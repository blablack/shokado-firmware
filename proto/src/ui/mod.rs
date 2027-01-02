//! The screens and what every control does, as described in `docs/shokado/ux.md`.
//!
//! Nothing here knows about hardware: it takes pads, buttons, knobs and taps, changes the
//! project and the engine, and draws the 1280x480 screen. `sim/` runs it on a PC.

mod bar;
pub mod bento;
pub mod canvas;
mod draw;
mod effect_icons;
pub mod faces;
mod input;
mod jam;
mod keyboard;
mod knobs;
mod lights;
mod looks;
mod midi;
mod modulate;
pub mod monitor;
mod mpe;
mod navigate;
mod new;
mod pages;
mod played;
mod presets;
mod roll;
pub mod saver;
pub mod scale;
mod scenes;
mod split;
#[cfg(test)]
mod tests;
pub mod tiles;
mod wave;
mod zoom;

use crate::resample;
use crate::system::{PadLevels, START_LAST};
use core::fmt::Write;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::click;
use crate::engine::{Bank, Engine, Timing};
use crate::project::*;
use crate::project_file;
use canvas::Rect;
pub use draw::{draw_progress, draw_splash, PROGRESS_HIGH};
use knobs::Setting;
pub use lights::Lit;
use looks::Look;
use presets::Browser;
pub use presets::{first_shown, Entry, Listing, Trial, BESIDE, ENTRIES, SHOWN};
pub use scenes::COMES_IN;

pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 480;

/// Buttons, numbered as the bento does.
pub mod buttons {
    pub const LEFT: usize = 0;
    pub const UP: usize = 1;
    pub const TRACKS: usize = 2;
    pub const LAUNCH: usize = 3;
    pub const SONG: usize = 4;
    pub const MIXER: usize = 5;
    pub const FX: usize = 6;
    pub const PROJ: usize = 7;
    pub const DOWN: usize = 8;
    pub const RIGHT: usize = 9;
    pub const INST: usize = 10;
    pub const SEQ: usize = 11;
    pub const SCENE: usize = 12;
    pub const REC: usize = 13;
    pub const STOP: usize = 14;
    pub const PLAY: usize = 15;
    pub const NAMES: [&str; 16] = [
        "Left", "Up", "Tracks", "Launch", "Song", "Mixer", "FX", "Proj", "Down", "Right", "Inst",
        "Seq", "Scene", "Rec", "Stop", "Play",
    ];
}

/// Everything the screens work on.
pub struct Studio<'a> {
    pub engine: &'a mut Engine,
    pub project: &'a mut Project,
    pub bank: &'a Bank,
    pub data: &'a [i16],
}

/// A short text, for names and values. What doesn't fit is cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    bytes: [u8; 64],
    len: usize,
}

impl Text {
    pub const EMPTY: Self = Self {
        bytes: [0; 64],
        len: 0,
    };

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for character in text.chars() {
            let end = self.len + character.len_utf8();
            let Some(to) = self.bytes.get_mut(self.len..end) else {
                break;
            };
            character.encode_utf8(to);
            self.len = end;
        }
        Ok(())
    }
}

/// The most letters of the names of missing samples on their line.
const MISSING_NAMES: usize = 48;

/// What to say about the samples of a project that aren't loaded, if there are any.
fn which_are_missing(studio: &Studio) -> Option<(Text, Text)> {
    let count = usize::from(studio.project.sample_count);
    let paths = studio.project.samples.iter().zip(studio.bank).take(count);
    let missing = paths.filter(|(_, info)| info.channels == 0);
    let names = missing.map(|(path, _)| {
        let path = path.as_str();
        path.rsplit_once('/').map_or(path, |(_, file)| file)
    });
    let total = names.clone().count();
    let title = match total {
        0 => return None,
        1 => text(format_args!("1 sample is missing")),
        _ => text(format_args!("{total} samples are missing")),
    };
    // As many names as fit, and how many more there are.
    let mut line = Text::EMPTY;
    for (n, name) in names.enumerate() {
        if n > 0 && line.len + name.len() > MISSING_NAMES {
            let _ = write!(line, " and {} more", total - n);
            break;
        }
        let between = if n == 0 { "" } else { ", " };
        let _ = write!(line, "{between}{name}");
    }
    Some((title, line))
}

fn text(format: core::fmt::Arguments) -> Text {
    let mut new = Text::EMPTY;
    let _ = new.write_fmt(format);
    new
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Tracks,
    Inst,
    Seq,
    Launch,
    Scene,
    Song,
    Mixer,
    Fx,
    Proj,
}

const PAGES: usize = 9;

impl Page {
    fn of_button(button: usize) -> Option<Self> {
        use buttons::*;
        Some(match button {
            TRACKS => Self::Tracks,
            INST => Self::Inst,
            SEQ => Self::Seq,
            LAUNCH => Self::Launch,
            SCENE => Self::Scene,
            SONG => Self::Song,
            MIXER => Self::Mixer,
            FX => Self::Fx,
            PROJ => Self::Proj,
            _ => return None,
        })
    }
}

