//! Shokado. Takes the place of stock's main app and is started by the bootloader. Shows
//! that it is ready, keeps the battery, and is a USB serial port: the PC can load another
//! build into memory and start it, see load.rs. That build is this same program with the
//! feature "ram".
#![no_std]
#![no_main]

mod app;
mod blitter;
mod cache;
mod card;
mod charger;
mod clock;
mod controls;
mod crash;
mod display;
mod far;
mod fast_stack;
mod files;
mod flash;
mod groove;
mod handover;
mod i2c;
mod load;
mod memory_protection;
mod midi;
mod mmio;
mod power;
mod put;
mod screen;
mod sdram;
mod second_core;
mod second_screen;
mod sleeper;
mod sound;
mod start;
mod status;
mod stream;
mod streams;
mod temperature;
mod tick;
mod timing;
mod touch;
mod usb;
mod usb_audio;
mod usb_host;
mod usb_storage;
mod watchdog;

use core::fmt::Write;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use shokado_proto::controls::{second_program, OUR_SECOND, REPORT, STOCK_SECOND};
use shokado_proto::crash::Why;
use shokado_proto::mass_storage::Disk;
use shokado_proto::ui::faces;

use app::App;
use controls::Link;
use load::Load;
use mmio::*;
use put::Put;
use shokado_proto::card::{filesystem, first_partition, Filesystem};
use shokado_proto::controls::{Controls, Lights, BUTTON_NAMES};
use shokado_proto::ui::Request;
use shokado_proto::{build_block, Command, LineParser, BLOCK_COUNT, BLOCK_LEN};
use sound::Sound;
use synopsys_usb_otg::UsbBus;
use touch::Touch;
use usb_device::bus::UsbBusAllocator;
use usb_device::device::UsbRev;
use usb_device::prelude::*;
use usbd_serial::CdcAcmClass;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PACKET: usize = 512;

/// Time off the bus before we connect, so the PC sees us leave.
const OFF_BUS_MS: u32 = 1_000;
const USB_CHIP_TIMEOUT_MS: u32 = 2_000;
/// Without the USB chip there is no way to load a build, so start over after this.
const NO_USB_RESTART_MS: u32 = 30_000;

const ORANGE: u32 = 0xFF_8000;

/// Which caches are on.
const SCB_CCR: u32 = 0xE000_ED14;
const SCB_ICIALLU: u32 = 0xE000_EF50;
const INSTRUCTION_CACHE: u32 = 1 << 17;

struct Report {
    /// Level and original mode of PJ4, PG3, PJ8, PD4, as we found them.
    pins: [(u32, u32); 4],
    voltage: bool,
    full_speed: bool,
    usb33: bool,
    /// Why the last restart happened, if it shouldn't have.
    last: Option<Why>,
}

#[no_mangle]
extern "C" fn main() -> ! {
    // Before anything that may be in the fast memory runs.
    if !load::fast_code_is_there() {
        unsafe { start::restart() }
    }
    handover::clean_up();
    watchdog::init();
    memory_protection::init();
    clock::init();
    let mut time = clock::Millis::start();

    // GPIO A B C D E F G H I J
    modify(RCC_AHB4ENR, 0, 0b11_1111_1111);
    read(RCC_AHB4ENR);
    let mut report = Report {
        pins: [(GPIOJ, 4), (GPIOG, 3), (GPIOJ, 8), (GPIOD, 4)]
            .map(|(port, pin)| look(&mut time, port, pin)),
        voltage: false,
        full_speed: false,
        usb33: false,
        last: crash::last(),
    };
    let left = power::mark_running();

    // Stock's order.
    power::pd4_low();
    report.voltage = power::core_voltage(&mut time);
    report.full_speed = report.voltage && time.full_speed();
    power::pins_on(&mut time);
    usb::init();
    report.usb33 = power::usb_voltage_detector(&mut time);

    // Filled in below, so that the builds don't carry an empty one around.
    static mut APP: MaybeUninit<App> = MaybeUninit::uninit();
    // Safe: main runs once.
    let app = unsafe { &mut *addr_of_mut!(APP) };
    let app = app.write(App::new(&mut time, report.full_speed));
    app.boot(&mut time, left, report.last);

    usb::disconnect(&mut time);
    time.pause(OFF_BUS_MS);
    if usb::start_core(&mut time, USB_CHIP_TIMEOUT_MS) {
        serve(&mut time, app, &report);
    }
    time.pause(NO_USB_RESTART_MS);
    unsafe { start::restart() }
}

/// Level and original mode of a pin. In its reset state (mode 3) a pin always
/// reads 0, so make it an input to see its real level.
fn look(time: &mut clock::Millis, port: u32, pin: u32) -> (u32, u32) {
    let mode = (read(port) >> (pin * 2)) & 0b11;
    if mode == 3 {
        modify(port, 0b11 << (pin * 2), 0);
        time.pause(5);
    }
    ((read(port + GPIO_IDR) >> pin) & 1, mode)
}

