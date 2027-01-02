//! The groovebox: the engine of the proto crate with its samples from the card, and the
//! screens of `proto/src/ui` that the pads, buttons, knobs and fingers work. The USB
//! commands `kit` and `keys` give the tracks their sounds, from a folder or a preset file,
//! `save` and `open` keep them. The screens' preset browser loads preset files too.
//!
//! | Big memory           | Used for                               |
//! |----------------------|----------------------------------------|
//! | C0140000 - C01FFFFF  | the letters for the blitter, blitter.rs |
//! | C0200000 - C41FFFFF  | the file being read, see files.rs      |
//! | C4200000 - C423FFFF  | a picture written down, second_screen.rs |
//! | C4400000 - C44AFFFF  | the project                            |
//! | C44B0000 - C44CFFFF  | file names while loading               |
//! | C44D0000 - C44EFFFF  | the folder in the preset browser       |
//! | C44F0000 - C44FFFFF  | where each sample is, the bank         |
//! | C4500000 - C47EFFFF  | the project or a preset as text        |
//! | C4800000 - C492BFFF  | the second picture                     |
//! | C4930000 - C4933FFF  | a track's sounds while another is tried |
//! | C4934000 - C493FFFF  | what Random picks from, see engines.rs |
//! | C4A00000 - C4DFFFFF  | streaming, see stream.rs               |
//! | C4E00000 -           | samples, or only the start of long ones|
//! | to C7FFFFFF          | a recording, undo, the resonators'     |
//! |                      | strings, the reverb, the delays' echoes |

use core::fmt::{self, Write};
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use shokado_proto::effects;
use shokado_proto::reverb;

use shokado_proto::beeps::{Frame, RATE};
use shokado_proto::browse::{self, Browser, Shelf};
use shokado_proto::controls::{Controls, Lights};
use shokado_proto::engine::{Bank, Engine, SampleInfo, Source};
use shokado_proto::exfat::{Entry, Folder, Name, Volume};
use shokado_proto::gauge::Gauge;
use shokado_proto::history::History;
use shokado_proto::instrument::{self, Hold};
use shokado_proto::project::*;
use shokado_proto::ui::bento::{self, Hands};
use shokado_proto::ui::monitor::Measured;
use shokado_proto::ui::saver::Screen;
use shokado_proto::ui::{scale, PresetAsk, Request, Studio, Text as Label, Ui};
use shokado_proto::{kit, preset, project_file, resample, rings, sample, system, wav, wavetable};

use shokado_proto::sends::Settings;

use crate::card::Card;
use crate::charger::Battery;
use crate::clock::Millis;
use crate::display::Display;
use crate::far::Far;
use crate::files::{self, CardDisk};
use crate::mmio::{read, write as write_word};
use crate::second_screen::SecondScreen;
use crate::sound::Sound;
use crate::stream::{self, Stream};
use crate::touch::{self, Touch};
use crate::{blitter, cache, fast_stack, screen, sdram, watchdog};

/// The delays' memory, and after it the stutters'.
const DELAY_VALUES: usize = effects::MEMORY + shokado_proto::fill::MEMORY;
const TEXT: u32 = 0xC450_0000;
/// A track's own sounds, while the pads try a preset in their place.
const OWN_SLOTS: u32 = 0xC493_0000;
const _: () = assert!(TEXT as usize + project_file::TEXT_MAX <= OWN_SLOTS as usize);
const _: () = assert!(screen::SECOND_PICTURE + screen::PICTURE_BYTES <= OWN_SLOTS);
/// Lists of file names while loading, which the stack has no room for.
const SCRATCH: u32 = 0xC44B_0000;
/// The open folder of the preset browser.
const SHELF: u32 = 0xC44D_0000;
const _: () = assert!(size_of::<Project>() <= (SCRATCH - PROJECT) as usize);
/// Where each sample of the project is in the pool.
pub const BANK: u32 = 0xC44F_0000;
pub const PROJECT: u32 = 0xC440_0000;
const _: () = assert!(size_of::<Scratch>() <= (SHELF - SCRATCH) as usize);
const _: () = assert!(size_of::<Shelf>() <= (BANK - SHELF) as usize);
const _: () = assert!(size_of::<Bank>() <= (TEXT - BANK) as usize);
const _: () = assert!(TEXT as usize + project_file::TEXT_MAX <= POOL as usize);
pub const POOL: u32 = 0xC4E0_0000;
// The second picture is between the project's text and the card's buffers.
const _: () = assert!(TEXT as usize + project_file::TEXT_MAX <= screen::SECOND_PICTURE as usize);
const _: () = assert!(screen::SECOND_PICTURE + screen::PICTURE_BYTES <= stream::START);
const _: () = assert!(stream::END <= POOL);
/// The delays' memory, at the very end of the big memory. It is cached like the samples.
const DELAYS: u32 = 0xC800_0000 - (DELAY_VALUES * 2) as u32;
/// The reverb's memory, right before the delays'.
const ROOM: u32 = DELAYS - (reverb::MEMORY * 4) as u32;
/// The strings of the resonators (#173), right before the reverb's.
const STRINGS: u32 = ROOM - (rings::MEMORY * 4) as u32;
/// The undo history, right before the strings': the project as of its last step, then the
/// steps. Cached, like all of this end of the memory.
const UNDO_LOG_BYTES: usize = 4 << 20;
const UNDO_LOG: u32 = STRINGS - UNDO_LOG_BYTES as u32;
const SHADOW: u32 = UNDO_LOG - (PROJECT_ROOM as u32);
const PROJECT_ROOM: usize = 0xB_0000;
/// A recording of what was played, as the WAV file that is saved (#69).
const TAKE: u32 = SHADOW - TAKE_BYTES as u32;
const TAKE_BYTES: usize = 0x58_0000;
const _: () = assert!(resample::HEADER + 4 * resample::MOST_FRAMES <= TAKE_BYTES);
const _: () = assert!(size_of::<Project>() <= PROJECT_ROOM);
pub const POOL_LEN: usize = (TAKE - POOL) as usize / 2;

/// How often the progress bar moves while a project opens.
const PROGRESS_EVERY_MS: u32 = 200;
/// A long folder is read in slices of about this long (#107).
const FOLDER_SLICE_MS: u32 = 20;
/// How often the system monitor's numbers are taken.
const MEASURE_EVERY_MS: u32 = 500;
/// Our own files: the settings, the template and unsaved work.
const FOLDER: &str = "/Shokado";
const PROJECTS: &str = "/Projects";
const ENDING: &str = ".shk";
/// Samples are converted this many moments at a time, so the watchdog stays fed.
const CONVERT: usize = 2048;
/// How many samples that didn't load are told of one by one: the answer to the PC is short.
const TOLD: usize = 3;
/// How many words of the project are looked at in one turn, to see whether it changed.
const CHECK: usize = 1024;
/// The voices, the sequencer and the effects, in DTCM up to its end: mixing goes to them all
/// the time, and DTCM is the fastest memory.
const ENGINE: u32 = 0x2001_A000;
const _: () = assert!(size_of::<Engine>() <= 0x6000);
/// The screens' state, in DTCM behind the stack of fast_stack.rs.
const UI: u32 = 0x2001_0000;
const _: () = assert!(size_of::<Ui>() <= (ENGINE - UI) as usize);

struct State {
    hands: Hands,
    /// Values of the pool that are taken.
    used: usize,
}

static mut STATE: State = State {
    hands: Hands::new(),
    used: 0,
};

static mut TABLE: [f32; sample::TABLE] = [0.0; sample::TABLE];

struct Scratch {
    found: [SamplePath; SOUNDS],
    name: Name,
    path: [u8; SAMPLE_PATH],
}

