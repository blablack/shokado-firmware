//! A project: tracks, their sounds, patterns, scenes and the song.
//!
//! Everything is plain numbers, so a project can live anywhere in memory: fill it with
//! zeros, then call [`Project::clear`]. It is far too big for the stack.

use crate::glitch::{Glitch, GLITCHES};
use crate::modulation::{Lane, Modulation, LANES, POINTS};
use crate::moves::Moves;
use crate::when;

pub const TRACKS: usize = 8;
/// The pads of a drum kit.
pub const PADS: usize = 16;
/// Sounds of one track: the pads of a kit, or the zones of a multisample.
pub const SOUNDS: usize = 256;
pub const PATTERNS: usize = 8;
/// Notes in one pattern.
pub const NOTES: usize = 512;
pub const SCENES: usize = 16;
pub const SONG: usize = 32;
/// Different sample files in a project.
pub const SAMPLES: usize = 1024;
/// Bytes in a sample's path on the card.
pub const SAMPLE_PATH: usize = 208;

/// Ticks in a quarter note.
pub const BEAT: u32 = 96;
/// Ticks in a step, a sixteenth note.
pub const STEP: u32 = BEAT / 4;
/// Four beats.
pub const BAR: u32 = 16 * STEP;
/// Steps in the longest pattern.
pub const STEPS: u32 = 512;

/// Play to the end, whether the pad is still held or not.
pub const ONE_SHOT: u8 = 0;
/// Play while held.
pub const GATE: u8 = 1;
/// Play while held, going round the sample's loop.
pub const LOOP: u8 = 2;
/// A loop that lasts as many beats as it is set to, at its own pitch (#68).
pub const STRETCH: u8 = 3;
/// The same by playing it faster or slower, which changes the pitch.
pub const REPITCH: u8 = 4;

pub const NO_FILTER: u8 = 0;
pub const LOW_PASS: u8 = 1;
pub const HIGH_PASS: u8 = 2;
pub const BAND_PASS: u8 = 3;

pub const DRUMS: u8 = 0;
pub const KEYS: u8 = 1;
/// One sample cut into slices, each played by a pad, [`crate::slices`].
pub const SAMPLER: u8 = 2;
/// One sample played as short grains, [`crate::granular`].
pub const GRANULAR: u8 = 3;
/// Two oscillators that play wavetables, [`crate::wavetable`]. Its first two sounds are the
/// tables and how each is tuned, and the first one's other settings are for both.
pub const WAVETABLE: u8 = 4;
/// A string, plate or tube that each note strikes, [`crate::rings`].
pub const RINGS: u8 = 5;

/// Whether a track of this kind sounds without any sample. Its settings are its first sound's.
pub const fn is_synth(kind: u8) -> bool {
    matches!(kind, RINGS)
}

/// The most slices a sample is cut into.
pub const SLICES: usize = 64;
/// How many settings a track has for its kind of instrument.
pub const OWN: usize = 12;

/// The most sounds a track of this kind takes.
pub const fn most_sounds(kind: u8) -> usize {
    match kind {
        GRANULAR => 1,
        WAVETABLE => 2,
        RINGS => 1,
        SAMPLER => SLICES,
        DRUMS => PADS,
        _ => SOUNDS,
    }
}

/// How many sounds have a pad of their own on a track of this kind, from [`FIRST_PAD`] up.
/// 0 is a track of keys, whose pads are notes.
pub const fn pads(kind: u8) -> usize {
    match kind {
        DRUMS => PADS,
        SAMPLER => SLICES,
        _ => 0,
    }
}

/// An effect in one of the two places of a track, or of the master.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Insert {
    /// One of [`crate::effects`]'s kinds. 0 is none.
    pub kind: u8,
    pub on: bool,
    /// Its knobs, see [`crate::effects::knobs`].
    pub settings: [u8; 4],
    /// A delay's echoes go from side to side.
    pub ping_pong: bool,
    /// What a compressor listens to, [`crate::sidechain::code`]. 0 is its own sound.
    pub key: u8,
}

impl Insert {
    pub const EMPTY: Self = Self {
        kind: 0,
        on: false,
        settings: [0; 4],
        ping_pong: false,
        key: 0,
    };
}

