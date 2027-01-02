//! What the eight knobs change on each page, and how their values are shown.

use super::pages::seq::length_words;
use super::roll;
use super::scenes::{set_with, with_at, WITHS};
use super::*;
use crate::chords::*;
use crate::effects::{self, Time};
use crate::engine::SampleInfo;
use crate::instrument::*;
use crate::system::{self, PadLevels};
use crate::system::{START_EMPTY, START_TEMPLATE};
use crate::transition::LENGTHS;
use crate::{granular, rings, slices, stretch, wavetable, when};

/// One thing a knob can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Nothing,
    TrackVolume(u8),
    TrackPan(u8),
    TrackSend(u8),
    /// The six of a note's glitch.
    Strikes,
    Spacing,
    Fade,
    Into,
    Backwards,
    Drop,
    /// What the chosen source of the matrix gives this destination.
    Amount(u8),
    LfoShape(u8),
    LfoRate(u8),
    LfoRestart(u8),
    ModAttack,
    ModDecay,
    /// How long a stretched loop is.
    Beats,
    Start,
    End,
    Pitch,
    Fine,
    Gain,
    SoundPan,
    /// Sounds of a kit with the same number cut each other off.
    Choke,
    /// How much of a loop is blended into what leads up to it.
    LoopFade,
    /// The note a zone's sample was made at, and the lowest and highest it plays.
    ZoneRoot,
    ZoneLow,
    ZoneHigh,
    Attack,
    Decay,
    Sustain,
    Release,
    FilterKind,
    Cutoff,
    Resonance,
    Velocity,
    Length,
    Chance,
    Swing,
    /// The piano roll's: where it is, how close, and what notes snap to.
    ScrollTime,
    ScrollPitch,
    ZoomTime,
    ZoomPitch,
    Grid,
    Position,
    Repeats,
    LoopFrom,
    LoopTo,
    Effect(u8),
    Tempo,
    Master,
    /// Out 1 to 3, from 0.
    Output(u8),
    Playhead,
    Brightness,
    /// Where the chosen pad goes down, and where it is let go.
    PadPress,
    PadRelease,
    TrackDelay(u8),
    TrackFault(u8),
    /// A strip of the Mixer's EQ, the master being the last, and low, mid or high.
    Band(u8, u8),
    /// What the two sends come back as: reverb, then delay.
    Return(u8),
    /// How much of the Cloud's tail comes back an octave up.
    Shimmer,
    /// The tape delay's own two.
    Flutter,
    DelayTone,
    Root,
    Scale,
    PadLights,
    Curve,
    NewRoot,
    NewScale,
    SceneWhen,
    SceneWith,
    /// Over how long it is heard.
    SceneOver,
    /// Number in [`KEPT`].
    SceneKeeps(u8),
    /// Which project to load.
    Choice,
    /// Which folder of presets, and what in it.
    Folder,
    InFolder,
    ChordType,
    Inversion,
    Strum,
    /// The time the pitch takes from note to note on a track of keys.
    Glide,
    ArpMode,
    ArpRate,
    ArpOctaves,
    ArpGate,
    /// A setting of the kind of instrument, see [`crate::instrument`].
    Own(u8),
    /// Of a wavetable track.
    Detune,
    Octave,
    LoopStart,
    LoopEnd,
    /// The metronome: off or how loud, the bars counted before recording, and the output.
    ClickLevel,
    CountIn,
    ClickOut,
    Saver,
    ScreenOff,
    Mpe,
    NotesLand,
    StartWith,
}

/// What a knob's box says: its name, its value, and how full its bar is in percent.
pub(super) struct Shown {
    pub name: Text,
    pub value: Text,
    pub amount: u8,
}

const FILTERS: [&str; 4] = ["Off", "Low pass", "High pass", "Band pass"];

/// A volume or loudness in percent, as decibels.
fn decibels(percent: u8) -> Text {
    if percent == 0 {
        return text(format_args!("off"));
    }
    let value = libm::roundf(20.0 * libm::log10f(f32::from(percent) / 100.0)) as i32;
    text(format_args!("{value} dB"))
}

fn pan(value: i8) -> Text {
    match value {
        0 => text(format_args!("Center")),
        1.. => text(format_args!("R {value}")),
        _ => text(format_args!("L {}", -i16::from(value))),
    }
}

/// The furthest that the second oscillator is tuned away from the first, in cents.
const DETUNE: i32 = 2450;
/// A sound is never trimmed or looped shorter than this many moments, unless its sample is.
const SHORTEST: i32 = 960;

/// How many choke groups a knob goes through. Presets may have more.
const CHOKE_GROUPS: i32 = 8;

/// The longest glide, in milliseconds.
const GLIDE_MAX: u16 = 2000;

/// `value` turned by `steps` of `by`, kept between `low` and `high`.
pub(super) fn turned(value: i32, steps: i32, by: i32, low: i32, high: i32) -> i32 {
    (value + steps * by).clamp(low, high)
}

/// Times get coarser as they get longer.
pub(super) fn longer(ms: u16, steps: i32) -> u16 {
    (0..steps.unsigned_abs()).fold(ms, |ms, _| {
        let by = (ms / 12).max(1);
        if steps > 0 {
            ms.saturating_add(by).min(10_000)
        } else {
            ms.saturating_sub(by)
        }
    })
}

pub(super) fn time_amount(ms: u16) -> u8 {
    (libm::sqrtf(f32::from(ms) / 10_000.0) * 100.0) as u8
}

impl Ui {
    /// For a knob that is about the loop, while the chosen sound has one.
    fn if_it_loops(&self, project: &Project, looped: Setting, otherwise: Setting) -> Setting {
        let slot = &project.tracks[self.track].slots[self.chosen_sound()];
        if slot.mode >= STRETCH && looped == Setting::LoopFade {
            // How long it is matters more there.
            Setting::Beats
        } else if slot.mode >= LOOP {
            looped
        } else {
            otherwise
        }
    }