#[path = "audition.rs"]
mod audition;
#[path = "engines.rs"]
mod engines;
pub use engines::TABLES_END;
#[path = "idea.rs"]
mod idea;
#[path = "recovery.rs"]
mod recovery;
#[path = "startup.rs"]
mod startup;
pub use startup::keep_full;
#[path = "take.rs"]
mod take;
#[path = "undo.rs"]
mod undo;

/// There is only ever one.
pub struct Session {
    state: &'static mut State,
    engine: &'static mut Engine,
    project: &'static mut Project,
    bank: &'static mut Bank,
    pool: &'static mut [i16],
    stream: Stream,
    screens: &'static mut Ui,
    display: Display,
    second: SecondScreen,
    touch: Option<Touch>,
    /// The finger that the screens follow, until all are gone.
    finger: Option<u8>,
    changes: Changes,
    browser: Browser,
    /// When the reading of a folder began.
    folder_since: u32,
    trying: audition::Audition,
    /// Stems that are still to be exported.
    stems: Option<take::Stems>,
    history: History,
    /// The settings file was read, or there is none: we may write it without being asked.
    settings_read: bool,
    /// A full battery's save has been asked for (#194).
    full_asked: bool,
    /// The screens have the names of the projects as they are on the card.
    projects_listed: bool,
    /// The engine's count of gaps when this began.
    gaps_before: u32,
    /// When the system monitor last got its numbers.
    measured_at: u32,
    /// When the project was last looked at for changes.
    checked_at: u32,
}

/// Whether the project differs from what is on the card: a sum over all of it, taken a
/// piece at a time.
#[derive(Default)]
struct Changes {
    at: usize,
    sum: u32,
    /// The sum when it was last saved or opened.
    saved: Option<u32>,
    changed: bool,
    /// Kept work was brought back and isn't saved yet: it differs from the card, and the
    /// recovery file holds it until it is saved.
    recovered: bool,
    /// Its file was deleted: it counts as never saved.
    deleted: bool,
    /// The project is a random idea (#88), and whether nothing was done to it since.
    idea: bool,
    untouched: bool,
}

impl Changes {
    fn step(&mut self) {
        let words = size_of::<Project>() / 4;
        for at in self.at..(self.at + CHECK).min(words) {
            let word = read(PROJECT + at as u32 * 4);
            self.sum = (self.sum ^ word).wrapping_mul(0x0100_0193);
        }
        self.at += CHECK;
        if self.at >= words {
            let same = *self.saved.get_or_insert(self.sum) == self.sum;
            self.changed = !same || self.recovered || self.deleted || self.idea;
            self.untouched = self.idea && same;
            (self.at, self.sum) = (0, 0);
        }
    }
}

/// Read a preset's file and look at all of it. Its text stays at [`TEXT`], out of the way of
/// the samples, which go where files are read to.
#[inline(never)]
fn read_preset(
    time: &mut Millis,
    card: &Card,
    volume: &Volume,
    path: &str,
) -> Result<(&'static str, preset::Instrument), &'static str> {
    if !browse::holds(path) {
        return Err("presets are only read from /Presets");
    }
    let mut disk = CardDisk::new(card, time);
    let entry = volume
        .find(&mut disk, path)?
        .filter(|entry| !entry.folder)
        .ok_or("that is a folder")?;
    let file = files::read_file(time, card, volume, &entry)?;
    // Safe: only loading and saving use this part of the memory, one at a time.
    let copy = unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
    let copy = copy.get_mut(..file.len()).ok_or("the preset is too big")?;
    copy.copy_from_slice(file);
    let text = core::str::from_utf8(copy).map_err(|_| "the preset looks damaged")?;
    let made = preset::read(text, |_| Ok(()))?;
    watchdog::feed();
    Ok((text, made))
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Text into a fixed piece of memory.
struct Text<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let to = self
            .bytes
            .get_mut(self.len..self.len + s.len())
            .ok_or(fmt::Error)?;
        to.copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        cache::data_off();
    }
}

