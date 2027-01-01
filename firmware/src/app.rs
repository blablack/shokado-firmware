//! What the bento is doing while the PC is connected: which commands run, and the work
//! that each turn of the main loop has for them.

use core::fmt::Write;

use shokado_proto::beeps::{self, Beeps, OUTPUTS};
use shokado_proto::controls::{second_program, Controls, PowerButton, WayOut, OUR_SECOND};
use shokado_proto::crash::Why;
use shokado_proto::exfat::NOT_FOUND;
use shokado_proto::midi::{Message, Parser};
use shokado_proto::midi_clock::Sender;
use shokado_proto::ui::{draw_splash, Request, Studio, Ui};
use shokado_proto::Command;
use shokado_proto::{crc32, put_target};

use crate::charger::{self, Battery};
use crate::clock::Millis;
use crate::controls::{self, Link};
use crate::crash;
use crate::display::Display;
use crate::far::{self, Far};
use crate::fast_stack;
use crate::files::CardDisk;
use crate::midi;
use crate::mmio::*;
use crate::power::{self, Left};
use crate::put::Put;
use crate::sound::Sound;
use crate::temperature;
use crate::timing::{self, Part};
use crate::touch::Touch;
use crate::usb_audio;
use crate::usb_host;
use crate::watchdog;
use crate::{files, groove, load, screen, start, status, streams, Fingers, Output, Panel, Report};
use shokado_proto::gauge::Gauge;

const POWERING_DOWN: &str = "Powering down";
const TOUCH_EVERY_MS: u32 = 10;
/// Less often under the screens: asking takes time that the sound may need.
const SCREENS_TOUCH_EVERY_MS: u32 = 20;
/// The second chip has new values every 2 ms.
const CONTROLS_EVERY_MS: u32 = 2;
/// Without the test screen, only for the way out. The second chip must hear something every
/// 100 ms.
const CONTROLS_IDLE_MS: u32 = 20;
/// Each message keeps us busy for most of a millisecond, and the groovebox needs that
/// time for sound.
const CONTROLS_PLAYING_MS: u32 = 3;
/// Every so many of the groovebox's messages is the sends' settings instead of the lights.
const SETTINGS_EVERY: u32 = 8;
/// Don't flood the PC if the sound is late.
const LATE_EVERY_MS: u32 = 1_000;
/// How often the groovebox says how hard it works.
const LOAD_EVERY_MS: u32 = 10_000;
/// How often we look at the battery.
const BATTERY_EVERY_MS: u32 = 5_000;
/// And while the groovebox runs, which has sound to fill.
const BATTERY_PLAYING_MS: u32 = 10_000;
/// Under the charging picture: USB was just plugged in, and the charger may change its limit.
const BATTERY_CHARGING_PICTURE_MS: u32 = 500;
/// Without a PC and with nothing pressed, turn off after this long.
const IDLE_MS: u32 = 10 * 60 * 1000;
/// A pad that reads more than this is pressed. Some read up to about 3000 by themselves
/// (#28), which must not keep the bento on. The groovebox goes by each pad's own levels.
const PAD_PRESSED: u16 = 4_000;
/// With USB power there may be a PC. It gets this long to find us before the groovebox
/// starts, as nobody answers it while a project opens.
const PC_FIRST_MS: u32 = 2_000;
const STOP_BUTTON: u16 = 1 << 14;
const PLAY_BUTTON: u16 = 1 << 15;

pub struct App {
    touch: Option<Touch>,
    last_touch: u32,
    fingers: Fingers,
    panel: Option<Panel>,
    link: Option<Link>,
    last_link: u32,
    way_out: WayOut,
    power: PowerButton,
    off: Option<Off>,
    sound: Option<Sound>,
    /// How often the sound was late when we last said so, and when that was.
    told_late: (u32, u32),
    told_load: u32,
    /// When the chip's temperature was last told.
    told_heat: u32,
    /// The way to the sends on the second chip, once it is open.
    far: Option<Far>,
    told_far: bool,
    /// How many messages the second chip has had, to choose what goes.
    messages: u32,
    beeps: Beeps,
    /// One for each MIDI input, one for the bytes that the PC sends, and the last one for
    /// the controller's USB port.
    midi: [Parser; midi::PORTS + 2],
    /// Our MIDI clock, for the controller.
    clock: Sender,
    listing: Option<files::Listing>,
    streams: Option<streams::Test>,
    playing: Option<files::Playing>,
    groove: Option<groove::Session>,
    /// The computer has the card (#103).
    card_mode: Option<card_mode::CardMode>,
    /// How long after the main loop began the groovebox starts by itself. None: it doesn't,
    /// or it already did.
    autostart: Option<u32>,
    loop_began: Option<u32>,
    /// Since when the splash is on the screen, until the groovebox opens.
    splash_since: Option<u32>,
    /// The groovebox is to open, with these buttons down.
    open: Option<u16>,
    /// Card gaps we last told of, and when.
    told_gaps: (u32, u32),
    /// What the charger said last, if it answered.
    battery: Option<Battery>,
    /// How full it is, counted (#39).
    gauge: Gauge,
    /// A full battery seen while off has gone to the card (#194).
    full_kept: bool,
    last_battery: u32,
    /// Halfway through asking the charger while the groovebox runs.
    battery_look: Option<charger::Look>,
    charging_on: bool,
    /// The charger has its settings.
    charger_ready: bool,
    /// The screen shows that we are ready, and nothing else has drawn on it since.
    showing_status: bool,
    /// Why the last restart happened, for the ready screen.
    last_restart: Option<Why>,
    /// When something was last pressed, or a PC was there.
    last_used: u32,
    used_controls: Controls,
}

#[path = "card_mode.rs"]
mod card_mode;