    /// The settings of the current page, from left to right.
    pub(super) fn settings(&self, project: &Project) -> [Setting; 8] {
        use Setting::*;
        let row = |of: &[Setting]| core::array::from_fn(|n| of.get(n).copied().unwrap_or(Nothing));
        let tracks = |of: fn(u8) -> Setting| core::array::from_fn(|n| of(n as u8));
        match (self.page, self.shown_tab(project)) {
            (Page::Tracks, _) => row(&[
                Master,
                Output(0),
                Output(1),
                Output(2),
                Nothing,
                Nothing,
                Tempo,
                Playhead,
            ]),
            (Page::Launch, _) => row(&[]),
            (Page::Scene, _) => row(&[
                SceneWhen,
                SceneWith,
                SceneOver,
                SceneKeeps(0),
                SceneKeeps(1),
                SceneKeeps(2),
            ]),
            (Page::Mixer, tab @ (0 | SENDS_TAB)) => tracks(match self.shown_row(tab) {
                0 => TrackVolume,
                1 => TrackPan,
                2 => TrackSend,
                3 => TrackDelay,
                _ => TrackFault,
            }),
            (Page::Mixer, EQ_TAB) => {
                let band = self.shown_row(EQ_TAB) - 5;
                core::array::from_fn(|n| Band(n as u8, band))
            }
            (Page::Mixer, _) => row(&[
                Return(0),
                Nothing,
                Nothing,
                Return(3),
                Nothing,
                Nothing,
                Master,
            ]),
            (Page::Inst, 0) => self.sample_settings(project),
            (Page::Inst, ENVELOPE_TAB) => row(&[Attack, Decay, Sustain, Release]),
            (Page::Inst, FILTER_TAB) => row(&[FilterKind, Cutoff, Resonance]),
            (Page::Inst, PLAY_TAB) => self.play_settings(),
            (Page::Inst, MOD_TAB) => core::array::from_fn(|to| Amount(to as u8)),
            (Page::Inst, LFO_TAB) => [
                LfoShape(0),
                LfoRate(0),
                LfoRestart(0),
                LfoShape(1),
                LfoRate(1),
                LfoRestart(1),
                ModAttack,
                ModDecay,
            ],
            (Page::Inst, _) => row(&[Folder, InFolder]),
            (Page::Seq, GLITCH_TAB) => [
                ScrollTime,
                ScrollPitch,
                Strikes,
                Spacing,
                Fade,
                Into,
                Backwards,
                Drop,
            ],
            (Page::Seq, _) => [
                ScrollTime,
                ScrollPitch,
                ZoomTime,
                ZoomPitch,
                Velocity,
                Length,
                Chance,
                Grid,
            ],
            (Page::Song, _) => row(&[Position, Repeats, LoopFrom, LoopTo]),
            (Page::Fx, FX_SENDS_TAB) => send_settings(&project.sends),
            (Page::Fx, _) => row(&[Effect(0), Effect(1), Effect(2), Effect(3)]),
            (Page::Proj, _) => self.project_settings(),
        }
    }

    /// What the knobs change on the first tab of the Sound page.
    fn sample_settings(&self, project: &Project) -> [Setting; 8] {
        use Setting::*;
        match self.look(project, self.track) {
            Look::Kit => [
                Start,
                End,
                Pitch,
                Fine,
                Gain,
                SoundPan,
                Choke,
                self.if_it_loops(project, LoopFade, Nothing),
            ],
            // Its resonance is on the Filter tab too.
            Look::Multisample => [
                Pitch,
                Fine,
                Gain,
                SoundPan,
                ZoneRoot,
                ZoneLow,
                ZoneHigh,
                // Envelope and filter have tabs of their own.
                self.if_it_loops(project, LoopFade, Nothing),
            ],
            Look::Sampler => [
                Start,
                End,
                Pitch,
                Gain,
                self.if_it_loops(project, LoopFade, SoundPan),
                Own(SLICE_COUNT as u8),
                LoopStart,
                LoopEnd,
            ],
            Look::Granular => [
                Own(POSITION as u8),
                Own(GRAIN_SIZE as u8),
                Own(DENSITY as u8),
                Own(WINDOW as u8),
                Own(JITTER as u8),
                Pitch,
                Own(GRAIN_SPREAD as u8),
                Gain,
            ],
            Look::Rings => [
                Own(MODEL as u8),
                Own(STRUCTURE as u8),
                Own(BRIGHTNESS as u8),
                Own(DAMPING as u8),
                Own(POSITION_OF_STRIKE as u8),
                Pitch,
                Gain,
                SoundPan,
            ],
            Look::Wavetable => [
                Own(FIRST_WAVE as u8),
                Own(SECOND_WAVE as u8),
                Own(MOVE as u8),
                Own(SPEED as u8),
                Own(MIX as u8),
                Detune,
                Octave,
                Own(WAVE_SPREAD as u8),
            ],
        }
    }

    /// Chords in the left three columns, the voices in the fourth, the arpeggiator in the
    /// right four.
    pub(super) fn play_settings(&self) -> [Setting; 8] {
        use Setting::*;
        [
            ChordType, Inversion, Strum, Glide, ArpMode, ArpRate, ArpOctaves, ArpGate,
        ]
    }

    fn project_settings(&self) -> [Setting; 8] {
        use Setting::*;
        let row = |of: &[Setting]| core::array::from_fn(|n| of.get(n).copied().unwrap_or(Nothing));
        match self.view {
            View::Project => match self.tab() {
                PROJECTS_TAB => row(&[Choice]),
                SETUP_TAB if self.setup_row == 0 => {
                    row(&[Brightness, Saver, ScreenOff, PadLights, Curve, Mpe])
                }
                SETUP_TAB => row(&[
                    ClickLevel, CountIn, ClickOut, NotesLand, StartWith, NewRoot, NewScale,
                ]),
                BENTO_TAB => row(&[]),
                _ => row(&[Tempo, Swing, Root, Scale]),
            },
            View::Pads => row(&[PadPress, PadRelease]),
            View::Resample | View::Ask(_) | View::Idea => row(&[]),
        }
    }

    /// What each knob of the page reads now.
    pub(super) fn knob_values(&self, studio: &Studio) -> [(Text, u8); 8] {
        self.settings(studio.project).map(|setting| {
            if setting == Setting::Nothing {
                return (text(format_args!("")), 0);
            }
            let shown = self.show(setting, studio);
            (shown.value, shown.amount)
        })
    }

    /// Open the drawer on a knob whose value changed, where the page doesn't have the values
    /// on it already.
    pub(super) fn show_turned(&mut self, knob: usize, project: &Project) {
        if !self.values_on_page(project) && self.page != Page::Launch {
            (self.drawer_until, self.drawer_knob) = (self.now + DRAWER_MS, knob);
        }
    }

    /// The Scene, Proj and System screens and some tabs of Inst have the values on them
    /// already.
    fn values_on_page(&self, project: &Project) -> bool {
        let tab = self.shown_tab(project);
        (self.page == Page::Inst
            && matches!(
                tab,
                ENVELOPE_TAB | FILTER_TAB | PLAY_TAB | MOD_TAB | LFO_TAB
            ))
            || self.page == Page::Scene
            || self.page == Page::Proj
    }

    /// A knob turned by this many steps. Where the page doesn't show what the knobs do,
    /// the first nudge only opens the drawer that does.
    pub fn knob(&mut self, knob: usize, steps: i32, studio: &mut Studio) {
        self.held_used = true;
        self.splash_until = 0;
        self.used();
        self.hands.turned(self.now);
        let setting = self.settings(studio.project)[knob];
        let shown = self.values_on_page(studio.project);
        let nudge = !shown && !self.drawer_open() && self.press.is_none();
        if !shown && self.page != Page::Launch {
            (self.drawer_until, self.drawer_knob) = (self.now + DRAWER_MS, knob);
        }
        if nudge {
            return;
        }
        if let Some(press) = &mut self.press {
            press.turned = true;
        }
        self.turn(setting, steps, studio);
    }