/// Be a serial port, and run the app. Never returns.
fn serve(time: &mut clock::Millis, app: &mut App, report: &Report) -> ! {
    static mut USB_MEMORY: [u32; 384] = [0; 384];
    // There are no interrupts, and this is only called once, so it is the only reference.
    let bus = UsbBus::new(usb::Usb1, unsafe { &mut *addr_of_mut!(USB_MEMORY) });
    let mut serial = CdcAcmClass::new(&bus, PACKET as u16);
    let mut audio = usb_audio::Audio::new(&bus);
    let mut storage = usb_storage::Storage::new(&bus);
    let mut device = usb_device(&bus);

    static mut OUTPUT: MaybeUninit<Output> = MaybeUninit::uninit();
    // Like the USB memory above, only this call uses it.
    let output = unsafe { &mut *addr_of_mut!(OUTPUT) };
    let output = output.write(Output::new(PACKET));
    // It holds a whole line and a file on its way in: too big for the stack, which the card
    // needs.
    static mut PC: Pc = Pc::new();
    // Like the two above.
    let pc = unsafe { &mut *addr_of_mut!(PC) };
    let mut was_open = false;
    let mut frames = usb::Frames::new(time.now());

    midi::start();
    tick::start();
    loop {
        let now = time.now();
        device.poll(&mut [&mut serial, &mut audio, &mut storage]);
        run_storage(&mut storage, app, time, output);
        let connected = device.state() == UsbDeviceState::Configured && frames.alive(now);

        let open = connected && serial.dtr();
        if open != was_open {
            was_open = open;
            pc.forget();
            output.clear();
            if open {
                hello(output);
            }
        }

        let mut packet = [0; PACKET];
        let len = serial.read_packet(&mut packet).unwrap_or(0);
        pc.receive(&packet[..len], app, time, output, report, now);
        app.run(time, output, now, connected);
        app.open_if_asked(time, output, now);
        if open {
            output.send(&mut serial);
        }
        pc.act(app, time, output, now);
        watchdog::feed();
    }
}

/// What the computer asks of the card, a little at a time.
fn run_storage(
    storage: &mut usb_storage::Storage<UsbBus<usb::Usb1>>,
    app: &mut App,
    time: &mut clock::Millis,
    output: &mut Output,
) {
    let ejected = {
        let mut disk = app.card_disk(time);
        storage.run(disk.as_mut().map(|disk| disk as &mut dyn Disk))
    };
    if ejected {
        app.leave_card_mode(output);
    }
}

/// What the PC sees of us.
fn usb_device(bus: &UsbBusAllocator<UsbBus<usb::Usb1>>) -> UsbDevice<'_, UsbBus<usb::Usb1>> {
    // 1209:0001 is the public ID for private tests.
    UsbDeviceBuilder::new(bus, UsbVidPid(0x1209, 0x0001))
        // Two things at once: the serial port and the sound card.
        .composite_with_iads()
        .usb_rev(UsbRev::Usb200)
        .strings(&[StringDescriptors::default()
            .manufacturer("Shokado")
            .product("Shokado")
            .serial_number(VERSION)])
        .unwrap()
        .max_packet_size_0(64)
        .unwrap()
        .max_power(100)
        .unwrap()
        .build()
}

/// What arrives from the PC, and what it asked for that happens a moment later.
struct Pc {
    input: LineParser,
    load: Option<Load>,
    put: Option<Put>,
    /// When to start the loaded build, and when to restart.
    start_at: Option<u32>,
    reboot_at: Option<u32>,
    dev_mode_at: Option<u32>,
}

impl Pc {
    const fn new() -> Self {
        Self {
            input: LineParser::new(),
            load: None,
            put: None,
            start_at: None,
            reboot_at: None,
            dev_mode_at: None,
        }
    }

    /// The port was opened or closed: half a line or half a build are worth nothing.
    fn forget(&mut self) {
        self.input.clear();
        self.put = None;
        if self.start_at.is_none() {
            self.load = None;
        }
    }