/// The delay send's types.
pub const DIGITAL: u8 = 0;
pub const TAPE_DELAY: u8 = 1;
/// The names of the types, as on the screen and in a project file.
pub const DELAY_TYPES: [&str; 2] = ["Digital", "Tape"];
pub const REVERB_TYPES: [&str; 2] = ["Room", "Cloud"];

/// What goes to the shared reverb and delay, and what these are set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Sends {
    /// How much of each track goes there, in percent.
    pub reverb: [u8; TRACKS],
    pub delay: [u8; TRACKS],
    /// Reverb level, size and tone, then delay level, time and feedback. All are percent,
    /// but the time, see [`crate::effects::delay_time`].
    pub returns: [u8; 6],
    /// The delay's echoes go from side to side.
    pub ping_pong: bool,
    /// The master's Loud switch (#170): peaks are clipped instead of the mix turned down.
    pub loud: bool,
    /// The reverb's type: Cloud (#99), with its shimmer in percent. Freeze isn't saved, as
    /// there is nothing to hold in a project that was just opened.
    pub cloud: bool,
    pub shimmer: u8,
    pub freeze: bool,
    /// The delay's type, [`DIGITAL`] or [`TAPE_DELAY`], and the tape's own two settings in
    /// percent.
    pub delay_type: u8,
    pub flutter: u8,
    pub delay_tone: u8,
    /// Low, mid and high of each track, then of the master, -100 to 100 (#169).
    pub eq: [[i8; 3]; TRACKS + 1],
    /// What each track, then the master, does during a fill (#189), see [`crate::fill`].
    pub fill: [u8; TRACKS + 1],
}

impl Sends {
    pub const EMPTY: Self = Self {
        reverb: [0; TRACKS],
        delay: [0; TRACKS],
        returns: [70, 60, 45, 60, 7, 35],
        ping_pong: false,
        cloud: false,
        shimmer: 0,
        freeze: false,
        loud: false,
        delay_type: DIGITAL,
        flutter: 50,
        delay_tone: 50,
        eq: [[0; 3]; TRACKS + 1],
        fill: [0; TRACKS + 1],
    };
}

/// The note of a kit's first pad. Bitwig's Drum Machine starts here too.
pub const FIRST_PAD: u8 = 36;

/// One sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Slot {
    /// Number of the sample plus one. 0 is no sound.
    pub sample: u16,
    /// Cents.
    pub tune: i16,
    /// Play the sample from this moment on.
    pub start: u32,
    /// Play the sample only to this moment of it. 0 is all of it.
    pub end: u32,
    /// The loop of this sound, from a moment to the one behind it. Both 0 is the sample's
    /// own, if it has one.
    pub loop_from: u32,
    pub loop_to: u32,
    /// How much of the loop's end is blended into what leads up to its start, so that the
    /// jump back doesn't click: percent of the loop, 0 is none.
    pub loop_fade: u8,
    /// How long a stretched or repitched loop is: a number in [`crate::stretch::BEATS`].
    pub beats: u8,
    /// Milliseconds.
    pub attack: u16,
    pub decay: u16,
    pub release: u16,
    /// The note that plays the sample as it is.
    pub root: u8,
    /// The notes this sound answers to, on a track of keys.
    pub low: u8,
    pub high: u8,
    /// The velocities it answers to, on a track of keys: layers of the same notes.
    pub softest: u8,
    pub hardest: u8,
    pub mode: u8,
    /// Sounds of the same group cut each other off. 0 is none.
    pub choke: u8,
    /// Percent, up to 200.
    pub volume: u8,
    /// -100 left to 100 right.
    pub pan: i8,
    /// Percent of full loudness that stays after the decay.
    pub sustain: u8,
    pub filter: u8,
    /// 0 to 100: 20 Hz to 20 kHz.
    pub cutoff: u8,
    /// 0 to 100.
    pub resonance: u8,
}