    fn turn(&mut self, setting: Setting, steps: i32, studio: &mut Studio) {
        use Setting::*;
        if self.record_move(setting, steps, studio) {
            return;
        }
        let project = &mut *studio.project;
        match setting {
            TrackVolume(_) | TrackPan(_) | TrackSend(_) | TrackDelay(_) | TrackFault(_) => {
                turn_track(setting, steps, project)
            }
            Band(strip, band) => {
                let value = &mut project.sends.eq[usize::from(strip)][usize::from(band)];
                *value = turned((*value).into(), steps, 4, -100, 100) as i8;
            }
            Return(n) => turn_return(&mut project.sends, usize::from(n), steps),
            Shimmer | Flutter | DelayTone => turn_own_of_sends(&mut project.sends, setting, steps),
            SceneWhen | SceneWith | SceneOver | SceneKeeps(_) => {
                self.turn_scene(setting, steps, project)
            }
            Root => project.root = turned(project.root.into(), steps, 1, 0, 11) as u8,
            Scale => {
                project.scale = scale::scale_turned(project.scale, steps, false);
            }
            NewRoot | NewScale | PadLights | Curve => self.turn_choice(setting, steps),
            ClickLevel | CountIn | ClickOut => self.turn_click(setting, steps),
            Saver | ScreenOff | Mpe | NotesLand | StartWith => self.turn_setup(setting, steps),
            Choice => self.pick_project(steps as isize),
            Folder => self.browse(steps as isize),
            InFolder => self.highlight(steps as isize),
            Start | End | LoopStart | LoopEnd => self.trim(setting, steps, studio),
            Own(n) => self.turn_own(n, steps, studio),
            Detune | Octave => self.turn_tuning(setting, steps, project),
            Pitch | Fine | Gain | SoundPan | Choke | LoopFade | Beats | Attack | Decay
            | Sustain | Release | FilterKind | Cutoff | Resonance | ZoneRoot | ZoneLow
            | ZoneHigh => self.turn_sound(setting, steps, project),
            Amount(_) | LfoShape(_) | LfoRate(_) | LfoRestart(_) | ModAttack | ModDecay => {
                self.turn_matrix(setting, steps, project);
            }
            Velocity | Length | Chance | Strikes | Spacing | Fade | Into | Backwards | Drop => {
                self.turn_in_pattern(setting, steps, studio);
            }
            ScrollTime | ScrollPitch | ZoomTime | ZoomPitch => {
                let number = studio.engine.pattern(self.track);
                self.turn_view(setting, steps, project, number);
            }
            Grid => {
                let most = roll::GRIDS.len() as i32 - 1;
                self.grid = turned(self.grid.into(), steps, 1, 0, most) as u8;
            }
            Swing => project.swing = turned(project.swing.into(), steps, 1, 50, 75) as u8,
            Position => {
                let last = i32::from(project.song_len.max(1)) - 1;
                self.part = turned(self.part as i32, steps, 1, 0, last) as usize;
            }
            Repeats if project.song_len > 0 => {
                let repeats = &mut project.song[self.part].repeats;
                *repeats = turned((*repeats).into(), steps, 1, 1, 99) as u8;
            }
            LoopFrom | LoopTo => turn_loop(setting, steps, project),
            Effect(n) => {
                let mut new = project.inserts[self.effect_slot()][self.insert];
                turn_effect(&mut new, usize::from(n), steps);
                self.put_insert(new, project);
            }
            Tempo => {
                project.tempo = turned(project.tempo.into(), steps, 10, 400, 2400) as u16;
            }
            Master => {
                let master = &mut self.extras.master;
                *master = turned((*master).into(), steps, 2, 0, 100) as u8;
                self.volumes_turned = Some(self.now);
            }
            Output(n) => {
                let level = &mut self.extras.outputs[usize::from(n)];
                *level = turned((*level).into(), steps, 2, 0, 100) as u8;
                self.volumes_turned = Some(self.now);
            }
            Playhead => self.turn_playhead(steps, studio),
            Brightness => {
                let before = self.extras.brightness;
                let light = turned(before.into(), steps, 2, 5, 100) as u8;
                self.extras.brightness = light;
                self.system_changed |= light != before;
            }
            PadPress | PadRelease => self.turn_pad(setting, steps),
            Glide => {
                let glide = &mut project.tracks[self.track].glide;
                *glide = longer(*glide, steps).min(GLIDE_MAX);
            }
            ChordType | Inversion | Strum | ArpMode | ArpRate | ArpOctaves | ArpGate => {
                self.turn_play(setting, steps, project)
            }
            Nothing | Repeats => {}
        }
    }

    fn turn_pad(&mut self, setting: Setting, steps: i32) {
        let levels = &mut self.extras.levels[self.pad_at];
        let by = i32::from(system::STEP);
        let moved = |level: u16| {
            let (low, high) = (system::LOWEST.into(), system::HIGHEST.into());
            turned(level.into(), steps, by, low, high) as u16
        };
        let new = if setting == Setting::PadPress {
            PadLevels::new(moved(levels.press), levels.release)
        } else {
            PadLevels::new(levels.press, moved(levels.release))
        };
        self.system_changed |= new != *levels;
        *levels = new;
    }

    fn turn_play(&mut self, setting: Setting, steps: i32, project: &mut Project) {
        use Setting::*;
        let play = &mut project.tracks[self.track].play;
        let (value, low, high) = match setting {
            ChordType => (&mut play.chord, 0, CHORDS.len() - 1),
            Inversion => (&mut play.inversion, 0, INVERSIONS.len() - 1),
            Strum => (&mut play.strum, 0, LONGEST_STRUM.into()),
            ArpMode => (&mut play.mode, 0, MODES.len() - 1),
            ArpRate => (&mut play.rate, 0, RATES.len() - 1),
            ArpOctaves => (&mut play.octaves, 1, OCTAVES.into()),
            _ => (&mut play.gate, 5, 100),
        };
        *value = turned((*value).into(), steps, 1, low, high as i32) as u8;
    }

    fn turn_scene(&mut self, setting: Setting, steps: i32, project: &mut Project) {
        let sound = &mut project.mixes[self.scene];
        match setting {
            Setting::SceneWhen => {
                let most = COMES_IN.len() as i32 - 1;
                sound.comes_in = turned(sound.comes_in.into(), steps, 1, 0, most) as u8;
            }
            Setting::SceneWith => {
                let at = turned(with_at(sound) as i32, steps, 1, 0, WITHS as i32 - 1);
                set_with(sound, at as usize);
            }
            Setting::SceneOver => {
                let most = LENGTHS.len() as i32 - 1;
                sound.length = turned(sound.length.into(), steps, 1, 0, most) as u8;
            }
            Setting::SceneKeeps(what) if steps > 0 => sound.keeps |= 1 << what,
            Setting::SceneKeeps(what) => sound.keeps &= !(1 << what),
            _ => {}
        }
    }

    fn turn_choice(&mut self, setting: Setting, steps: i32) {
        let extras = &mut self.extras;
        let (value, by, most) = match setting {
            Setting::NewRoot => (&mut extras.new_root, 1, scale::ROOT_RANDOM.into()),
            Setting::NewScale => {
                let before = extras.new_scale;
                extras.new_scale = scale::scale_turned(before, steps, true);
                self.system_changed |= extras.new_scale != before;
                return;
            }
            Setting::PadLights => (&mut extras.pad_lights, 5, 100),
            _ => (&mut extras.curve, 1, bento::CURVES.len() as i32 - 1),
        };
        let before = *value;
        *value = turned(before.into(), steps, by, 0, most) as u8;
        self.system_changed |= *value != before;
    }

    fn turn_click(&mut self, setting: Setting, steps: i32) {
        let click = &mut self.extras.click;
        let before = *click;
        let (value, by, least, most) = match setting {
            Setting::ClickLevel => (&mut click.level, 5, click::QUIETEST.into(), 100),
            Setting::CountIn => (&mut click.count_in, 1, 0, click::MOST_BARS.into()),
            _ => (&mut click.output, 1, 0, click::OUTPUTS.into()),
        };
        *value = turned((*value).into(), steps, by, least, most) as u8;
        self.system_changed |= *click != before;
    }