    /// Take the bytes of a packet: commands, or a build on its way in.
    fn receive(
        &mut self,
        mut rest: &[u8],
        app: &mut App,
        time: &mut clock::Millis,
        output: &mut Output,
        report: &Report,
        now: u32,
    ) {
        while !rest.is_empty() && self.start_at.is_none() {
            if self.load.is_some() {
                rest = self.receive_build(rest, output, now);
                continue;
            }
            if self.put.is_some() {
                rest = self.receive_file(rest, app, time, output, now);
                continue;
            }
            let command = self.input.push(rest[0]);
            rest = &rest[1..];
            match command {
                None => {}
                Some(Command::Reboot) => {
                    output.text("# restarting\r\n");
                    self.reboot_at = Some(now.wrapping_add(200));
                }
                Some(Command::DevMode) if app.is_off() || app.in_card_mode() => {
                    output.text("# not while off or in microSD mode\r\n");
                }
                Some(Command::DevMode) => {
                    output.text("# restarting into the USB dev mode\r\n");
                    self.dev_mode_at = Some(now.wrapping_add(200));
                }
                Some(Command::Put { .. }) if app.is_off() => {
                    put_failed(output, "off, hold the power button");
                }
                Some(Command::Put { .. }) if app.in_card_mode() => {
                    put_failed(output, "the computer has the card");
                }
                Some(Command::Load { .. }) if app.in_card_mode() => {
                    load_failed(output, "the computer has the card");
                }
                Some(Command::Load { len, crc }) => match load_begin(app, time, len, crc, now) {
                    Ok(load) => {
                        // A line of its own, so that a PC tool from before it still knows the answer.
                        output.text("# takes fast code\r\n# load ready\r\n");
                        self.load = Some(load);
                    }
                    Err(why) => load_failed(output, why),
                },
                Some(Command::Put {
                    len,
                    crc,
                    path,
                    replace,
                }) => match Put::begin(len, crc, path, replace, now) {
                    Ok(put) => {
                        app.stay();
                        output.text("# put ready\r\n");
                        self.put = Some(put);
                    }
                    Err(why) => put_failed(output, why),
                },
                Some(command) => app.command(command, time, output, report, now),
            }
        }
        if self.start_at.is_none() && self.load.as_ref().is_some_and(|load| load.timed_out(now)) {
            load_failed(output, "no data for 3 seconds");
            self.load = None;
        }
        if self.put.as_ref().is_some_and(|put| put.timed_out(now)) {
            put_failed(output, "no data for 3 seconds");
            self.put = None;
        }
    }

    /// Returns what wasn't part of the file.
    fn receive_file<'a>(
        &mut self,
        rest: &'a [u8],
        app: &mut App,
        time: &mut clock::Millis,
        output: &mut Output,
        now: u32,
    ) -> &'a [u8] {
        let Some(put) = &mut self.put else {
            return rest;
        };
        let taken = put.push(rest, now);
        if put.complete() {
            app.save_put(put, time, output, now);
            self.put = None;
        }
        &rest[taken..]
    }

    /// Returns what wasn't part of the build.
    fn receive_build<'a>(&mut self, rest: &'a [u8], output: &mut Output, now: u32) -> &'a [u8] {
        let Some(load) = &mut self.load else {
            return rest;
        };
        let taken = load.push(rest, now);
        if load.complete() {
            match load.check() {
                Ok(_) => {
                    output.text("# loaded, starting it\r\n");
                    self.start_at = Some(now.wrapping_add(200));
                }
                Err(why) => {
                    load_failed(output, why);
                    self.load = None;
                }
            }
        }
        &rest[taken..]
    }

    /// Start the loaded build or restart, once it is time.
    fn act(&mut self, app: &mut App, time: &mut clock::Millis, output: &mut Output, now: u32) {
        let due = |at: Option<u32>| at.is_some_and(|at| now.wrapping_sub(at) as i32 >= 0);
        if due(self.start_at) {
            if let Some(load) = &self.load {
                // Nothing may still be writing into the big memory.
                app.pause_card(time);
                app.wake(time);
                load.start(time);
            }
        }
        if due(self.dev_mode_at) {
            // Once only: it stays on if unsaved work couldn't be kept.
            self.dev_mode_at = None;
            app.restart_into_dev_mode(time, output);
        }
        if due(self.reboot_at) {
            sound::stop(time); // or it stays awake in the base
            app.stay_connected(time);
            unsafe { start::restart() }
        }
    }
}

/// USB waits meanwhile, about 1.5 s. The PC doesn't mind.
fn start_screen(output: &mut Output, time: &mut clock::Millis) {
    let mut draw_ms = 0;
    let result = sdram::start(time).and_then(|()| {
        draw_ms = screen::draw(time, ORANGE);
        screen::start(time)
    });
    if output.dumping() {
        return;
    }
    let _ = match result {
        Ok(screen) => write!(
            output,
            "# screen started, drawing {}, panel id {:02x?}, DSI errors {:x} {:x}, drawn in {draw_ms} ms\r\n",
            screen.running as u32, screen.panel_id, screen.dsi_errors.0, screen.dsi_errors.1
        ),
        Err(why) => write!(output, "# screen failed: {why}\r\n"),
    };
}

/// Where each finger was at the last report.
type Fingers = [Option<(u32, u32)>; touch::MAX_POINTS];

fn start_touch(output: &mut Output, time: &mut clock::Millis) -> Option<Touch> {
    let result = Touch::start(time);
    if !output.dumping() {
        let _ = match &result {
            Ok(touch) => write!(
                output,
                "# touch started, chip {} version {:04x}, size {} x {}\r\n",
                touch.name.escape_ascii(),
                touch.version,
                touch.size.0,
                touch.size.1
            ),
            Err(why) => write!(output, "# touch failed: {why}\r\n"),
        };
    }
    screen::draw_targets(time);
    result.ok()
}