/// Is this command of no use with the screen off?
fn needs_screen(command: &Command) -> bool {
    matches!(
        command,
        Command::Color(_)
            | Command::Light(_)
            | Command::Touch
            | Command::Controls
            | Command::Sound(_)
            | Command::Picture
    )
}

/// Turned off. With USB power we stay on, dark and silent, and the battery charges.
#[derive(Default)]
struct Off {
    /// The charger has been told to disconnect the battery.
    charger_told: bool,
    /// It has been asked to, for when USB power goes (#37).
    asked_while_powered: bool,
    /// When we last asked the charger whether USB power is there.
    last_asked: u32,
    /// It said no the last time. Only a second no in a row counts.
    said_no: bool,
    /// Since when the charging picture has been up.
    picture: Option<u32>,
}

/// How long the charging picture stays.
const PICTURE_MS: u32 = 4_000;
/// How often to look whether USB power has gone while off.
const POWER_ASK_MS: u32 = 500;

/// PI8, low while the button is down. Stock reads it as a plain input.
const POWER_BUTTON: u32 = 8;

fn power_button_down() -> bool {
    read(GPIOI + GPIO_IDR) >> POWER_BUTTON & 1 == 0
}

impl App {
    /// The link to the second chip needs the clock of full speed.
    pub fn new(time: &mut Millis, full_speed: bool) -> Self {
        modify(GPIOI + 0x0C, 0b11 << (POWER_BUTTON * 2), 0);
        modify(GPIOI, 0b11 << (POWER_BUTTON * 2), 0);
        Self {
            touch: None,
            last_touch: 0,
            fingers: Fingers::default(),
            panel: None,
            link: full_speed.then(|| Link::start(time)),
            last_link: 0,
            way_out: WayOut::default(),
            power: PowerButton::default(),
            off: None,
            sound: None,
            told_late: (0, 0),
            told_load: 0,
            told_heat: 0,
            far: None,
            told_far: false,
            messages: 0,
            beeps: Beeps::new(0),
            midi: [Parser::NEW; midi::PORTS + 2],
            clock: Sender::NEW,
            listing: None,
            streams: None,
            playing: None,
            groove: None,
            card_mode: None,
            autostart: None,
            loop_began: None,
            splash_since: None,
            open: None,
            told_gaps: (0, 0),
            battery: None,
            last_battery: 0,
            battery_look: None,
            gauge: Gauge::default(),
            full_kept: false,
            charging_on: false,
            charger_ready: false,
            showing_status: false,
            last_restart: None,
            last_used: 0,
            used_controls: Controls::default(),
        }
    }

    pub fn is_off(&self) -> bool {
        self.off.is_some()
    }

    /// Once, before USB: set up the charger and show that we are ready. If it was off and
    /// only USB power woke it, show that it charges and stay off.
    pub fn boot(&mut self, time: &mut Millis, left: Left, last_restart: Option<Why>) {
        self.last_restart = last_restart;
        self.charger_ready = charger::set_up(time).is_ok();
        // The meter needs a moment for its first reading.
        time.pause(100);
        self.look_at_battery(time);
        let woken = left == Left::Off && self.usb_woke_us(time);
        if !woken && self.starts_by_itself() {
            let powered = charger::usb_power(time) == Some(true);
            self.autostart = Some(if powered { PC_FIRST_MS } else { 0 });
        }
        // Screen start also starts the big memory, which loading a build needs.
        if crate::sdram::start(time).is_ok() {
            if woken {
                status::show_charging(self.battery);
            } else if self.autostart.is_some() {
                // The groovebox needs it anyway, and drawing is slow without.
                crate::instruction_cache_on();
                Display::new().still(|canvas| draw_splash(canvas, ""));
                self.splash_since = Some(time.now());
            } else {
                status::show(self.battery, self.last_restart);
            }
            if screen::start(time).is_ok() {
                screen::set_light(50);
                self.showing_status = !woken && self.autostart.is_none();
            }
        }
        if woken {
            let picture = Some(time.now());
            self.stay_dark(picture);
        }
        self.last_used = time.now();
    }

    /// The flashed build opens the groovebox at power on. Not after a crash, or something
    /// that crashes it would do so again and again.
    fn starts_by_itself(&self) -> bool {
        load::running_build().is_none()
            && self.link.is_some()
            && self.last_restart.is_none()
            && !crash::dev_mode()
    }

    /// The PC wants the bento for something else: stay on the ready screen.
    pub fn stay(&mut self) {
        if self.autostart.take().is_some() {
            self.show_ready();
        }
    }

    /// The ready screen, which says how to go on.
    fn show_ready(&mut self) {
        if screen::started() {
            status::show(self.battery, self.last_restart);
            self.showing_status = true;
            self.splash_since = None;
        }
    }

    /// The groovebox at power on, unless a button is held. Stop and Play don't count: they
    /// may still be down from asking for the restart.
    fn run_autostart(&mut self, time: &mut Millis, now: u32) {
        let began = *self.loop_began.get_or_insert(now);
        if self
            .autostart
            .is_none_or(|wait| now.wrapping_sub(began) < wait)
        {
            return;
        }
        self.autostart = None;
        let held = self.link.as_mut().and_then(|link| link.wait(time).ok());
        let held = held.unwrap_or_default();
        if held.buttons & !(STOP_BUTTON | PLAY_BUTTON) != 0 {
            self.used_controls = held;
            self.show_ready();
            return;
        }
        self.open = Some(held.buttons);
    }

    /// Open the groovebox without a PC having asked for it. Not a part of `run`, or its
    /// stack frame would come on top of what the card needs.
    pub fn open_if_asked(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        let Some(down) = self.open.take() else {
            return;
        };
        self.showing_status = false;
        self.start_groove(beeps::GROOVE_LOUDNESS, time, output, now);
        match &mut self.groove {
            Some(groove) => {
                groove.already_down(down);
                if let Some(since) = self.splash_since.take() {
                    groove.splash(since);
                }
            }
            None => self.show_ready(),
        }
    }