    fn turn_setup(&mut self, setting: Setting, steps: i32) {
        let extras = &mut self.extras;
        let before = (extras.saver_after, extras.off_after, extras.start);
        let switches = (extras.mpe, extras.as_played);
        let minutes = |set: u8| {
            let at = saver::AFTER.iter().position(|&of| of == set).unwrap_or(0);
            let last = saver::AFTER.len() as i32 - 1;
            saver::AFTER[turned(at as i32, steps, 1, 0, last) as usize]
        };
        let switch = |on: bool| turned(i32::from(on), steps, 1, 0, 1) != 0;
        match setting {
            Setting::Saver => extras.saver_after = minutes(extras.saver_after),
            Setting::ScreenOff => extras.off_after = minutes(extras.off_after),
            Setting::Mpe => extras.mpe = switch(extras.mpe),
            Setting::NotesLand => extras.as_played = switch(extras.as_played),
            _ => {
                let most = START_TEMPLATE.into();
                extras.start = turned(extras.start.into(), steps, 1, 0, most) as u8;
            }
        }
        self.system_changed |= before != (extras.saver_after, extras.off_after, extras.start)
            || switches != (extras.mpe, extras.as_played);
    }

    /// By bars. Playing jumps there at once, stopped Play starts there.
    fn turn_playhead(&mut self, steps: i32, studio: &mut Studio) {
        let playing = studio.engine.playing();
        let from = if playing {
            studio.engine.ticks() / BAR
        } else {
            self.playhead
        };
        self.playhead = turned(from as i32, steps, 1, 0, 998) as u32;
        if playing {
            studio.engine.seek(studio.project, self.playhead * BAR);
        }
    }

    /// Where the chosen sound starts, ends or loops. All of it stays in order, and at least
    /// a few milliseconds apart.
    fn trim(&mut self, setting: Setting, steps: i32, studio: &mut Studio) {
        let Some(info) = self.sample_info(studio) else {
            return;
        };
        // A zoomed waveform stays at what is turned.
        self.zoom_around(match setting {
            Setting::Start => zoom::Point::Start,
            Setting::End => zoom::Point::End,
            Setting::LoopStart => zoom::Point::LoopStart,
            _ => zoom::Point::LoopEnd,
        });
        let level = self.zoom_level(studio.project);
        let track = &mut studio.project.tracks[self.track];
        let kind = track.kind;
        let slot = &mut track.slots[usize::from(self.chosen[self.track])];
        let frames = info.frames as i32;
        let least = (frames / 200).clamp(1, SHORTEST);
        // A pad is trimmed by hundredths of its sample, a slice much finer. Zoomed in,
        // both are finer still.
        let by = if kind == SAMPLER {
            frames / 2000
        } else {
            frames / 200
        };
        let by = (by >> level).max(1);
        let start = slot.start as i32;
        let end = if slot.end > 0 {
            slot.end as i32
        } else {
            frames
        };
        let looped = slot.loop_to > slot.loop_from;
        let (from, to) = if looped {
            (slot.loop_from as i32, slot.loop_to as i32)
        } else {
            (start, end)
        };
        let moved = |at: i32, low: i32, high: i32| turned(at, steps, by, low, high.max(low));
        match setting {
            Setting::Start => {
                // Of a long sample only the beginning is in memory at once.
                let last = if info.head > 0 {
                    (info.head / 2) as i32
                } else {
                    frames
                };
                slot.start = moved(start, 0, (end - least).min(last)) as u32;
            }
            Setting::End => {
                let new = moved(end, start + least, frames);
                slot.end = if new == frames { 0 } else { new as u32 };
            }
            Setting::LoopStart => {
                (slot.loop_from, slot.loop_to) = (moved(from, start, to - least) as u32, to as u32);
            }
            _ => {
                (slot.loop_from, slot.loop_to) = (from as u32, moved(to, from + least, end) as u32);
            }
        }
        if slot.loop_to > slot.loop_from {
            // The loop stays inside what is played.
            let end = if slot.end > 0 { slot.end } else { info.frames };
            slot.loop_from = slot.loop_from.max(slot.start);
            slot.loop_to = slot.loop_to.min(end);
        }
    }

    /// What is known of the chosen sound's sample, if it is loaded.
    pub(super) fn sample_info(&self, studio: &Studio) -> Option<SampleInfo> {
        let slot = &studio.project.tracks[self.track].slots[usize::from(self.chosen[self.track])];
        let number = usize::from(slot.sample).checked_sub(1)?;
        let info = studio.bank.get(number).copied()?;
        (info.channels > 0).then_some(info)
    }

    fn turn_own(&mut self, setting: u8, steps: i32, studio: &mut Studio) {
        let track = &mut studio.project.tracks[self.track];
        let at = usize::from(setting);
        let most = i32::from(most(track.kind, at));
        let by = if most == 1000 { 5 } else { 1 };
        let low = i32::from(track.kind == SAMPLER);
        track.own[at] = turned(track.own[at].into(), steps, by, low, most) as u16;
        if track.kind == SAMPLER {
            self.cut_slices(studio);
        }
    }

    /// Cut the sampler's sample again, as its settings say.
    pub(super) fn cut_slices(&mut self, studio: &mut Studio) {
        let number = studio.project.tracks[self.track].slots[0].sample;
        let info = usize::from(number).checked_sub(1);
        let info = info.and_then(|n| studio.bank.get(n)).copied();
        let Some(info) = info.filter(|info| info.channels > 0) else {
            return;
        };
        let track = &mut studio.project.tracks[self.track];
        slices::cut(track, &info, studio.data);
        let last = slices::count(track).max(1) as u8 - 1;
        self.chosen[self.track] = self.chosen[self.track].min(last);
    }

    fn turn_tuning(&self, setting: Setting, steps: i32, project: &mut Project) {
        let (first, others) = project.tracks[self.track].slots.split_at_mut(1);
        let [first, second] = [&mut first[0].tune, &mut others[0].tune];
        let apart = i32::from(*second - *first);
        if setting == Setting::Octave {
            let octave = turned(i32::from(*first / 1200), steps, 1, -3, 3);
            *first = (octave * 1200) as i16;
            *second = (octave * 1200 + apart) as i16;
        } else {
            *second = *first + turned(apart, steps, 1, -DETUNE, DETUNE) as i16;
        }
    }

    /// A tap on the kind of filter, for the sounds that its knob changes.
    pub(super) fn choose_filter(&mut self, kind: u8, project: &mut Project) {
        let chosen = usize::from(self.chosen[self.track]);
        let track = &mut project.tracks[self.track];
        let keys = track.kind != DRUMS;
        for (number, slot) in track.slots.iter_mut().enumerate() {
            let heard = slot.sample != 0 || (is_synth(track.kind) && number == 0);
            if (keys || number == chosen) && heard {
                slot.filter = kind.min(BAND_PASS);
            }
        }
    }

    /// The knobs of Seq that change the selected note.
    fn turn_in_pattern(&mut self, setting: Setting, steps: i32, studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        match setting {
            Setting::Velocity | Setting::Length | Setting::Chance => {
                self.turn_note(setting, steps, pattern);
            }
            _ => self.turn_glitch(setting, steps, pattern),
        }
    }