fn show_touch(output: &mut Output, time: &mut clock::Millis, touch: &Touch, fingers: &mut Fingers) {
    let mut points = [touch::Point::default(); touch::MAX_POINTS];
    match touch.read(time, &mut points) {
        Ok(None) => {}
        Ok(Some(0)) => {
            if core::mem::take(fingers).iter().any(Option::is_some) {
                output.text("# touch none\r\n");
            }
        }
        Ok(Some(count)) => {
            let before = core::mem::take(fingers);
            for point in &points[..count] {
                let n = usize::from(point.finger) % before.len();
                fingers[n] = Some((point.x, point.y));
                screen::draw_touch(
                    before[n].unwrap_or((point.x, point.y)),
                    (point.x, point.y),
                    point.finger,
                );
                if !output.dumping() {
                    let _ = write!(
                        output,
                        "# touch finger {} at {} {}, raw {} {}\r\n",
                        point.finger, point.x, point.y, point.raw.0, point.raw.1
                    );
                }
            }
        }
        Err(why) => {
            if !output.dumping() {
                let _ = write!(output, "# touch error: {why}\r\n");
            }
        }
    }
}

fn start_sound(output: &mut Output, time: &mut clock::Millis) -> Option<Sound> {
    let result = Sound::start(time);
    if !output.dumping() {
        let _ = match &result {
            Ok(_) => write!(output, "# sound started\r\n"),
            Err(why) => write!(output, "# sound failed: {why}\r\n"),
        };
    }
    result.ok()
}

fn stop_sound(sound: Option<Sound>, time: &mut clock::Millis) -> Option<Sound> {
    if sound.is_some() {
        sound::stop(time);
    }
    None
}

/// Never part of the main loop's stack frame: the card needs a deep one.
#[inline(never)]
fn groove_command(
    command: Command,
    groove: &mut groove::Session,
    sound: &mut Sound,
    output: &mut Output,
    time: &mut clock::Millis,
) {
    sound.catch_up(); // silence while the card is busy
    groove.pause_card(time);
    let result = match command {
        Command::Instrument(kind, track, path) => {
            groove.load_track(time, track as usize, path.as_str(), kind, output)
        }
        Command::Save(name) => groove.save(time, name.as_str(), output),
        Command::Open(name) => groove.open(time, name.as_str(), output),
        _ => Ok(()),
    };
    if let Err(why) = result {
        if !output.dumping() {
            let _ = write!(output, "# groove failed: {why}\r\n");
        }
    }
    groove.resume_card(time);
    groove.resync();
    sound.catch_up();
    sound.forget_counts();
}

/// Do what the groovebox's screens ask for, which the card is needed for.
fn groove_request(
    request: Request,
    groove: &mut groove::Session,
    sound: &mut Sound,
    output: &mut Output,
    time: &mut clock::Millis,
) {
    if request == Request::Projects && groove.projects_listed() {
        return;
    }
    sound.catch_up(); // silence while the card is busy
    groove.pause_card(time);
    if let Err(why) = groove.serve(request, time, output) {
        groove.failed(why);
        if !output.dumping() {
            let _ = write!(output, "# groove failed: {why}\r\n");
        }
    }
    groove.resume_card(time);
    groove.resync();
    sound.catch_up();
    sound.forget_counts();
}

/// Its deep stack frame is gone before the card is used, which needs a deep one too.
#[inline(never)]
fn start_groove(
    output: &mut Output,
    link: &mut Option<Link>,
    time: &mut clock::Millis,
    loudness: u32,
) -> Option<groove::Session> {
    let result = match link {
        Some(link) => link.wait(time).map(|_| ()),
        None => Err("only works at full speed"),
    }
    .and_then(|()| {
        instruction_cache_on();
        groove::Session::start(time, loudness)
    });
    if !output.dumping() {
        let _ = match &result {
            Ok(_) => {
                let control = read(SCB_CCR);
                write!(
                    output,
                    "# groove started, empty, instruction cache {}, data cache {}\r\n",
                    control >> 17 & 1,
                    control >> 16 & 1
                )
            }
            Err(why) => write!(output, "# groove failed: {why}\r\n"),
        };
    }
    if result.is_ok() {
        ready_second_core(output, time);
    }
    result.ok()
}

/// The engine is several times faster with it. It only ever holds code, which nobody
/// changes while it runs: load.rs empties it after putting a new build in place. It stays
/// on until the next restart.
fn instruction_cache_on() {
    if read(SCB_CCR) & INSTRUCTION_CACHE == 0 {
        write(SCB_ICIALLU, 0);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        modify(SCB_CCR, 0, INSTRUCTION_CACHE);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
    }
}