    /// Restart into the flashed build, which then stays on the ready screen.
    #[inline(never)]
    pub fn restart_into_dev_mode(&mut self, time: &mut Millis, output: &mut Output) {
        if !self.keep_unsaved(time, output, "Restarting") {
            return;
        }
        self.close_groove(time);
        self.stop_sound(time);
        crate::lights_off(&mut self.link, time);
        crash::set_dev_mode(true);
        power::note(Left::On);
        unsafe { start::restart() }
    }

    /// Was it USB power and not the button? The meter may need a moment for both voltages.
    fn usb_woke_us(&mut self, time: &mut Millis) -> bool {
        const TRIES: u32 = 5;
        for _ in 0..TRIES {
            if power_button_down() {
                return false;
            }
            if charger::usb_power(time) == Some(true) && self.charging_on {
                return true;
            }
            time.pause(100);
            self.look_at_battery(time);
        }
        charger::usb_power(time) == Some(true)
    }

    fn look_at_battery(&mut self, time: &mut Millis) {
        if !self.charger_ready {
            self.charger_ready = charger::set_up(time).is_ok();
            return;
        }
        let battery = charger::look(time, &mut self.charging_on).ok();
        self.battery = battery.map(|mut battery| {
            self.gauge.read(&mut battery, time.now());
            battery
        });
    }

    /// Run a command from the PC. The ones about the USB connection itself aren't ours.
    pub fn command(
        &mut self,
        command: Command,
        time: &mut Millis,
        output: &mut Output,
        report: &Report,
        now: u32,
    ) {
        if self.off.is_some() && command != Command::Charger {
            output.text("# off, hold the power button to turn on\r\n");
            return;
        }
        // The card test has the card to itself, so anything else ends it.
        if command != Command::Hello {
            self.streams = None;
        }
        if !matches!(command, Command::Hello | Command::Info | Command::Unknown) {
            self.stay();
        }
        if self.refused_in_card_mode(&command, output) {
            return;
        }
        self.close_groove_for(&command, time, output);
        if needs_screen(&command) && !screen::started() {
            output.text("# the screen is off, start it with: screen\r\n");
            return;
        }
        if (needs_screen(&command) && command != Command::Picture)
            || matches!(
                command,
                Command::Screen | Command::Groove(_) | Command::Memory(_) | Command::Play(..)
            )
        {
            self.showing_status = false;
        }
        match command {
            Command::Hello => crate::hello(output),
            Command::Info => crate::info(output, report),
            Command::Dump => output.start_dump(),
            Command::Charger => crate::show_charger(output, time),
            Command::SecondCore(start) => crate::show_second_core(output, time, start),
            Command::Screen => {
                self.touch = None;
                self.stop_sound(time);
                self.stop_panel(time);
                crate::start_screen(output, time);
            }
            Command::Touch => {
                self.stop_sound(time);
                self.stop_panel(time);
                self.touch = crate::start_touch(output, time);
            }
            Command::Controls => {
                self.touch = None;
                self.stop_sound(time);
                self.panel = Panel::start(output, &mut self.link, time);
            }
            Command::Sound(loudness) => self.beep(loudness, time, output, now),
            Command::Color(color) => {
                self.touch = None;
                self.stop_sound(time);
                self.stop_panel(time);
                screen::draw(time, color);
                output.text("# ok\r\n");
            }
            Command::Light(percent) => {
                screen::set_light(percent);
                output.text("# ok\r\n");
            }
            Command::Picture => output.start_picture(screen::picture(), now),
            Command::Press(_) | Command::Tap(..) | Command::Turn(..) | Command::Midi(..) => {
                self.by_hand(&command, output, now);
            }
            Command::Card(megabytes) => {
                self.stop_sound(time);
                self.listing = None;
                crate::test_card(output, time, megabytes);
            }
            Command::Files(path) => {
                self.pause_card(time);
                self.listing = files::Listing::start(output, time, path.as_str());
            }
            Command::Streams(path) => {
                self.stop_sound(time);
                self.listing = None;
                self.streams = streams::Test::start(output, time, path.as_str());
            }
            Command::Play(percent, path) => self.play(percent, path.as_str(), time, output, now),
            Command::Get(path) => self.send_file(path.as_str(), time, output),
            Command::Memory(megabytes) => {
                self.stop_sound(time);
                crate::test_memory(output, time, megabytes);
            }
            Command::Groove(loudness) => self.start_groove(loudness, time, output, now),
            Command::Instrument(..) | Command::Save(_) | Command::Open(_) => {
                self.groove_command(command, time, output, now);
            }
            Command::Peek(address) => crate::peek(output, &mut self.link, time, address),
            Command::Reboot
            | Command::DevMode
            | Command::Load { .. }
            | Command::Put { .. } => {}
            Command::Unknown => output.text(
                "# commands: hello, info, dump, load, charger, m4, screen, touch, controls, sound, card, files, streams, get, put, replace, play, groove, kit, keys, sampler, granular, save, open, color, light, picture, press, tap, turn, midi, memory, peek, reboot, devmode\r\n",
            ),
        }
    }

    /// Save a file that arrived over USB. The card and the memory that files are read to
    /// are taken from whoever had them.
    pub fn save_put(&mut self, put: &Put, time: &mut Millis, output: &mut Output, now: u32) {
        (self.listing, self.streams) = (None, None);
        if self.playing.take().is_some() {
            self.stop_sound(time);
        }
        if let Some(sound) = &mut self.sound {
            sound.catch_up(); // silence while the card is busy
        }
        self.pause_card(time);
        let start = time.now();
        let result = save_file(put, time);
        let ms = time.now().wrapping_sub(start);
        if let Some(groove) = &mut self.groove {
            groove.resume_card(time);
            groove.resync();
        }
        if let Some(sound) = &mut self.sound {
            sound.catch_up();
            sound.forget_counts();
        }
        timing::forget();
        self.told_late = (0, now);
        if !output.dumping() {
            let _ = match result {
                Ok(len) => write!(output, "# put ok: {len} bytes in {ms} ms\r\n"),
                Err(why) => write!(output, "# put failed: {why}\r\n"),
            };
        }
    }