    /// A kit's knobs change the chosen sound, those of any other track all its sounds. Of a
    /// sampler the envelope and the filter are for all slices, the rest for the chosen one.
    fn turn_sound(&mut self, setting: Setting, steps: i32, project: &mut Project) {
        use Setting::*;
        let chosen = usize::from(self.chosen[self.track]);
        let track = &mut project.tracks[self.track];
        let one =
            matches!(setting, Pitch | Fine | Gain | SoundPan | LoopFade) && track.kind == SAMPLER;
        // A zone's notes are its own.
        let one = one || matches!(setting, ZoneRoot | ZoneLow | ZoneHigh);
        let keys = track.kind != DRUMS && !one;
        // The sounds of a kit's pad that take turns are set together (#67).
        let pad = track.kind == DRUMS;
        for (number, slot) in track.slots.iter_mut().enumerate() {
            let meant = number == chosen || (pad && number % PADS == chosen);
            let heard = slot.sample != 0 || (is_synth(track.kind) && number == 0);
            if (!keys && !meant) || !heard {
                continue;
            }
            let add = |value: i32, by, low, high| turned(value, steps, by, low, high);
            match setting {
                Pitch => slot.tune = add(slot.tune.into(), 100, -4800, 4800) as i16,
                Fine => slot.tune = add(slot.tune.into(), 1, -4800, 4800) as i16,
                Gain => slot.volume = add(slot.volume.into(), 2, 0, 200) as u8,
                SoundPan => slot.pan = add(slot.pan.into(), 4, -100, 100) as i8,
                ZoneRoot => slot.root = add(slot.root.into(), 1, 0, 127) as u8,
                ZoneLow => slot.low = add(slot.low.into(), 1, 0, slot.high.into()) as u8,
                ZoneHigh => slot.high = add(slot.high.into(), 1, slot.low.into(), 127) as u8,
                Choke => slot.choke = add(slot.choke.into(), 1, 0, CHOKE_GROUPS) as u8,
                LoopFade => slot.loop_fade = add(slot.loop_fade.into(), 2, 0, 100) as u8,
                Attack => slot.attack = longer(slot.attack, steps),
                Beats => {
                    let most = stretch::BEATS.len() as i32 - 1;
                    slot.beats = add(slot.beats.into(), 1, 0, most) as u8;
                }
                Decay => slot.decay = longer(slot.decay, steps),
                Sustain => slot.sustain = add(slot.sustain.into(), 2, 0, 100) as u8,
                Release => slot.release = longer(slot.release, steps),
                FilterKind => slot.filter = add(slot.filter.into(), 1, 0, 3) as u8,
                Cutoff => slot.cutoff = add(slot.cutoff.into(), 1, 0, 100) as u8,
                Resonance => slot.resonance = add(slot.resonance.into(), 1, 0, 100) as u8,
                _ => {}
            }
        }
    }

    pub(super) fn show(&self, setting: Setting, studio: &Studio) -> Shown {
        use Setting::*;
        let project = &*studio.project;
        let (name, value, amount) = match setting {
            TrackVolume(n) | TrackPan(n) | TrackSend(n) | TrackDelay(n) | TrackFault(n) => {
                self.show_track(setting, n, project)
            }
            Start | End | LoopStart | LoopEnd => self.show_place(setting, studio),
            Pitch | Fine | Gain | SoundPan | Choke | LoopFade | Beats | Attack | Decay
            | Sustain | Release | FilterKind | Cutoff | Resonance | ZoneRoot | ZoneLow
            | ZoneHigh => self.show_sound(setting, project),
            Strikes | Spacing | Fade | Into | Backwards | Drop => self.show_glitch(setting, studio),
            Amount(_) | LfoShape(_) | LfoRate(_) | LfoRestart(_) | ModAttack | ModDecay => {
                self.show_matrix(setting, project)
            }
            Velocity => number("Velocity", self.velocity.into(), 127),
            Length => self.show_length(studio),
            Chance if self.when == when::ALWAYS => percent("Chance", self.chance),
            Chance => {
                let words = text(format_args!("{}", when::words(self.when)));
                ("Plays", words, when::amount(self.when))
            }
            Swing => ("Swing", text(format_args!("{} %", project.swing)), {
                (project.swing.saturating_sub(50)) * 4
            }),
            ScrollTime | ScrollPitch | ZoomTime | ZoomPitch | Grid => {
                self.show_view(setting, studio)
            }
            Position => {
                let parts = usize::from(project.song_len);
                let at = (self.part + 1).min(parts);
                let amount = (at * 100 / parts.max(1)) as u8;
                ("Position", text(format_args!("{at} of {parts}")), amount)
            }
            Repeats => {
                let repeats = project.song[self.part].repeats;
                number("Repeats", repeats.into(), 16)
            }
            LoopFrom | LoopTo => show_loop(setting, project),
            Effect(n) => {
                let insert = project.inserts[self.effect_slot()][self.insert];
                effect(insert, usize::from(n))
            }
            Tempo => (
                "Tempo",
                text(format_args!(
                    "{}.{}",
                    project.tempo / 10,
                    project.tempo % 10
                )),
                (project.tempo / 24) as u8,
            ),
            Master => {
                let name = if self.page == Page::Tracks {
                    "Headphones"
                } else {
                    "Master"
                };
                (name, decibels(self.extras.master), self.extras.master)
            }
            Playhead => {
                let bar = if studio.engine.playing() {
                    studio.engine.ticks() / BAR
                } else {
                    self.playhead
                };
                let value = text(format_args!("bar {}", bar + 1));
                ("Playhead", value, bar.min(100) as u8)
            }
            Brightness => percent("Screen", self.extras.brightness),
            Output(_) | Return(_) | Shimmer | Flutter | DelayTone | SceneWhen | SceneWith
            | SceneOver | SceneKeeps(_) | Root | Scale | ClickLevel | CountIn | ClickOut
            | Saver | ScreenOff | Mpe | NotesLand | StartWith | NewRoot | NewScale | PadLights
            | PadPress | PadRelease | Curve | Choice | Folder | InFolder => {
                self.show_other(setting, project)
            }
            ChordType | Inversion | Strum | ArpMode | ArpRate | ArpOctaves | ArpGate => {
                self.show_play(setting, project)
            }
            Glide => self.show_glide(studio.project),
            Own(n) => self.show_own(n, project),
            Detune | Octave => self.show_tuning(setting, project),
            Band(strip, band) => show_band(&project.sends, strip, band),
            Nothing => ("", Text::EMPTY, 0),
        };
        Shown {
            name: self.named(setting, name, project),
            value,
            amount: amount.min(100),
        }
    }

    /// What a setting is called above its knob: some are named after a track or a note.
    fn named(&self, setting: Setting, name: &str, project: &Project) -> Text {
        use Setting::*;
        match setting {
            TrackVolume(n) | TrackPan(n) | TrackSend(n) | TrackDelay(n) | TrackFault(n) => {
                self.track_name(project, usize::from(n))
            }
            // Which band of which strip.
            Band(8, _) => text(format_args!("Master {name}")),
            Band(n, _) => text(format_args!(
                "{} {name}",
                self.track_name(project, usize::from(n)).as_str()
            )),
            // Say which note a finger is on.
            Velocity | Length | Chance | Strikes | Spacing | Fade | Into | Backwards | Drop
                if self.press.is_some() =>
            {
                let note = self.note.map_or(0, |(_, key)| key);
                text(format_args!("{} {}", note_name(note).as_str(), name))
            }
            _ => text(format_args!("{name}")),
        }
    }