impl Slot {
    pub const EMPTY: Self = Self {
        sample: 0,
        tune: 0,
        start: 0,
        end: 0,
        loop_from: 0,
        loop_to: 0,
        loop_fade: 0,
        beats: 0,
        attack: 0,
        decay: 0,
        release: 10,
        root: 60,
        low: 0,
        high: 127,
        softest: 1,
        hardest: 127,
        mode: ONE_SHOT,
        choke: 0,
        volume: 100,
        pan: 0,
        sustain: 100,
        filter: NO_FILTER,
        cutoff: 100,
        resonance: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Note {
    /// Ticks from the start of the pattern.
    pub start: u16,
    /// Ticks.
    pub length: u16,
    pub key: u8,
    /// 1 to 127.
    pub velocity: u8,
    /// Percent.
    pub chance: u8,
    /// Which times round it plays, see [`crate::when`], in the lower four bits, and the
    /// number of its glitch in the pattern's list in the upper four. 0 is none.
    pub extra: u8,
}

impl Note {
    pub fn when(&self) -> u8 {
        self.extra & 0x0F
    }

    pub fn set_when(&mut self, when: u8) {
        self.extra = self.extra & 0xF0 | when & 0x0F;
    }

    pub fn glitch_number(&self) -> u8 {
        self.extra >> 4
    }

    pub fn set_glitch_number(&mut self, number: u8) {
        self.extra = self.extra & 0x0F | number << 4;
    }
}

#[derive(Debug)]
#[repr(C)]
pub struct Pattern {
    /// 1 to [`STEPS`].
    pub steps: u16,
    pub count: u16,
    /// Which way round it goes, see [`crate::when`].
    pub direction: u8,
    /// The glitches that its notes have, see [`Pattern::glitch`].
    pub glitches: [Glitch; GLITCHES],
    /// What was drawn or recorded to move settings, see [`crate::modulation`].
    pub lanes: [Lane; LANES],
    pub notes: [Note; NOTES],
}

impl Pattern {
    pub fn notes(&self) -> &[Note] {
        &self.notes[..usize::from(self.count).min(NOTES)]
    }

    pub fn ticks(&self) -> u32 {
        u32::from(self.steps).clamp(1, STEPS) * STEP
    }

    /// The glitch of one of its notes.
    #[inline]
    pub fn glitch(&self, note: &Note) -> Glitch {
        match usize::from(note.glitch_number()).checked_sub(1) {
            Some(n) => self.glitches[n].fitted(),
            None => Glitch::NONE,
        }
    }

    /// Give the note at this place of the list a glitch. False when its notes have as many
    /// different ones as a pattern holds.
    pub fn set_glitch(&mut self, place: usize, glitch: Glitch) -> bool {
        if place >= self.notes().len() {
            return false;
        }
        let number = if glitch.is_none() {
            0
        } else {
            // Which the other notes use.
            let others = self.notes().iter().enumerate();
            let used = others
                .filter(|(at, _)| *at != place)
                .fold(0u16, |used, (_, note)| used | 1 << note.glitch_number());
            let is_used = |number: &usize| used & (1 << *number) != 0;
            let same = (1..=GLITCHES)
                .find(|number| is_used(number) && self.glitches[number - 1] == glitch);
            let free = || (1..=GLITCHES).find(|number| !is_used(number));
            let Some(number) = same.or_else(free) else {
                return false;
            };
            self.glitches[number - 1] = glitch;
            number as u8
        };
        self.notes[place].set_glitch_number(number);
        true
    }

    /// False when the pattern is full.
    pub fn add(&mut self, note: Note) -> bool {
        let Some(free) = self.notes.get_mut(usize::from(self.count)) else {
            return false;
        };
        *free = note;
        self.count += 1;
        true
    }

    /// Remove every note that `gone` picks. Returns how many.
    pub fn remove(&mut self, mut gone: impl FnMut(&Note) -> bool) -> usize {
        let before = self.notes().len();
        let mut kept = 0;
        for n in 0..before {
            if !gone(&self.notes[n]) {
                self.notes[kept] = self.notes[n];
                kept += 1;
            }
        }
        self.count = kept as u16;
        before - kept
    }
}

/// How a track of keys turns the pressed ones into notes, see [`crate::chords`]. Of the
/// project only, so choosing another preset keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Play {
    pub chords: bool,
    pub arp: bool,
    /// The arpeggiator goes on when the pads are let go.
    pub hold: bool,
    /// Numbers in the lists of [`crate::chords`].
    pub chord: u8,
    pub inversion: u8,
    pub mode: u8,
    pub rate: u8,
    /// From one note of a chord to the next, in steps of 5 ms.
    pub strum: u8,
    pub octaves: u8,
    /// How long an arpeggiated note is, in percent of the time to the next one.
    pub gate: u8,
}

impl Play {
    pub const OFF: Self = Self {
        chords: false,
        arp: false,
        hold: false,
        chord: 0,
        inversion: 0,
        mode: 0,
        rate: 3,
        strum: 0,
        octaves: 2,
        gate: 60,
    };
}

/// Every note its own sound.
pub const POLY: u8 = 0;
/// One note at a time, each starting its sound again.
pub const MONO: u8 = 1;
/// One note at a time, and into the next without starting again while the first is held.
pub const LEGATO: u8 = 2;

pub const NORMAL: u8 = 0;
pub const HIGH_PRIORITY: u8 = 1;
pub const LOW_PRIORITY: u8 = 2;

/// The master mix, on the headphones and Out 1.
pub const MAIN: u8 = 0;
/// One of Out 1 to 3 alone, and the headphones: with its inserts, but without the sends and
/// the master's effects. Out 1 then has none of the master mix.
pub const OUT_2: u8 = 1;
pub const OUT_3: u8 = 2;
/// The last number, as the two above were saved before there was this one.
pub const OUT_1: u8 = 3;

#[derive(Debug)]
#[repr(C)]
pub struct Track {
    pub kind: u8,
    /// Percent, up to 200.
    pub volume: u8,
    pub pan: i8,
    pub mute: u8,
    /// How broken the machine is, in percent (#97), see [`crate::fault`].
    pub fault: u8,
    /// How a track of keys takes more notes than one: `POLY`, `MONO` or `LEGATO`.
    pub voicing: u8,
    /// Which voices go first when there are too many: `NORMAL`, `HIGH_PRIORITY` or
    /// `LOW_PRIORITY`. Of the project only, presets don't have it.
    pub priority: u8,
    /// Where it goes: `MAIN`, `OUT_1`, `OUT_2` or `OUT_3`. Of the project only, like the priority.
    pub output: u8,
    /// Milliseconds that the pitch takes from one note to the next, in mono and legato.
    pub glide: u16,
    /// Settings of this kind of instrument, see [`crate::instrument`].
    pub own: [u16; OWN],
    pub play: Play,
    pub slots: [Slot; SOUNDS],
    /// Its modulation matrix. Of the project only, like the priority.
    pub modulation: Modulation,
    /// The preset file that the sounds came from, empty if from none.
    pub preset: SamplePath,
    pub patterns: [Pattern; PATTERNS],
}

impl Track {
    /// Whether it is a sound that can be set: a resonator's first has no sample.
    pub fn is_sound(&self, number: usize) -> bool {
        self.slots[number].sample != 0 || (self.kind == RINGS && number == 0)
    }