    /// Push a button, tap the screen, turn a knob or play over MIDI for the PC.
    fn by_hand(&mut self, command: &Command, output: &mut Output, now: u32) {
        if let (true, Command::Press(button)) = (self.in_card_mode(), command) {
            self.card_button(1 << *button, output, now);
            return output.text("# press ok\r\n");
        }
        if let Command::Midi(bytes, count) = command {
            return self.midi_by_hand(&bytes[..*count], output, now);
        }
        let what = match command {
            Command::Press(_) => "press",
            Command::Tap(..) => "tap",
            _ => "turn",
        };
        let work = |screens: &mut Ui, studio: &mut Studio| match *command {
            Command::Press(button) => {
                screens.button(button, true, studio);
                screens.button(button, false, studio);
            }
            Command::Tap(x, y) => {
                screens.touch_down(x, y, studio);
                screens.touch_up(studio);
            }
            Command::Turn(knob, steps) => {
                screens.knob(knob, steps, studio);
            }
            _ => {}
        };
        let done = self.groove.as_mut().map(|groove| groove.work(work));
        if !output.dumping() {
            let how = match done {
                Some(()) => "ok",
                None => "failed: start the groovebox first, with: groove",
            };
            let _ = write!(output, "# {what} {how}\r\n");
        }
    }

    /// What the MIDI inputs heard since the last time.
    fn run_midi(&mut self, now: u32) {
        while let Some((port, byte)) = midi::take() {
            self.midi_byte(port, byte, now);
        }
    }

    /// The controller on the second USB port, powered while the groovebox is open.
    fn run_controller(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        // A packet of USB MIDI has no more bytes of MIDI than this.
        let mut bytes = [0; usb_host::PACKET / 4 * 3];
        let mut count = 0;
        let changed = usb_host::run(self.groove.is_some(), time, now, &mut |byte| {
            if let Some(place) = bytes.get_mut(count) {
                *place = byte;
                count += 1;
            }
        });
        for &byte in &bytes[..count] {
            self.midi_byte(midi::PORTS + 1, byte, now);
        }
        if let Some(state) = changed.filter(|_| !output.dumping()) {
            crate::tell_controller(output, state);
        }
        let Some(groove) = &self.groove else {
            return;
        };
        // Whoever follows a clock doesn't send one, or the two would chase each other.
        if groove.follows_clock(now) {
            self.clock.forget();
        } else {
            let (playing, tempo) = groove.transport();
            self.clock.step(now, playing, tempo, &mut usb_host::send);
        }
    }

    /// Bytes from the PC, as if they came in over MIDI.
    fn midi_by_hand(&mut self, bytes: &[u8], output: &mut Output, now: u32) {
        for &byte in bytes {
            self.midi_byte(midi::PORTS, byte, now);
        }
        output.text(if self.groove.is_some() {
            "# midi ok\r\n"
        } else {
            "# midi failed: start the groovebox first, with: groove\r\n"
        });
    }

    fn midi_byte(&mut self, port: usize, byte: u8, now: u32) {
        let message = self.midi[port].push(byte);
        if let (Some(message), Some(groove)) = (message, self.groove.as_mut()) {
            // Someone plays, if only on a track without a sound.
            if matches!(message, Message::NoteOn { .. }) {
                self.last_used = now;
            }
            groove.work(|screens, studio| screens.midi(message, now, studio));
        }
    }

    /// Send a file of the card to the PC. It takes the memory that files are read to.
    fn send_file(&mut self, path: &str, time: &mut Millis, output: &mut Output) {
        self.listing = None;
        if self.playing.take().is_some() {
            self.stop_sound(time);
        }
        if let Some(sound) = &mut self.sound {
            sound.catch_up(); // silence while the card is busy
        }
        match files::fetch(time, path) {
            Ok((file, crc)) => output.start_file(file, crc),
            Err(why) => {
                if !output.dumping() {
                    let _ = write!(output, "# get failed: {why}\r\n");
                }
            }
        }
        if let Some(sound) = &mut self.sound {
            sound.catch_up();
            sound.forget_counts();
        }
    }

    /// Some commands need the big memory, the sound or the controls for themselves.
    fn close_groove_for(&mut self, command: &Command, time: &mut Millis, output: &mut Output) {
        let takes_over = matches!(
            command,
            Command::Screen
                | Command::Card(_)
                | Command::Play(..)
                | Command::Streams(_)
                | Command::Get(_)
                | Command::Memory(_)
                | Command::Sound(_)
                | Command::Color(_)
                | Command::Touch
                | Command::Controls
        );
        if takes_over && self.close_groove(time) {
            self.stop_sound(time);
            crate::lights_off(&mut self.link, time);
            output.text("# groove closed\r\n");
        }
    }

    /// Let go of the card, if the groovebox is reading from it.
    pub fn pause_card(&mut self, time: &mut Millis) {
        if let Some(groove) = &mut self.groove {
            groove.pause_card(time);
        }
    }

    /// True if there was one. It must not be left in the middle of a read.
    pub fn close_groove(&mut self, time: &mut Millis) -> bool {
        self.pause_card(time);
        if let Some(groove) = &mut self.groove {
            groove.rest_screen();
        }
        // Not taken out: that would copy it onto the stack.
        let was_there = self.groove.is_some();
        self.groove = None;
        was_there
    }