/// Ask the second chip for 32 bytes of its memory. Only a patched bento2.bin answers.
fn peek(output: &mut Output, link: &mut Option<Link>, time: &mut clock::Millis, address: u32) {
    let answer = match link {
        Some(link) => link.peek(time, address),
        None => Err("there is no link to the second chip"),
    };
    let _ = match answer {
        Ok(Some(bytes)) => {
            let _ = write!(output, "# peek {address:08x} ");
            for byte in bytes {
                let _ = write!(output, "{byte:02x}");
            }
            write!(output, "\r\n")
        }
        Ok(None) => write!(output, "# peek {address:08x} refused\r\n"),
        Err(why) => write!(output, "# peek failed: {why}\r\n"),
    };
}

fn lights_off(link: &mut Option<Link>, time: &mut clock::Millis) {
    if let Some(link) = link {
        time.pause(2);
        let _ = link.exchange(time, &Lights::default());
    }
}

/// Lights off.
fn stop_panel(panel: &mut Option<Panel>, link: &mut Option<Link>, time: &mut clock::Millis) {
    if let (Some(_), Some(link)) = (panel.take(), link) {
        time.pause(2);
        let _ = link.exchange(time, &Lights::default());
    }
}

/// Shows the controls on the screen and their own lights, and tells the PC what changed.
struct Panel {
    lights: Lights,
    last: Controls,
    /// The hardest push since a pad went down.
    peaks: [u16; 16],
    told_knobs: [u16; 8],
    told_at: u32,
}

impl Panel {
    const IDLE: u32 = 0x00_0020;
    const PUSHED: u32 = ORANGE;
    /// Don't flood the PC while a knob turns.
    const KNOBS_EVERY_MS: u32 = 100;
    const KNOB_STEP: u16 = 100;

    fn start(
        output: &mut Output,
        link: &mut Option<Link>,
        time: &mut clock::Millis,
    ) -> Option<Self> {
        let result = match link {
            Some(link) => link.wait(time),
            None => Err("only works at full speed"),
        };
        screen::draw_controls(time);
        let first = match result {
            Ok(first) => first,
            Err(why) => {
                if !output.dumping() {
                    let last = controls::last();
                    let _ = write!(
                        output,
                        "# controls failed: {why}, got {} bytes, status {:x}: {:02x?}\r\n",
                        last.received, last.status, last.bytes
                    );
                }
                return None;
            }
        };
        if !output.dumping() {
            let _ = write!(
                output,
                "# controls started, buttons {:04x}, knobs {:?}, pads {:?}\r\n",
                first.buttons, first.knobs, first.pads
            );
        }
        for (n, knob) in (0..).zip(first.knobs) {
            screen::draw_knob(n, knob);
        }
        Some(Self {
            lights: Lights {
                brightness: 1000,
                buttons: 0,
                pads: [Self::IDLE; 16],
            },
            // Buttons and pads that are down already count as new.
            last: Controls {
                knobs: first.knobs,
                ..Controls::default()
            },
            peaks: [0; 16],
            told_knobs: first.knobs,
            told_at: time.now(),
        })
    }

    fn update(&mut self, new: Controls, output: &mut Output, time: &mut clock::Millis) {
        let old = core::mem::replace(&mut self.last, new);
        self.lights.buttons = new.buttons;
        for n in (0..16).filter(|n| (old.buttons ^ new.buttons) >> n & 1 != 0) {
            let down = new.buttons >> n & 1 != 0;
            screen::draw_button(n, down);
            if !output.dumping() {
                let what = if down { "down" } else { "up" };
                let _ = write!(
                    output,
                    "# controls button {} {what}\r\n",
                    BUTTON_NAMES[n as usize]
                );
            }
        }
        for n in (0..16).filter(|n| old.pads[*n] != new.pads[*n]) {
            let push = new.pads[n];
            screen::draw_pad(n as u32, push);
            self.lights.pads[n] = if push > 0 { Self::PUSHED } else { Self::IDLE };
            self.peaks[n] = self.peaks[n].max(push);
            if !output.dumping() && old.pads[n] == 0 {
                let _ = write!(output, "# controls pad {n} down\r\n");
            } else if !output.dumping() && push == 0 {
                let _ = write!(output, "# controls pad {n} up, peak {}\r\n", self.peaks[n]);
            }
            if push == 0 {
                self.peaks[n] = 0;
            }
        }
        for n in (0..8).filter(|n| old.knobs[*n] != new.knobs[*n]) {
            screen::draw_knob(n as u32, new.knobs[n]);
        }
        if time.now().wrapping_sub(self.told_at) >= Self::KNOBS_EVERY_MS {
            for (n, (told, knob)) in self.told_knobs.iter_mut().zip(new.knobs).enumerate() {
                let moved = told.abs_diff(knob);
                if moved.min(36000 - moved) >= Self::KNOB_STEP {
                    *told = knob;
                    self.told_at = time.now();
                    if !output.dumping() {
                        let _ = write!(output, "# controls knob {n} at {}\r\n", knob / 100);
                    }
                }
            }
        }
    }
}