/// The tabs of Inst, by what they show. Which ones there are depends on the instrument.
const ENVELOPE_TAB: usize = 1;
const FILTER_TAB: usize = 2;
/// The tab of Inst that browses presets.
const PRESETS_TAB: usize = 3;
/// Chords, voices and the arpeggiator, for tracks of keys.
const PLAY_TAB: usize = 4;
/// The tab of Seq whose knobs glitch a note.
const GLITCH_TAB: usize = 1;
const AUTOMATION_TAB: usize = 2;
/// The words for a sound's mode.
const MODE_NAMES: [&str; 5] = ["One shot", "Gate", "Loop", "Stretch", "Repitch"];
/// The tabs of Inst for the modulation matrix and its sources.
const MOD_TAB: usize = 5;
const LFO_TAB: usize = 6;
/// The tabs of Proj after Song: the list of projects, the settings and the bento itself.
const PROJECTS_TAB: usize = 1;
const SETUP_TAB: usize = 2;
const BENTO_TAB: usize = 3;
/// The Mixer's tab for low, mid and high (#169).
const EQ_TAB: usize = 1;
/// The Mixer's tab for what the tracks send.
const SENDS_TAB: usize = 2;
/// The Mixer's tab for the reverb, the delay and the master.
const MASTER_TAB: usize = 3;
/// The tab of FX for the two sends. Its first is the chosen track's, its second the master's.
const FX_SENDS_TAB: usize = 2;

/// What the screens show that the project and the engine don't have yet. None of it
/// changes the sound, except mute and solo.
pub struct Extras {
    /// When each pad counts as down, which the program around the screens keeps.
    pub levels: [PadLevels; 16],
    /// What each pad reads now, and the most since the pad settings were opened.
    pub readings: [u16; 16],
    pub highest: [u16; 16],
    pub track_names: [Text; TRACKS],
    pub scene_names: [Text; SCENES],
    /// Loudness of the headphones, in percent.
    pub master: u8,
    /// And of Out 1 to 3.
    pub outputs: [u8; 3],
    pub brightness: u8,
    /// The root and scale that new projects start with, choices of [`scale::new_key`].
    pub new_root: u8,
    pub new_scale: u8,
    /// The metronome.
    pub click: click::Settings,
    /// What the groovebox opens with, see [`crate::system`].
    pub start: u8,
    /// Recording keeps notes where they were played, instead of on the grid.
    pub as_played: bool,
    /// Minutes until the screensaver, and until the screen is off (#158).
    pub saver_after: u8,
    /// Each note of a controller has its own channel to bend and press it (#159).
    pub mpe: bool,
    pub off_after: u8,
    /// The project that was last opened or saved, which the program around the screens keeps.
    pub last_project: Text,
    /// Brightness of the pads' lights, in percent.
    pub pad_lights: u8,
    /// The velocity curve of the pads, one of [`bento::CURVES`].
    pub curve: u8,
    /// Percent, where the program around the screens knows it.
    pub battery: Option<u8>,
    pub charging: bool,
    /// The battery's current, negative while it is being emptied.
    pub milliamps: Option<i32>,
    /// What is known of the battery, and what of it the card has (#39). The program around
    /// the screens keeps them.
    pub gauge: crate::gauge::Saved,
    pub gauge_written: crate::gauge::Saved,
    /// Free room on the SD card, in gigabytes.
    pub card_free: Option<u32>,
    pub monitor: monitor::Monitor,
}

pub use crate::chords::{ALL, SCALES, SCALE_ORDER};

/// Something only the program around the screens can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Open the project with this number in the list.
    Open(usize),
    /// Under its own name, or a new one if it has none.
    Save,
    SaveCopy,
    New,
    BackToStock,
    /// Delete the project of this place in the list from the card (#110).
    Delete(usize),
    /// Hand the card to the computer (#103).
    CardMode,
    /// The bento's own settings were changed: keep them.
    SaveSystem,
    Preset(PresetAsk),
    /// Read the names of the saved projects, for the list to choose from.
    Projects,
    /// Count the free room on the card, for [`Extras::card_free`].
    CardRoom,
    /// Take the last change of the project back, or bring it back again.
    Undo,
    Redo,
    /// Under the name that was typed, [`Ui::typed_name`]. If another project has it, say
    /// so with [`Ui::project_taken`].
    SaveAs,
    /// Under that name, over the project that has it.
    SaveOver,
    /// Save under [`Ui::typed_name`] and delete the project's old file.
    Rename,
    /// Bring back the unsaved work that was kept when the bento turned off.
    Recover,
    /// Don't, and forget it.
    ForgetRecovery,
    /// Keep the project as the template that new starts can open.
    SaveTemplate,
    /// Make the chosen track an instrument of this kind: a sampler or a granular one out of
    /// its chosen sound's sample, or a wavetable one with a new random sound.
    Make(u8),
    /// Back to the wavetable sound before the last random one.
    StepBack,
    /// The groovebox just started: open what it is set to open with.
    Start,
    /// A recording of what was played is finished: save it (#69).
    SaveTake,
    /// Write each track that plays as a WAV of its own (#70).
    ExportStems,
    /// A new project with a few tracks made up (#88). The bits are the parts of the idea
    /// before that stay: drums, bass, chords and lead. 0 makes all of it new.
    Idea(u8),
    /// The idea before the last one.
    IdeaBack,
    /// The next of them.
    NextStem,
}