    fn stop_sound(&mut self, time: &mut Millis) {
        self.sound = crate::stop_sound(self.sound.take(), time);
    }

    fn stop_panel(&mut self, time: &mut Millis) {
        crate::stop_panel(&mut self.panel, &mut self.link, time);
    }

    /// The first eight pads beep.
    fn beep(&mut self, loudness: u32, time: &mut Millis, output: &mut Output, now: u32) {
        self.touch = None;
        self.stop_sound(time);
        self.playing = None;
        self.beeps = Beeps::new(loudness);
        self.sound = crate::start_sound(output, time);
        self.told_late = (0, now);
        if let Some(sound) = &mut self.sound {
            self.panel = Panel::start(output, &mut self.link, time);
            sound.catch_up();
        }
    }

    /// Play a WAV from the card.
    fn play(&mut self, percent: u32, path: &str, time: &mut Millis, output: &mut Output, now: u32) {
        self.touch = None;
        self.listing = None;
        self.stop_panel(time);
        // The sound keeps running between samples, as starting it clicks.
        if let Some(sound) = &mut self.sound {
            sound.catch_up(); // silence while we load
        }
        self.playing = files::Playing::load(output, time, percent, path);
        if let Some(playing) = &mut self.playing {
            if let Some(sound) = &mut self.sound {
                sound.catch_up();
                sound.forget_counts();
            } else {
                self.sound = crate::start_sound(output, time);
                playing.wait_first();
            }
            self.told_late = (0, now);
        }
    }

    #[inline(never)]
    fn start_groove(&mut self, loudness: u32, time: &mut Millis, output: &mut Output, now: u32) {
        self.touch = None;
        self.listing = None;
        self.playing = None;
        self.stop_panel(time);
        self.close_groove(time); // the old one must be gone first
        self.stop_sound(time);
        self.groove = crate::start_groove(output, &mut self.link, time, loudness);
        self.told_gaps = (0, now);
        if let Some(groove) = &mut self.groove {
            groove.set_battery(self.battery, &mut self.gauge);
            if let Err(why) = groove.offer_recovery(time) {
                if !output.dumping() {
                    let _ = write!(output, "# groove recovery file: {why}\r\n");
                }
            }
            // Opened in the next turn of the main loop, with the screen showing.
            groove.start_up_next();
            // Without the file, the pads keep their usual levels.
            if let Err(why) = groove.read_system(time) {
                if !output.dumping() {
                    let _ = write!(output, "# groove pad settings: {why}\r\n");
                }
            }
            // Before there is sound, so that Proj doesn't have to (#191). If this doesn't
            // work, Proj asks again and says why.
            let _ = groove.list_projects(time);
            self.sound = crate::start_sound(output, time);
            self.told_late = (0, now);
            self.told_load = now;
            timing::forget();
        }
    }

    fn groove_command(
        &mut self,
        command: Command,
        time: &mut Millis,
        output: &mut Output,
        now: u32,
    ) {
        self.listing = None;
        if let (Some(groove), Some(sound)) = (&mut self.groove, &mut self.sound) {
            crate::groove_command(command, groove, sound, output, time);
            timing::forget(); // loading and saving take long, and are not what we look for
            self.told_late = (0, now);
        } else {
            output.text("# groove failed: start it first, with: groove\r\n");
        }
    }

    /// The work of one turn of the main loop.
    pub fn run(&mut self, time: &mut Millis, output: &mut Output, now: u32, pc: bool) {
        self.run_power(time, output, now);
        if self.off.is_none() {
            self.run_idle(time, output, now, pc);
        }
        if self.off.is_none() {
            self.run_autostart(time, now);
        }
        // Also while off, because it is what switches charging on.
        self.run_battery(time, now);
        self.run_full_battery(time, output);
        self.run_touch(time, output, now);
        self.run_controls(time, output, now);
        self.run_midi(now);
        self.run_controller(time, output, now);
        self.run_sound(output, now);
        self.run_stream(time, output, now);
        // The copying stops when a fill is due, which then mustn't wait for the screens.
        self.run_sound(output, now);
        self.run_screens(time, output, now);
        if let Some(listing) = &mut self.listing {
            if output.has_room() && !listing.next(output, time) {
                self.listing = None;
            }
        }
        if let Some(test) = &mut self.streams {
            if output.has_room() && !test.next(output, time) {
                self.streams = None;
            }
        }
    }

    /// Draw the groovebox's screens, take what a finger does on them, and do what they ask.
    fn run_screens(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        let (Some(groove), Some(sound)) = (&mut self.groove, &mut self.sound) else {
            return;
        };
        if !screen::started() {
            return;
        }
        if now.wrapping_sub(self.last_touch) >= SCREENS_TOUCH_EVERY_MS {
            self.last_touch = now;
            groove.touch(time);
        }
        // Not `now`: a command may have loaded samples for seconds since that was read.
        let held = output.sending_picture(now);
        groove.draw(time.now(), held);
        let request = groove.request();
        if request == Some(Request::CardMode) {
            self.enter_card_mode(time, output);
        } else if let Some(request) = request {
            self.listing = None;
            crate::groove_request(request, groove, sound, output, time);
            timing::forget();
            self.told_late = (0, now);
        } else if groove.audition_moves(time.now()) {
            // Silent, as for loading: see below.
            sound.catch_up();
            groove.audition(time.now());
            sound.catch_up();
            sound.forget_counts();
            timing::forget();
            self.told_late = (0, now);
        } else if self.listing.is_none() && groove.folder_waits() {
            // Silent, as for loading: see below.
            sound.catch_up();
            groove.read_folder(time, output);
            sound.catch_up();
            sound.forget_counts();
            timing::forget();
            self.told_late = (0, now);
        } else if self.listing.is_none() && groove.preview_waits(time.now()) {
            // The sound's buffer goes round by itself, so nothing may be left in it.
            sound.catch_up();
            groove.load_preview(time, output);
            sound.catch_up();
            sound.forget_counts();
            timing::forget();
            self.told_late = (0, now);
        }
    }