/// Takes a while, and USB waits meanwhile. The screen shows what's in the memory.
fn test_memory(output: &mut Output, time: &mut clock::Millis, megabytes: u32) {
    if output.dumping() {
        return;
    }
    let _ = match sdram::start(time) {
        Err(why) => write!(output, "# memory failed: {why}\r\n"),
        Ok(()) => {
            let test = sdram::test(time, megabytes);
            screen::draw(time, ORANGE);
            match test.first {
                None => write!(output, "# memory ok: {megabytes} MB, {} ms\r\n", test.ms),
                Some((at, want, got)) => write!(
                    output,
                    "# memory failed: {} wrong, first at {at:08x}: {want:08x} became {got:08x}\r\n",
                    test.wrong
                ),
            }
        }
    };
}

/// Reads the start of the card twice, into two parts of the big memory, and compares them.
/// USB waits meanwhile.
fn test_card(output: &mut Output, time: &mut clock::Millis, megabytes: u32) {
    if output.dumping() {
        return;
    }
    if let Err(why) = try_card(output, time, megabytes) {
        let _ = write!(output, "# card failed: {why}\r\n");
    }
}

fn try_card(
    output: &mut Output,
    time: &mut clock::Millis,
    megabytes: u32,
) -> Result<(), &'static str> {
    // Behind the picture, with room for 32 MB each.
    const FIRST: u32 = 0xC020_0000;
    const SECOND: u32 = 0xC220_0000;
    sdram::start(time)?;
    let card = card::Card::start(time)?;
    let mut start = 0;
    let mut block = card.read_block(time, 0)?;
    if let (Filesystem::Other, Some(partition)) = (filesystem(&block), first_partition(&block)) {
        start = partition;
        block = card.read_block(time, start)?;
    }
    let before = time.now();
    for to in [FIRST, SECOND] {
        // Safe: the memory runs, and only the picture and this use it.
        unsafe { card.read(time, 0, megabytes * 2048, to)? };
    }
    let ms = time.now().wrapping_sub(before).max(1);
    let mut wrong = 0;
    for at in (0..megabytes << 20).step_by(4) {
        wrong += u32::from(read(FIRST + at) != read(SECOND + at));
        if at % 4096 == 0 {
            time.now();
            watchdog::feed();
        }
    }
    let _ = write!(
        output,
        "# card {}, {} MB, {} from block {start}, read {megabytes} MB twice in {ms} ms, {} KB/s, {wrong} differences\r\n",
        card.name.escape_ascii(),
        card.blocks / 2048,
        filesystem(&block).name(),
        megabytes * 2048 * 1000 / ms,
    );
    Ok(())
}

/// load.rs wants the data cache off, and the groovebox is what uses it.
fn load_begin(
    app: &mut App,
    time: &mut clock::Millis,
    len: u32,
    crc: u32,
    now: u32,
) -> Result<Load, &'static str> {
    app.stay();
    app.close_groove(time);
    Load::begin(len, crc, now)
}

fn put_failed(output: &mut Output, why: &str) {
    if !output.dumping() {
        let _ = write!(output, "# put failed: {why}\r\n");
    }
}

fn load_failed(output: &mut Output, why: &str) {
    if !output.dumping() {
        let _ = write!(output, "# load failed: {why}\r\n");
    }
}

/// The charger's registers, for issue #35. The PC tool puts names to them.
fn show_charger(output: &mut Output, time: &mut clock::Millis) {
    let registers = charger::registers(time);
    if output.dumping() {
        return;
    }
    match registers {
        Ok(all) => {
            for (name, bytes) in [("settings", &all.settings[..]), ("meters", &all.meters)] {
                let _ = write!(output, "# charger {name} ");
                for byte in bytes {
                    let _ = write!(output, "{byte:02x}");
                }
                output.text("\r\n");
            }
        }
        Err(why) => {
            let _ = write!(output, "# charger failed: {why}\r\n");
        }
    }
}

/// The M4 draws the groovebox's screens if it can be had. If not, the M7 does.
fn ready_second_core(output: &mut Output, time: &mut clock::Millis) {
    let result = second_core::prepare(time);
    if output.dumping() {
        return;
    }
    let _ = match result {
        Ok(()) => write!(output, "# groove screens: the m4 draws\r\n"),
        Err(why) => write!(output, "# groove screens: the m7 draws, m4: {why}\r\n"),
    };
}

/// The M4, for issue #40.
fn show_second_core(output: &mut Output, time: &mut clock::Millis, start: bool) {
    use second_core::State;
    let state = if start {
        second_core::start(time)
    } else {
        second_core::look(time)
    };
    if output.dumping() {
        return;
    }
    let _ = match state {
        Ok(State::Asleep) => write!(output, "# m4 asleep\r\n"),
        Ok(State::Ours {
            core,
            count,
            agrees,
        }) => {
            let same = if agrees { "same" } else { "DIFFERENT" };
            write!(
                output,
                "# m4 runs our program, core {core:08x}, count {count}, {same} result as the m7\r\n"
            )
        }
        Ok(State::Fault(number)) => {
            write!(output, "# m4 stopped in our program, fault {number}\r\n")
        }
        Ok(State::Unknown { address, mark }) => {
            write!(output, "# m4 unknown, {address:08x} {mark:08x}\r\n")
        }
        Err(why) => write!(output, "# m4 failed: {why}\r\n"),
    };
}