    /// Make it a new resonator (#173). Its notes ring on a while after they are let go.
    pub fn make_resonator(&mut self) {
        self.slots.fill(Slot::EMPTY);
        self.preset = SamplePath::EMPTY;
        (self.kind, self.voicing, self.glide) = (RINGS, POLY, 0);
        self.own = crate::instrument::usual(RINGS);
        self.slots[0] = Slot {
            mode: GATE,
            release: 2000,
            ..Slot::EMPTY
        };
    }

    pub fn clear(&mut self) {
        (self.kind, self.volume, self.pan, self.mute) = (DRUMS, 100, 0, 0);
        (self.fault, self.voicing, self.priority, self.glide) = (0, POLY, NORMAL, 0);
        self.output = MAIN;
        (self.own, self.play) = ([0; OWN], Play::OFF);
        self.modulation = Modulation::NONE;
        // Not as a whole array, which would take a lot of stack.
        self.slots.fill(Slot::EMPTY);
        self.preset = SamplePath::EMPTY;
        self.clear_patterns();
    }

    pub fn clear_patterns(&mut self) {
        for pattern in &mut self.patterns {
            (pattern.steps, pattern.count, pattern.direction) = (16, 0, when::FORWARDS);
            pattern.lanes = [[0; POINTS]; LANES];
            pattern.glitches = [Glitch::NONE; GLITCHES];
        }
    }