    /// Turn off when nobody is there.
    fn run_idle(&mut self, time: &mut Millis, output: &mut Output, now: u32, pc: bool) {
        if pc || self.playing.is_some() {
            self.last_used = now;
        }
        if let Some(groove) = &self.groove {
            // A finger on the screen or a pad counts as much as a button.
            let alone = if groove.sounding() {
                0
            } else {
                groove.left_alone()
            };
            if alone < now.wrapping_sub(self.last_used) {
                self.last_used = now.wrapping_sub(alone);
            }
        }
        if now.wrapping_sub(self.last_used) > IDLE_MS {
            self.turn_off(time, output, now);
        }
    }

    /// A battery that got full while off goes to the card at once: unplugging cuts the power,
    /// and starting again forgets what only the memory holds (#194).
    fn run_full_battery(&mut self, time: &mut Millis, output: &mut Output) {
        if self.full_kept || self.off.is_none() || !screen::started() {
            return;
        }
        if self.gauge.saved().drawn != 0 {
            return;
        }
        // Once: a card that can't be written isn't tried again and again.
        self.full_kept = true;
        if let Err(why) = groove::keep_full(time, output, &mut self.gauge) {
            let _ = write!(output, "# groove failed to save the battery: {why}\r\n");
        }
    }

    /// Asking the charger takes a few ms, too long while there is sound to fill.
    fn run_battery(&mut self, time: &mut Millis, now: u32) {
        let every = match &self.off {
            Some(off) if off.picture.is_some() => BATTERY_CHARGING_PICTURE_MS,
            _ => BATTERY_EVERY_MS,
        };
        if self.sound.is_some() {
            self.run_battery_playing(time, now);
            return;
        }
        if now.wrapping_sub(self.last_battery) < every {
            return;
        }
        self.last_battery = now;
        self.look_at_battery(time);
        if self.showing_status {
            status::update(self.battery, self.last_restart);
        }
    }

    /// The same while the groovebox runs, one short step at each turn.
    fn run_battery_playing(&mut self, time: &mut Millis, now: u32) {
        let Some(groove) = &mut self.groove else {
            return;
        };
        let due = self.charger_ready && now.wrapping_sub(self.last_battery) >= BATTERY_PLAYING_MS;
        if self.battery_look.is_none() && !due {
            return;
        }
        self.last_battery = now;
        let look = self.battery_look.get_or_insert_default();
        match look.next(time, &mut self.charging_on) {
            Ok(None) => return,
            Ok(Some(mut battery)) => {
                self.gauge.read(&mut battery, now);
                self.battery = Some(battery);
                groove.set_battery(self.battery, &mut self.gauge);
            }
            // Asked again the next time.
            Err(_) => {}
        }
        self.battery_look = None;
    }

    /// Hold the power button to turn off. Once off, a short press shows the battery, and
    /// holding it restarts, while it is still down, so that holding on brings up the
    /// bootloader's screen.
    fn run_power(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        let held = self.power.released(power_button_down(), now);
        let long = |ms| ms >= PowerButton::OFF_MS;
        if self.off.is_none() && self.power.down_for(now).is_some_and(long) {
            // Held long enough, which says so before it is let go.
            if let Some(groove) = &mut self.groove {
                groove.leaving(POWERING_DOWN);
            }
        }
        if self.off.is_none() {
            if held.is_some_and(long) {
                self.turn_off(time, output, now);
            }
            return;
        }
        let down = self.power.down_for(now);
        if down.is_some_and(|ms| ms >= PowerButton::ON_MS) {
            self.stay_connected(time);
            power::note(Left::On);
            unsafe { start::restart() }
        }
        if held.is_some_and(|ms| ms >= PowerButton::PRESS_MS) {
            self.show_level(time, now);
        }
        self.stay_off(time, now);
    }

    /// While off, the charging picture again, with the battery as it is now.
    fn show_level(&mut self, time: &mut Millis, now: u32) {
        if !screen::started() {
            return;
        }
        self.look_at_battery(time);
        status::show_charging(self.battery);
        screen::set_light(50);
        if let Some(off) = &mut self.off {
            off.picture = Some(now);
        }
    }

    /// Put the charging picture away, and disconnect the battery once USB power is gone.
    fn stay_off(&mut self, time: &mut Millis, now: u32) {
        let Some(off) = &mut self.off else {
            return;
        };
        if off
            .picture
            .is_some_and(|since| now.wrapping_sub(since) >= PICTURE_MS)
        {
            off.picture = None;
            screen::set_light(0);
        }
        if off.charger_told || now.wrapping_sub(off.last_asked) < POWER_ASK_MS {
            return;
        }
        off.last_asked = now;
        // With USB power, from a PC or a charger, the battery stays and charges. No answer
        // says nothing, so ask again.
        let Some(powered) = charger::usb_power(time) else {
            return;
        };
        // Already now, so that an almost empty battery that stops the meter can't leave us
        // on in the dark after unplugging (#37). It takes effect when USB power goes.
        if powered && !off.asked_while_powered {
            off.asked_while_powered = charger::disconnect_battery(time).is_ok();
        }
        if !powered && off.said_no {
            off.charger_told = charger::disconnect_battery(time).is_ok();
        }
        off.said_no = !powered;
    }

    /// Before a restart while off: take back the request to disconnect the battery, so that
    /// unplugging later doesn't cut the power of a bento that is on.
    pub fn stay_connected(&mut self, time: &mut Millis) {
        if self.off.is_some() {
            // Without an answer there was none made either, or the next start tries again.
            let _ = charger::stay_connected(time);
        }
    }