    /// The selected note's, in sixteenths or in finer steps.
    fn show_length(&self, studio: &Studio) -> (&'static str, Text, u8) {
        let number = studio.engine.pattern(self.track);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        if self.holds_the_end() {
            let words = length_words(pattern.steps);
            let amount = (u32::from(pattern.steps) * 100 / STEPS).min(100) as u8;
            return ("Pattern", words, amount);
        }
        let Some(note) = self.selected(pattern) else {
            return ("Length", text(format_args!("-")), 0);
        };
        let ticks = u32::from(note.length);
        let value = if ticks.is_multiple_of(STEP) {
            text(format_args!("{}/16", ticks / STEP))
        } else if ticks.is_multiple_of(STEP / 2) {
            text(format_args!("{}/32", ticks * 2 / STEP))
        } else {
            // Recorded as played.
            let tenths = (ticks * 10 + STEP / 2) / STEP;
            text(format_args!("{}.{}/16", tenths / 10, tenths % 10))
        };
        ("Length", value, (ticks * 100 / BAR).min(100) as u8)
    }

    /// The knobs that move around the piano roll, and its grid.
    fn show_view(&self, setting: Setting, studio: &Studio) -> (&'static str, Text, u8) {
        let number = studio.engine.pattern(self.track);
        let view = self.roll_view(studio.project, number);
        match setting {
            Setting::ScrollTime => {
                let (bar, beat) = (view.scroll / BAR + 1, view.scroll % BAR / BEAT + 1);
                let amount = view.scroll * 100 / (STEPS * STEP);
                (
                    "Scroll time",
                    text(format_args!("{bar}.{beat}")),
                    amount as u8,
                )
            }
            Setting::ScrollPitch => {
                let name = self.row_name(studio.project, view.low);
                ("Scroll pitch", name, view.low)
            }
            Setting::ZoomTime => {
                let at = roll::SPANS.iter().position(|span| span.1 == view.span);
                let at = at.unwrap_or(0);
                let name = text(format_args!("{}", roll::SPANS[at].0));
                ("Zoom time", name, (roll::SPANS.len() - at) as u8 * 25)
            }
            Setting::ZoomPitch => {
                let rows = view.rows;
                (
                    "Zoom pitch",
                    text(format_args!("{rows} rows")),
                    (22 - rows as u8) * 7,
                )
            }
            _ => {
                let at = usize::from(self.grid) % roll::GRIDS.len();
                let name = text(format_args!("{}", roll::GRIDS[at].0));
                ("Grid", name, (at as u8 + 1) * 25)
            }
        }
    }

    pub(super) fn show_glide(&self, project: &Project) -> (&'static str, Text, u8) {
        let ms = project.tracks[self.track].glide;
        let amount = libm::sqrtf(f32::from(ms) / f32::from(GLIDE_MAX)) * 100.0;
        ("Glide", text(format_args!("{ms} ms")), amount as u8)
    }

    pub(super) fn show_play(
        &self,
        setting: Setting,
        project: &Project,
    ) -> (&'static str, Text, u8) {
        use Setting::*;
        let play = project.tracks[self.track].play;
        let word = |name, words: &[&str], at: u8| {
            let shown = words[usize::from(at) % words.len()];
            let amount = ((usize::from(at) + 1) * 100 / words.len()) as u8;
            (name, text(format_args!("{shown}")), amount)
        };
        match setting {
            ChordType => word("Chord type", &CHORDS, play.chord),
            Inversion => word("Inversion", &INVERSIONS, play.inversion),
            Strum => {
                let ms = u16::from(play.strum) * 5;
                ("Strum", text(format_args!("{ms} ms")), ms.min(100) as u8)
            }
            ArpMode => word("Mode", &MODES, play.mode),
            ArpRate => word("Rate", &RATES, play.rate),
            ArpOctaves => number("Octaves", play.octaves.into(), OCTAVES.into()),
            _ => percent("Gate", play.gate),
        }
    }

    /// A setting of the kind of instrument that the track is.
    fn show_own(&self, setting: u8, project: &Project) -> (&'static str, Text, u8) {
        let track = &project.tracks[self.track];
        let at = usize::from(setting);
        let value = track.own[at];
        let amount = (u32::from(value) * 100 / u32::from(most(track.kind, at)).max(1)) as u8;
        let name = match (track.kind, at) {
            (SAMPLER, SLICE_COUNT) => "Slices",
            (GRANULAR, POSITION) => "Position",
            (GRANULAR, GRAIN_SIZE) => "Grain size",
            (GRANULAR, DENSITY) => "Density",
            (GRANULAR, WINDOW) => "Window",
            (GRANULAR, JITTER) => "Jitter",
            (WAVETABLE, FIRST_WAVE) => "Wave A",
            (WAVETABLE, SECOND_WAVE) => "Wave B",
            (WAVETABLE, MOVE) => "Move",
            (WAVETABLE, SPEED) => "Speed",
            (WAVETABLE, MIX) => "Mix A to B",
            (RINGS, MODEL) => "Model",
            (RINGS, STRUCTURE) => "Structure",
            (RINGS, BRIGHTNESS) => "Brightness",
            (RINGS, DAMPING) => "Ring",
            (RINGS, POSITION_OF_STRIKE) => "Position",
            _ => "Spread",
        };
        let shown = match (track.kind, at) {
            (SAMPLER, _) => text(format_args!("{}", slices::count(track))),
            (RINGS, MODEL) => {
                let model = usize::from(value.min(rings::STRING));
                text(format_args!("{}", rings::MODELS[model]))
            }
            (GRANULAR, POSITION) | (WAVETABLE, FIRST_WAVE | SECOND_WAVE) => {
                text(format_args!("{}.{} %", value / 10, value % 10))
            }
            (GRANULAR, GRAIN_SIZE) => text(format_args!("{} ms", granular::milliseconds(value))),
            (WAVETABLE, SPEED) => match wavetable::way_ms(value) {
                ms @ 0..1000 => text(format_args!("{ms} ms")),
                ms => text(format_args!("{}.{} s", ms / 1000, ms % 1000 / 100)),
            },
            _ => text(format_args!("{value} %")),
        };
        (name, shown, amount)
    }

    /// How the oscillators of a wavetable track are tuned.
    fn show_tuning(&self, setting: Setting, project: &Project) -> (&'static str, Text, u8) {
        let [first, second] = [0, 1].map(|n| project.tracks[self.track].slots[n].tune);
        if setting == Setting::Octave {
            let octave = first / 1200;
            let amount = (i32::from(octave) + 3) * 100 / 6;
            return ("Octave", text(format_args!("{octave:+}")), amount as u8);
        }
        let apart = second - first;
        // To the nearest semitone, so that a little below an octave isn't 11 and a lot.
        let semitones = (apart + apart.signum() * 50) / 100;
        let cents = apart - semitones * 100;
        let shown = if semitones == 0 {
            text(format_args!("{cents:+} ct"))
        } else {
            text(format_args!("{semitones:+} {cents:+}"))
        };
        (
            "Detune B",
            shown,
            ((i32::from(apart) + DETUNE) * 50 / DETUNE) as u8,
        )
    }