    /// The sound that this note plays, hit this hard. On a track of keys with layers, the
    /// layer that is for this velocity, and if none is, any for the note.
    pub fn slot_for(&self, key: u8, velocity: u8) -> Option<usize> {
        if is_synth(self.kind) {
            return Some(0);
        }
        if pads(self.kind) > 0 {
            let pad = usize::from(key.checked_sub(FIRST_PAD)?);
            return (pad < pads(self.kind) && self.slots[pad].sample != 0).then_some(pad);
        }
        let mut other = None;
        for (n, slot) in self.slots.iter().enumerate() {
            if slot.sample != 0 && (slot.low..=slot.high).contains(&key) {
                if (slot.softest..=slot.hardest).contains(&velocity) {
                    return Some(n);
                }
                other = other.or(Some(n));
            }
        }
        other
    }

    /// Do two sounds take turns (#67)? On a kit those of one pad, which are
    /// [`PADS`] apart. On a track of keys the zones with the same notes and velocities.
    pub fn take_turns(&self, one: usize, other: usize) -> bool {
        let (first, second) = (&self.slots[one], &self.slots[other]);
        first.sample != 0
            && second.sample != 0
            && match self.kind {
                DRUMS => one % PADS == other % PADS,
                KEYS => {
                    let played = |slot: &Slot| (slot.low, slot.high, slot.softest, slot.hardest);
                    played(first) == played(second)
                }
                _ => one == other,
            }
    }

    /// How many sounds take turns where this one is. 0 if there is none.
    #[inline]
    pub fn turns(&self, slot: usize) -> usize {
        (0..SOUNDS)
            .filter(|other| self.take_turns(slot, *other))
            .count()
    }

    /// Which of the sounds that take turns with `slot` is played now: at random, never the
    /// one that was `last`, which this remembers.
    pub fn pick(&self, slot: usize, random: u32, last: &mut u16) -> usize {
        let others =
            || (0..SOUNDS).filter(|n| self.take_turns(slot, *n) && *n != usize::from(*last));
        let count = others().count().max(1);
        let picked = others().nth(random as usize % count).unwrap_or(slot);
        *last = picked as u16;
        picked
    }

    /// Which of these notes have a sound, a bit for each. One look through the sounds, as
    /// the pads' lights ask often.
    pub fn sounding(&self, keys: &[u8; PADS]) -> u16 {
        let mut found = 0;
        if is_synth(self.kind) {
            return u16::MAX;
        }
        if pads(self.kind) > 0 {
            for (bit, key) in keys.iter().enumerate() {
                found |= u16::from(self.slot_for(*key, 127).is_some()) << bit;
            }
            return found;
        }
        for slot in self.slots.iter().filter(|slot| slot.sample != 0) {
            for (bit, key) in keys.iter().enumerate() {
                found |= u16::from((slot.low..=slot.high).contains(key)) << bit;
            }
        }
        found
    }
}

/// What a preset is called: its file's name without `.json`.
pub fn preset_name(path: &str) -> &str {
    let file = path.rsplit_once('/').map_or(path, |(_, file)| file);
    match file
        .len()
        .checked_sub(5)
        .and_then(|at| file.split_at_checked(at))
    {
        Some((name, end)) if end.eq_ignore_ascii_case(".json") => name,
        _ => file,
    }
}

/// A path on the card.
#[derive(Debug, Clone, Copy)]
// Aligned, so that a long list of them is cleared quickly.
#[repr(C, align(4))]
pub struct SamplePath {
    bytes: [u8; SAMPLE_PATH],
    len: u8,
}

impl SamplePath {
    pub const EMPTY: Self = Self {
        bytes: [0; SAMPLE_PATH],
        len: 0,
    };