    /// False if there is unsaved work and it couldn't be kept. The screen says meanwhile what
    /// the bento is doing.
    fn keep_unsaved(&mut self, time: &mut Millis, output: &mut Output, doing: &str) -> bool {
        let Some(groove) = &mut self.groove else {
            return true;
        };
        if let Some(sound) = &mut self.sound {
            sound.catch_up(); // silence while the card is busy
        }
        groove.pause_card(time);
        watchdog::feed();
        groove.leaving(doing);
        groove.draw_all();
        watchdog::feed();
        let kept = groove.keep_unsaved(time, output);
        if let Err(why) = kept {
            groove.failed("Couldn't keep your work, so staying on");
            if !output.dumping() {
                let _ = write!(output, "# groove failed, staying on: {why}\r\n");
            }
            groove.resume_card(time);
        }
        groove.resync();
        if let Some(sound) = &mut self.sound {
            sound.catch_up();
            sound.forget_counts();
        }
        kept.is_ok()
    }

    /// Stop everything and go dark. Unsaved work goes into the recovery file first, and if
    /// that fails we stay on.
    fn turn_off(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        if !self.keep_unsaved(time, output, POWERING_DOWN) {
            // Ask again in a while, not at every turn.
            self.last_used = now;
            return;
        }
        (self.touch, self.panel, self.listing) = (None, None, None);
        self.streams = None;
        self.close_groove(time);
        (self.playing, self.card_mode) = (None, None);
        self.stop_sound(time);
        crate::lights_off(&mut self.link, time);
        if screen::started() {
            screen::set_light(0);
            // The panel goes on taking the picture, and the next light would come on with
            // this one still there for a moment (#124).
            screen::rect(0, 0, screen::WIDTH, screen::HEIGHT, 0);
        }
        self.showing_status = false;
        self.autostart = None;
        crash::set_dev_mode(false); // turned on again, it is a groovebox
        self.stay_dark(None);
        output.text("# off\r\n");
    }

    /// Off from here on. The second chip never turns its button lights quite off, so it is
    /// held in reset. That silences the buttons, but not the power button.
    fn stay_dark(&mut self, picture: Option<u32>) {
        power::note(Left::Off);
        self.link = None;
        controls::hold_second_chip();
        self.off = Some(Off {
            picture,
            ..Off::default()
        });
    }

    /// A loaded build is about to start. It must find the second chip running, and not stay
    /// off itself.
    pub fn wake(&mut self, time: &mut Millis) {
        self.stay_connected(time);
        if self.off.take().is_some() {
            power::note(Left::On);
            controls::release_second_chip(time);
        }
    }

    fn run_touch(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        if let Some(touch) = &self.touch {
            if now.wrapping_sub(self.last_touch) >= TOUCH_EVERY_MS {
                self.last_touch = now;
                crate::show_touch(output, time, touch, &mut self.fingers);
            }
        }
    }

    /// Talk to the second chip: the lights go there, and the controls come back. For the
    /// groovebox a message is started here and picked up in a later turn.
    fn run_controls(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        let every = if self.panel.is_some() {
            CONTROLS_EVERY_MS
        } else if self.groove.is_some() {
            CONTROLS_PLAYING_MS
        } else {
            CONTROLS_IDLE_MS
        };
        let Some(link) = &mut self.link else {
            return;
        };
        // Only the groovebox has no time to wait. The test screen and the ready screen have
        // each message answered at once, as the computer expects of them.
        let waits = self.groove.is_none();
        let mut answer = if waits { None } else { link.answer(time) };
        if now.wrapping_sub(self.last_link) >= every {
            self.last_link = now;
            let before = timing::now();
            let lights = match &self.groove {
                Some(groove) => groove.lights(),
                None => self
                    .panel
                    .as_ref()
                    .map(|panel| panel.lights)
                    .unwrap_or_default(),
            };
            self.messages = self.messages.wrapping_add(1);
            // Now and then the sends' settings go in the lights' place, if anyone there
            // wants them.
            let settings = self.groove.as_ref().map(groove::Session::sends);
            let settings =
                settings.filter(|_| self.messages.is_multiple_of(SETTINGS_EVERY) && ours());
            match settings {
                _ if waits => answer = Some(link.exchange(time, &lights)),
                Some(settings) => link.send(time, &settings.message()),
                None => link.send(time, &lights.message()),
            }
            timing::took(Part::Controls, before);
        }
        match answer {
            Some(Ok(Some(new))) => self.new_controls(new, time, output, now),
            Some(Err(why)) => {
                if self.panel.take().is_some() && !output.dumping() {
                    let _ = write!(output, "# controls error: {why}\r\n");
                }
            }
            Some(Ok(None)) | None => {}
        }
    }

    fn new_controls(&mut self, new: Controls, time: &mut Millis, output: &mut Output, now: u32) {
        if self.way_out.held(&new, now) {
            power::note(Left::On);
            unsafe { start::restart() }
        }
        let pressed = new.buttons & !self.used_controls.buttons;
        // Knobs jitter a little, so only buttons, pads and real turns count here. The rest
        // that the groovebox hears is in run_idle.
        let old = &self.used_controls;
        let turned = new.knobs.iter().zip(old.knobs).any(|(new, old)| {
            let apart = new.abs_diff(old);
            apart.min(36_000 - apart) > 300
        });
        let pressing = self.groove.is_none() && new.pads.iter().any(|pad| *pad > PAD_PRESSED);
        if turned || new.buttons != old.buttons || pressing {
            self.used_controls = new;
            self.last_used = now;
        }
        let play = pressed & PLAY_BUTTON != 0 && new.buttons & STOP_BUTTON == 0;
        if play && self.showing_status && self.autostart.is_none() {
            crash::set_dev_mode(false);
            self.open = Some(new.buttons);
            return;
        }
        if self.in_card_mode() {
            self.card_button(pressed, output, now);
            return;
        }
        if let Some(panel) = &mut self.panel {
            panel.update(new, output, time);
        }
        if let Some(groove) = &mut self.groove {
            groove.controls(&new, output);
        }
    }