    /// Where a sound starts, ends and loops, in seconds.
    fn show_place(&self, setting: Setting, studio: &Studio) -> (&'static str, Text, u8) {
        let slot = &studio.project.tracks[self.track].slots[usize::from(self.chosen[self.track])];
        let info = self.sample_info(studio).unwrap_or_default();
        let end = if slot.end > 0 { slot.end } else { info.frames };
        let looped = slot.loop_to > slot.loop_from;
        let (name, at) = match setting {
            Setting::Start => ("Start", slot.start),
            Setting::End => ("End", end),
            Setting::LoopStart => (
                "Loop from",
                if looped { slot.loop_from } else { slot.start },
            ),
            _ => ("Loop to", if looped { slot.loop_to } else { end }),
        };
        let ms = u64::from(at) * 1000 / u64::from(info.rate.max(1));
        let amount = u64::from(at) * 100 / u64::from(info.frames.max(1));
        let shown = text(format_args!("{}.{:03} s", ms / 1000, ms % 1000));
        (name, shown, amount.min(100) as u8)
    }

    /// Settings that aren't about a track or a sound.
    fn show_other(&self, setting: Setting, project: &Project) -> (&'static str, Text, u8) {
        match setting {
            Setting::Return(n) => show_return(&project.sends, usize::from(n)),
            Setting::Shimmer => percent("Shimmer", project.sends.shimmer),
            Setting::Flutter => percent("Delay flutter", project.sends.flutter),
            Setting::DelayTone => percent("Delay tone", project.sends.delay_tone),
            Setting::Output(n) => {
                let level = self.extras.outputs[usize::from(n)];
                let name = ["Out 1", "Out 2", "Out 3"][usize::from(n)];
                (name, decibels(level), level)
            }
            Setting::Choice => {
                let at = (self.project_at + 1).min(self.project_count);
                let count = self.project_count;
                ("Project", text(format_args!("{at} of {count}")), 0)
            }
            Setting::PadPress | Setting::PadRelease => {
                let levels = self.extras.levels[self.pad_at];
                let (name, level) = if setting == Setting::PadPress {
                    ("Goes down at", levels.press)
                } else {
                    ("Lets go below", levels.release)
                };
                let amount = (level / (system::HIGHEST / 100)) as u8;
                (name, text(format_args!("{level}")), amount)
            }
            Setting::Folder => ("Folder", self.browser.folder(), 0),
            Setting::InFolder => ("In it", self.browser.place(), 0),
            Setting::SceneWhen
            | Setting::SceneWith
            | Setting::SceneOver
            | Setting::SceneKeeps(_) => ("", Text::EMPTY, 0),
            Setting::Root => (
                "Root",
                note_letter(project.root),
                project.root.saturating_mul(9),
            ),
            Setting::Scale => {
                let name = SCALES[usize::from(project.scale) % SCALES.len()].0;
                (
                    "Scale",
                    text(format_args!("{name}")),
                    (scale::scale_place(project.scale) * 100 / (SCALES.len() - 1)) as u8,
                )
            }
            _ => self.show_choice(setting),
        }
    }

    fn show_choice(&self, setting: Setting) -> (&'static str, Text, u8) {
        let extras = &self.extras;
        match setting {
            Setting::NewRoot => (
                "New key",
                scale::root_name(extras.new_root),
                extras.new_root.saturating_mul(100 / scale::ROOT_RANDOM),
            ),
            Setting::NewScale => (
                "New mode",
                scale::mode_name(extras.new_scale),
                (scale::scale_place(extras.new_scale) * 100 / SCALES.len()) as u8,
            ),
            Setting::PadLights => percent("Pad lights", extras.pad_lights),
            Setting::ClickLevel => percent("Click volume", extras.click.level),
            Setting::CountIn => {
                let bars = extras.click.count_in;
                let value = match bars {
                    0 => text(format_args!("Off")),
                    1 => text(format_args!("1 bar")),
                    _ => text(format_args!("{bars} bars")),
                };
                ("Count-in", value, bars * 50)
            }
            Setting::ClickOut => {
                let output = extras.click.output;
                let value = match output {
                    0 => text(format_args!("Phones")),
                    _ => text(format_args!("Out {output}")),
                };
                ("Click on", value, output * 33)
            }
            Setting::Saver => show_minutes("Screensaver", extras.saver_after),
            Setting::ScreenOff => show_minutes("Screen off", extras.off_after),
            Setting::Mpe => {
                let value = if extras.mpe { "On" } else { "Off" };
                let amount = u8::from(extras.mpe) * 100;
                ("MPE", text(format_args!("{value}")), amount)
            }
            Setting::NotesLand => {
                let value = if extras.as_played {
                    "As played"
                } else {
                    "On 1/16"
                };
                let amount = u8::from(extras.as_played) * 100;
                ("Notes land", text(format_args!("{value}")), amount)
            }
            Setting::StartWith => {
                let value = match extras.start {
                    START_EMPTY => "Empty",
                    START_TEMPLATE => "Template",
                    _ => "Last",
                };
                let amount = extras.start * 50;
                ("Start with", text(format_args!("{value}")), amount)
            }
            _ => {
                let name = bento::CURVES[usize::from(extras.curve)];
                let amount = extras.curve * 33;
                ("Velocity", text(format_args!("{name}")), amount)
            }
        }
    }

    fn show_track(&self, setting: Setting, n: u8, project: &Project) -> (&'static str, Text, u8) {
        let track = &project.tracks[usize::from(n)];
        match setting {
            Setting::TrackPan(_) => ("", pan(track.pan), (i16::from(track.pan) / 2 + 50) as u8),
            Setting::TrackSend(_) => {
                let send = project.sends.reverb[usize::from(n)];
                ("", text(format_args!("{send} %")), send)
            }
            Setting::TrackFault(_) => {
                let fault = project.tracks[usize::from(n)].fault;
                ("", text(format_args!("{fault} %")), fault)
            }
            Setting::TrackDelay(_) => {
                let send = project.sends.delay[usize::from(n)];
                ("", text(format_args!("{send} %")), send)
            }
            _ => ("", decibels(track.volume), track.volume / 2),
        }
    }

    fn show_sound(&self, setting: Setting, project: &Project) -> (&'static str, Text, u8) {
        use Setting::*;
        let chosen = usize::from(self.chosen[self.track]);
        let slot = &project.tracks[self.track].slots[chosen];
        let semitones = (slot.tune + slot.tune.signum() * 50) / 100;
        let cents = slot.tune - semitones * 100;
        match setting {
            Pitch => (
                "Pitch",
                text(format_args!("{semitones:+} st")),
                (i32::from(semitones) + 48).clamp(0, 96) as u8,
            ),
            Fine => (
                "Fine",
                text(format_args!("{cents:+} ct")),
                (cents + 50).clamp(0, 100) as u8,
            ),
            Gain => ("Gain", decibels(slot.volume), slot.volume / 2),
            SoundPan => ("Pan", pan(slot.pan), (i16::from(slot.pan) / 2 + 50) as u8),
            LoopFade => percent("Loop fade", slot.loop_fade),
            ZoneRoot | ZoneLow | ZoneHigh => {
                let (name, key) = match setting {
                    ZoneRoot => ("Root", slot.root),
                    ZoneLow => ("Lowest note", slot.low),
                    _ => ("Highest note", slot.high),
                };
                (name, note_name(key), key)
            }
            Beats => {
                let at = usize::from(slot.beats).min(stretch::BEATS.len() - 1);
                let words = text(format_args!("{}", stretch::BEAT_NAMES[at]));
                (
                    "Length",
                    words,
                    (at * 100 / (stretch::BEATS.len() - 1)) as u8,
                )
            }
            Choke => {
                let shown = match slot.choke {
                    0 => text(format_args!("Off")),
                    group => text(format_args!("{group}")),
                };
                let amount = i32::from(slot.choke) * 100 / CHOKE_GROUPS;
                ("Choke group", shown, amount.min(100) as u8)
            }
            Attack => time("Attack", slot.attack),
            Decay => time("Decay", slot.decay),
            Sustain => percent("Sustain", slot.sustain),
            Release => time("Release", slot.release),
            FilterKind => (
                "Filter",
                text(format_args!("{}", FILTERS[usize::from(slot.filter.min(3))])),
                slot.filter * 33,
            ),
            Cutoff => percent("Cutoff", slot.cutoff),
            _ => percent("Resonance", slot.resonance),
        }
    }
}