    pub fn new(path: &str) -> Option<Self> {
        let mut new = Self::EMPTY;
        new.set(&[path]).then_some(new)
    }

    /// Become these parts, one after the other, in place: a second path would take a lot of
    /// stack. False when they are too long, and then it is empty.
    pub fn set(&mut self, parts: &[&str]) -> bool {
        self.len = 0;
        let mut len = 0;
        for part in parts {
            let Some(to) = self.bytes.get_mut(len..len + part.len()) else {
                return false;
            };
            to.copy_from_slice(part.as_bytes());
            len += part.len();
        }
        self.len = len as u8;
        true
    }

    pub fn as_str(&self) -> &str {
        let len = usize::from(self.len).min(SAMPLE_PATH);
        core::str::from_utf8(&self.bytes[..len]).unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Part {
    pub scene: u8,
    /// Times the scene's longest pattern.
    pub repeats: u8,
}

/// The mix as a scene found it, and how the scene comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct SceneMix {
    /// There is a mix to go back to.
    pub saved: u8,
    /// Tracks muted by hand, a bit each.
    pub muted: u8,
    /// What comes back with the scene: the mutes, the levels and the effects, a bit each.
    pub keeps: u8,
    /// 0 at the pattern's end, 1 at the next bar.
    pub comes_in: u8,
    /// What is heard on the way in, see [`crate::transition`].
    pub transition: u8,
    /// Over how long, and the pattern of the drum track that is the fill.
    pub length: u8,
    pub fill: u8,
    pub volume: [u8; TRACKS],
    pub pan: [i8; TRACKS],
    /// The effects as the scene found them.
    pub sound: SceneSound,
}

/// What a scene keeps of the effects: the sends, the EQ and the inserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct SceneSound {
    /// The effects were kept.
    pub kept: u8,
    pub reverb: [u8; TRACKS],
    pub delay: [u8; TRACKS],
    pub eq: [[i8; 3]; TRACKS + 1],
    pub inserts: [[Insert; 2]; TRACKS + 1],
}

impl SceneSound {
    pub const EMPTY: Self = Self {
        kept: 0,
        reverb: [0; TRACKS],
        delay: [0; TRACKS],
        eq: [[0; 3]; TRACKS + 1],
        inserts: [[Insert::EMPTY; 2]; TRACKS + 1],
    };
}

impl SceneMix {
    pub const EMPTY: Self = Self {
        saved: 0,
        muted: 0,
        keeps: 0b111,
        comes_in: 0,
        transition: 0,
        length: 1,
        fill: 1,
        volume: [100; TRACKS],
        pan: [0; TRACKS],
        sound: SceneSound::EMPTY,
    };

    pub fn keeps(&self, what: usize) -> bool {
        self.keeps >> what & 1 != 0
    }
}

#[repr(C)]
pub struct Project {
    /// Beats per minute, times ten.
    pub tempo: u16,
    /// Where the second sixteenth of each pair falls, in percent of the pair: 50 to 75.
    pub swing: u8,
    pub sample_count: u16,
    pub scene_count: u8,
    pub song_len: u8,
    /// The key: 0 is C.
    pub root: u8,
    /// Tracks soloed when it was saved, a bit each. Only for the file: while the project is
    /// open, the screens keep it, and put what it silences into the tracks' `mute`.
    pub solo: u8,
    /// Which notes belong to it: a number in the screens' list of scales.
    pub scale: u8,
    pub samples: [SamplePath; SAMPLES],
    pub tracks: [Track; TRACKS],
    /// The pattern of each track.
    pub scenes: [[u8; TRACKS]; SCENES],
    pub song: [Part; SONG],
    /// The parts that the song repeats: the first, and the one after the last. 0 there is the
    /// end of the song, also when parts are added. [`Project::song_loop`] has them in range.
    pub song_from: u8,
    pub song_to: u8,
    /// Of each scene.
    pub mixes: [SceneMix; SCENES],
    /// Two for each track, and two for the master.
    pub inserts: [[Insert; 2]; TRACKS + 1],
    pub sends: Sends,
    /// Names that were typed (#54), empty for the ones that are made up.
    pub track_names: [SamplePath; TRACKS],
    pub scene_names: [SamplePath; SCENES],
    /// How recorded notes were bent and pressed (#159).
    pub moves: Moves,
}

impl Project {
    pub fn clear(&mut self) {
        (self.tempo, self.swing) = (1200, 50);
        (self.sample_count, self.scene_count, self.song_len) = (0, 0, 0);
        (self.root, self.scale, self.solo) = (0, 0, 0);
        self.samples.fill(SamplePath::EMPTY);
        self.tracks.iter_mut().for_each(Track::clear);
        self.scenes = [[0; TRACKS]; SCENES];
        self.song = [Part {
            scene: 0,
            repeats: 1,
        }; SONG];
        (self.song_from, self.song_to) = (0, 0);
        self.mixes = [SceneMix::EMPTY; SCENES];
        self.inserts = [[Insert::EMPTY; 2]; TRACKS + 1];
        self.sends = Sends::EMPTY;
        self.track_names = [SamplePath::EMPTY; TRACKS];
        self.scene_names = [SamplePath::EMPTY; SCENES];
        self.moves.clear();
    }