impl Session {
    /// Starts with an empty project.
    pub fn start(time: &mut Millis, loudness: u32) -> Result<Self, &'static str> {
        sdram::start(time)?;
        blitter::start();
        watchdog::feed();
        // Safe: there is one thread and no interrupts, and the caller drops the old
        // session first. The memory runs, and only this uses these parts of it.
        let (state, project, bank, pool) = unsafe {
            core::ptr::write_bytes(PROJECT as *mut u8, 0, size_of::<Project>());
            core::ptr::write_bytes(BANK as *mut u8, 0, size_of::<Bank>());
            (
                &mut *addr_of_mut!(STATE),
                &mut *(PROJECT as *mut Project),
                &mut *(BANK as *mut Bank),
                core::slice::from_raw_parts_mut(POOL as *mut i16, POOL_LEN),
            )
        };
        project.clear();
        let history = undo::history(project);
        // The memory checks what it holds against what was written, so write all of it
        // in whole words first.
        for at in (0..size_of::<Engine>()).step_by(4) {
            write_word(ENGINE + at as u32, 0);
        }
        // Safe: only this uses that memory, and the caller drops the old session first.
        let engine = Engine::new_in(unsafe { &mut *(ENGINE as *mut MaybeUninit<Engine>) });
        engine.set_loudness(loudness);
        // Safe: only the engine uses that memory, and the caller drops the old session
        // first. The delays never read what they haven't written.
        let delays = unsafe { core::slice::from_raw_parts_mut(DELAYS as *mut i16, DELAY_VALUES) };
        engine.set_delay_memory(delays);
        // Safe: the same goes for this memory.
        let room = unsafe { core::slice::from_raw_parts_mut(ROOM as *mut f32, reverb::MEMORY) };
        engine.set_reverb_memory(room);
        // Safe: and for this one. A string is wiped before it is first heard.
        let strings =
            unsafe { core::slice::from_raw_parts_mut(STRINGS as *mut f32, rings::MEMORY) };
        engine.set_rings_memory(strings);
        take::give_memory(engine);
        fast_stack::prepare();
        state.hands = Hands::new();
        bank.fill(SampleInfo::default());
        state.used = 0;
        sample::make_table(unsafe { &mut *addr_of_mut!(TABLE) });
        watchdog::feed();
        let gaps_before = engine.gaps();
        // Safe: only the preset browser uses that memory. All zeros is an empty folder.
        unsafe { core::ptr::write_bytes(SHELF as *mut u32, 0, size_of::<Shelf>() / 4) };
        engines::forget_tables();
        // The memory checks what it holds against what was written, so write all of it
        // in whole words first.
        for at in (0..size_of::<Ui>()).step_by(4) {
            write_word(UI + at as u32, 0);
        }
        // Safe: only this uses that memory, and the caller drops the old session first.
        let screens = Ui::new_in(unsafe { &mut *(UI as *mut MaybeUninit<Ui>) });
        let now = time.now();
        screens.frame(now);
        screens.splash(now);
        cache::data_on();
        // Without the screen or its touch, the pads and knobs still play.
        let touch = screen::started().then(|| Touch::start(time).ok()).flatten();
        Ok(Self {
            state,
            engine,
            project,
            bank,
            pool,
            stream: Stream::new(),
            screens,
            display: Display::new(),
            second: SecondScreen::default(),
            touch,
            finger: None,
            changes: Changes::default(),
            browser: Browser::NEW,
            folder_since: 0,
            trying: audition::Audition::default(),
            stems: None,
            history,
            settings_read: false,
            full_asked: false,
            projects_listed: false,
            gaps_before,
            measured_at: 0,
            checked_at: 0,
        })
    }

    /// These buttons were pressed for something else than the groovebox.
    pub fn already_down(&mut self, buttons: u16) {
        self.state.hands.already_down(buttons);
    }

    /// The splash is on the screen since then already.
    pub fn splash(&mut self, since: u32) {
        self.screens.splash(since);
    }

    /// What the charger said last.
    pub fn set_battery(&mut self, battery: Option<Battery>, gauge: &mut Gauge) {
        let extras = &mut self.screens.extras;
        extras.battery = battery.map(|battery| battery.percent);
        extras.charging = battery.is_some_and(|battery| battery.charging);
        extras.milliamps = battery.and_then(|battery| battery.milliamps);
        // Not before the card's settings are read, or what it knows would be lost.
        if battery.is_none() || !self.settings_read {
            return;
        }
        gauge.restore(extras.gauge);
        let saved = gauge.saved();
        let learned = saved.capacity != extras.gauge.capacity;
        extras.gauge = saved;
        // A full battery too, as it may run flat before it is turned off (#194). Not while
        // there is sound, which writing the card would stop for a moment.
        let mut full = false;
        if saved.drawn != 0 {
            self.full_asked = false;
        } else if !self.full_asked && saved.differs(&self.screens.extras.gauge_written) {
            full = !self.sounding();
            self.full_asked = full;
        }
        // At once, as a battery that is nearly empty may not last until it is turned off.
        if learned || full {
            self.screens.keep_settings();
        }
    }

    /// Give the system monitor what was measured, about twice a second.
    pub fn measure(&mut self, sound: &mut Sound, now: u32) {
        let ms = now.wrapping_sub(self.measured_at);
        if ms < MEASURE_EVERY_MS {
            return;
        }
        self.measured_at = now;
        let (busy, worst) = sound.take_load(ms);
        let megabytes = |values: usize| (values * 2 / 1_000_000) as u16;
        self.screens.measured(Measured {
            sound: busy,
            worst,
            drawing: self.second.take_drawing(ms),
            picture_ms: self.second.last_ms.min(u16::MAX.into()) as u16,
            voices: self.engine.voices_on() as u16,
            late: sound.late,
            dropped: self.engine.dropped(),
            gaps: self.gaps(),
            samples: megabytes(self.state.used),
            memory: megabytes(POOL_LEN),
        });
    }

    /// Draw the next strip of the screen.
    /// Nothing new while the picture on the screen is `held`, as the next one is drawn over
    /// the one before it.
    pub fn draw(&mut self, now: u32, held: bool) {
        // Once a millisecond is often enough to see what changed, however fast the main loop
        // turns (#157). While a preset is on trial the project isn't what it is.
        if now != self.checked_at {
            self.checked_at = now;
            if self.trying.holds_a_track() {
                (self.changes.at, self.changes.sum) = (0, 0);
            } else {
                self.changes.step();
            }
            self.follow_history();
        }
        self.screens.frame(now);
        let mut name = Label::EMPTY;
        let _ = name.write_str(self.screens.project_name());
        self.screens
            .set_project(name.as_str(), self.changes.changed);
        self.screens.set_idea(self.changes.untouched);
        let mut studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        self.screens.follow(&mut studio);
        if !self
            .second
            .turn(&mut self.display, self.screens, &studio, (now, held))
        {
            self.display.strip(self.screens, &studio, held);
        }
        let dark = self.screens.screen() == Screen::Dark;
        let light = if dark {
            0
        } else {
            self.screens.extras.brightness
        };
        screen::set_light(u32::from(light));
    }

    /// Wait until the second core has stopped drawing.
    pub fn rest_screen(&mut self) {
        self.second.rest();
    }

    /// How long the second core had for a picture when the M7 gave up on it, once.
    pub fn take_gave_up(&mut self) -> Option<u32> {
        self.second.gave_up.take()
    }

    /// The longest the second core has taken for a picture.
    pub fn picture_ms(&self) -> u32 {
        self.second.slowest_ms
    }

    /// Draw the whole screen now, before something that takes a while.
    pub fn draw_all(&mut self) {
        let studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        self.second.rest();
        self.display.whole(self.screens, &studio);
    }

    /// Before something long that shows a progress bar: the screen as it is now, in both
    /// pictures, so that drawing only the bar can swap them.
    fn draw_for_progress(&mut self) {
        self.draw_all();
        self.draw_all();
    }

    /// Where the fingers are. It takes a moment to ask.
    pub fn touch(&mut self, time: &mut Millis) {
        let Some(touch) = &self.touch else {
            return;
        };
        let mut points = [touch::Point::default(); touch::MAX_POINTS];
        let Ok(Some(count)) = touch.read(time, &mut points) else {
            return;
        };
        let mut studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        let points = &points[..count.min(touch::MAX_POINTS)];
        let place = |point: &touch::Point| (point.x as i32, point.y as i32);
        match self.finger {
            None => {
                if let Some(first) = points.first() {
                    let (x, y) = place(first);
                    self.screens.touch_down(x, y, &mut studio);
                    self.finger = Some(first.finger);
                }
            }
            Some(_) if points.is_empty() => {
                self.screens.touch_up(&mut studio);
                self.finger = None;
            }
            // Another finger left on the screen doesn't take over.
            Some(id) => match points.iter().find(|point| point.finger == id) {
                Some(first) => {
                    let (x, y) = place(first);
                    self.screens.touch_move(x, y, &mut studio);
                    // Two fingers zoom a waveform (#182), and move about Seq (#192).
                    let second = points.iter().find(|point| point.finger != id);
                    let both = second.map(|second| [(x, y), place(second)]);
                    self.screens.pinch(both, &mut studio);
                }
                None => self.screens.touch_up(&mut studio),
            },
        }
    }

    pub fn playing(&self) -> bool {
        self.engine.playing()
    }

    /// The sequencer runs, or a sound is still to be heard.
    pub fn sounding(&self) -> bool {
        self.engine.playing() || self.engine.voices_on() > 0
    }

    /// How long nobody has touched the pads, controls or screen, in milliseconds.
    pub fn left_alone(&self) -> u32 {
        self.screens.left_alone()
    }

    /// What the second chip has to know to run the sends (#79).
    pub fn sends(&self) -> Settings {
        Settings::of(self.project)
    }

    pub fn sends_far(&self) -> bool {
        self.engine.sends_far()
    }

    /// The moment at this place of the sound's ring.
    pub fn next(&mut self, at: usize, far: Option<Far>) -> Frame {
        let source = Source {
            project: self.project,
            bank: self.bank,
            data: self.pool,
            streamed: self.stream.streamed(),
        };
        let [left, right] = self.engine.next(&source);
        if let Some(far) = far {
            let send = self.engine.wire(None);
            let back = far.moment(at, send);
            self.engine.wire(back);
        }
        let mut frame = Frame::default();
        (frame[0], frame[1]) = (left, right);
        // Out 1 to 3 follow the headphones' pair, each with its left and right.
        for (pair, moment) in frame[2..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(self.engine.outputs())
        {
            *pair = moment;
        }
        frame
    }

    /// Is the song running, past a count-in, and at what tempo, in tenths.
    pub fn transport(&self) -> (bool, u16) {
        let running = self.engine.playing() && self.engine.counting() == 0;
        (running, self.project.tempo)
    }

    pub fn follows_clock(&self, now: u32) -> bool {
        self.screens.follows_clock(now)
    }

    pub fn loudness(&self) -> u32 {
        self.engine.loudness()
    }

    /// See [`Engine::keep_up`].
    pub fn keep_up(&mut self, load: u32) {
        self.engine.keep_up(load);
    }

    /// Sounds faded out because there was no time for them.
    pub fn dropped(&self) -> u32 {
        self.engine.dropped()
    }

    /// Use the screens, for the PC.
    pub fn work(&mut self, work: impl FnOnce(&mut Ui, &mut Studio)) {
        let mut studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        work(self.screens, &mut studio);
    }

    pub fn controls(&mut self, new: &Controls, say: &mut impl Write) {
        let hands = &mut self.state.hands;
        let mut studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        let before = (
            studio.engine.playing(),
            self.screens.page(),
            self.screens.track(),
        );
        hands.controls(new, self.screens, &mut studio, say);
        let after = (
            studio.engine.playing(),
            self.screens.page(),
            self.screens.track(),
        );
        if before != after {
            let (playing, page, track) = after;
            let playing = if playing { ", playing" } else { "" };
            let _ = write!(
                say,
                "# groove page {page:?}, track {}{playing}\r\n",
                track + 1
            );
        }
        // The track's own sounds are what plays, so they come back before the first note.
        if self.engine.playing() {
            self.untry();
        }
    }

    pub fn lights(&self) -> Lights {
        let light = self.screens.extras.pad_lights;
        bento::lights(&self.screens.lights_of(self.engine, self.project), light)
    }

    /// What the screens want done with the card.
    pub fn request(&mut self) -> Option<Request> {
        let mut request = self.screens.take_request();
        // Only a place in the list, which the card isn't needed for.
        if let Some(Request::Preset(PresetAsk::Highlight(at))) = request {
            self.browser.at = at;
            if !self.screens.holds_entries(at) {
                // Safe: only the preset browser uses that memory.
                let shelf = unsafe { &*(SHELF as *const Shelf) };
                self.browser.show(shelf, true, self.screens);
            }
            request = None;
        }
        // Sound stops while the card is read for a request, so not for this while it plays.
        if request == Some(Request::CardRoom) && self.engine.playing() {
            request = None;
        }
        if request.is_none() && self.engine.take.state() == resample::State::Done {
            request = Some(Request::SaveTake);
        }
        if request.is_none() && self.stems.is_some() {
            request = Some(Request::NextStem);
        }
        request
    }

    /// Say what the bento is about to do, in place of the page.
    pub fn leaving(&mut self, doing: &str) {
        self.screens.leaving(doing);
    }

    /// The last request didn't work: say why, and don't go on to what was to follow it.
    pub fn failed(&mut self, why: &str) {
        self.screens.give_up();
        self.screens.say(why);
    }

    pub fn serve(
        &mut self,
        request: Request,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        // Everything else than browsing works on the track's own sounds.
        if !matches!(request, Request::Preset(_)) {
            self.untry();
        }
        match request {
            Request::Projects => self.list_projects(time),
            Request::CardRoom => self.count_card_room(time),
            Request::Delete(number) => self.delete_project(time, number, say),
            Request::Open(number) => {
                let mut name = Label::EMPTY;
                let found = self.screens.project_at(number).ok_or("no such project")?;
                let _ = name.write_str(found);
                self.screens.say("Loading...");
                self.open(time, name.as_str(), say)?;
                self.screens.say("Loaded");
                Ok(())
            }
            // A project's first save and a copy ask for a name, with one filled in.
            Request::Save if !self.screens.project_name().is_empty() => {
                let mut name = Label::EMPTY;
                let _ = name.write_str(self.screens.project_name());
                self.save_showing(time, name.as_str(), say)
            }
            Request::Save | Request::SaveCopy => {
                let name = self.name_to_save(time, request == Request::SaveCopy)?;
                self.screens.ask_name(name.as_str());
                Ok(())
            }
            Request::SaveAs | Request::SaveOver => {
                let mut name = Label::EMPTY;
                let _ = name.write_str(self.screens.typed_name());
                let own = name
                    .as_str()
                    .eq_ignore_ascii_case(self.screens.project_name());
                if request == Request::SaveAs && !own && project_exists(time, name.as_str())? {
                    self.screens.project_taken();
                    return Ok(());
                }
                self.save_showing(time, name.as_str(), say)
            }
            Request::Rename => self.rename_project(time, say),
            Request::Idea(keep) => self.random_idea(keep, time, say),
            Request::IdeaBack => self.last_idea(time, say),
            Request::New => {
                self.forget_sounds();
                self.project.clear();
                self.new_key(time);
                self.opened("");
                Ok(())
            }
            // Stock's main app is gone: the way back is the bootloader.
            Request::BackToStock => {
                self.screens
                    .say("Turn off, hold power 5 s, then REC with stock on the card");
                Ok(())
            }
            // It ends the groovebox, so app.rs does it.
            Request::CardMode => Ok(()),
            Request::Preset(ask) => self.presets(ask, time, say),
            Request::Undo | Request::Redo => self.step_history(time, request == Request::Redo, say),
            Request::Make(kind) => self.make(kind, time, say),
            Request::StepBack => self.step_back(time, say),
            Request::SaveSystem => self.save_system(time, say),
            Request::Recover => self.recover(time, say),
            Request::SaveTemplate => self.save_template(time, say),
            Request::Start => self.start_up(time, say),
            Request::SaveTake => self.save_take(time, say),
            Request::ExportStems => self.export_stems(time),
            Request::NextStem => self.next_stem(time, say),
            Request::ForgetRecovery => self.forget_recovery(time),
        }
    }

    /// Save for the screens, saying so.
    fn save_showing(
        &mut self,
        time: &mut Millis,
        name: &str,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.screens.say("Saving...");
        self.draw_all();
        self.save(time, name, say)?;
        // Now, while the sound is stopped anyway. It is read later if this doesn't work.
        let _ = self.list_projects(time);
        self.screens.say("Saved");
        Ok(())
    }

    /// What the preset browser asks for: a look around the card's folders, or a preset on
    /// the track.
    #[inline(never)]
    fn presets(
        &mut self,
        ask: PresetAsk,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        // Safe: only this uses that memory, and there is only one session.
        let shelf = unsafe { &mut *(SHELF as *mut Shelf) };
        self.browser.turn_to(self.screens.picks_samples());
        match ask {
            PresetAsk::Load if self.screens.picks_folder() => {
                let folder = SamplePath::new(self.browser.folder()).ok_or("no folder")?;
                let track = self.screens.track();
                self.screens.say("Loading...");
                self.draw_all();
                self.load_track(time, track, folder.as_str(), KEYS, say)?;
                self.screens.say("Loaded");
            }
            PresetAsk::Load | PresetAsk::Replace | PresetAsk::KeepBoth
                if self.browser.samples() =>
            {
                let path = self.browser.preset(shelf).ok_or("Choose a sample first")?;
                let add = ask == PresetAsk::KeepBoth;
                self.load_single(time, path.as_str(), add, say)?;
                self.screens.say("Loaded");
            }
            PresetAsk::Load => {
                let path = self.browser.preset(shelf).ok_or("Choose a preset first")?;
                if !self.keep_trial(path.as_str()) {
                    self.screens.say("Loading...");
                    self.draw_all();
                    let track = self.screens.track();
                    self.load_preset(time, track, path.as_str(), say)?;
                }
                self.screens.say("Loaded");
            }
            PresetAsk::Save | PresetAsk::Replace | PresetAsk::KeepBoth => {
                self.save_preset(time, ask, say)?;
            }
            walk => {
                let start = time.now();
                let (card, volume) = files::open_card(time)?;
                let mut disk = CardDisk::new(&card, time);
                self.browser.start_walk(walk, &volume, &mut disk, shelf)?;
                self.folder_since = start;
                // A short folder is read at once. The rest of a long one follows, in
                // between the screens and the knobs (#107).
                let done = self.browser.go_on(&volume, &mut disk, shelf, |disk| {
                    disk.now().wrapping_sub(start) >= FOLDER_SLICE_MS
                })?;
                self.show_folder(done, time.now(), say);
            }
        }
        Ok(())
    }

    /// Give the screens the open folder, or say that it is still being read.
    fn show_folder(&mut self, done: bool, now: u32, say: &mut impl Write) {
        // Safe: only the preset browser uses that memory, and there is only one session.
        let shelf = unsafe { &*(SHELF as *const Shelf) };
        self.browser.show(shelf, true, self.screens);
        if !done {
            return;
        }
        let ms = now.wrapping_sub(self.folder_since);
        let _ = write!(
            say,
            "# groove presets: {} entries, read in {ms} ms\r\n",
            shelf.count
        );
        if shelf.more {
            self.screens.say("Too many to show them all");
        }
    }

    /// Whether a folder waits for its next slice to be read.
    pub fn folder_waits(&self) -> bool {
        self.browser.reading() && self.screens.browsing() && self.display.between_pictures()
    }

    /// Read on in the open folder.
    pub fn read_folder(&mut self, time: &mut Millis, say: &mut impl Write) {
        let done = self.read_on(time);
        match done {
            Ok(false) => {}
            Ok(true) => self.show_folder(true, time.now(), say),
            Err(why) => {
                self.browser.stop_reading();
                self.screens.say(why);
                let _ = write!(say, "# groove failed to read the folder: {why}\r\n");
            }
        }
    }

    fn read_on(&mut self, time: &mut Millis) -> Result<bool, &'static str> {
        let card = self.stream.lend(time)?;
        let volume = files::mount(&card, time)?;
        let start = time.now();
        let mut disk = CardDisk::new(&card, time);
        // Safe: only the preset browser uses that memory, and there is only one session.
        let shelf = unsafe { &mut *(SHELF as *mut Shelf) };
        let done = self.browser.go_on(&volume, &mut disk, shelf, |disk| {
            disk.now().wrapping_sub(start) >= FOLDER_SLICE_MS
        })?;
        self.stream.take_back(card);
        Ok(done)
    }

    /// A key for a new project.
    fn new_key(&mut self, time: &mut Millis) {
        // How long it took to get here is random enough.
        let random = time.now().wrapping_mul(0x9E37_79B9) >> 16;
        let extras = &self.screens.extras;
        let key = scale::new_key(extras.new_root, extras.new_scale, random);
        (self.project.root, self.project.scale) = key;
    }

    /// Take the bento's own settings from the card, if it has any.
    pub fn read_system(&mut self, time: &mut Millis) -> Result<(), &'static str> {
        self.settings_read = false;
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        let Some(mut folder) = volume.folder_at(&mut disk, FOLDER)? else {
            self.settings_read = true;
            return Ok(());
        };
        let mut name = Name::new();
        while let Some(entry) = volume.next(&mut disk, &mut folder, &mut name)? {
            if entry.folder || !name.as_str().eq_ignore_ascii_case(system::FILE) {
                continue;
            }
            let text = files::read_file(time, &card, &volume, &entry)?;
            let text = core::str::from_utf8(text).map_err(|_| "system.json looks damaged")?;
            let settings = system::read(text)?;
            self.screens.extras.levels = settings.pads;
            self.screens.extras.brightness = settings.brightness;
            self.screens.extras.pad_lights = settings.pad_lights;
            self.screens.extras.curve = settings.curve;
            self.screens.extras.click = settings.click;
            self.screens.extras.start = settings.start;
            self.screens.extras.as_played = settings.as_played;
            self.screens.extras.saver_after = settings.saver_after;
            self.screens.extras.mpe = settings.mpe;
            self.screens.extras.off_after = settings.off_after;
            self.screens.extras.last_project = settings.last;
            self.screens.extras.gauge = settings.battery;
            self.screens.extras.gauge_written = settings.battery;
            self.screens.extras.new_root = settings.root;
            self.screens.extras.new_scale = settings.scale;
            let [master, outputs @ ..] = settings.volumes;
            self.screens.extras.master = master;
            self.screens.extras.outputs = outputs;
            // The project is still empty: it gets the key of a new one.
            self.new_key(time);
            break;
        }
        self.settings_read = true;
        Ok(())
    }

    fn save_system(&mut self, time: &mut Millis, say: &mut impl Write) -> Result<(), &'static str> {
        self.write_system(time, say)?;
        self.screens.say("Settings saved");
        Ok(())
    }

    fn write_system(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        // Safe: only saving uses this part of the memory, one file at a time.
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
        let mut text = Text { bytes, len: 0 };
        let extras = &self.screens.extras;
        let settings = system::Settings {
            pads: extras.levels,
            brightness: extras.brightness,
            pad_lights: extras.pad_lights,
            curve: extras.curve,
            click: extras.click,
            root: extras.new_root,
            scale: extras.new_scale,
            volumes: [
                extras.master,
                extras.outputs[0],
                extras.outputs[1],
                extras.outputs[2],
            ],
            start: extras.start,
            as_played: extras.as_played,
            saver_after: extras.saver_after,
            mpe: extras.mpe,
            off_after: extras.off_after,
            battery: extras.gauge,
            last: extras.last_project,
        };
        system::write(&settings, &mut text).map_err(|_| "no room")?;
        let len = text.len;
        watchdog::feed();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        volume.save(&mut disk, FOLDER, system::FILE, &text.bytes[..len])?;
        let _ = write!(say, "# groove ok: saved {FOLDER}/{}\r\n", system::FILE);
        self.screens.settings_saved();
        self.screens.extras.gauge_written = self.screens.extras.gauge;
        Ok(())
    }

    /// Save what waits of the settings, turned volumes and the battery's count, which are all
    /// in one file. Only when the groovebox is left: writing the card stops the sound and the screen for a moment (#162).
    #[inline(never)]
    pub fn save_volumes(&mut self, time: &mut Millis, say: &mut impl Write) {
        let extras = &self.screens.extras;
        let counted = extras.gauge.differs(&extras.gauge_written);
        let waits = self.screens.volumes_wait(0) || self.screens.settings_wait();
        if !self.settings_read || !(counted || waits) {
            return;
        }
        if let Err(why) = self.write_system(time, say) {
            let _ = write!(say, "# groove failed to save the settings: {why}\r\n");
        }
    }

    /// Something that was read for a long sample isn't all in place yet.
    pub fn copying(&self) -> bool {
        self.stream.copying()
    }

    /// Read ahead for the streamed samples. Call often.
    pub fn feed(&mut self, time: &mut Millis) -> Result<(), &'static str> {
        self.stream.feed(time, self.engine, self.project, self.bank)
    }

    /// Let go of the card, for someone else to use it.
    pub fn pause_card(&mut self, time: &mut Millis) {
        self.stream.pause(time);
    }

    /// Take the card back before it is needed, which takes a while.
    pub fn resume_card(&mut self, time: &mut Millis) {
        if self.bank.iter().any(|info| info.head > 0) {
            // If it fails, `feed` tries again and says why.
            let _ = self.stream.start_card(time);
        }
    }

    /// How often a sound had a hole because the card was behind.
    pub fn gaps(&self) -> u32 {
        self.engine.gaps().wrapping_sub(self.gaps_before)
    }

    /// After something slow.
    pub fn resync(&mut self) {
        self.state.hands.resync();
    }

    /// Make a track an instrument of this kind, with sounds from the card: a folder for a
    /// drum kit, a folder or a single file for the others. A preset file says its kind.
    pub fn load_track(
        &mut self,
        time: &mut Millis,
        track: usize,
        path: &str,
        kind: u8,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.untry();
        let is_preset =
            path.len() > 5 && path.as_bytes()[path.len() - 5..].eq_ignore_ascii_case(b".json");
        if is_preset {
            return self.load_preset(time, track, path, say);
        }
        let keys = kind != DRUMS;
        let start = time.now();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        let (found, count, all) = find_sounds(&volume, &mut disk, path, keys, say)?;
        if count == 0 {
            return Err("no WAV files there");
        }
        let count = count.min(engines::most_files(kind));
        if all > count {
            let _ = write!(say, "# groove only the first {count} of {all} files\r\n");
        }

        self.empty_track(track, kind);

        for (n, path) in found[..count].iter().enumerate() {
            let path = path.as_str();
            let number = self.project.sample(path).ok_or("too many samples")?;
            // New, or listed but missing when the project was opened.
            let is_new = self.bank[number].channels == 0;
            let root = match self.ensure(time, (&card, &volume), track, number) {
                Ok(root) => root,
                Err(why) => {
                    // Listed but not loaded: it stays silent, and tidy removes it.
                    let _ = write!(say, "# groove {path}: {why}\r\n");
                    continue;
                }
            };
            let same = |slot: &&Slot| usize::from(slot.sample) == number + 1;
            let mut others = self.project.tracks.iter().flat_map(|track| &track.slots);
            let other = others.find(same).filter(|_| !is_new);
            let root = root.or(other.map(|slot| slot.root));
            let info = self.bank[number];
            let slot = &mut self.project.tracks[track].slots[n];
            slot.sample = number as u16 + 1;
            let root = root.or_else(|| sample::note_in_name(path)).unwrap_or(60);
            if kind == KEYS {
                slot.root = root;
                slot.mode = if info.loop_end > 0 { LOOP } else { GATE };
                slot.release = 100;
            } else if keys {
                *slot = engines::whole(kind, number as u16 + 1, root);
            }
        }
        if kind == KEYS {
            kit::zones(&mut self.project.tracks[track].slots);
        }
        self.cut_slices(track);
        self.loaded(track, time.now().wrapping_sub(start), say);
        Ok(())
    }

    /// "Load" for a single sample (#55).
    fn load_single(
        &mut self,
        time: &mut Millis,
        path: &str,
        add: bool,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        // A trial goes first: this starts from the track's own sounds.
        self.untry();
        self.screens.say("Loading...");
        self.draw_all();
        let track = self.screens.track();
        let start = time.now();
        let (card, volume) = files::open_card(time)?;
        self.rest_screen();
        self.engine.cut();
        // If it fails, the track is as it was.
        let put = self.put_single(time, (&card, &volume), track, path, add);
        // The sample that was replaced may have no other use.
        self.state.used = kit::tidy(self.project, self.bank, self.pool);
        let sound = put?;
        self.screens.choose_sound(track, sound);
        self.loaded(track, time.now().wrapping_sub(start), say);
        Ok(())
    }

    /// One sample from the card onto a track: see [`kit::put_sample`].
    fn put_single(
        &mut self,
        time: &mut Millis,
        (card, volume): (&Card, &Volume),
        track: usize,
        path: &str,
        add: bool,
    ) -> Result<usize, &'static str> {
        let number = self.project.sample(path).ok_or("too many samples")?;
        // New, or listed but missing when the project was opened.
        let is_new = self.bank[number].channels == 0;
        let root = self.ensure(time, (card, volume), track, number)?;
        let same = |slot: &&Slot| usize::from(slot.sample) == number + 1;
        let mut others = self.project.tracks.iter().flat_map(|track| &track.slots);
        let other = others.find(same).filter(|_| !is_new);
        let root = root.or(other.map(|slot| slot.root));
        let root = root.or_else(|| sample::note_in_name(path)).unwrap_or(60);
        let looped = self.bank[number].loop_end > 0;
        let chosen = self.screens.sample_target();
        let to = &mut self.project.tracks[track];
        let sound = kit::put_sample(to, chosen, number as u16 + 1, root, looped, add)?;
        self.cut_slices(track);
        Ok(sound)
    }

    /// Give a track the sounds of a preset file (docs/shokado/formats.md).
    fn load_preset(
        &mut self,
        time: &mut Millis,
        track: usize,
        path: &str,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let start = time.now();
        let (card, volume) = files::open_card(time)?;
        // All of it is looked at before the old sounds go.
        let (text, made) = read_preset(time, &card, &volume, path)?;
        self.empty_track(track, made.kind);
        let kept = SamplePath::new(path).unwrap_or(SamplePath::EMPTY);
        self.put_on(track, &made, kept);
        let folder = folder_of(path);
        let mut missing = 0;
        preset::read(text, |part| {
            let name = part.sample;
            if let Err(why) = self.add_part(time, &card, &volume, track, folder, &part) {
                if missing < TOLD {
                    let _ = write!(say, "# groove {name}: {why}\r\n");
                }
                missing += 1;
            }
            watchdog::feed();
            Ok(())
        })?;
        self.told_missing(missing, say);
        self.loaded(track, time.now().wrapping_sub(start), say);
        Ok(())
    }

    /// What a preset says of the whole track.
    fn put_on(&mut self, track: usize, made: &preset::Instrument, path: SamplePath) {
        let to = &mut self.project.tracks[track];
        (to.voicing, to.glide, to.own) = (made.voicing, made.glide, made.own);
        to.preset = path;
    }

    fn told_missing(&self, missing: usize, say: &mut impl Write) {
        if missing > 0 {
            let _ = write!(
                say,
                "# groove {missing} sounds of the preset didn't load\r\n"
            );
        }
    }

    /// One pad or zone of a preset, with its sample from the card if it isn't loaded.
    fn add_part(
        &mut self,
        time: &mut Millis,
        card: &Card,
        volume: &Volume,
        track: usize,
        folder: &str,
        part: &preset::Part,
    ) -> Result<(), &'static str> {
        if part.place >= SOUNDS {
            return Err("a track takes no more zones");
        }
        let mut bytes = [0; SAMPLE_PATH];
        let mut full = Text {
            bytes: &mut bytes,
            len: 0,
        };
        let within = if part.sample.starts_with('/') {
            write!(full, "{}", part.sample)
        } else {
            write!(full, "{folder}/{}", part.sample)
        };
        within.map_err(|_| "that path is too long")?;
        let len = full.len;
        let full = core::str::from_utf8(&bytes[..len]).map_err(|_| "that name doesn't work")?;
        let number = self.project.sample(full).ok_or("too many samples")?;
        self.ensure(time, (card, volume), track, number)?;
        let info = self.bank[number];
        // The preset counts in the file's frames, the sound in those of the loaded sample.
        let moment = |frame: u32| {
            let at = u64::from(frame) * u64::from(info.rate) / u64::from(info.file_rate.max(1));
            at.min(u64::from(info.frames)) as u32
        };
        let (from, to) = part.repeat.unwrap_or_default();
        // Of a streamed sample only the beginning is in memory at once.
        let latest = if info.head > 0 {
            info.head / 2
        } else {
            info.frames
        };
        self.project.tracks[track].slots[part.place] = Slot {
            sample: number as u16 + 1,
            start: moment(part.start).min(latest),
            end: part.end.map_or(0, moment),
            loop_from: moment(from),
            loop_to: moment(to),
            ..part.slot
        };
        Ok(())
    }

    /// The old sounds of a track go, to make room for new ones.
    fn empty_track(&mut self, track: usize, kind: u8) {
        self.rest_screen();
        self.engine.cut();
        self.screens.new_sounds(track);
        let to = &mut self.project.tracks[track];
        to.slots.fill(Slot::EMPTY);
        to.preset = SamplePath::EMPTY;
        (to.kind, to.voicing, to.glide) = (kind, POLY, 0);
        to.own = instrument::usual(kind);
        self.state.used = kit::tidy(self.project, self.bank, self.pool);
    }

    fn loaded(&self, track: usize, ms: u32, say: &mut impl Write) {
        let slots = &self.project.tracks[track].slots;
        let _ = write!(
            say,
            "# groove ok: track {} has {} sounds, memory for samples {}% full, loaded in {ms} ms\r\n",
            track + 1,
            slots.iter().filter(|slot| slot.sample != 0).count(),
            self.state.used * 100 / POOL_LEN,
        );
    }

    /// Read a file, make it 16 bit and put it at the end of the pool. Returns the root note
    /// that the file names, if it does.
    fn load_sample(
        &mut self,
        time: &mut Millis,
        card: &Card,
        volume: &Volume,
        (path, number): (&str, usize),
        hold: Hold,
    ) -> Result<Option<u8>, &'static str> {
        if hold == Hold::Waves {
            return self.load_table(time, card, volume, (path, number));
        }
        let mut disk = CardDisk::new(card, time);
        let entry = files::index()
            .find(volume, &mut disk, path)?
            .filter(|entry| !entry.folder)
            .ok_or("there is no such file")?;
        let (stored, slot) = self.stream.free(self.bank).ok_or("too many samples")?;
        let head = match hold {
            Hold::Start => stream::load_head(time, card, volume, &entry, slot)?,
            _ => None,
        };
        let (file, info, markers, head) = match head {
            Some(head) => (head.file, head.wav, head.markers, head.moments),
            None => {
                let file = files::read_file(time, card, volume, &entry)?;
                (file, wav::parse(file)?, sample::markers(file), 0)
            }
        };
        let loaded = sample::as_loaded(&info);
        let rate = sample::kept_rate(&info);
        let channels = usize::from(info.channels);
        let frames = sample::frames(&loaded);
        let used = self.state.used;
        // All of it, or only the head.
        let held = if head > 0 { head as usize } else { frames };
        let out = held
            .checked_mul(channels)
            .and_then(|len| self.pool.get_mut(used..used.checked_add(len)?))
            .ok_or("no room left for samples")?;
        if frames == 0 {
            return Err("the file is empty");
        }
        // Safe: only this function uses it, and it isn't called from itself.
        let table = unsafe { &*addr_of_mut!(TABLE) };
        for (n, piece) in out.chunks_mut(CONVERT * channels).enumerate() {
            sample::convert(&loaded, file, table, n * CONVERT, piece);
            time.now();
            watchdog::feed();
        }
        let at = |moment: u32| {
            let at = u64::from(moment) * u64::from(rate);
            (at / u64::from(info.rate)).min(frames as u64) as u32
        };
        let (loop_start, loop_end) = markers
            .repeat
            .map_or((0, 0), |(start, end)| (at(start), at(end)));
        self.bank[number] = SampleInfo {
            start: used as u32,
            frames: frames as u32,
            channels: info.channels as u8,
            loop_start,
            loop_end,
            rate,
            file_rate: info.rate,
            head,
            stored,
            waves: 0,
        };
        self.state.used = used + held * channels;
        Ok(markers.root)
    }

    /// The same for a wavetable. It has no root note.
    fn load_table(
        &mut self,
        time: &mut Millis,
        card: &Card,
        volume: &Volume,
        (path, number): (&str, usize),
    ) -> Result<Option<u8>, &'static str> {
        let used = self.state.used;
        let out = self
            .pool
            .get_mut(used..)
            .ok_or("no room left for samples")?;
        let waves = engines::load_waves(time, card, volume, path, out)?;
        let info = SampleInfo {
            start: used as u32,
            frames: u32::from(waves) * wavetable::WAVE as u32,
            channels: 1,
            rate: RATE,
            file_rate: RATE,
            waves,
            ..SampleInfo::default()
        };
        self.bank[number] = info;
        self.state.used = used + info.values();
        Ok(None)
    }

    pub fn save(
        &mut self,
        time: &mut Millis,
        name: &str,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.untry();
        let mut file = [0; 64];
        let name = file_name(&mut file, name)?;
        // Safe: only save uses this part of the memory.
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
        let mut text = Text { bytes, len: 0 };
        self.screens
            .write_project(self.project, &mut text)
            .map_err(|_| "the project is too big")?;
        let len = text.len;
        watchdog::feed();
        let (card, volume) = files::open_card(time)?;
        let start = time.now();
        let mut disk = CardDisk::new(&card, time);
        self.projects_listed = false;
        volume.save(&mut disk, PROJECTS, name, &text.bytes[..len])?;
        let recovered = self.changes.recovered;
        self.saved(name.strip_suffix(ENDING).unwrap_or(name));
        let ms = time.now().wrapping_sub(start);
        if recovered {
            // The project is saved, so a failure here isn't the save's.
            if let Err(why) = self.forget_recovery(time) {
                let _ = write!(say, "# groove recovery file: {why}\r\n");
            }
        }
        self.remember(time, say);
        let _ = write!(
            say,
            "# groove ok: saved {PROJECTS}/{name}, {len} bytes in {ms} ms\r\n"
        );
        Ok(())
    }

    pub fn open(
        &mut self,
        time: &mut Millis,
        name: &str,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.untry();
        let mut file = [0; 64];
        let name = file_name(&mut file, name)?;
        let start = time.now();
        let missing = self.read_project(time, (PROJECTS, name), say)?;
        let ms = time.now().wrapping_sub(start);
        self.opened(name.strip_suffix(ENDING).unwrap_or(name));
        let _ = write!(
            say,
            "# groove ok: opened {name}, {} samples, {missing} missing, in {ms} ms\r\n",
            self.project.sample_count,
        );
        self.remember(time, say);
        Ok(())
    }

    /// A project's file as text. Of the projects, or one of ours: the template or unsaved work.
    fn project_text(
        time: &mut Millis,
        (folder, name): (&str, &str),
    ) -> Result<&'static str, &'static str> {
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        let mut folder = volume
            .folder_at(&mut disk, folder)?
            .ok_or("no project was saved yet")?;
        let entry = file_in(&volume, &mut disk, &mut folder, name)?;
        let text = files::read_file(time, &card, &volume, &entry)?;
        core::str::from_utf8(text).map_err(|_| "the project file looks damaged")
    }

    /// Put the project of this file in place of the one that is there, with its samples.
    /// Says how many of them are missing.
    fn read_project(
        &mut self,
        time: &mut Millis,
        file: (&str, &str),
        say: &mut impl Write,
    ) -> Result<u32, &'static str> {
        let text = Self::project_text(time, file)?;
        // Before anything of the old project goes: if the card fails here, that one stays.
        // It doesn't use the memory that the text is in.
        let (card, volume) = files::open_card(time)?;
        self.draw_for_progress();
        self.rest_screen();
        self.engine.cut();
        self.bank.fill(SampleInfo::default());
        self.state.used = 0;
        if let Err(why) = project_file::read(self.project, text) {
            // The screens must forget the name of the project that was here, or the next
            // save would put this empty one over it.
            self.project.clear();
            self.opened("");
            return Err(why);
        }
        watchdog::feed();
        let mut missing = 0;
        let count = usize::from(self.project.sample_count);
        let mut shown = time.now();
        for number in 0..count {
            // Often enough to be seen to move, and seldom enough not to slow anything.
            if time.now().wrapping_sub(shown) >= PROGRESS_EVERY_MS {
                shown = time.now();
                self.display.progress(number, count);
            }
            let path = self.project.samples[number];
            let hold = Hold::wanted(self.project, number);
            let what = (path.as_str(), number);
            if let Err(why) = self.load_sample(time, &card, &volume, what, hold) {
                let _ = write!(say, "# groove {}: {why}\r\n", path.as_str());
                missing += 1;
            }
        }
        // Full, while what is left is done: the last look was before the last sample.
        if count > 0 {
            while screen::swapping() {}
            self.display.progress(count, count);
        }
        Ok(missing)
    }
}