fn turn_effect(insert: &mut Insert, n: usize, steps: i32) {
    let most = effects::knobs(insert.kind)[n].most;
    let value = &mut insert.settings[n];
    *value = turned((*value).into(), steps, 1, 0, most.into()) as u8;
}

/// Where the song's loop starts and ends.
fn turn_loop(setting: Setting, steps: i32, project: &mut Project) {
    let (from, to) = project.song_loop();
    let (from, to) = (from as i32, to as i32);
    let len = i32::from(project.song_len.max(1));
    if setting == Setting::LoopFrom {
        project.song_from = turned(from, steps, 1, 0, to - 1) as u8;
    } else {
        let to = turned(to, steps, 1, from + 1, len);
        project.song_to = if to == len { 0 } else { to as u8 };
    }
}

fn show_band(sends: &Sends, strip: u8, band: u8) -> (&'static str, Text, u8) {
    let value = sends.eq[usize::from(strip)][usize::from(band)];
    let name = ["Low", "Mid", "High"][usize::from(band)];
    let amount = (i16::from(value) + 100) / 2;
    (name, text(format_args!("{value}")), amount as u8)
}

/// What the Mixer's knobs turn of one track.
fn turn_track(setting: Setting, steps: i32, project: &mut Project) {
    use Setting::*;
    let (TrackVolume(n) | TrackPan(n) | TrackSend(n) | TrackDelay(n) | TrackFault(n)) = setting
    else {
        return;
    };
    let number = usize::from(n);
    let (track, sends) = (&mut project.tracks[number], &mut project.sends);
    let percent = |value: u8| turned(value.into(), steps, 2, 0, 100) as u8;
    match setting {
        TrackVolume(_) => track.volume = turned(track.volume.into(), steps, 2, 0, 200) as u8,
        TrackPan(_) => track.pan = turned(track.pan.into(), steps, 4, -100, 100) as i8,
        TrackSend(_) => sends.reverb[number] = percent(sends.reverb[number]),
        TrackDelay(_) => sends.delay[number] = percent(sends.delay[number]),
        _ => track.fault = percent(track.fault),
    }
}

/// A setting that only one type of a send has.
fn turn_own_of_sends(sends: &mut Sends, setting: Setting, steps: i32) {
    let value = match setting {
        Setting::Shimmer => &mut sends.shimmer,
        Setting::Flutter => &mut sends.flutter,
        _ => &mut sends.delay_tone,
    };
    *value = turned((*value).into(), steps, 2, 0, 100) as u8;
}

/// The knobs of FX's Sends tab: the reverb's four, then the delay's.
fn send_settings(sends: &Sends) -> [Setting; 8] {
    use Setting::*;
    let tape = sends.delay_type == TAPE_DELAY;
    let only = |shown: bool, setting| if shown { setting } else { Nothing };
    [
        Return(1),
        Return(2),
        only(sends.cloud, Shimmer),
        Nothing,
        Return(4),
        Return(5),
        only(tape, Flutter),
        only(tape, DelayTone),
    ]
}

/// The delay's time is one of the two units, and keeps to it.
fn turn_return(sends: &mut Sends, n: usize, steps: i32) {
    let value = &mut sends.returns[n];
    let (by, low, high) = match n {
        4 if *value <= effects::LAST_NOTE => (1, 0, effects::LAST_NOTE),
        4 => (1, effects::LAST_NOTE + 1, 100),
        _ => (2, 0, 100),
    };
    *value = turned((*value).into(), steps, by, low.into(), high.into()) as u8;
}

pub(super) fn show_return(sends: &Sends, n: usize) -> (&'static str, Text, u8) {
    let names = [
        "Reverb level",
        "Reverb size",
        "Reverb tone",
        "Delay level",
        "Delay time",
        "Delay feedback",
    ];
    let value = sends.returns[n];
    if n == 4 {
        (names[n], delay_text(value), value)
    } else {
        percent(names[n], value)
    }
}

fn delay_text(value: u8) -> Text {
    match effects::delay_time(value) {
        Time::Note(note) => text(format_args!("{note}")),
        Time::Ms(ms) => text(format_args!("{ms} ms")),
    }
}

/// One end of what the song repeats.
fn show_loop(setting: Setting, project: &Project) -> (&'static str, Text, u8) {
    let (from, to) = project.song_loop();
    let len = u32::from(project.song_len.max(1));
    if setting == Setting::LoopFrom {
        number("Loop from", from as u32 + 1, len)
    } else if project.song_to == 0 {
        ("Loop to", text(format_args!("End")), 100)
    } else {
        number("Loop to", to as u32, len)
    }
}

/// What an insert's knob shows: its name, its value and how far it is turned.
fn effect(insert: Insert, n: usize) -> (&'static str, Text, u8) {
    let knob = effects::knobs(insert.kind)[n];
    let value = insert.settings[n];
    let amount = (u32::from(value) * 100 / u32::from(knob.most.max(1))).min(100) as u8;
    let shown = match (insert.kind, n) {
        (effects::NONE, _) => text(format_args!("-")),
        (effects::FILTER, 0) => {
            let kind = effects::FILTER_TYPES[usize::from(value) % effects::FILTER_TYPES.len()];
            text(format_args!("{kind}"))
        }
        (effects::DELAY, 0) => delay_text(value),
        _ => text(format_args!("{value} %")),
    };
    (knob.name, shown, amount)
}

/// One of [`saver::AFTER`], 0 being never.
fn show_minutes(name: &'static str, minutes: u8) -> (&'static str, Text, u8) {
    let at = saver::AFTER
        .iter()
        .position(|&of| of == minutes)
        .unwrap_or(0);
    let value = match minutes {
        0 => text(format_args!("Never")),
        minutes => text(format_args!("{minutes} min")),
    };
    (name, value, (at * 100 / (saver::AFTER.len() - 1)) as u8)
}

fn percent(name: &'static str, value: u8) -> (&'static str, Text, u8) {
    (name, text(format_args!("{value} %")), value)
}

fn number(name: &'static str, value: u32, most: u32) -> (&'static str, Text, u8) {
    let amount = (value.min(most) * 100 / most) as u8;
    (name, text(format_args!("{value}")), amount)
}

fn time(name: &'static str, ms: u16) -> (&'static str, Text, u8) {
    (name, text(format_args!("{ms} ms")), time_amount(ms))
}

const LETTERS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// A note without its octave.
pub(super) fn note_letter(key: u8) -> Text {
    text(format_args!("{}", LETTERS[usize::from(key % 12)]))
}

/// What a note is called. C3 is 60.
pub(super) fn note_name(key: u8) -> Text {
    let octave = i32::from(key / 12) - 2;
    text(format_args!("{}{octave}", LETTERS[usize::from(key % 12)]))
}