fn hello(output: &mut Output) {
    if output.dumping() {
        return;
    }
    let _ = write!(output, "# hello from Shokado {VERSION}, flash is locked, ");
    let _ = match load::running_build() {
        Some(crc) => write!(output, "running from memory, build {crc:08x}\r\n"),
        None => write!(output, "running from flash\r\n"),
    };
    if !faces::there() {
        output.text("# no text on the screen: flash this build's bento1.bin, the fonts differ\r\n");
    }
}

/// Our second chip's sends have made it restart (#79).
fn tell_report(output: &mut Output, report: &[u8]) {
    let Some((&[times, step], words)) = report.split_first_chunk() else {
        return;
    };
    let word = |from: usize| {
        let bytes = words
            .get(from..from + 4)
            .and_then(|part| part.try_into().ok());
        bytes.map_or(0, u32::from_le_bytes)
    };
    if times > 0 {
        let _ = write!(
            output,
            "# the second chip's sends restarted it {times} times, at step {step}, \
             fault {:08x} at {:08x}\r\n",
            word(0),
            word(4)
        );
    }
}

/// What is plugged into the controller's port.
fn tell_controller(output: &mut Output, state: usb_host::State) {
    use usb_host::State;
    let _ = match state {
        State::Nothing => output.write_str("# usb midi: nothing plugged in\r\n"),
        State::Starting => output.write_str("# usb midi: something is there\r\n"),
        State::Listening(vendor, product) => write!(
            output,
            "# usb midi: listening to {vendor:04x}:{product:04x}\r\n"
        ),
        State::Unusable(why) => write!(output, "# usb midi: not used, {why}\r\n"),
    };
}

/// Facts we can only get from the real device. This only reads.
fn info(output: &mut Output, report: &Report) {
    if output.dumping() {
        return;
    }
    let [pj4, pg3, pj8, pd4] = report.pins;
    let _ = write!(
        output,
        "# chip id {:08x}\r\n# option status {:08x} (read protection byte {:02x})\r\n\
         # reset cause {:08x}\r\n# boot mode register {:08x}\r\n# power supply setup {:08x}\r\n\
         # power pins as we found them (level, mode): PJ4={pj4:?} PG3={pg3:?} PJ8={pj8:?} PD4={pd4:?}\r\n",
        read(DBGMCU_IDCODE),
        read(FLASH_OPTSR_CUR),
        (read(FLASH_OPTSR_CUR) >> 8) & 0xFF,
        read(RCC_RSR),
        read(RTC_BKP0R),
        read(PWR_CR3),
    );
    let _ = write!(
        output,
        "# power setup: core voltage {}, full speed {}, USB 3.3 V seen {}\r\n",
        report.voltage as u32, report.full_speed as u32, report.usb33 as u32,
    );
    if let Some(why) = report.last {
        let _ = write!(output, "# last restart: {why}\r\n");
    }
    if let Some(degrees) = temperature::read_celsius() {
        let _ = write!(output, "# chip temperature {degrees} C\r\n");
    }
    let (packets, lost) = usb_audio::counts();
    let _ = write!(
        output,
        "# usb audio: {packets} packets, out of step {lost} times\r\n"
    );
    tell_controller(output, usb_host::state());
    tell_report(output, &controls::last().bytes[REPORT]);
    let _ = match second_program(&controls::last().bytes) {
        Some(OUR_SECOND) => write!(output, "# the second chip runs ours\r\n"),
        Some(STOCK_SECOND) => write!(output, "# the second chip runs stock's\r\n"),
        Some(version) => write!(output, "# the second chip runs version {version}\r\n"),
        None => write!(output, "# the second chip hasn't said what it runs\r\n"),
    };
    output.text("# info ends\r\n");
}

/// A picture on its way to the PC: its checksum so far, how much was left when we last
/// looked, and since when.
struct Picture {
    sum: u32,
    left: usize,
    since: u32,
}

/// Everything waiting to go to the PC: text first, then the dump.
struct Output {
    packet_size: usize,
    text: [u8; 1024],
    text_len: usize,
    block: [u8; BLOCK_LEN],
    block_sent: usize,
    next_block: Option<u32>,
    /// What is left to send of a file from the card, behind the text.
    file: &'static [u8],
    /// The file is the picture on the screen.
    picture: Option<Picture>,
    packet: [u8; PACKET],
    packet_len: Option<usize>,
    needs_end: bool,
}