/// What the preset browser wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetAsk {
    /// The browser came up: show the open folder.
    Show,
    /// Out of this folder.
    Up,
    /// Into the folder that is this entry.
    Into(usize),
    /// The folder with this number, of those next to the open one.
    Beside(usize),
    Highlight(usize),
    /// Keep the highlighted preset on the track.
    Load,
    /// Save the track's sound here.
    Save,
    /// Save over the preset of the same name.
    Replace,
    /// Save under another name.
    KeepBoth,
}

/// What the Proj button's page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    /// The tab itself.
    Project,
    /// The pads' levels, from the Setup tab.
    Pads,
    /// Choosing what to record of what is played.
    Resample,
    /// Choosing which parts of the idea stay.
    Idea,
    /// Asking about unsaved changes, before this.
    Ask(Request),
}

/// What a tap on the screen does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tap {
    /// Under a box that lies over the page.
    Nothing,
    /// The list of missing samples was read.
    Read,
    /// Open or close the page's menu.
    Menu,
    Tab(u8),
    /// The metronome on or off, on Song.
    Click,
    /// Have the knobs turn this row of Setup.
    SetupRow(u8),
    Track(u8),
    Mute(u8),
    Solo(u8),
    /// The master's effects, on the FX page.
    MasterEffects,
    /// Which of volume, pan, reverb and delay the Mixer's knobs turn.
    MixRow(u8),
    /// A level of the Mixer's Master tab: the reverb send, the delay send or the master.
    Level(u8),
    Slot(u8),
    /// A note under a multisample, by the pad that plays it.
    Note(u8),
    /// The sampler's waveform: the slice under the finger.
    Slices,
    /// The waveform closer, or further away.
    Zoom(bool),
    /// Cut it again: at hits, or evenly.
    Cut(bool),
    /// Make a new instrument of this kind out of what is there.
    Make(u8),
    /// Which model a resonator is.
    Model(u8),
    /// A switch of the kind of instrument, see [`crate::instrument`].
    Switch(u8),
    /// The wavetable sound before the last random one.
    StepBack,
    Chords,
    Arp,
    Hold,
    /// Poly, mono or legato for the track.
    Voicing(u8),
    /// The kind of filter, as in a sound.
    Filter(u8),
    LoadFolder,
    Mode,
    LoadSample,
    /// Choose one of a wavetable's two tables from the card.
    LoadTable(u8),
    Preset(u8),
    Grid,
    Ruler,
    /// The name of the row of this note.
    Row(u8),
    Cell {
        track: u8,
        pattern: u8,
    },
    Scene(u8),
    /// Whether the chosen scene brings back this part of its mix.
    Keep(u8),
    SaveScene,
    OverwriteScene,
    RenameScene,
    RenameTrack,
    /// The chosen pattern's recorded bends and pressure go.
    ClearMoves,
    /// Every note of the pattern, from Seq's menu.
    ClearNotes,
    /// What a key's pressure, or its slide, changes on the chosen track.
    Touch(bool),
    LaneRow(u8),
    Part(u8),
    AddPart,
    DuplicatePart,
    PartLeft,
    PartRight,
    RemovePart,
    Insert(u8),
    ChangeEffect(u8),
    /// Peaks, and what is tapped of the two sends.
    Send(SendTap),
    ToggleEffect(u8),
    PingPong(u8),
    /// What a compressor listens to: the next track, or the next sound of a kit.
    SideTrack(u8),
    SideSound(u8),
    /// The page for recording what is played, what and how long there, and go.
    Resample,
    ResampleFrom,
    ResampleLength,
    Record,
    Stems,
    /// Keep what the Fault knob did.
    KeepFaults,
    /// Make up a new groove (#88).
    Idea,
    /// Keep this part of the idea, or draw it again.
    KeepPart(u8),
    /// What the box about ideas offers.
    NewIdea,
    LastIdea,
    Project(u8),
    ShowPads,
    ResetMonitor,
    PickPad(u8),
    ResetPads,
    Load,
    Save,
    SaveCopy,
    New,
    Rename,
    /// Back to the project.
    Done,
    SaveFirst,
    SaveTemplate,
    /// The answers to the offer of unsaved work.
    Recover,
    ForgetRecovery,
    Discard,
    Card,
    Delete,
    Answer(bool),
    Folder(u8),
    /// The keys of the keyboard.
    Key(u8),
    KeySpace,
    KeyShift,
    KeyBack,
    KeyClear,
    KeyCancel,
    KeyDone,
    /// The answers about a name that another project has.
    ReplaceProject,
    OtherName,
    /// Close the preset browser's question and save nothing.
    CancelSave,
    /// The piano roll's Select button, and what is done with the chosen notes.
    Select,
    Notes(select::NoteAction),
    CopyPattern,
    PastePattern,
    /// Start or end recording a jam into the song.
    Jam,
    /// Split the pads between two tracks, or end that.
    Split,
    /// Ask for a fill, or end it.
    Fill,
    /// A row of the modulation matrix.
    Source(u8),
    /// A lane, to draw on.
    Lane(u8),
    ClearLane(u8),
    /// What a menu asks before doing it.
    Question(Question),
    /// The answer: the number of the button in the question.
    Choose(u8),
    Dismiss,
    Entry(u16),
    Ask(PresetAsk),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Pad {
    down: bool,
    /// The track and key it is sounding.
    sounding: Option<(u8, u8)>,
    /// The note it recorded: pattern, start, and the tick at which it went down.
    recorded: Option<(usize, u16, u32)>,
    /// Where it is remembered among what was played, [`played::Played`].
    noted: Option<u16>,
}