    /// The parts that the song repeats: the first, and the one after the last.
    pub fn song_loop(&self) -> (usize, usize) {
        let len = usize::from(self.song_len).clamp(1, SONG);
        let from = usize::from(self.song_from).min(len - 1);
        let to = match usize::from(self.song_to) {
            0 => len,
            to => to.clamp(from + 1, len),
        };
        (from, to)
    }

    /// The number of this sample, adding it if it's new. None when the list is full or the
    /// path is too long.
    pub fn sample(&mut self, path: &str) -> Option<usize> {
        let count = usize::from(self.sample_count);
        if let Some(n) = self.samples[..count]
            .iter()
            .position(|sample| sample.as_str() == path)
        {
            return Some(n);
        }
        *self.samples.get_mut(count)? = SamplePath::new(path)?;
        self.sample_count += 1;
        Some(count)
    }
}

#[cfg(test)]
pub(crate) fn boxed() -> Box<Project> {
    // Safe: every field is plain numbers, for which zero is fine.
    let mut project: Box<Project> = unsafe { Box::new_zeroed().assume_init() };
    project.clear();
    project
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_is_called_as_its_file() {
        assert_eq!(preset_name("/Presets/Mine/Soft kit.json"), "Soft kit");
        assert_eq!(preset_name("E Piano.JSON"), "E Piano");
        assert_eq!(preset_name("/Kits/No end"), "No end");
        assert_eq!(preset_name(""), "");
        assert_eq!(preset_name("/Grüße"), "Grüße");
    }

    #[test]
    fn zones_and_layers() {
        let mut project = boxed();
        let track = &mut project.tracks[0];
        track.kind = KEYS;
        // A zone for each note, the higher ones in two layers.
        for (n, slot) in track.slots.iter_mut().take(200).enumerate() {
            let key = if n < 100 {
                n as u8
            } else {
                100 + (n as u8 - 100) / 2
            };
            (slot.sample, slot.low, slot.high) = (n as u16 + 1, key, key);
            if n >= 100 {
                (slot.softest, slot.hardest) = if n % 2 == 0 { (1, 80) } else { (81, 126) };
            }
        }
        assert_eq!(
            track.slot_for(99, 100),
            Some(99),
            "a zone past the sixteenth"
        );
        assert_eq!(track.slot_for(101, 80), Some(102));
        assert_eq!(track.slot_for(101, 81), Some(103));
        assert_eq!(track.slot_for(101, 127), Some(102), "no layer for it");
        assert_eq!(track.slot_for(150, 100), None);
        let keys = core::array::from_fn(|n| n as u8 * 10);
        assert_eq!(track.sounding(&keys), 0b0111_1111_1111_1111);
        track.kind = DRUMS;
        let pads = core::array::from_fn(|n| FIRST_PAD + n as u8);
        assert_eq!(track.sounding(&pads), 0xFFFF);
        assert_eq!(
            track.slot_for(FIRST_PAD + 16, 100),
            None,
            "a kit has 16 pads"
        );
    }
}