impl Session {
    fn forget_sounds(&mut self) {
        self.rest_screen();
        self.engine.cut();
        self.bank.fill(SampleInfo::default());
        self.state.used = 0;
    }

    /// The project is now as the card has it, under this name.
    fn saved(&mut self, name: &str) {
        self.changes = Changes::default();
        self.screens.set_project(name, false);
    }

    /// Another project is in place of the one that was there.
    fn opened(&mut self, name: &str) {
        self.saved(name);
        self.history.reset(self.project);
        let mut studio = Studio {
            engine: self.engine,
            project: self.project,
            bank: self.bank,
            data: self.pool,
        };
        self.screens.opened(&mut studio);
    }

    /// Give the screens the names of the projects on the card.
    pub fn list_projects(&mut self, time: &mut Millis) -> Result<(), &'static str> {
        let (names, count) = project_names(time)?;
        let names = names[..count].iter().map(SamplePath::as_str);
        self.screens.set_projects(names);
        self.projects_listed = true;
        Ok(())
    }

    /// Nothing but the groovebox changes the card while it is open, so the list that it has
    /// is still right. Reading it again would stop the sound for a moment (#191).
    pub fn projects_listed(&self) -> bool {
        self.projects_listed
    }

    /// The free room on the card, for the Bento tab.
    #[inline(never)] // its own frame: serving a request is deep in the stack
    fn count_card_room(&mut self, time: &mut Millis) -> Result<(), &'static str> {
        let card = self.stream.lend(time)?;
        let volume = files::mount(&card, time)?;
        let free = volume.free_blocks(&mut CardDisk::new(&card, time))?;
        self.stream.take_back(card);
        // In the card makers' gigabytes, of 1,000,000,000 bytes.
        self.screens.extras.card_free = Some(free / (1_000_000_000 / 512));
        Ok(())
    }

    /// The name to fill in: for a new project or a copy, one that no file has.
    fn name_to_save(&mut self, time: &mut Millis, copy: bool) -> Result<Label, &'static str> {
        let mut name = Label::EMPTY;
        let current = self.screens.project_name();
        if !copy && !current.is_empty() {
            let _ = name.write_str(current);
            return Ok(name);
        }
        // A card without projects has no folder for them yet.
        let taken = project_names(time).unwrap_or_default();
        let base = if current.is_empty() {
            "Project"
        } else {
            current
        };
        for number in 1..100 {
            name = Label::EMPTY;
            let _ = write!(name, "{base} {number}");
            let same = |other: &SamplePath| other.as_str().eq_ignore_ascii_case(name.as_str());
            if !taken.0[..taken.1].iter().any(same) {
                return Ok(name);
            }
        }
        Err("too many projects of that name")
    }
}