impl Pad {
    const UP: Self = Self {
        down: false,
        sounding: None,
        recorded: None,
        noted: None,
    };
}

const AREAS: usize = 128;
const PROJECTS: usize = 16;
/// A bar in ticks.
/// Holding a page button this long shows the page only until it is let go.
const HOLD_MS: u32 = 400;
/// The most of a gap between two frames that counts towards a hold. In a longer one the
/// program was busy, and a button let go meanwhile was not seen.
const STALL_MS: u32 = 100;
const STOCK_HOLD_MS: u32 = 3_000;
const MESSAGE_MS: u32 = 2_500;
/// The knob drawer stays this long after the last turn.
const DRAWER_MS: u32 = 2_000;
const SPLASH_MS: u32 = 2_000;

/// The buttons of the Output question, and what each sets.
const OUTPUT_CHOICES: [(&str, u8); 4] = [
    ("Main", MAIN),
    ("Out 1", OUT_1),
    ("Out 2", OUT_2),
    ("Out 3", OUT_3),
];

/// What is tapped of the two sends, and Peaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendTap {
    /// To the two sends on FX.
    Page,
    /// The list of types for the reverb's or the delay's.
    ReverbType,
    DelayType,
    /// Holding what rings in the Cloud.
    Freeze,
    /// The delay's ping-pong, and whether its time is a note value.
    PingPong,
    Unit,
    /// Limit or Clip.
    Peaks,
}

/// What a menu asks before doing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// How many bars of what was just played to keep as a pattern.
    Keep,
    /// Onto the piano roll's grid.
    Quantize,
    /// Loosen timing and velocity.
    Humanize,
    /// Which way round the pattern goes.
    Direction,
    /// How hard the chosen track holds on to its voices.
    Priority,
    /// Which outputs the chosen track goes to.
    Output,
    /// Whether a copied pattern replaces one that has notes.
    ReplacePattern,
    /// What the lane of Seq changes.
    Target,
    /// The kind of a new instrument, which takes the place of the track's.
    NewKind,
    /// The effect of the chosen insert.
    Effect,
    /// What the track, or the master, does during a fill.
    FillEffect,
    /// The type of the reverb send, and of the delay send.
    ReverbType,
    DelayType,
}