impl Output {
    const fn new(packet_size: usize) -> Self {
        Self {
            packet_size,
            text: [0; 1024],
            text_len: 0,
            block: [0; BLOCK_LEN],
            block_sent: BLOCK_LEN,
            next_block: None,
            file: &[],
            picture: None,
            packet: [0; PACKET],
            packet_len: None,
            needs_end: false,
        }
    }

    fn clear(&mut self) {
        self.text_len = 0;
        self.block_sent = BLOCK_LEN;
        self.next_block = None;
        self.file = &[];
        self.picture = None;
        self.packet_len = None;
        self.needs_end = false;
    }

    /// For one more line of a listing, however long.
    fn has_room(&self) -> bool {
        self.text_len == 0 && !self.dumping()
    }

    fn dumping(&self) -> bool {
        self.next_block.is_some() || self.block_sent < BLOCK_LEN || !self.file.is_empty()
    }

    /// Text during a dump would land in the middle of a block, so it is dropped.
    fn text(&mut self, text: &str) {
        if !self.dumping() {
            let _ = self.write_str(text);
        }
    }

    fn start_dump(&mut self) {
        if !self.dumping() {
            self.text("# dump starts\r\n");
            self.next_block = Some(0);
        }
    }

    /// A file for the PC, after a line that says how long it is.
    fn start_file(&mut self, file: &'static [u8], crc: u32) {
        if !self.dumping() {
            let len = file.len();
            let _ = write!(self, "# get ok: {len} bytes, checksum {crc:08x}\r\n");
            self.file = file;
        }
    }

    /// What is on the screen. Making the checksum first would take too long for the sound, so
    /// it comes at the end.
    fn start_picture(&mut self, picture: &'static [u8], now: u32) {
        if !self.dumping() {
            let _ = write!(self, "# picture starts, {} bytes\r\n", picture.len());
            self.file = picture;
            self.picture = Some(Picture {
                sum: !0,
                left: picture.len(),
                since: now,
            });
        }
    }

    /// While this is true nothing may be drawn over the picture. A PC that doesn't take it
    /// can't hold up the screen for long.
    fn sending_picture(&mut self, now: u32) -> bool {
        const LONGEST_WAIT_MS: u32 = 1_000;
        let Some(picture) = &mut self.picture else {
            return false;
        };
        if picture.left != self.file.len() {
            (picture.left, picture.since) = (self.file.len(), now);
        } else if now.wrapping_sub(picture.since) > LONGEST_WAIT_MS {
            (self.file, self.picture) = (&[], None);
            self.text("\r\n# picture failed: the PC stopped taking it\r\n");
        }
        self.picture.is_some()
    }

    fn fill_packet(&mut self) -> usize {
        let mut len = self.text_len.min(self.packet_size);
        self.packet[..len].copy_from_slice(&self.text[..len]);
        self.text.copy_within(len..self.text_len, 0);
        self.text_len -= len;

        if self.text_len == 0 {
            let n = (self.packet_size - len).min(self.file.len());
            self.packet[len..len + n].copy_from_slice(&self.file[..n]);
            self.file = &self.file[n..];
            if let Some(picture) = &mut self.picture {
                picture.sum = shokado_proto::crc32_more(picture.sum, &self.packet[len..len + n]);
                if self.file.is_empty() {
                    let sum = !picture.sum;
                    self.picture = None;
                    let _ = write!(self, "# picture ends, checksum {sum:08x}\r\n");
                }
            }
            len += n;
        }

        while len < self.packet_size && self.text_len == 0 {
            if self.block_sent == BLOCK_LEN {
                let Some(index) = self.next_block else { break };
                build_block(index, &mut self.block, flash::read_chunk);
                self.block_sent = 0;
                self.next_block = Some(index + 1).filter(|i| *i < BLOCK_COUNT);
            }
            let n = (self.packet_size - len).min(BLOCK_LEN - self.block_sent);
            self.packet[len..len + n]
                .copy_from_slice(&self.block[self.block_sent..self.block_sent + n]);
            self.block_sent += n;
            len += n;
            if !self.dumping() {
                self.text("# dump ends\r\n");
                break;
            }
        }
        len
    }

    fn send(&mut self, serial: &mut CdcAcmClass<UsbBus<usb::Usb1>>) {
        let len = match self.packet_len {
            Some(len) => len,
            None => {
                let len = self.fill_packet();
                // A full packet must be followed by a shorter one, even an empty
                // one, or the PC keeps waiting for more.
                if len == 0 && !self.needs_end {
                    return;
                }
                self.packet_len = Some(len);
                len
            }
        };
        if serial.write_packet(&self.packet[..len]).is_ok() {
            self.packet_len = None;
            self.needs_end = len == self.packet_size;
        }
    }
}

impl Write for Output {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        if self.dumping() {
            return Ok(());
        }
        let n = s.len().min(self.text.len() - self.text_len);
        self.text[self.text_len..self.text_len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.text_len += n;
        Ok(())
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    crash::panicked();
    unsafe { start::restart() }
}