/// True if the card has a project of this name.
fn project_exists(time: &mut Millis, name: &str) -> Result<bool, &'static str> {
    let mut file = [0; 64];
    let file = file_name(&mut file, name)?;
    let (card, volume) = files::open_card(time)?;
    let mut disk = CardDisk::new(&card, time);
    let Some(mut folder) = volume.folder_at(&mut disk, PROJECTS)? else {
        return Ok(false);
    };
    let mut found = Name::new();
    while let Some(entry) = volume.next(&mut disk, &mut folder, &mut found)? {
        if !entry.folder && found.as_str().eq_ignore_ascii_case(file) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The first names of the projects on the card, in order, and how many there are of them.
fn project_names(time: &mut Millis) -> Result<(&'static [SamplePath], usize), &'static str> {
    let (card, volume) = files::open_card(time)?;
    let mut disk = CardDisk::new(&card, time);
    // Safe: the memory runs, and only one of this and find_sounds uses it at a time.
    let Scratch { found, name, .. } = unsafe {
        core::ptr::write_bytes(SCRATCH as *mut u8, 0, size_of::<Scratch>());
        &mut *(SCRATCH as *mut Scratch)
    };
    let mut count = 0;
    let Some(mut folder) = volume.folder_at(&mut disk, PROJECTS)? else {
        return Ok((found, count));
    };
    while let Some(file) = volume.next(&mut disk, &mut folder, name)? {
        let stem = name.as_str().strip_suffix(ENDING);
        let path = stem.and_then(SamplePath::new);
        if let Some(path) = path.filter(|_| !file.folder) {
            kit::keep_first(found, &mut count, path);
        }
    }
    Ok((found, count))
}

/// The file called `name` from this place in a folder on. Not inlined: the name it reads
/// into would be on the stack while the folder is looked for, where the stack is short.
#[inline(never)]
fn file_in(
    volume: &Volume,
    disk: &mut CardDisk,
    folder: &mut Folder,
    name: &str,
) -> Result<Entry, &'static str> {
    let mut found = Name::new();
    loop {
        let entry = volume
            .next(disk, folder, &mut found)?
            .ok_or("there is no such project")?;
        if !entry.folder && found.as_str().eq_ignore_ascii_case(name) {
            return Ok(entry);
        }
    }
}

/// The WAV files of a folder, in order: the first of them, how many of those there are,
/// and how many there were altogether. For keys the path may also be a single file.
fn find_sounds(
    volume: &Volume,
    disk: &mut CardDisk,
    path: &str,
    keys: bool,
    say: &mut impl Write,
) -> Result<(&'static [SamplePath; SOUNDS], usize, usize), &'static str> {
    let entry = volume.find(disk, path)?;
    let path = path.trim_end_matches('/');
    // Safe: the memory runs, and only this function uses this part of it.
    let Scratch {
        found,
        name,
        path: bytes,
    } = unsafe {
        core::ptr::write_bytes(SCRATCH as *mut u8, 0, size_of::<Scratch>());
        &mut *(SCRATCH as *mut Scratch)
    };
    let (mut count, mut all) = (0, 0);
    match entry {
        Some(file) if !file.folder => {
            if !keys {
                return Err("a drum kit is a folder");
            }
            found[0] = SamplePath::new(path).ok_or("that path is too long")?;
            (count, all) = (1, 1);
        }
        entry => {
            let mut folder = match &entry {
                Some(entry) => volume.open(entry)?,
                None => volume.root(),
            };
            while let Some(file) = volume.next(disk, &mut folder, name)? {
                if file.folder || !kit::is_sound(name.as_str()) {
                    continue;
                }
                let mut full = Text {
                    bytes: &mut bytes[..],
                    len: 0,
                };
                if write!(full, "{path}/{}", name.as_str()).is_err() {
                    let _ = write!(say, "# groove path too long: {}\r\n", name.as_str());
                    continue;
                }
                let len = full.len;
                let full = core::str::from_utf8(&bytes[..len]).ok();
                if let Some(full) = full.and_then(SamplePath::new) {
                    kit::keep_first(found, &mut count, full);
                    all += 1;
                }
            }
        }
    }
    Ok((found, count, all))
}

/// The name with our ending.
fn file_name<'a>(to: &'a mut [u8; 64], name: &str) -> Result<&'a str, &'static str> {
    let mut text = Text { bytes: to, len: 0 };
    write!(text, "{name}{ENDING}").map_err(|_| "that name is too long")?;
    let len = text.len;
    core::str::from_utf8(&to[..len]).map_err(|_| "that name doesn't work")
}