pub struct Ui {
    /// The keyboard, while a name is typed, and the name it gave last.
    naming: Option<keyboard::Naming>,
    typed: Text,
    /// The typed name is another project's.
    name_taken: bool,
    /// What follows the save that waits for a name.
    waiting: Option<Request>,
    /// The name of the project whose unsaved work is offered back.
    recovery: Option<Text>,
    page: Page,
    /// The tab of each page.
    tabs: [u8; PAGES],
    track: usize,
    /// The sound of each track that the screens work on.
    chosen: [u8; TRACKS],
    /// Octaves up or down for the pads of a track of keys.
    octave: [i8; TRACKS],
    /// What the piano roll of each track shows.
    roll: [roll::Roll; TRACKS],
    /// What its notes snap to.
    grid: u8,
    /// The row of the piano roll last used, for each track.
    row_key: [u8; TRACKS],
    /// The tick that the playhead of the notes is drawn at.
    shown_tick: Option<u32>,
    scene: usize,
    /// The scene whose patterns haven't all started yet.
    coming: Option<usize>,
    /// The part of the song that the mix was last set for.
    song_part: Option<usize>,
    /// When the Scene button went down, and whether a pad was hit since.
    /// The bar Play starts at.
    playhead: u32,
    part: usize,
    project_at: usize,
    /// The list of projects is on the screen, so its names have been asked for.
    projects_shown: bool,
    bento_shown: bool,
    /// The row of Setup that the knobs turn.
    setup_row: u8,
    insert: usize,
    recording: bool,
    /// The selected note, which the knobs change.
    note: Option<(u16, u8)>,
    velocity: u8,
    chance: u8,
    /// Which times round, as velocity and chance: of the selected note and of new ones.
    when: u8,
    /// The row of the modulation matrix that the knobs turn.
    mod_row: u8,
    /// The knob that is being recorded into a lane.
    moving: Option<modulate::Moving>,
    /// The lane a finger is drawing on, and the point it was at last.
    pencil: Option<(usize, Option<u16>)>,
    /// The fader or knob of the Mixer that a finger is on.
    fader: Option<input::Fader>,
    /// The lane that Seq's Automation tab shows, from 1: the two lanes, then the velocities.
    lane_row: u8,
    /// The last tap on a note: when, and which.
    last_tap: Option<(u32, u16, u8)>,
    /// Tracks muted and soloed by hand, one bit each.
    muted: u8,
    soloed: u8,
    pads: [Pad; 16],
    /// The keys of a MIDI keyboard.
    keys: midi::Keys,
    mpe: mpe::Mpe,
    sync: midi::Sync,
    selection: select::Selection,
    buttons_down: u16,
    /// Rec is held, and whether Left or Right was pressed meanwhile: if not, letting go of
    /// it starts or stops recording.
    rec_held: Option<bool>,
    /// What [`Ui::follow_history`] goes by.
    hands: history::Hands,
    /// A page button being held: the button, the page before it, and for how long.
    held: Option<(usize, Page, u32)>,
    held_used: bool,
    stock_since: Option<u32>,
    /// What is only done after a yes: back to stock, or the dev mode.
    asking: Option<Request>,
    /// A menu asked this, and it isn't answered yet.
    question: Option<Question>,
    menu_open: bool,
    drawer_until: u32,
    /// The knob turned last.
    drawer_knob: usize,
    splash_until: u32,
    /// What is being loaded at the start. The splash stays until it is.
    loading: Option<Text>,
    press: Option<roll::Press>,
    navigate: navigate::Navigate,
    /// What the Mixer's knobs turn: volume, pan, reverb or delay.
    mix_row: u8,
    /// The pad whose levels the knobs set.
    pad_at: usize,
    /// Settings of the bento that were changed and not kept yet.
    system_changed: bool,
    /// When a volume was last turned, if it isn't on the card yet.
    volumes_turned: Option<u32>,
    /// What the pads played since the sequencer started.
    played: played::Played,
    /// A live jam being recorded into the song.
    jam: jam::Jam,
    /// The pads split between two tracks.
    split: split::Split,
    /// What a recording of the output is of, [`crate::resample::MIX`] or a track, and how
    /// long, a place in [`crate::resample::LENGTHS`].
    take_source: u8,
    take_length: usize,
    view: View,
    /// What to do after the request that is waiting.
    then: Option<Request>,
    browser: Browser,
    /// The shape of the sound that the Sound page shows.
    wave: wave::Peaks,
    zoom: zoom::Zoom,
    /// What fingers on the waveform hold.
    grab: Option<zoom::Grab>,
    /// The open project, and whether it differs from the saved one.
    project_name: Text,
    changed: bool,
    /// The project is a random idea that nothing was done to since it was made.
    idea: bool,
    /// The project began as a random idea, so parts of it can be kept for the next one,
    /// which of them as bits, and whether there is an idea before it to go back to.
    from_idea: bool,
    keep: u8,
    idea_back: bool,
    /// What the meters on the Tracks page show, falling slowly.
    message: Text,
    message_until: u32,
    /// Samples of the opened project that didn't load: how many, and which. Shown until
    /// it is tapped away.
    missing: Option<(Text, Text)>,
    now: u32,
    /// When the bento was last touched.
    used_at: u32,
    projects: [Text; PROJECTS],
    project_count: usize,
    request: Option<Request>,
    areas: [(Rect, Tap); AREAS],
    area_count: usize,
    pub extras: Extras,
}

/// Write these fields where they are to be. Leaving one out, or one too many, doesn't
/// compile: the same list also has to make a whole struct, though that is never done.
macro_rules! write_fields {
    ($at:ident: $kind:ident, apart: [$($apart:ident),*], $($field:ident: $value:expr,)*) => {
        let _every_field = |$($apart,)* $($field),*| $kind { $($apart,)* $($field),* };
        $(addr_of_mut!((*$at).$field).write($value);)*
    };
}

mod effect;
mod fill;
mod glitched;
mod history;
// After the macro above, which it uses.
mod select;
pub use select::NoteAction;