    /// Read ahead for the groovebox's long samples.
    fn run_stream(&mut self, time: &mut Millis, output: &mut Output, now: u32) {
        let Some(groove) = &mut self.groove else {
            return;
        };
        // A listing has the card to itself.
        if self.listing.is_some() {
            return;
        }
        loop {
            if let Err(why) = groove.feed(time) {
                if !output.dumping() {
                    let _ = write!(output, "# groove card: {why}\r\n");
                }
                break;
            }
            // What was read is copied a slice at a time, and while mixing is slow there are
            // too few turns for one slice in each (#116). So go on until a fill is due.
            let due = self.sound.as_ref().is_none_or(Sound::due);
            if due || !groove.copying() {
                break;
            }
        }
        if let Some(after) = groove.take_gave_up() {
            let _ = write!(
                output,
                "# m4 gave no picture for {after} ms, the m7 draws\r\n"
            );
        }
        let gaps = groove.gaps();
        if gaps > self.told_gaps.0 && now.wrapping_sub(self.told_gaps.1) > LATE_EVERY_MS {
            self.told_gaps = (gaps, now);
            if !output.dumping() {
                let _ = write!(output, "# groove card behind, {gaps} gaps\r\n");
            }
        }
    }

    /// Fill the buffer with whatever is making sound.
    fn run_sound(&mut self, output: &mut Output, now: u32) {
        let Some(sound) = &mut self.sound else {
            (self.playing, self.groove) = (None, None);
            return;
        };
        if self.groove.is_some() && now.wrapping_sub(self.told_heat) > LOAD_EVERY_MS {
            self.told_heat = now;
            let heat = temperature::read_celsius().filter(|_| !output.dumping());
            if let Some(degrees) = heat {
                let _ = write!(output, "# chip temperature {degrees} C\r\n");
            }
        }
        if let Some(groove) = &mut self.groove {
            timing::turn();
            let mut load = None;
            if !far::running() {
                self.far = None;
            }
            if self.far.is_none() && ours() {
                self.far = Far::start();
            }
            let far = self.far;
            fast_stack::run(|| load = sound.update(|at| groove.next(at, far)));
            if groove.sends_far() != self.told_far && !output.dumping() {
                self.told_far = groove.sends_far();
                let who = if self.told_far { "second" } else { "main" };
                let _ = write!(output, "# the {who} chip runs the sends\r\n");
            }
            usb_audio::set_loudness(groove.loudness());
            if let Some(load) = load {
                groove.keep_up(load);
            }
            groove.measure(sound, now);
            if groove.playing() && now.wrapping_sub(self.told_load) > LOAD_EVERY_MS {
                self.told_load = now;
                if !output.dumping() {
                    let _ = write!(
                        output,
                        "# groove slowest fill {} of 5333 us, late {}, voices dropped {}\r\n",
                        sound.slowest_us(),
                        sound.late,
                        groove.dropped()
                    );
                    tell_worst(output, groove.picture_ms());
                }
            }
        } else if let Some(playing) = &mut self.playing {
            sound.update(|_| playing.next());
        } else {
            // The first eight pads, each for one output.
            let held = self.panel.as_ref().map(|panel| panel.last.pads);
            let on =
                core::array::from_fn::<_, OUTPUTS, _>(|n| held.is_some_and(|pads| pads[n] > 0));
            sound.update(|_| self.beeps.next(&on));
        }
        if sound.late > self.told_late.0 && now.wrapping_sub(self.told_late.1) > LATE_EVERY_MS {
            self.told_late = (sound.late, now);
            if !output.dumping() {
                let _ = write!(output, "# sound late {} times\r\n", sound.late);
                if let Some(groove) = &self.groove {
                    tell_worst(output, groove.picture_ms());
                }
            }
        }
        if self.playing.as_ref().is_some_and(files::Playing::finished) {
            self.playing = None;
            if !output.dumping() {
                let _ = write!(
                    output,
                    "# play done, slowest fill {} of 5333 us, late {}\r\n",
                    sound.slowest_us(),
                    sound.late
                );
            }
        }
    }
}

fn tell_worst(output: &mut Output, picture_ms: u32) {
    let [turn, controls, start, end, copy, draw, show] = timing::worst();
    let _ = write!(
        output,
        "# groove worst us: turn {turn}, controls {controls}, read start {start}, read end {end}, copy {copy}, draw {draw}, show {show}, m4 picture {picture_ms} ms\r\n"
    );
}

fn save_file(put: &Put, time: &mut Millis) -> Result<usize, &'static str> {
    let data = put.data()?;
    let (folder, name) = put_target(put.path.as_str())?;
    let (card, volume) = files::open_card(time)?;
    let mut disk = CardDisk::new(&card, time);
    if !put.replace {
        // Anything but "it isn't there" stops here: we don't write what we couldn't look up.
        match volume.find(&mut disk, put.path.as_str()) {
            Err(NOT_FOUND) => {}
            Ok(_) => return Err("there is such a file already"),
            Err(why) => return Err(why),
        }
    }
    volume.save(&mut disk, folder, name, data)?;
    let len = data.len();
    // It may be the next firmware: only say ok once the card gives back what was sent.
    let entry = volume
        .find(&mut disk, put.path.as_str())?
        .ok_or(NOT_FOUND)?;
    let back = files::read_file(time, &card, &volume, &entry)?;
    if back.len() != len || crc32(back) != put.crc {
        return Err("the card gives back something else: put it again");
    }
    Ok(len)
}

/// Whether the second chip said last that it runs our program.
fn ours() -> bool {
    second_program(&controls::last().bytes) == Some(OUR_SECOND)
}