/// All but the extras, as the screens start out.
///
/// # Safety
///
/// `at` must be writable.
unsafe fn write_own(at: *mut Ui) {
    write_fields! {
        at: Ui,
        apart: [extras, selection],
        page: Page::Tracks,
        tabs: [0; PAGES],
        track: 0,
        chosen: [0; TRACKS],
        octave: [0; TRACKS],
        roll: [roll::Roll::NEW; TRACKS],
        grid: 2,
        row_key: [60; TRACKS],
        shown_tick: None,
        scene: 0,
        coming: None,
        song_part: None,
        playhead: 0,
        part: 0,
        project_at: 0,
        projects_shown: false,
        bento_shown: false,
        setup_row: 0,
        insert: 0,
        recording: false,
        note: None,
        velocity: 100,
        chance: 100,
        when: 0,
        mod_row: 0,
        moving: None,
        pencil: None,
        fader: None,
        lane_row: 1,
        last_tap: None,
        muted: 0,
        soloed: 0,
        pads: [Pad::UP; 16],
        keys: midi::Keys::NONE,
        mpe: mpe::Mpe::NEW,
        sync: midi::Sync::NONE,
        buttons_down: 0,
        rec_held: None,
        hands: history::Hands::NONE,
        held: None,
        held_used: false,
        stock_since: None,
        asking: None,
        question: None,
        naming: None,
        typed: Text::EMPTY,
        name_taken: false,
        waiting: None,
        recovery: None,
        menu_open: false,
        drawer_until: 0,
        drawer_knob: 0,
        splash_until: 0,
        loading: None,
        press: None,
        navigate: navigate::Navigate::NONE,
        mix_row: 0,
        pad_at: 0,
        system_changed: false,
            volumes_turned: None,
        played: played::Played::NONE,
        jam: jam::Jam::NONE,
        split: split::Split::NONE,
        take_source: resample::MIX,
        take_length: 0,
        view: View::Project,
        then: None,
        browser: Browser::EMPTY,
        wave: wave::Peaks::NONE,
        zoom: zoom::Zoom::NONE,
        grab: None,
        project_name: Text::EMPTY,
        changed: false,
        idea: false,
        from_idea: false,
        keep: 0,
        idea_back: false,
        message: Text::EMPTY,
        message_until: 0,
        missing: None,
        now: 0,
        used_at: 0,
        projects: [Text::EMPTY; PROJECTS],
        project_count: 0,
        request: None,
        areas: [(Rect::new(0, 0, 0, 0), Tap::Grid); AREAS],
        area_count: 0,
    }
}

impl Extras {
    /// Where recording puts a note.
    pub(crate) fn timing(&self) -> Timing {
        if self.as_played {
            Timing::Played
        } else {
            Timing::Grid
        }
    }
}

/// # Safety
///
/// `at` must be writable.
unsafe fn write_extras(at: *mut Extras) {
    write_fields! {
        at: Extras,
        apart: [],
        track_names: [Text::EMPTY; TRACKS],
        scene_names: [Text::EMPTY; SCENES],
        master: 100,
        outputs: [100; 3],
        brightness: 50,
        new_root: 0,
        new_scale: 0,
        click: click::Settings::DEFAULT,
        start: START_LAST,
        as_played: false,
        saver_after: saver::SAVER_AFTER,
        mpe: false,
        off_after: saver::OFF_AFTER,
        last_project: Text::EMPTY,
        pad_lights: 60,
        curve: bento::MEDIUM,
        levels: [PadLevels::DEFAULT; 16],
        readings: [0; 16],
        highest: [0; 16],
        battery: None,
        charging: false,
        milliamps: None,
        gauge: crate::gauge::Saved::NONE,
        gauge_written: crate::gauge::Saved::NONE,
        card_free: None,
        monitor: monitor::Monitor::default(),
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    /// Take back what drawing left in a copy of this: where taps go, and the shape of the
    /// sound that was looked at. For a device that draws from a copy.
    pub fn take_drawn(&mut self, copy: &Self) {
        self.areas = copy.areas;
        self.area_count = copy.area_count;
        self.wave = copy.wave;
    }

    pub fn new() -> Self {
        let mut place = MaybeUninit::uninit();
        Self::new_in(&mut place);
        // Safe: just built.
        unsafe { place.assume_init() }
    }

    /// The same as [`Ui::new`], built where it is to stay.
    pub fn new_in(place: &mut MaybeUninit<Self>) -> &mut Self {
        // Field by field: it is too big for the stack, and a copy of it kept ready in the
        // program took 20 KB of it.
        let at = place.as_mut_ptr();
        // Safe: `write_extras` and `write_own` write every field, which the compiler checks
        // there.
        let new = unsafe {
            write_own(at);
            write_extras(addr_of_mut!((*at).extras));
            select::write_new(addr_of_mut!((*at).selection));
            place.assume_init_mut()
        };
        new.name_things();
        new
    }

    fn name_things(&mut self) {
        for (n, name) in self.extras.track_names.iter_mut().enumerate() {
            *name = text(format_args!("Track {}", n + 1));
        }
        for (n, name) in self.extras.scene_names.iter_mut().enumerate() {
            *name = text(format_args!("Scene {}", n + 1));
        }
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// What the page's tab shows: 0 for the first one, 3 presets, 4 chords and arpeggiator.
    pub fn tab_shown(&self, project: &Project) -> usize {
        self.shown_tab(project)
    }

    /// The track and key that a pad is sounding.
    pub fn sounding(&self, pad: usize) -> Option<(usize, u8)> {
        let (track, key) = self.pads[pad].sounding?;
        Some((usize::from(track), key))
    }

    /// The open project's name, empty if it was never saved.
    pub fn project_name(&self) -> &str {
        self.project_name.as_str()
    }

    /// The name of the project with this number in the list.
    pub fn project_at(&self, number: usize) -> Option<&str> {
        let name = self.projects.get(..self.project_count)?.get(number)?;
        Some(name.as_str())
    }

    pub fn track(&self) -> usize {
        self.track
    }

    /// Show this page for this track, for a program that has its own controls.
    pub fn look_at(&mut self, page: Page, track: usize) {
        (self.page, self.track) = (page, track.min(TRACKS - 1));
    }

    /// Show the name and version for a moment, or until something is touched. They may have
    /// been on the screen `since` before the groovebox opened.
    pub fn splash(&mut self, since: u32) {
        self.splash_until = since + SPLASH_MS;
    }

    /// Show the splash with the name of what the groovebox opens with, until `loaded`.
    pub fn loading(&mut self, what: &str) {
        self.loading = Some(text(format_args!("Loading {what}")));
    }

    /// Show the splash with this under it, while the bento turns off or restarts. It stays
    /// until `loaded` or `give_up`.
    pub fn leaving(&mut self, doing: &str) {
        self.loading = Some(text(format_args!("{doing}")));
    }

    pub fn loaded(&mut self) {
        (self.loading, self.splash_until) = (None, 0);
    }

    /// Is what the knobs do on the screen, over the page?
    pub fn drawer_open(&self) -> bool {
        self.now < self.drawer_until
    }

    /// The open project's name, empty if it was never saved.
    pub fn set_project(&mut self, name: &str, changed: bool) {
        self.project_name = text(format_args!("{name}"));
        self.changed = changed;
    }

    /// The project is a random idea as it was made: another may take its place without
    /// asking.
    pub fn set_idea(&mut self, untouched: bool) {
        self.idea = untouched;
    }

    /// An idea was made, after [`Ui::opened`]. `back`: there is one before it.
    pub fn idea_made(&mut self, back: bool) {
        (self.from_idea, self.idea_back) = (true, back);
    }

    /// Did the open project begin as a random idea?
    pub fn from_idea(&self) -> bool {
        self.from_idea
    }

    /// Have the program around the screens open what it is set to start with.
    pub fn start_up(&mut self) {
        self.request = Some(Request::Start);
    }

    /// Ask whether to bring back the unsaved work of the project of this name. The
    /// question stays until it is answered, so that nothing else replaces what was kept.
    pub fn offer_recovery(&mut self, name: &str) {
        self.recovery = Some(text(format_args!("{name}")));
    }

    /// Show a message for a moment.
    pub fn say(&mut self, message: &str) {
        self.message = text(format_args!("{message}"));
        self.message_until = self.now + MESSAGE_MS;
    }

    /// What a pad reads, whether or not that counts as a hit.
    pub fn pad_reading(&mut self, pad: usize, push: u16) {
        self.extras.readings[pad] = push;
        self.extras.highest[pad] = self.extras.highest[pad].max(push);
    }

    /// Call often, with the time in milliseconds.
    pub fn frame(&mut self, now: u32) {
        if let Some(held) = &mut self.held {
            held.2 = held
                .2
                .saturating_add(now.wrapping_sub(self.now).min(STALL_MS));
        }
        // The first time round, it has only just been opened.
        if self.now == 0 {
            self.used_at = now;
        }
        self.now = now;
        if now >= self.message_until {
            self.message = Text::EMPTY;
        }
        if self
            .stock_since
            .is_some_and(|since| now.wrapping_sub(since) >= STOCK_HOLD_MS)
        {
            self.stock_since = None;
            self.request = Some(Request::BackToStock);
        }
        // Kept on leaving the settings, not at every turn of a knob.
        let system = self.page == Page::Proj && self.tab() == SETUP_TAB;
        let there = system && matches!(self.view, View::Project | View::Pads);
        if self.system_changed && !there && self.request.is_none() {
            (self.system_changed, self.request) = (false, Some(Request::SaveSystem));
        }
    }

    /// Have the bento's settings saved, as after changing one.
    pub fn keep_settings(&mut self) {
        self.system_changed = true;
    }

    /// Whether a setting of the bento waits to be saved.
    pub fn settings_wait(&self) -> bool {
        self.system_changed
    }

    /// Whether volumes wait to be saved and have been left alone for this long.
    pub fn volumes_wait(&self, for_ms: u32) -> bool {
        self.volumes_turned
            .is_some_and(|at| self.now.wrapping_sub(at) >= for_ms)
    }

    pub fn settings_saved(&mut self) {
        (self.volumes_turned, self.system_changed) = (None, false);
    }

    pub fn take_request(&mut self) -> Option<Request> {
        if self.request.is_none() && self.presets_came_up() {
            return Some(Request::Preset(PresetAsk::Show));
        }
        if self.request.is_none() && self.projects_came_up() {
            return Some(Request::Projects);
        }
        if self.request.is_none() && self.bento_came_up() {
            return Some(Request::CardRoom);
        }
        let request = self.request.take();
        if request.is_some() {
            self.request = self.then.take();
        }
        request
    }

    /// Each time the list of projects comes up, it is asked for. The groovebox only reads the
    /// card again if it may have changed (#191).
    fn projects_came_up(&mut self) -> bool {
        let shown = self.page == Page::Proj && self.tab() == PROJECTS_TAB;
        let came_up = shown && !self.projects_shown;
        self.projects_shown = shown;
        came_up
    }

    /// Each time the Bento tab comes up, the card's free room is counted again.
    fn bento_came_up(&mut self) -> bool {
        let shown = self.page == Page::Proj && self.tab() == BENTO_TAB;
        let came_up = shown && !self.bento_shown;
        self.bento_shown = shown;
        came_up
    }

    /// The last request didn't work: don't go on to what was to follow it.
    pub fn give_up(&mut self) {
        self.request = None;
        self.then = None;
        self.loading = None;
        self.stop_naming();
    }

    /// The names of the saved projects.
    pub fn set_projects<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        self.project_count = 0;
        for (to, name) in self.projects.iter_mut().zip(names) {
            *to = text(format_args!("{name}"));
            self.project_count += 1;
        }
        self.project_at = self.project_at.min(self.project_count.saturating_sub(1));
    }

    /// Another project was opened: forget what belonged to the old one.
    pub fn opened(&mut self, studio: &mut Studio) {
        (self.scene, self.part, self.note) = (0, 0, None);
        (self.roll, self.last_tap) = ([roll::Roll::NEW; TRACKS], None);
        self.playhead = 0;
        self.from_idea = false;
        self.played.clear();
        self.jam = jam::Jam::NONE;
        self.split = split::Split::NONE;
        (self.muted, self.soloed) = (0, 0);
        (self.coming, self.song_part) = (None, None);
        self.chosen = Default::default();
        self.missing = which_are_missing(studio);
        for (number, track) in studio.project.tracks.iter().enumerate() {
            self.muted |= u8::from(track.mute != 0) << number;
        }
        self.soloed = studio.project.solo;
        self.apply_mutes(studio.project);
    }

    /// The number of the chosen track's chosen sound.
    pub fn chosen_sound(&self) -> usize {
        self.chosen[self.track].into()
    }

    /// A track got other sounds: the first of them is the chosen one.
    pub fn new_sounds(&mut self, track: usize) {
        self.chosen[track] = 0;
    }

    /// The project's file, with the mutes made by hand and, apart from them, the solo.
    pub fn write_project(&self, project: &mut Project, out: &mut impl Write) -> core::fmt::Result {
        self.write_kept(project, None, out)
    }

    /// The same for the recovery file, which remembers the name it was open under.
    pub fn write_kept(
        &self,
        project: &mut Project,
        name: Option<&str>,
        out: &mut impl Write,
    ) -> core::fmt::Result {
        for (number, track) in project.tracks.iter_mut().enumerate() {
            track.mute = self.muted >> number & 1;
        }
        let before = core::mem::replace(&mut project.solo, self.soloed);
        let written = project_file::write_kept(project, name, out);
        project.solo = before;
        self.apply_mutes(project);
        written
    }

    /// Put mute and solo into the project, which is what the engine listens to.
    pub fn apply_mutes(&self, project: &mut Project) {
        for (number, track) in project.tracks.iter_mut().enumerate() {
            let bit = 1 << number;
            let silent = self.muted & bit != 0 || (self.soloed != 0 && self.soloed & bit == 0);
            track.mute = u8::from(silent);
        }
    }

    /// What a track is called on the screens: the preset on it, or else its own name.
    fn track_name(&self, project: &Project, number: usize) -> Text {
        let typed = project.track_names[number].as_str();
        let preset = preset_name(project.tracks[number].preset.as_str());
        match (typed, preset) {
            ("", "") => self.extras.track_names[number],
            ("", name) | (name, _) => text(format_args!("{name}")),
        }
    }

    /// What a scene is called: its typed name, or else its own.
    fn scene_name(&self, project: &Project, number: usize) -> Text {
        match project.scene_names[number].as_str() {
            "" => self.extras.scene_names[number],
            typed => text(format_args!("{typed}")),
        }
    }

    /// The tab that the page shows.
    /// Does Seq show a lane in place of the notes (#145)?
    fn on_lanes(&self) -> bool {
        self.page == Page::Seq && self.tab() == AUTOMATION_TAB
    }

    fn tab(&self) -> usize {
        usize::from(self.tabs[self.page as usize])
    }

    /// The piano roll's chosen row: the chosen sound of a kit, or the row last used.
    fn row_note(&self, project: &Project) -> u8 {
        if pads(project.tracks[self.track].kind) > 0 {
            FIRST_PAD + self.chosen[self.track]
        } else {
            self.row_key[self.track]
        }
    }

    /// The note a pad plays on the chosen track.
    fn key(&self, project: &Project, pad: usize) -> u8 {
        if pads(project.tracks[self.track].kind) > 0 {
            // A sampler can have more slices than there are pads: those around the chosen.
            FIRST_PAD + self.chosen[self.track] / PADS as u8 * PADS as u8 + pad as u8
        } else {
            // Low notes are on the bottom row.
            scale::pad_key(project, (pad + 8) % 16, self.octave[self.track])
        }
    }
}
