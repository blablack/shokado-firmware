//! Playing a project: up to [`VOICES`] sounds at once, and the sequencer that starts them.
//! It gives stereo at 48 kHz, one moment at a time.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::beeps::{LOUDEST, RATE};
use crate::chords::{self, Arp};
use crate::click;
use crate::clipper::Clipper;
use crate::cutoff;
use crate::effects::{self, CHAINS};
use crate::eq::{self, Eq};
use crate::fault;
use crate::fill;
use crate::glitch::{Glitch, CUT, MOST_START};
use crate::granular::{Buffer, Clouds};
use crate::instrument::{FIRST_WAVE, POSITION, POSITION_OF_STRIKE, SECOND_WAVE};
use crate::limiter::Limiter;
use crate::moves::{self, Express};
use crate::project::*;
use crate::resample::Take;
use crate::rings::{self, Rings};
use crate::sends::{self, Returns, Settings};
use crate::sidechain::{self, Keys};
use crate::stream::{in_file, Need, Streamed, RING};
use crate::stretch;
use crate::transition::{self, Coming, Way};
use crate::wavetable::{self, Oscillators};
use crate::when;
use crate::wire::Wire;

/// Sounds at once. More than [`MOST`] fade the oldest out, and the spare ones leave room
/// for that fade.
pub const VOICES: usize = 24;
const MOST: usize = 20;
/// Fewer than this are never faded out for taking too long to make.
const FEWEST: usize = 6;
/// Percent of a piece's playing time that making it may take. Above, sounds are faded out.
/// The rest is for the screen, the card and the controls.
const TOO_SLOW: u32 = 75;
/// Below this there is room to try one more.
const EASY: u32 = 55;
/// Half a second of fills, and the holes in it that are too many (#116). A voice goes when
/// that happens twice in a row, not for one hiccup.
const CARD_LOOK_FILLS: u16 = 94;
const TOO_MANY_HOLES: u32 = 64;
/// Sound is made in pieces of this many moments, or shorter up to a tick.
const BLOCK: usize = 32;
const _: () = assert!(BLOCK == sidechain::LOOK * sidechain::PIECES);
/// The meters after those of the tracks: what comes back from the reverb and from the delay,
/// and the master mix.
pub const REVERB_METER: usize = TRACKS;
pub const DELAY_METER: usize = TRACKS + 1;
pub const MASTER_METER: usize = TRACKS + 2;
const METERS: usize = TRACKS + 3;
/// What is left of a meter after each block: it falls by 40 decibels a second.
const FALL: f32 = 0.996_934;
/// How long the master says that it was too loud, in blocks: a second.
const CLIP_SHOWN: u32 = RATE / BLOCK as u32;
/// Fading a sound out that had to go takes 2 ms.
const KILL_FRAMES: f32 = 96.0;
/// A tick is due when this much has been counted: see [`Engine::frames_to_tick`].
const TICK: u32 = RATE * 60 * 10;
/// As many notes as there are pads can be recorded a little early at once.
const HEARD: usize = 16;

/// Where a recorded note goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    /// To the nearest 1/16.
    Grid,
    /// Where it was played.
    Played,
}

/// Where a sample is in the big buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleInfo {
    /// First value in the buffer.
    pub start: u32,
    /// Moments.
    pub frames: u32,
    /// 1 or 2. 0 is not loaded.
    pub channels: u8,
    /// First moment of the loop and the one behind its end. Both 0 is the whole sample.
    pub loop_start: u32,
    pub loop_end: u32,
    /// Moments a second.
    pub rate: u32,
    /// The rate of the file it came from, in whose frames a preset counts.
    pub file_rate: u32,
    /// Moments in the buffer, if the rest is streamed from the card. 0 is all of them.
    pub head: u32,
    /// Where on the card the rest is, see [`crate::stream::Stored`].
    pub stored: u16,
    /// It is a wavetable with so many waves, see [`crate::wavetable`]. 0 is a sample.
    pub waves: u16,
}

impl SampleInfo {
    /// Values of the buffer that it takes.
    pub fn values(&self) -> usize {
        if self.waves > 0 {
            return usize::from(self.waves) * wavetable::FULL;
        }
        let moments = if self.head > 0 {
            self.head
        } else {
            self.frames
        };
        moments as usize * usize::from(self.channels)
    }
}

impl Default for SampleInfo {
    fn default() -> Self {
        EMPTY
    }
}

const EMPTY: SampleInfo = SampleInfo {
    start: 0,
    frames: 0,
    channels: 0,
    loop_start: 0,
    loop_end: 0,
    rate: RATE,
    file_rate: RATE,
    head: 0,
    stored: 0,
    waves: 0,
};

/// What is loaded, in the order of the project's samples.
pub type Bank = [SampleInfo; SAMPLES];

pub static EMPTY_BANK: Bank = [EMPTY; SAMPLES];

/// Everything that sound is made from.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub project: &'a Project,
    pub bank: &'a Bank,
    pub data: &'a [i16],
    pub streamed: Streamed<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Off,
    Attack,
    Decay,
    Release,
    /// Being faded out.
    Kill,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    stage: Stage,
    track: u8,
    slot: u8,
    /// The key that was pressed for it.
    key: u8,
    /// Held by a finger or the sequencer, so a release still matters.
    held: bool,
    /// Its track's priority when it started, lowest first: it is faded out sooner.
    rank: u8,
    /// Ticks until the sequencer lets go. 0 is not the sequencer's.
    ticks: u32,
    age: u32,
    /// Moment in the sample, in 2^32nds.
    position: u64,
    step: u64,
    /// The speed it is gliding to, and how many octaves it gets nearer each moment.
    target: u64,
    slide: f32,
    level: f32,
    attack: f32,
    decay: f32,
    release: f32,
    fade: f32,
    sustain: f32,
    loudness: f32,
    /// Plays its sample from the end to the start.
    backwards: bool,
    /// What its modulation goes by.
    note: Played,
    /// The MIDI channel that plays it, from 1. 0 is none.
    channel: u8,
    /// Of a stretched loop.
    grains: Grains,
    /// The filter's memory for each side.
    memory: [[f32; 2]; 2],
    /// The four moments around `window_at`. The big memory is slow to read, so each
    /// moment is read only once.
    window: [[f32; 2]; 4],
    window_at: u32,
    /// Working out a filter takes a while, so it is kept until the sound changes.
    filter: Filter,
    /// It had a hole since the card was last looked at.
    starved: bool,
}

const SILENT: Voice = Voice {
    starved: false,
    stage: Stage::Off,
    track: 0,
    slot: 0,
    key: 0,
    held: false,
    rank: 0,
    ticks: 0,
    age: 0,
    position: 0,
    step: 0,
    target: 0,
    slide: 0.0,
    level: 0.0,
    attack: 0.0,
    decay: 0.0,
    release: 0.0,
    fade: 0.0,
    sustain: 0.0,
    loudness: 0.0,
    backwards: false,
    note: Played::NONE,
    channel: 0,
    grains: Grains::NONE,
    memory: [[0.0; 2]; 2],
    window: [[0.0; 2]; 4],
    window_at: NO_WINDOW,
    filter: Filter::NONE,
};

const NO_WINDOW: u32 = u32::MAX;

/// How much of the way is left after each moment, to be nearly there after `ms`.
fn curve(ms: u16) -> f32 {
    libm::expf(-5.0 / (f32::from(ms.max(1)) * 48.0))
}

#[derive(Debug, Clone, Copy)]
struct Filter {
    kind: u8,
    cutoff: u8,
    resonance: u8,
    damping: f32,
    coefficients: [f32; 3],
}

impl Filter {
    const NONE: Self = Self {
        kind: NO_FILTER,
        cutoff: 0,
        resonance: 0,
        damping: 0.0,
        coefficients: [0.0; 3],
    };

    /// Of this kind, cutoff and resonance.
    fn is_for(&self, wanted: (u8, u8, u8)) -> bool {
        (self.kind, self.cutoff, self.resonance) == wanted
    }

    fn new((kind, at, peak): (u8, u8, u8)) -> Self {
        if kind == NO_FILTER {
            return Self {
                cutoff: at,
                resonance: peak,
                ..Self::NONE
            };
        }
        let warped = cutoff::warped(at);
        let damping = 2.0 - 1.9 * f32::from(peak.min(100)) / 100.0;
        let first = 1.0 / (1.0 + warped * (warped + damping));
        Self {
            kind,
            cutoff: at,
            resonance: peak,
            damping,
            coefficients: [first, warped * first, warped * warped * first],
        }
    }

    /// A state variable filter that stays stable while it is changed.
    fn run(&self, memory: &mut [f32; 2], x: f32) -> f32 {
        let [a1, a2, a3] = self.coefficients;
        let v3 = x - memory[1];
        let v1 = a1 * memory[0] + a2 * v3;
        let v2 = memory[1] + a2 * memory[0] + a3 * v3;
        *memory = [2.0 * v1 - memory[0], 2.0 * v2 - memory[1]];
        match self.kind {
            LOW_PASS => v2,
            HIGH_PASS => x - self.damping * v1 - v2,
            BAND_PASS => v1,
            _ => x,
        }
    }
}

/// Between `b` and `c`, on a smooth curve through all four.
fn between(before: f32, from: f32, to: f32, after: f32, part: f32) -> f32 {
    let c1 = 0.5 * (to - before);
    let c2 = before - 2.5 * from + 2.0 * to - 0.5 * after;
    let c3 = 0.5 * (after - before) + 1.5 * (from - to);
    ((c3 * part + c2) * part + c1) * part + from
}

/// The sample that a voice plays.
struct Playing<'a> {
    data: &'a [i16],
    /// Moments in `data`. Less than `frames` means the rest is in `ring`.
    head: u32,
    ring: &'a [i16],
    /// The count of moments up to which the ring has them.
    filled: u32,
    /// A moment was wanted that hadn't arrived.
    missed: core::cell::Cell<bool>,
    channels: usize,
    frames: u32,
    looping: bool,
    /// The part that is played, or goes round.
    from: u32,
    to: u32,
    /// It stops before the sample does, so it has to be faded out.
    cut_short: bool,
    /// From this moment of the file to `to`, the loop is blended into what leads up to
    /// `from`, over `fade` moments. Past the end of everything if it isn't.
    fade_from: u32,
    fade: u32,
    /// There is nothing before the loop to blend with: the end fades out instead, and the
    /// first `rise` moments of the loop fade in.
    dips: bool,
    rise: u32,
}

/// Every loop is blended over at least this many moments, 2 ms, which takes a click away
/// without doing anything else to the sound (#67). A very short loop only over an eighth of
/// itself, as it may be a single wave.
const LEAST_FADE: u32 = 96;

/// How many moments at the end of a loop are blended into what leads up to it. Only as much
/// as there is before the loop to blend with.
fn fade_length(slot: &Slot, looping: bool, from: u32, to: u32) -> u32 {
    if !looping || to <= from {
        return 0;
    }
    let wanted = u64::from(to - from) * u64::from(slot.loop_fade.min(100)) / 100;
    (wanted as u32)
        .max(LEAST_FADE.min((to - from) / 8))
        .min(from)
}

/// For a loop with too little before it to blend with, as one over a whole file: how long
/// its end fades out and its start fades in. None if it can be blended.
fn dip_lengths(slot: &Slot, from: u32, to: u32) -> Option<(u32, u32)> {
    let long = to.saturating_sub(from);
    let least = LEAST_FADE.min(long / 8);
    if slot.mode != LOOP || long == 0 || from >= least {
        return None;
    }
    let wanted = u64::from(long) * u64::from(slot.loop_fade.min(100)) / 100;
    Some(((wanted as u32).clamp(least, long / 2), least))
}

impl<'a> Playing<'a> {
    /// None if there is nothing to play. `voice` and `age` say whose ring to use.
    fn new(source: &Source<'a>, slot: &Slot, voice: usize, age: u32) -> Option<Self> {
        let number = usize::from(slot.sample).checked_sub(1)?;
        let info = source.bank.get(number)?;
        let (channels, frames) = (usize::from(info.channels), info.frames);
        if channels == 0 || frames == 0 {
            return None;
        }
        let data = source
            .data
            .get(info.start as usize..)?
            .get(..info.values())?;
        let head = (info.values() / channels) as u32;
        let (ring, filled) = if head < frames {
            source.streamed.ring(voice, age)
        } else {
            (&[][..], 0)
        };
        let (looping, from, to) = range(slot, info);
        // What leads up to a loop that starts behind the head isn't in memory, so then the
        // two are blended as they are read into the ring (stream.rs), not here.
        let dip = dip_lengths(slot, from, to).filter(|_| looping);
        let (fade, rise) = dip.unwrap_or_else(|| (fade_length(slot, looping, from, to), 0));
        let in_ring = head < frames && from > head;
        let fade_from = if fade > 0 && !in_ring {
            to - fade
        } else {
            u32::MAX
        };
        Some(Self {
            data,
            head,
            ring,
            filled,
            missed: core::cell::Cell::new(false),
            channels,
            frames,
            looping,
            from,
            to,
            cut_short: !looping && to < frames,
            fade_from,
            fade,
            dips: dip.is_some(),
            rise,
        })
    }

    fn streamed(&self) -> bool {
        self.head < self.frames
    }

    /// One moment of the sample, going round the loop if there is one.
    ///
    /// Here and below `STEREO` is whether it has two channels and `STREAMED` whether part
    /// of it is in the ring. They are settled before the mixing starts, so that the code for
    /// each moment doesn't have to ask (issue #78).
    #[inline(always)]
    fn moment<const STEREO: bool, const STREAMED: bool>(&self, at: u32) -> [f32; 2] {
        if STREAMED {
            return self.moment_streamed::<STEREO>(at);
        }
        let at = if self.looping && at >= self.to {
            (self.from + (at - self.to)).min(self.to - 1)
        } else {
            at.min(self.frames - 1)
        };
        let value = self.values::<STEREO>(self.data, at as usize);
        self.blended::<STEREO>(at, value)
    }

    /// `value` of the file's moment `at`, crossfaded if that is near the end of the loop.
    /// The last moment of the loop becomes the one before its start, which the first one
    /// follows as it did in the file.
    #[inline(always)]
    fn blended<const STEREO: bool>(&self, at: u32, value: [f32; 2]) -> [f32; 2] {
        if at.wrapping_sub(self.from) < self.rise {
            let share = (at - self.from) as f32 / self.rise as f32;
            return value.map(|side| side * share);
        }
        if at < self.fade_from {
            return value;
        }
        if self.dips {
            let share = (self.to - 1 - at.min(self.to - 1)) as f32 / self.fade as f32;
            return value.map(|side| side * share);
        }
        let before = at - (self.to - self.from);
        let other = self.values::<STEREO>(self.data, before as usize);
        let share = (at - self.fade_from + 1) as f32 / self.fade as f32;
        [0, 1].map(|side| value[side] + (other[side] - value[side]) * share)
    }

    /// Here `at` counts on through loops: see [`crate::stream`].
    fn moment_streamed<const STEREO: bool>(&self, at: u32) -> [f32; 2] {
        let at = if self.looping {
            at
        } else {
            at.min(self.frames - 1)
        };
        let file = in_file(at, self.looping, self.from, self.to);
        if file < self.head {
            let value = self.values::<STEREO>(self.data, file as usize);
            return self.blended::<STEREO>(file, value);
        }
        let size = (RING / if STEREO { 2 } else { 1 }) as u32;
        if at >= self.filled || self.ring.is_empty() || self.filled - at > size {
            self.missed.set(true);
            return [0.0; 2];
        }
        let value = self.values::<STEREO>(self.ring, (at % size) as usize);
        self.blended::<STEREO>(file, value)
    }

    #[inline(always)]
    fn values<const STEREO: bool>(&self, from: &[i16], moment: usize) -> [f32; 2] {
        if STEREO {
            let at = moment * 2;
            [from[at], from[at + 1]].map(|value| f32::from(value) / 32768.0)
        } else {
            [f32::from(from[moment]) / 32768.0; 2]
        }
    }

    /// The four moments around `at`, from those around `before`. Most were there already.
    #[inline(always)]
    fn slide<const STEREO: bool, const STREAMED: bool>(
        &self,
        window: &mut [[f32; 2]; 4],
        before: u32,
        at: u32,
    ) {
        let moved = at.wrapping_sub(before);
        let [_, second, third, fourth] = *window;
        *window = if before != NO_WINDOW && moved == 1 {
            [
                second,
                third,
                fourth,
                self.moment::<STEREO, STREAMED>(at + 2),
            ]
        } else if before != NO_WINDOW && moved == 2 {
            [
                third,
                fourth,
                self.moment::<STEREO, STREAMED>(at + 1),
                self.moment::<STEREO, STREAMED>(at + 2),
            ]
        } else {
            [
                self.moment::<STEREO, STREAMED>(at.saturating_sub(1)),
                self.moment::<STEREO, STREAMED>(at),
                self.moment::<STEREO, STREAMED>(at + 1),
                self.moment::<STEREO, STREAMED>(at + 2),
            ]
        };
    }

    /// Left and right between two moments, `part` 2^32nds of the way.
    #[inline(always)]
    fn value<const STEREO: bool>(window: &[[f32; 2]; 4], part: u32) -> [f32; 2] {
        let [before, from, to, after] = window;
        if part == 0 {
            return *from;
        }
        let part = part as f32 * (1.0 / 4_294_967_296.0);
        let left = between(before[0], from[0], to[0], after[0], part);
        let right = if STEREO {
            between(before[1], from[1], to[1], after[1], part)
        } else {
            left
        };
        [left, right]
    }
}

/// Whether the sound goes round, and the part of the sample that it plays.
fn range(slot: &Slot, info: &SampleInfo) -> (bool, u32, u32) {
    let looping = slot.mode >= LOOP;
    let end = if slot.end > 0 {
        slot.end.min(info.frames)
    } else {
        info.frames
    };
    let (from, to) = if slot.loop_to > slot.loop_from {
        (slot.loop_from, slot.loop_to)
    } else {
        (info.loop_start, info.loop_end)
    };
    let start = slot.start.min(end.saturating_sub(1));
    if looping && to > from && from < end && from >= start {
        (true, from, to.min(end))
    } else {
        (looping, start, end)
    }
}

/// A track of keys that isn't polyphonic. Kits have their choke groups for this.
fn one_at_a_time(track: &Track) -> bool {
    pads(track.kind) == 0 && track.voicing != POLY
}

impl Voice {
    /// Playing, and not being faded out.
    fn sounds(&self) -> bool {
        !matches!(self.stage, Stage::Off | Stage::Kill)
    }

    /// The envelope one moment later.
    #[inline(always)]
    fn envelope(&self, stage: Stage, level: f32) -> (Stage, f32) {
        match stage {
            Stage::Off => (stage, level),
            Stage::Attack => {
                let level = level + self.attack;
                if level >= 1.0 {
                    (Stage::Decay, 1.0)
                } else {
                    (stage, level)
                }
            }
            // No decay means it stays at full loudness.
            Stage::Decay if self.decay > 0.0 => {
                (stage, self.sustain + (level - self.sustain) * self.decay)
            }
            Stage::Decay => (stage, level),
            Stage::Release => {
                let level = level * self.release;
                let stage = if level < 0.0002 { Stage::Off } else { stage };
                (stage, level)
            }
            Stage::Kill => {
                let level = level - self.fade;
                if level <= 0.0 {
                    (Stage::Off, 0.0)
                } else {
                    (stage, level)
                }
            }
        }
    }

    /// Its filter, worked out again only when it is another one than before.
    fn filter_for(&mut self, wanted: (u8, u8, u8)) -> Filter {
        if !self.filter.is_for(wanted) {
            self.filter = Filter::new(wanted);
        }
        self.filter
    }

    /// Left and right loudness, as the mixer has them now.
    #[inline]
    fn gain(&self, track: &Track, slot: &Slot, moved: &Moved) -> [f32; 2] {
        let level = if track.mute != 0 {
            0.0
        } else {
            self.loudness * moved.volume * f32::from(slot.volume) / 100.0 * f32::from(track.volume)
                / 100.0
        };
        let pan = [slot.pan, track.pan].map(|pan| f32::from(pan.clamp(-100, 100)) / 100.0);
        let pan = (pan[0] + pan[1] + moved.pan).clamp(-1.0, 1.0);
        [level * (1.0 - pan).min(1.0), level * (1.0 + pan).min(1.0)]
    }

    /// Go to this speed, over this time.
    #[inline]
    fn glide_to(&mut self, target: u64, ms: u16) {
        self.target = target;
        if ms == 0 || self.step == 0 || target == 0 {
            (self.step, self.slide) = (target, 0.0);
        } else {
            let octaves = libm::log2f(target as f32 / self.step as f32);
            self.slide = octaves / (f32::from(ms) * 48.0);
        }
    }

    /// What a glitch does to a note of this length once it has started, but for where it
    /// starts and its repeats.
    fn glitched(&mut self, glitch: Glitch, ticks: u32, tempo: u16) {
        if glitch.drop != 0 {
            self.fall_by(glitch.drop, ticks, tempo);
        }
        // Cut off dead, also a sound that would play to its end.
        if glitch.repeats == CUT && ticks > 0 {
            (self.held, self.ticks) = (true, (ticks / 4).max(3));
            self.release = curve(0);
        }
    }

    /// Move the pitch by this many semitones while a note this long sounds.
    fn fall_by(&mut self, semitones: i8, ticks: u32, tempo: u16) {
        let tempo = u32::from(tempo.clamp(200, 3000));
        let moments = ticks.max(1) as f32 * (TICK / BEAT) as f32 / tempo as f32;
        let octaves = f32::from(semitones) / 12.0;
        if self.step == 0 {
            self.step = self.target;
        }
        self.target = (self.target as f32 * libm::powf(2.0, octaves)) as u64;
        self.slide = octaves / moments;
    }

    /// The speed a little further on its way, this many moments later.
    fn slide_on(&mut self, moments: usize) {
        let step = self.step as f32 * libm::powf(2.0, self.slide * moments as f32);
        let target = self.target as f32;
        if (self.slide > 0.0 && step >= target) || (self.slide < 0.0 && step <= target) {
            (self.step, self.slide) = (self.target, 0.0);
        } else {
            self.step = step as u64;
        }
    }

    /// Adds this sound to `out`. `number` is which voice this is. True if part of the
    /// sample hadn't arrived from the card.
    fn render(
        &mut self,
        source: &Source,
        (number, tempo): (usize, u16),
        moved: &Moved,
        out: &mut [[f32; 2]],
    ) -> bool {
        let track = &source.project.tracks[usize::from(self.track)];
        let slot = &track.slots[usize::from(self.slot)];
        let Some(playing) = Playing::new(source, slot, number, self.age) else {
            self.stage = Stage::Off;
            return false;
        };
        let filter = self.filter_for(moved.filter(slot));
        let gain = self.gain(track, slot, moved);
        if self.slide != 0.0 {
            self.slide_on(out.len());
        }
        // The pitch is moved only while this piece is made.
        let own = self.step;
        if moved.pitch != 1.0 {
            self.step = (own as f32 * moved.pitch) as u64;
        }

        // A loop that follows the tempo.
        if slot.mode >= STRETCH {
            let ratio = loop_ratio(source, slot, tempo);
            if slot.mode == STRETCH {
                self.mix_stretched(&playing, ratio, gain, out);
                self.step = own;
                return playing.missed.get();
            }
            // Faster or slower as a whole, its pitch with it.
            let natural = natural_speed(source, slot).max(1);
            self.step = (ratio as f32 * (self.step as f32 / natural as f32)) as u64;
        }
        // At exactly the sample's own speed, from a whole moment on: nothing lies between
        // two moments, so there is no curve to draw.
        let exact = self.step == 1 << 32 && self.position as u32 == 0;
        if self.backwards {
            self.mix_backwards(&playing, gain, out);
            self.step = own;
            return false;
        }
        let mix = match (playing.channels == 2, playing.streamed(), exact) {
            (true, false, false) => Self::mix::<true, false, false>,
            (false, false, false) => Self::mix::<false, false, false>,
            (true, true, false) => Self::mix::<true, true, false>,
            (false, true, false) => Self::mix::<false, true, false>,
            (true, false, true) => Self::mix::<true, false, true>,
            (false, false, true) => Self::mix::<false, false, true>,
            (true, true, true) => Self::mix::<true, true, true>,
            (false, true, true) => Self::mix::<false, true, true>,
        };
        // Most pieces of most sounds are nowhere near an end or a fade, and have a quicker
        // way (#150).
        if !exact && filter.kind == NO_FILTER && self.plain(&playing, out.len()) {
            if playing.channels == 2 {
                self.mix_plain::<2>(&playing, gain, out);
            } else {
                self.mix_plain::<1>(&playing, gain, out);
            }
        } else {
            mix(self, &playing, &filter, gain, out);
        }
        self.step = own;
        playing.missed.get()
    }

    /// Whether everything that this many moments read is in memory, just as it was recorded:
    /// no end, no jump back and no fade is near.
    fn plain(&self, playing: &Playing, moments: usize) -> bool {
        let first = (self.position >> 32) as u32;
        let over = self
            .position
            .saturating_add(self.step.saturating_mul(moments as u64));
        // The curve reads one moment back, and two on.
        let back = if playing.rise > 0 {
            playing.from + playing.rise
        } else {
            0
        };
        let on = playing.to.min(playing.fade_from).min(playing.frames);
        !playing.streamed()
            && !playing.cut_short
            && first > back
            && (over >> 32) + 3 < u64::from(on)
    }

    /// [`Voice::mix`] for a piece that is [`Voice::plain`], without a filter and not at the
    /// sample's own speed: it has nothing to ask at each moment.
    fn mix_plain<const CHANNELS: usize>(
        &mut self,
        playing: &Playing,
        gain: [f32; 2],
        out: &mut [[f32; 2]],
    ) {
        let data = playing.data.as_chunks::<CHANNELS>().0;
        let (mut stage, mut level, mut position) = (self.stage, self.level, self.position);
        let step = self.step;
        for moment in out {
            if stage == Stage::Off {
                break;
            }
            (stage, level) = self.envelope(stage, level);
            let before = (position >> 32) as usize - 1;
            let around = data.get(before..).and_then(<[_]>::first_chunk::<4>);
            let Some(around) = around else {
                break;
            };
            let part = position as u32 as f32 * (1.0 / 4_294_967_296.0);
            let side = |side: usize| {
                let [before, from, to, after] =
                    around.map(|values| f32::from(values[side]) / 32768.0);
                between(before, from, to, after, part)
            };
            // Exactly on a moment there is no curve to draw.
            let [left, right] = if position as u32 == 0 {
                [around[1][0], around[1][CHANNELS - 1]].map(|value| f32::from(value) / 32768.0)
            } else {
                [side(0), side(CHANNELS - 1)]
            };
            moment[0] += left * level * gain[0];
            moment[1] += right * level * gain[1];
            position += step;
        }
        (self.stage, self.level, self.position) = (stage, level, position);
        // The other way fills it anew when it is its turn again.
        self.window_at = NO_WINDOW;
    }

    /// The same for a track that makes its sound another way than playing its sample.
    fn render_made(
        &mut self,
        source: &Source,
        made: &mut Made,
        number: usize,
        moved: &Moved,
        out: &mut [[f32; 2]],
    ) {
        let track = &source.project.tracks[usize::from(self.track)];
        let slot = &track.slots[usize::from(self.slot)];
        if self.slide != 0.0 {
            self.slide_on(out.len());
        }
        let mut raw = [[0.0; 2]; BLOCK];
        let raw = &mut raw[..out.len()];
        let step = (self.step as f32 * moved.pitch) as u64;
        // Where the waves or the grains come from, moved.
        let mut own = track.own;
        if moved.shape != 0.0 {
            let (places, most): (&[usize], f32) = match track.kind {
                WAVETABLE => (&[FIRST_WAVE, SECOND_WAVE], 1000.0),
                RINGS => (&[POSITION_OF_STRIKE], 100.0),
                _ => (&[POSITION], 1000.0),
            };
            for &place in places {
                let at = f32::from(own[place]) + moved.shape * most;
                own[place] = at.clamp(0.0, most) as u16;
            }
        }
        if track.kind == WAVETABLE {
            let second = &track.slots[1];
            let tables = [slot, second].map(|slot| waves_of(source, slot));
            let apart = libm::exp2f(f32::from(second.tune - slot.tune) / 1200.0);
            let notes = &mut made.oscillators[number];
            notes.render(tables, &own, (step, apart), raw);
        } else if track.kind == RINGS {
            let turns = step as f32 / 4_294_967_296.0;
            made.rings.render(number, &own, turns, raw);
        } else {
            let Some(buffer) = grains_of(source, slot) else {
                self.stage = Stage::Off;
                return;
            };
            made.clouds.render(number, &buffer, &own, step, raw);
        }
        self.filter_for(moved.filter(slot));
        self.shape(raw, self.gain(track, slot, moved), out);
    }

    /// Filter, envelope and loudness on sound that was already made.
    #[inline]
    fn shape(&mut self, raw: &[[f32; 2]], gain: [f32; 2], out: &mut [[f32; 2]]) {
        let (mut stage, mut level) = (self.stage, self.level);
        let filter = self.filter;
        for (moment, sides) in out.iter_mut().zip(raw) {
            if stage == Stage::Off {
                break;
            }
            (stage, level) = self.envelope(stage, level);
            for side in 0..2 {
                let mut value = sides[side];
                if filter.kind != NO_FILTER {
                    value = filter.run(&mut self.memory[side], value);
                }
                moment[side] += value * level * gain[side];
            }
        }
        (self.stage, self.level) = (stage, level);
    }

    /// A sample that plays from its end to its start, which only one that is all in memory
    /// does. It is rare, so it isn't written for speed.
    fn mix_backwards(&mut self, playing: &Playing, gain: [f32; 2], out: &mut [[f32; 2]]) {
        let last = playing.to.saturating_sub(1);
        let mut raw = [[0.0; 2]; BLOCK];
        let raw = &mut raw[..out.len()];
        for moment in raw.iter_mut() {
            let back = (self.position >> 32) as u32;
            // Its last moments here are the sample's first: fade, or it clicks.
            let left = last.saturating_sub(back).saturating_sub(playing.from);
            let share = (left as f32 / KILL_FRAMES).min(1.0);
            let at = last.saturating_sub(back) as usize;
            let next = at.saturating_sub(1).max(playing.from as usize);
            let between = self.position as u32 as f32 / 4_294_967_296.0;
            let (one, other) = if playing.channels == 2 {
                let value = |at| playing.values::<true>(playing.data, at);
                (value(at), value(next))
            } else {
                let value = |at| playing.values::<false>(playing.data, at);
                (value(at), value(next))
            };
            *moment = [0, 1].map(|side| (one[side] + (other[side] - one[side]) * between) * share);
            if left > 0 {
                self.position += self.step;
            }
        }
        let ended = (self.position >> 32) as u32 >= last.saturating_sub(playing.from);
        self.shape(raw, gain, out);
        if ended {
            self.stage = Stage::Off;
        }
    }

    /// The moments of [`Voice::render`]. It is compiled once for each kind of sample.
    fn mix<const STEREO: bool, const STREAMED: bool, const EXACT: bool>(
        &mut self,
        playing: &Playing,
        filter: &Filter,
        gain: [f32; 2],
        out: &mut [[f32; 2]],
    ) {
        // Kept here while we work, which the compiler handles much better.
        let (mut stage, mut level, mut position) = (self.stage, self.level, self.position);
        let (mut window, mut window_at) = (self.window, self.window_at);
        let step = self.step;
        // A streamed loop counts on instead of jumping back, and never ends.
        let wraps = playing.looping && !STREAMED;
        let end = if playing.looping && !wraps {
            u64::MAX
        } else {
            u64::from(playing.to) << 32
        };
        let length = u64::from(playing.to - playing.from) << 32;
        // Stopping in the middle of a sample would click.
        let last = if playing.cut_short {
            end.saturating_sub((step as f32 * KILL_FRAMES) as u64)
        } else {
            u64::MAX
        };

        for moment in out {
            if stage == Stage::Off {
                break;
            }
            (stage, level) = self.envelope(stage, level);
            if position >= last && !matches!(stage, Stage::Kill | Stage::Off) {
                self.fade = level / KILL_FRAMES;
                stage = Stage::Kill;
            }
            if position >= end {
                stage = Stage::Off;
                break;
            }
            let at = (position >> 32) as u32;
            let [mut left, mut right] = if EXACT {
                playing.moment::<STEREO, STREAMED>(at)
            } else {
                if at != window_at {
                    playing.slide::<STEREO, STREAMED>(&mut window, window_at, at);
                    window_at = at;
                }
                Playing::value::<STEREO>(&window, position as u32)
            };
            if filter.kind != NO_FILTER {
                left = filter.run(&mut self.memory[0], left);
                // Both sides of a mono sample are the same, and so is what the filter
                // makes of them.
                if STEREO {
                    right = filter.run(&mut self.memory[1], right);
                } else {
                    right = left;
                    self.memory[1] = self.memory[0];
                }
            }
            moment[0] += left * level * gain[0];
            moment[1] += right * level * gain[1];
            position += step;
            if wraps {
                while position >= end {
                    position -= length;
                }
            }
        }
        (self.stage, self.level, self.position) = (stage, level, position);
        // Not kept up to date at the exact speed, so a glide from there fills it anew.
        let window_at = if EXACT { NO_WINDOW } else { window_at };
        (self.window, self.window_at) = (window, window_at);
    }
}

/// What the voices of granular, wavetable and resonator tracks remember besides, a place for each.
#[cfg_attr(test, derive(Debug))]
struct Made {
    clouds: Clouds<VOICES>,
    oscillators: [Oscillators; VOICES],
    rings: Rings,
}

impl Made {
    const NEW: Self = Self {
        clouds: Clouds::NEW,
        oscillators: [Oscillators::NEW; VOICES],
        rings: Rings::NEW,
    };
}

impl Made {
    /// A new note takes this voice.
    fn begin(&mut self, number: usize) {
        self.clouds.begin(number);
        self.oscillators[number] = Oscillators::NEW;
    }
}

/// Whether the engine makes the sound of this kind of track itself, not only plays samples.
fn is_made(kind: u8) -> bool {
    matches!(kind, GRANULAR | WAVETABLE | RINGS)
}

fn sample_of(source: &Source, slot: &Slot) -> Option<SampleInfo> {
    let number = usize::from(slot.sample).checked_sub(1)?;
    source.bank.get(number).copied()
}

/// The table of an oscillator, empty if it has none.
fn waves_of<'a>(source: &Source<'a>, slot: &Slot) -> &'a [i16] {
    let found = sample_of(source, slot).filter(|info| info.waves > 0);
    let data = found.and_then(|info| source.data.get(info.start as usize..)?.get(..info.values()));
    data.unwrap_or(&[])
}

/// What grains are taken from. Of a streamed sample only its start.
fn grains_of<'a>(source: &Source<'a>, slot: &Slot) -> Option<Buffer<'a>> {
    let info = sample_of(source, slot)?;
    let channels = usize::from(info.channels);
    let data = source
        .data
        .get(info.start as usize..)?
        .get(..info.values())?;
    let frames = data.len().checked_div(channels)?;
    (frames >= 2 && info.waves == 0).then_some(Buffer {
        data,
        channels,
        frames: frames as u32,
        rate: info.rate as f32 / RATE as f32,
    })
}

/// How many keys held at once are remembered, to drop back to.
const HELD: usize = 10;

/// The keys that are down on a track, with how hard each was hit, the latest last.
#[derive(Debug, Clone, Copy)]
struct Held {
    keys: [(u8, u8); HELD],
    count: usize,
}

impl Held {
    const NONE: Self = Self {
        keys: [(0, 0); HELD],
        count: 0,
    };

    fn remove(&mut self, key: u8) {
        if let Some(at) = self.keys[..self.count]
            .iter()
            .position(|held| held.0 == key)
        {
            self.keys.copy_within(at + 1..self.count, at);
            self.count -= 1;
        }
    }

    fn push(&mut self, key: u8, velocity: u8) {
        self.remove(key);
        if self.count == HELD {
            self.remove(self.keys[0].0);
        }
        self.keys[self.count] = (key, velocity);
        self.count += 1;
    }

    fn latest(&self) -> Option<(u8, u8)> {
        self.keys[..self.count].last().copied()
    }
}

/// A note about to start.
#[derive(Debug, Clone, Copy)]
struct Struck {
    key: u8,
    /// The key that was pressed for it, which is another one in a chord.
    by: u8,
    velocity: u8,
    /// Ticks until the sequencer lets go. 0 is not the sequencer's.
    ticks: u32,
    /// Another note of the track is still held, so mono and legato glide from it.
    over: bool,
    /// The notes of its chord, which sound together in mono and legato too. 1 is no chord.
    together: u8,
    glitch: Glitch,
}

/// How much a sound rises in each moment of its attack. With none it is there at once,
/// unless that would click.
fn attack_of(slot: &Slot, kind: u8, starts_inside: bool) -> f32 {
    // Starting in the middle of a sample would click, and so would a wave.
    let would_click = starts_inside || kind == WAVETABLE;
    match slot.attack {
        0 if would_click => 1.0 / 48.0,
        0 => 1.0,
        ms => 1.0 / (f32::from(ms) * 48.0),
    }
}

/// [`curve`] for a decay, where none stays at full loudness.
fn decay_of(ms: u16) -> f32 {
    if ms == 0 {
        0.0
    } else {
        curve(ms)
    }
}

/// The moment a sound starts at, and whether it plays backwards from there. For a glitch,
/// which the sounds that we make don't follow here.
fn starts_at(source: &Source, kind: u8, slot: &Slot, glitch: Glitch) -> (u32, bool) {
    if is_made(kind) {
        return (0, false);
    }
    let found = sample_of(source, slot);
    let Some(info) = found.filter(|_| glitch.start > 0 || glitch.backwards != 0) else {
        return (slot.start, false);
    };
    let (_, _, to) = range(slot, &info);
    let start = slot.start.min(to.saturating_sub(1));
    let into = (u64::from(to - start) * u64::from(glitch.start) / 100) as u32;
    // A long sample streams from the card, which only goes forwards, from what is in memory.
    if info.head > 0 {
        (
            start.max((start + into).min(info.head.saturating_sub(1))),
            false,
        )
    } else if glitch.backwards != 0 {
        // Counted back from its end.
        (into, true)
    } else {
        (start + into, false)
    }
}

/// The moments of a looping sound's sample for each moment of sound, so that it lasts its
/// beats.
fn loop_ratio(source: &Source, slot: &Slot, tempo: u16) -> u64 {
    sample_of(source, slot).map_or(1 << 32, |info| loop_ratio_of(&info, slot, tempo))
}

fn loop_ratio_of(info: &SampleInfo, slot: &Slot, tempo: u16) -> u64 {
    let (_, from, to) = range(slot, info);
    let frames = to.saturating_sub(from);
    let beats = stretch::beats(slot.beats, frames, info.rate, tempo);
    stretch::ratio(frames, beats, tempo)
}

/// The speed at which a sample sounds as it was made.
fn natural_speed(source: &Source, slot: &Slot) -> u64 {
    let rate = sample_of(source, slot).map_or(RATE, |info| info.rate);
    (u64::from(rate) << 32) / u64::from(RATE)
}

/// How fast to run through the sample of a sound for this note.
fn speed(source: &Source, kind: u8, slot: &Slot, key: u8) -> u64 {
    if kind == RINGS {
        return rings::speed(key, slot.tune);
    }
    if kind == WAVETABLE {
        return wavetable::speed(f32::from(key) + f32::from(slot.tune) / 100.0);
    }
    // Pads play their sample as it is, whatever their note.
    let away = if pads(kind) > 0 {
        0.0
    } else {
        f32::from(key) - f32::from(slot.root)
    };
    let semitones = (away + f32::from(slot.tune) / 100.0).clamp(-60.0, 60.0);
    // The sample's own rate is one more change of speed.
    let rate = usize::from(slot.sample)
        .checked_sub(1)
        .and_then(|number| source.bank.get(number))
        .map_or(RATE, |info| info.rate);
    let speed = libm::powf(2.0, semitones / 12.0) * (rate as f32 / RATE as f32);
    ((speed * 65536.0) as u64) << 16
}

#[derive(Debug, Clone, Copy, Default)]
struct Lane {
    pattern: u8,
    next: Option<u8>,
    /// `next` starts at the next bar, not when the pattern ends.
    soon: bool,
    /// The tick at which the pattern last started.
    origin: u32,
    /// How many times it has gone round since.
    rounds: u32,
}

impl Lane {
    const FIRST: Self = Self {
        pattern: 0,
        next: None,
        soon: false,
        origin: 0,
        rounds: 0,
    };
}

mod modulate;
mod play;
mod repeats;
mod stretched;
use modulate::{Moved, Played};
use play::{Waiting, WAITING};
use repeats::{Roll, ROLLS};
use stretched::Grains;

/// The part of the song after this one.
fn next_part(project: &Project, part: usize) -> usize {
    let (from, to) = project.song_loop();
    // Started behind the loop, it goes on to the song's end first.
    let over = part + 1 == to || part + 1 >= usize::from(project.song_len);
    if over {
        from
    } else {
        part + 1
    }
}

/// Where the chance of notes starts, and how loud it is before it is told.
const SEED: u32 = 0x2545_F491;
const QUIET: u32 = 5;

#[cfg_attr(test, derive(Debug))]
pub struct Engine {
    voices: [Voice; VOICES],
    made: Made,
    held: [Held; TRACKS],
    arps: [Arp; TRACKS],
    waiting: [Option<Waiting>; WAITING],
    rolls: [Option<Roll>; ROLLS],
    /// Moments since it last started playing, for the LFOs.
    clock: u32,
    /// The last note of each track, for what its sends go by.
    last: [Played; TRACKS],
    lanes: [Lane; TRACKS],
    /// The scene that was asked for and when, until its patterns have started. And when the
    /// song's part began.
    scene_next: Option<(u8, u32)>,
    part_start: u32,
    /// What the sweep's filter remembers.
    sweep: effects::State,
    /// What the compressors with a sidechain listen to.
    keys: Keys,
    /// The recording of what is played (#69).
    pub take: Take,
    /// Which of the sounds that take turns was last played, for each track and pad (#67).
    turns: [[u16; PADS]; TRACKS],
    block: [[f32; 2]; BLOCK],
    block_at: usize,
    playing: bool,
    /// Playing the song, and at which part.
    song: Option<usize>,
    part_end: u32,
    /// The tick that comes next.
    tick: u32,
    count: u32,
    /// Ticks since an arpeggiator started, while the sequencer is stopped.
    idle: u32,
    age: u32,
    random: u32,
    /// Master loudness in percent of what the audio chip can do.
    loudness: u32,
    /// Notes just recorded ahead of us, which were already heard: track, key, tick.
    heard: [Option<(u8, u8, u32)>; HEARD],
    /// Pieces of sound that had a hole because the card was behind.
    gaps: u32,
    /// Sounds at once, as far as the processor keeps up with them.
    most: usize,
    /// Sounds were just faded out, so the next timing still has them in it.
    settling: bool,
    /// The fills and holes since the card was last looked at, and whether it was behind.
    card_fills: u16,
    holes_seen: u32,
    card_behind: bool,
    /// Sounds faded out for taking too long to make.
    dropped: u32,
    /// The metronome, the click being made, and what of it goes into the block.
    click: click::Settings,
    clicking: click::Sound,
    clicks: [f32; BLOCK],
    /// Ticks still to count before the sequencer starts.
    counting: u32,
    nudge: i32,
    /// The channel, bend and pressure of the note that is being started by hand.
    touch: (u8, Express),
    /// A fill was asked for: its notes play until it is ended, or the engine stops.
    pub filling: bool,
    /// What the inserts remember, two for each track and two for the master.
    effects: [[effects::State; 2]; CHAINS],
    /// What each track and the master do during a fill.
    fills: [fill::State; CHAINS],
    /// For how many moments nothing has gone into or come out of each track's inserts.
    still: [u32; TRACKS],
    /// Where a track with inserts is mixed, before they change it.
    buses: [[[f32; 2]; BLOCK]; TRACKS],
    /// How loud each meter is, left and right, and for how many blocks the master was
    /// still too loud.
    levels: [[f32; 2]; METERS],
    clipped: u32,
    /// What goes to Out 1 to 3 alone, past the sends and the master's effects.
    direct: [[[f32; 2]; BLOCK]; 3],
    /// A track is sent to Out 1, which then has nothing of the master mix.
    out_1_alone: bool,
    /// Of the headphones and of Out 1 to 3.
    limiters: [Limiter; 4],
    /// Of each track, then of the master.
    eqs: [Eq; CHAINS],
    /// With Loud on, the four mixes and what is resampled are clipped instead, a moment at a
    /// time.
    loud: bool,
    clippers: [[Clipper; 2]; 5],
    /// This block as the outputs get it: the headphones, then Out 1 to 3. Worked out a
    /// block at a time, which takes far less than a moment at a time.
    frames: [[[i32; 2]; 4]; BLOCK],
    /// The volumes of the headphones and of everything, and of Out 1 to 3 on top of it.
    master: f32,
    outputs: [f32; 3],
    /// Memory for the delays, [`effects::MEMORY`] values. Without it they do nothing.
    delays: Option<&'static mut [i16]>,
    /// The shared reverb and delay.
    returns: Returns<BLOCK>,
    /// The sends' way to the second chip and back (#79).
    wire: Wire<BLOCK>,
    /// Memory for the reverb, [`crate::reverb::MEMORY`] values. Without it there is none.
    room: Option<&'static mut [f32]>,
}

impl Engine {
    pub const fn new() -> Self {
        Self {
            voices: [SILENT; VOICES],
            made: Made::NEW,
            held: [Held::NONE; TRACKS],
            arps: [Arp::NONE; TRACKS],
            waiting: [None; WAITING],
            rolls: [None; ROLLS],
            clock: 0,
            last: [Played::NONE; TRACKS],
            lanes: [Lane::FIRST; TRACKS],
            scene_next: None,
            part_start: 0,
            sweep: effects::State::NONE,
            keys: Keys::NONE,
            take: Take::NONE,
            turns: [[u16::MAX; PADS]; TRACKS],
            block: [[0.0; 2]; BLOCK],
            block_at: BLOCK,
            playing: false,
            song: None,
            part_end: 0,
            tick: 0,
            count: 0,
            idle: 0,
            age: 0,
            random: SEED,
            loudness: QUIET,
            heard: [None; HEARD],
            gaps: 0,
            most: MOST,
            settling: false,
            dropped: 0,
            card_fills: 0,
            holes_seen: 0,
            card_behind: false,
            click: click::Settings::DEFAULT,
            clicking: click::Sound::SILENT,
            clicks: [0.0; BLOCK],
            counting: 0,
            nudge: 0,
            touch: (0, Express::STILL),
            filling: false,
            effects: [[effects::State::NONE; 2]; CHAINS],
            fills: [fill::State::NONE; CHAINS],
            still: [0; TRACKS],
            buses: [[[0.0; 2]; BLOCK]; TRACKS],
            levels: [[0.0; 2]; METERS],
            clipped: 0,
            direct: [[[0.0; 2]; BLOCK]; 3],
            out_1_alone: false,
            limiters: [Limiter::OPEN; 4],
            loud: false,
            eqs: [Eq::NONE; CHAINS],
            clippers: [[Clipper::NONE; 2]; 5],
            frames: [[[0; 2]; 4]; BLOCK],
            master: 1.0,
            outputs: [1.0; 3],
            delays: None,
            returns: Returns::NONE,
            wire: Wire::NONE,
            room: None,
        }
    }

    /// The same as [`Engine::new`], built where it is to stay. A field at a time: one
    /// ready-made engine to copy from would take 4 KB of every build.
    pub fn new_in(place: &mut MaybeUninit<Self>) -> &mut Self {
        let new = place.as_mut_ptr();
        // Safe: every field is written, which `the_engine_built_in_place` checks.
        unsafe {
            for number in 0..VOICES {
                addr_of_mut!((*new).voices[number]).write(SILENT);
            }
            addr_of_mut!((*new).made).write_bytes(0, 1);
            addr_of_mut!((*new).held).write([Held::NONE; TRACKS]);
            addr_of_mut!((*new).arps).write([Arp::NONE; TRACKS]);
            addr_of_mut!((*new).waiting).write([None; WAITING]);
            addr_of_mut!((*new).lanes).write([Lane::FIRST; TRACKS]);
            addr_of_mut!((*new).scene_next).write(None);
            addr_of_mut!((*new).part_start).write(0);
            addr_of_mut!((*new).sweep).write(effects::State::NONE);
            addr_of_mut!((*new).keys).write(Keys::NONE);
            addr_of_mut!((*new).take).write(Take::NONE);
            addr_of_mut!((*new).turns).write([[u16::MAX; PADS]; TRACKS]);
            addr_of_mut!((*new).block).write_bytes(0, 1);
            addr_of_mut!((*new).block_at).write(BLOCK);
            addr_of_mut!((*new).playing).write(false);
            addr_of_mut!((*new).song).write(None);
            addr_of_mut!((*new).part_end).write(0);
            addr_of_mut!((*new).tick).write(0);
            addr_of_mut!((*new).count).write(0);
            addr_of_mut!((*new).idle).write(0);
            addr_of_mut!((*new).age).write(0);
            addr_of_mut!((*new).random).write(SEED);
            addr_of_mut!((*new).loudness).write(QUIET);
            addr_of_mut!((*new).heard).write([None; HEARD]);
            addr_of_mut!((*new).gaps).write(0);
            addr_of_mut!((*new).most).write(MOST);
            addr_of_mut!((*new).settling).write(false);
            addr_of_mut!((*new).dropped).write(0);
            addr_of_mut!((*new).card_fills).write(0);
            addr_of_mut!((*new).holes_seen).write(0);
            addr_of_mut!((*new).card_behind).write(false);
            addr_of_mut!((*new).click).write(click::Settings::DEFAULT);
            addr_of_mut!((*new).clicking).write(click::Sound::SILENT);
            addr_of_mut!((*new).clicks).write_bytes(0, 1);
            addr_of_mut!((*new).counting).write(0);
            addr_of_mut!((*new).nudge).write(0);
            addr_of_mut!((*new).touch).write((0, Express::STILL));
            addr_of_mut!((*new).filling).write(false);
            addr_of_mut!((*new).rolls).write([None; ROLLS]);
            addr_of_mut!((*new).clock).write(0);
            addr_of_mut!((*new).last).write([Played::NONE; TRACKS]);
            for number in 0..CHAINS {
                addr_of_mut!((*new).effects[number]).write([effects::State::NONE; 2]);
                addr_of_mut!((*new).fills[number]).write(fill::State::NONE);
            }
            addr_of_mut!((*new).still).write([0; TRACKS]);
            addr_of_mut!((*new).buses).write_bytes(0, 1);
            addr_of_mut!((*new).direct).write_bytes(0, 1);
            addr_of_mut!((*new).levels).write_bytes(0, 1);
            addr_of_mut!((*new).clipped).write(0);
            addr_of_mut!((*new).out_1_alone).write(false);
            addr_of_mut!((*new).limiters).write([Limiter::OPEN; 4]);
            addr_of_mut!((*new).loud).write(false);
            addr_of_mut!((*new).eqs).write([Eq::NONE; CHAINS]);
            addr_of_mut!((*new).clippers).write([[Clipper::NONE; 2]; 5]);
            addr_of_mut!((*new).frames).write([[[0; 2]; 4]; BLOCK]);
            addr_of_mut!((*new).master).write(1.0);
            addr_of_mut!((*new).outputs).write([1.0; 3]);
            addr_of_mut!((*new).delays).write(None);
            addr_of_mut!((*new).returns).write(Returns::NONE);
            addr_of_mut!((*new).wire).write(Wire::NONE);
            addr_of_mut!((*new).room).write(None);
            place.assume_init_mut()
        }
    }

    /// Give the delays their memory, [`effects::MEMORY`] values, followed by the stutters',
    /// [`fill::MEMORY`] more. Without those a stutter leaves the sound as it is.
    pub fn set_delay_memory(&mut self, memory: &'static mut [i16]) {
        self.delays = Some(memory);
    }

    /// Give the reverb its memory, [`reverb::MEMORY`] values.
    pub fn set_reverb_memory(&mut self, memory: &'static mut [f32]) {
        self.room = Some(memory);
    }

    /// Give the resonators their memory, [`rings::MEMORY`] values.
    pub fn set_rings_memory(&mut self, memory: &'static mut [f32]) {
        self.made.rings.set_memory(memory);
    }

    /// How often a sound had a hole because the card was behind.
    pub fn gaps(&self) -> u32 {
        self.gaps
    }

    /// How many sounds were faded out because making them took too long.
    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Tell how long the last piece of sound took to make, in percent of its playing time.
    /// Too long fades out as many sounds as it takes, and no more are started than that.
    pub fn keep_up(&mut self, load: u32) {
        self.keep_card_up();
        if core::mem::take(&mut self.settling) {
            return;
        }
        let sounding = self.sounding();
        if load > TOO_SLOW {
            let over = (sounding * (load - TOO_SLOW) as usize).div_ceil(load as usize);
            self.most = (sounding - over).max(FEWEST);
            for _ in self.most..sounding {
                self.fade_oldest();
                self.dropped += 1;
                self.settling = true;
            }
        } else if load < EASY && sounding >= self.most && self.most < MOST {
            self.most += 1;
        }
    }

    /// When the card stays behind, one of the voices that it leaves with holes goes, as
    /// holes are worse than a voice less (#116).
    fn keep_card_up(&mut self) {
        self.card_fills += 1;
        if self.card_fills < CARD_LOOK_FILLS {
            return;
        }
        self.card_fills = 0;
        let behind = self.gaps.wrapping_sub(self.holes_seen) >= TOO_MANY_HOLES;
        self.holes_seen = self.gaps;
        if behind && self.card_behind {
            let starved = self.voices.iter_mut().filter(|voice| voice.starved);
            if fade_first(starved) {
                self.dropped += 1;
            }
        }
        self.card_behind = behind;
        for voice in &mut self.voices {
            voice.starved = false;
        }
    }

    /// Sounds that aren't on their way out already.
    fn sounding(&self) -> usize {
        self.voices.iter().filter(|voice| voice.sounds()).count()
    }

    fn fade_oldest(&mut self) {
        fade_first(self.voices.iter_mut());
    }

    /// What a voice needs from the card, if it plays a streamed sample.
    pub fn need(&self, voice: usize, project: &Project, bank: &Bank) -> Option<Need> {
        let voice = self
            .voices
            .get(voice)
            .filter(|playing| playing.stage != Stage::Off)?;
        let track = &project.tracks[usize::from(voice.track)];
        if is_made(track.kind) {
            return None;
        }
        let slot = &track.slots[usize::from(voice.slot)];
        let number = usize::from(slot.sample).checked_sub(1)?;
        let info = bank.get(number)?;
        if info.channels == 0 || info.head == 0 || info.head >= info.frames {
            return None;
        }
        let (looping, from, to) = range(slot, info);
        let in_ring = from > info.head;
        Some(Need {
            fade: if in_ring {
                fade_length(slot, looping, from, to)
            } else {
                0
            },
            age: voice.age,
            stored: info.stored,
            channels: info.channels,
            frames: info.frames,
            head: info.head,
            at: if slot.mode == STRETCH {
                ((voice.position >> 32) as u32).saturating_sub(stretched::BACK)
            } else {
                (voice.position >> 32) as u32
            },
            step: if slot.mode >= STRETCH {
                loop_ratio_of(info, slot, project.tempo)
            } else {
                voice.step
            },
            looping,
            from,
            to,
        })
    }

    pub fn set_loudness(&mut self, percent: u32) {
        self.loudness = percent.min(LOUDEST);
    }

    /// The volumes that the screens have, in percent: of everything, and of Out 1 to 3 on
    /// top of that.
    pub fn set_volumes(&mut self, master: u8, outputs: [u8; 3]) {
        fn part(percent: u8) -> f32 {
            f32::from(percent.min(100)) / 100.0
        }
        self.master = part(master);
        self.outputs = outputs.map(part);
    }

    pub fn loudness(&self) -> u32 {
        self.loudness
    }

    /// How many voices are making sound.
    pub fn voices_on(&self) -> usize {
        self.voices
            .iter()
            .filter(|voice| voice.stage != Stage::Off)
            .count()
    }

    /// What moves with the sound in insert `n` of a chain, for its picture.
    pub fn insert_now(&self, chain: usize, n: usize) -> effects::Moving {
        self.effects[chain][n].now()
    }

    /// How loud a meter is, left and right, 1 being as loud as it can be. Those of the
    /// tracks are numbered as they are, after their inserts and volume.
    pub fn level(&self, meter: usize) -> [f32; 2] {
        self.levels[meter]
    }

    /// The master mix was too loud just now, and had to be turned down.
    pub fn clipping(&self) -> bool {
        self.clipped > 0
    }

    fn fall(&mut self) {
        for side in self.levels.iter_mut().flatten() {
            *side *= FALL;
        }
        self.clipped = self.clipped.saturating_sub(1);
    }

    /// Ticks played since [`Engine::play`].
    pub fn ticks(&self) -> u32 {
        self.tick
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn pattern(&self, track: usize) -> usize {
        usize::from(self.lanes[track].pattern)
    }

    /// The pattern that comes after the one playing, if another was asked for.
    pub fn queued(&self, track: usize) -> Option<usize> {
        self.lanes[track].next.map(usize::from)
    }

    /// The part of the song that is playing.
    pub fn part(&self) -> Option<usize> {
        self.song
    }

    /// Change the pattern: now when stopped, otherwise when the one playing ends.
    pub fn queue(&mut self, track: usize, pattern: usize) {
        if pattern < PATTERNS {
            // A single pattern is not a change of scene.
            self.scene_next = None;
            let lane = &mut self.lanes[track];
            if self.playing {
                (lane.next, lane.soon) = (Some(pattern as u8), false);
            } else {
                (lane.pattern, lane.next) = (pattern as u8, None);
            }
        }
    }

    pub fn queue_scene(&mut self, project: &Project, scene: usize) {
        if let Some(patterns) = project.scenes.get(scene) {
            for (track, pattern) in patterns.iter().enumerate() {
                self.queue(track, usize::from(*pattern));
            }
            if self.playing {
                self.scene_next = Some((scene as u8, self.tick));
            }
        }
    }

    /// The change of scene that is ahead, if one is.
    fn coming(&self, project: &Project) -> Option<Coming> {
        if let Some(part) = self.song {
            let scene = project.song[next_part(project, part)].scene;
            return Some(Coming {
                scene: usize::from(scene),
                end: self.part_end,
                known: self.part_start,
            });
        }
        let (scene, known) = self.scene_next?;
        // When the last of the tracks has changed.
        let end = self
            .lanes
            .iter()
            .zip(&project.tracks)
            .filter(|(lane, _)| lane.next.is_some())
            .map(|(lane, track)| {
                if lane.soon {
                    return self.tick.next_multiple_of(BAR);
                }
                let long = track.patterns[usize::from(lane.pattern)].ticks().max(1);
                let played = self.tick.saturating_sub(lane.origin);
                lane.origin + played.div_ceil(long).max(1) * long
            })
            .max()?;
        Some(Coming {
            scene: usize::from(scene),
            end,
            known,
        })
    }

    /// What is heard of a change of scene at this tick.
    fn way(&self, project: &Project, tick: u32) -> Option<Way> {
        if !self.playing || self.counting > 0 {
            return None;
        }
        self.coming(project)?.way(project, tick)
    }

    /// What waits for its pattern to end starts at the next bar instead.
    pub fn at_next_bar(&mut self) {
        for lane in &mut self.lanes {
            lane.soon = lane.next.is_some();
        }
    }

    /// Start from the beginning of the patterns, or of the song.
    pub fn play(&mut self, project: &Project, song: bool) {
        (self.playing, self.tick, self.heard) = (true, 0, [None; HEARD]);
        // What still sounds began before the clock starts again.
        for voice in &mut self.voices {
            voice.note.born = voice.note.born.wrapping_sub(self.clock);
        }
        (self.clock, self.last) = (0, [Played::NONE; TRACKS]);
        self.counting = 0;
        self.scene_next = None;
        // The first tick is right now.
        self.count = TICK;
        for lane in &mut self.lanes {
            (lane.origin, lane.rounds) = (0, 0);
            if let Some(next) = lane.next.take() {
                lane.pattern = next;
            }
        }
        self.song = (song && project.song_len > 0).then_some(0);
        if self.song.is_some() {
            self.start_part(project, 0);
        }
    }

    pub fn set_click(&mut self, click: click::Settings) {
        self.click = click;
    }

    /// Right after [`Engine::play`]: click for the bars set before the sequencer starts.
    pub fn count_in(&mut self) {
        self.counting = u32::from(self.click.count_in) * BAR;
    }

    /// Ticks of the count-in that are still to come.
    pub fn counting(&self) -> u32 {
        self.counting
    }

    /// Carry on from this many ticks after the start.
    pub fn seek(&mut self, project: &Project, tick: u32) {
        self.heard = [None; HEARD];
        // The clock may go back past where a pattern last started. Its place is counted
        // from the start again, and the next tick brings it up to date.
        for lane in &mut self.lanes {
            (lane.origin, lane.rounds) = (0, 0);
        }
        if self.song.is_some() {
            // Walk the song to the part that holds it.
            self.tick = 0;
            for part in 0..usize::from(project.song_len).min(SONG) {
                self.start_part(project, part);
                if tick < self.part_end {
                    break;
                }
                self.tick = self.part_end;
            }
        }
        self.tick = tick;
    }

    /// Run the sequencer this much faster or slower than the song says, in tenths of a beat
    /// a minute, to stay with a clock from outside.
    pub fn set_nudge(&mut self, tenths: i32) {
        self.nudge = tenths;
    }

    pub fn stop(&mut self) {
        self.nudge = 0;
        self.take.stop();
        self.playing = false;
        self.filling = false;
        self.counting = 0;
        self.scene_next = None;
        self.block_at = BLOCK;
        self.arps = [Arp::NONE; TRACKS];
        self.waiting = [None; WAITING];
        self.rolls = [None; ROLLS];
        for voice in &mut self.voices {
            voice.ticks = 0;
            voice.held = false;
            if matches!(voice.stage, Stage::Attack | Stage::Decay) {
                voice.stage = Stage::Release;
            }
        }
    }

    /// Stop a track's sounds at once, without a fade, as its sounds are about to change.
    pub fn cut_track(&mut self, track: usize) {
        for (number, voice) in self.voices.iter_mut().enumerate() {
            if usize::from(voice.track) == track {
                self.made.clouds.end(number);
                self.made.rings.end(number);
                *voice = SILENT;
            }
        }
        if let Some(held) = self.held.get_mut(track) {
            *held = Held::NONE;
            self.arps[track] = Arp::NONE;
        }
        self.drop_waiting(|waits| waits.is_of(track));
    }

    /// Fade everything out, also sounds that play to the end.
    pub fn silence(&mut self) {
        self.stop();
        self.voices.iter_mut().for_each(kill);
    }

    /// Forget every sound at once, without a fade. For when the samples are about to move.
    pub fn cut(&mut self) {
        self.stop();
        self.voices = [SILENT; VOICES];
        self.made.clouds.clear();
        self.made.rings.clear();
        self.held = [Held::NONE; TRACKS];
        self.block = [[0.0; 2]; BLOCK];
        self.block_at = BLOCK;
        self.effects = [[effects::State::NONE; 2]; CHAINS];
        self.returns = Returns::NONE;
        self.wire = Wire::NONE;
    }

    fn start_part(&mut self, project: &Project, part: usize) {
        let len = usize::from(project.song_len).min(SONG);
        let part = part % len.max(1);
        self.song = Some(part);
        let Part { scene, repeats } = project.song[part];
        let patterns = project.scenes[usize::from(scene).min(SCENES - 1)];
        let mut longest = 0;
        for ((lane, pattern), track) in self.lanes.iter_mut().zip(patterns).zip(&project.tracks) {
            let pattern = usize::from(pattern).min(PATTERNS - 1);
            (lane.pattern, lane.next) = (pattern as u8, None);
            (lane.origin, lane.rounds) = (self.tick, 0);
            longest = longest.max(track.patterns[pattern].ticks());
        }
        self.part_start = self.tick;
        self.part_end = self.tick + longest * u32::from(repeats.max(1));
    }

    /// Start a sound. A pad or key holds it until [`Engine::note_off`].
    pub fn note_on(&mut self, source: &Source, track: usize, key: u8, velocity: u8) {
        let Some(held) = self.held.get_mut(track) else {
            return;
        };
        held.remove(key);
        let over = held.count > 0;
        held.push(key, velocity);
        if chords::plays_arp(&source.project.tracks[track]) {
            self.press_arp(source.project, track, key, velocity);
            return;
        }
        let struck = Struck {
            key,
            by: key,
            velocity,
            ticks: 0,
            over,
            together: 1,
            glitch: Glitch::NONE,
        };
        self.strike(source, track, struck);
    }

    /// The notes that are started by hand from here on are played by this MIDI channel
    /// (from 1, 0 is none), and bent and pressed like this.
    pub fn set_touch(&mut self, channel: u8, express: Express) {
        self.touch = (channel, express);
    }

    /// The keys of this channel that are still held are bent and pressed like this now.
    pub fn express(&mut self, channel: u8, express: Express) {
        for voice in &mut self.voices {
            let held = voice.ticks == 0 && matches!(voice.stage, Stage::Attack | Stage::Decay);
            if held && voice.channel == channel {
                voice.note.express = express;
            }
        }
    }

    /// What was recorded for this tick of a pattern moves the sequencer's notes.
    fn replay(
        &mut self,
        project: &Project,
        (track, pattern): (usize, usize),
        (now, backwards): (u32, bool),
    ) {
        let length = project.tracks[track].patterns[pattern].ticks();
        let now = now % length;
        let tick = if backwards {
            when::mirrored(now, length)
        } else {
            now
        };
        for one in project.moves.at(moves::place(track, pattern), tick) {
            for voice in &mut self.voices {
                if voice.ticks > 0 && usize::from(voice.track) == track && voice.key == one.key {
                    voice.note.express.set(one.what, one.value);
                }
            }
        }
    }

    /// A pad or key is let go. In mono and legato the latest of those still held takes over.
    pub fn note_off(&mut self, source: &Source, track: usize, key: u8) {
        let Some(held) = self.held.get_mut(track) else {
            return;
        };
        held.remove(key);
        let back = held.latest();
        let of = &source.project.tracks[track];
        self.arps[track].let_go(key, of.play.hold);
        self.let_go_waiting(source.project, track, key);
        let takes_over = one_at_a_time(of) && !chords::plays_arp(of);
        let lead = self.lead(track).filter(|&n| {
            let voice = &self.voices[n];
            voice.key == key && voice.ticks == 0
        });
        if let (Some((key, velocity)), Some(_), true) = (back, lead, takes_over) {
            let struck = Struck {
                key,
                by: key,
                velocity,
                ticks: 0,
                over: true,
                together: 1,
                glitch: Glitch::NONE,
            };
            self.strike(source, track, struck);
            return;
        }
        for voice in &mut self.voices {
            if voice.held
                && voice.ticks == 0
                && usize::from(voice.track) == track
                && voice.key == key
            {
                voice.held = false;
                if matches!(voice.stage, Stage::Attack | Stage::Decay) {
                    voice.stage = Stage::Release;
                }
            }
        }
    }

    /// The latest voice of a track that is still being played, not one dying away.
    fn lead(&self, track: usize) -> Option<usize> {
        let playing = |voice: &Voice| voice.sounds() && voice.stage != Stage::Release;
        let voices = self.voices.iter().enumerate();
        voices
            .filter(|(_, voice)| usize::from(voice.track) == track && playing(voice))
            .max_by_key(|(_, voice)| voice.age)
            .map(|(n, _)| n)
    }

    fn start(&mut self, source: &Source, track: usize, struck: Struck) {
        let Some(of) = source.project.tracks.get(track) else {
            return;
        };
        let Some(mut n) = of.slot_for(struck.key, struck.velocity) else {
            return;
        };
        if of.turns(n) > 1 && track < TRACKS {
            self.stir();
            n = of.pick(n, self.random, &mut self.turns[track][n % PADS]);
        }
        // In mono and legato, the note that this one takes over from.
        let mut from = 0;
        if one_at_a_time(of) && struck.together == 1 {
            if let Some(lead) = self.lead(track).filter(|_| struck.over) {
                if of.voicing == LEGATO {
                    self.carry_on(source, track, lead, struck);
                    return;
                }
                from = self.voices[lead].step;
            }
            for voice in &mut self.voices {
                if usize::from(voice.track) == track {
                    kill(voice);
                }
            }
        }
        let slot = &of.slots[n];
        self.choke(track, of, slot);
        // Too many: one has to go.
        if self.sounding() >= self.most {
            self.fade_oldest();
        }
        let note = Played {
            born: self.clock,
            velocity: struck.velocity,
            key: struck.by,
            age: self.age + 1,
            express: self.touch.1,
        };
        // Where it starts in its sample is settled now.
        let shape = self.moved(source.project, track, note).shape;
        self.last[track] = note;
        let glitch = Glitch {
            start: (i32::from(struck.glitch.start) + (shape * 100.0) as i32)
                .clamp(0, MOST_START.into()) as u8,
            ..struck.glitch
        };
        let Some((number, voice)) = self.voices.iter_mut().enumerate().min_by_key(|(_, voice)| {
            (
                voice.stage != Stage::Off,
                voice.stage != Stage::Kill,
                voice.age,
            )
        }) else {
            return;
        };
        self.made.begin(number);
        let (start, backwards) = starts_at(source, of.kind, slot, glitch);
        let step = speed(source, of.kind, slot, struck.key);
        let push = f32::from(struck.velocity.clamp(1, 127)) / 127.0;
        self.age += 1;
        *voice = Voice {
            starved: false,
            stage: Stage::Attack,
            track: track as u8,
            slot: n as u8,
            key: struck.by,
            held: true,
            ticks: struck.ticks,
            age: self.age,
            rank: match of.priority {
                LOW_PRIORITY => 0,
                HIGH_PRIORITY => 2,
                _ => 1,
            },
            position: u64::from(start) << 32,
            step: from,
            target: step,
            slide: 0.0,
            level: 0.0,
            attack: attack_of(slot, of.kind, start > 0 || backwards),
            decay: decay_of(slot.decay),
            release: curve(slot.release),
            fade: 0.0,
            backwards,
            note,
            channel: self.touch.0,
            grains: Grains::NONE,
            sustain: f32::from(slot.sustain.min(100)) / 100.0,
            // The notes of a chord share it, or it would be far louder than a single one.
            loudness: push * push / libm::sqrtf(f32::from(struck.together.max(1))),
            memory: [[0.0; 2]; 2],
            window: [[0.0; 2]; 4],
            window_at: NO_WINDOW,
            filter: Filter::NONE,
        };
        // Without a note to come from, there is no speed to start at but its own.
        voice.glide_to(step, of.glide);
        // Sounds that play to the end don't care about being let go. Those that we make have
        // no end.
        if slot.mode == ONE_SHOT && !is_made(of.kind) {
            voice.held = false;
            voice.ticks = 0;
        }
        voice.glitched(glitch, struck.ticks, source.project.tempo);
        self.take_note(number, track, of, struck);
    }

    /// Give a new voice one of the resonator's notes, or take back the one it had.
    fn take_note(&mut self, number: usize, track: usize, of: &Track, struck: Struck) {
        if of.kind != RINGS {
            self.made.rings.end(number);
            return;
        }
        let alone = one_at_a_time(of) && struck.together == 1;
        if let Some(robbed) = self.made.rings.strike(number, track, alone) {
            self.voices[robbed] = SILENT;
        }
    }

    /// Cut off what a sound of this choke group cuts off.
    fn choke(&mut self, track: usize, of: &Track, slot: &Slot) {
        if slot.choke == 0 {
            return;
        }
        for voice in &mut self.voices {
            if usize::from(voice.track) == track
                && of.slots[usize::from(voice.slot)].choke == slot.choke
            {
                kill(voice);
            }
        }
    }

    /// Legato: the sound that plays goes on, at the new note's pitch.
    fn carry_on(&mut self, source: &Source, track: usize, voice: usize, struck: Struck) {
        let of = &source.project.tracks[track];
        let voice = &mut self.voices[voice];
        (voice.channel, voice.note.express) = self.touch;
        let slot = &of.slots[usize::from(voice.slot)];
        voice.glide_to(speed(source, of.kind, slot, struck.key), of.glide);
        voice.key = struck.by;
        if slot.mode != ONE_SHOT {
            (voice.held, voice.ticks) = (true, struck.ticks);
        }
    }

    /// Where we are in a track's pattern, in ticks.
    pub fn position(&self, project: &Project, track: usize) -> u32 {
        let lane = self.lanes[track];
        let pattern = &project.tracks[track].patterns[usize::from(lane.pattern)];
        let into = self.since_start(project, track);
        if when::backwards(pattern.direction, lane.rounds) {
            pattern.ticks() - 1 - into
        } else {
            into
        }
    }

    /// The ticks since a track's pattern started, whichever way it goes.
    fn since_start(&self, project: &Project, track: usize) -> u32 {
        let lane = self.lanes[track];
        let length = project.tracks[track].patterns[usize::from(lane.pattern)].ticks();
        // The tick that was played last.
        self.tick.saturating_sub(1).wrapping_sub(lane.origin) % length
    }

    /// Which time round its pattern a track is in, counting one that is `early` ticks
    /// away as begun.
    pub fn round(&self, project: &Project, track: usize, early: u32) -> u32 {
        let lane = self.lanes[track];
        let length = project.tracks[track].patterns[usize::from(lane.pattern)].ticks();
        // The origin moves on by the length each time round, so only what is left of it
        // by that counts.
        let played = self.tick.saturating_sub(1) + early;
        played.saturating_sub(lane.origin % length) / length
    }

    /// Put a note that was just played into the track's pattern, at the nearest step or
    /// where it was played. It is one step long until it is let go. Returns the pattern and
    /// the note's start, or None if stopped or the pattern is full.
    pub fn record(
        &mut self,
        project: &mut Project,
        track: usize,
        (key, velocity): (u8, u8),
        timing: Timing,
    ) -> Option<(usize, u16)> {
        // In the count-in, only a note that is a little early counts, as the first.
        if !self.playing || self.counting > STEP / 2 {
            return None;
        }
        let position = if self.counting > 0 {
            let lane = self.lanes[track];
            self.tick.wrapping_sub(lane.origin)
        } else {
            self.since_start(project, track)
        };
        let lane = self.lanes[track];
        let swinging = project.swing;
        let pattern = &mut project.tracks[track].patterns[usize::from(lane.pattern)];
        let length = pattern.ticks();
        // In the count-in there is nothing before the first step to put it on.
        let place = match timing {
            Timing::Played if self.counting == 0 => swing_back(swinging, position),
            _ => (position + STEP / 2) / STEP * STEP,
        };
        let slot = (place % length) as u16;
        let start = if when::backwards(pattern.direction, lane.rounds) {
            when::mirrored(slot.into(), length) as u16
        } else {
            slot
        };
        // Once is enough for one step and key. As played, it is hardly ever the same tick.
        let near = match timing {
            Timing::Grid => 1,
            Timing::Played => STEP / 2,
        };
        pattern.remove(|n| {
            let apart = u32::from(n.start.abs_diff(start));
            n.key == key && apart.min(length.saturating_sub(apart)) < near
        });
        let added = pattern.add(Note {
            start,
            length: STEP as u16,
            key,
            velocity,
            chance: 100,
            extra: 0,
        });
        if self.counting > 0 {
            // It was just heard.
            self.was_heard(track, key, self.tick);
        } else {
            let sounds = place + swing(swinging, slot);
            if sounds > position {
                let due = self.tick.saturating_sub(1) + (sounds - position);
                self.was_heard(track, key, due);
            }
        }
        added.then_some((usize::from(lane.pattern), start))
    }

    /// Don't play this note when its tick comes.
    fn was_heard(&mut self, track: usize, key: u8, due: u32) {
        let now = self.tick;
        let over = |heard: &Option<(u8, u8, u32)>| heard.is_none_or(|(_, _, due)| due < now);
        if let Some(free) = self.heard.iter_mut().find(|heard| over(heard)) {
            *free = Some((track as u8, key, due));
        }
    }

    /// In the last bar before a change of scene or of the song's part, notes of a fill play
    /// by themselves.
    fn ends_a_section(&self, project: &Project, tick: u32) -> bool {
        self.coming(project)
            .is_some_and(|coming| coming.end.saturating_sub(tick) <= BAR)
    }

    fn chance(&mut self, percent: u8) -> bool {
        self.stir();
        self.random % 100 < u32::from(percent)
    }

    /// Another random number.
    fn stir(&mut self) {
        // xorshift
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
    }

    fn run_tick(&mut self, source: &Source) {
        if self.counting > 0 {
            if self.counting.is_multiple_of(BEAT) {
                let level = self.click.level;
                self.clicking = click::Sound::start(level, self.counting.is_multiple_of(BAR));
            }
            self.counting -= 1;
            return;
        }
        let project = source.project;
        let tick = self.tick;
        if self.click.on && tick.is_multiple_of(BEAT) {
            self.clicking = click::Sound::start(self.click.level, tick.is_multiple_of(BAR));
        }
        if let Some(part) = self.song {
            if tick >= self.part_end {
                self.start_part(project, next_part(project, part));
            }
        }
        // Looked at before the lanes move on.
        let fill = match self.way(project, tick) {
            Some(Way::Fill { track, pattern, at }) => Some((track, pattern, at)),
            _ => None,
        };
        let filling = self.filling || self.ends_a_section(project, tick);
        // Before the notes, so that one that starts now isn't counted on at once.
        self.run_rolls(source);
        for (number, track) in project.tracks.iter().enumerate() {
            let lane = &mut self.lanes[number];
            let mut pattern = &track.patterns[usize::from(lane.pattern)];
            // Also right when the pattern just got shorter.
            let due = lane.soon && lane.next.is_some() && tick.is_multiple_of(4 * BEAT);
            if due || tick - lane.origin >= pattern.ticks() {
                lane.rounds += (tick - lane.origin) / pattern.ticks();
                lane.origin = tick - (tick - lane.origin) % pattern.ticks();
                if let Some(next) = lane.next.take() {
                    if next != lane.pattern {
                        lane.rounds = 0;
                    }
                    lane.pattern = next;
                    lane.origin = tick;
                    pattern = &track.patterns[usize::from(next)];
                }
            }
            let mut playing = usize::from(lane.pattern);
            let mut now = tick - lane.origin;
            // A drum fill, unless the track is in the new scene already.
            let filled = fill.filter(|(drums, ..)| *drums == number);
            if let Some((_, instead, at)) = filled {
                if self.song.is_some() || lane.next.is_some() {
                    (pattern, now, playing) = (&track.patterns[instead], at, instead);
                }
            }
            let rounds = lane.rounds;
            let backwards = when::backwards(pattern.direction, rounds);
            for note in pattern.notes() {
                // Most notes are nowhere near, which going forwards is seen at once: swing
                // only ever makes one late. The first ticks also get those that were so
                // late that they come round from the end (#154).
                let early = now.wrapping_sub(note.start.into()) > MOST_LATE;
                if early && !backwards && now > MOST_LATE {
                    continue;
                }
                // Notes after the end of a shortened pattern wait there.
                if u32::from(note.start) >= pattern.ticks() {
                    continue;
                }
                let slot = if backwards {
                    when::mirrored(note.start.into(), pattern.ticks()) as u16
                } else {
                    note.start
                };
                let late = swing(project.swing, slot);
                let due = (u32::from(slot) + late) % pattern.ticks();
                if due != now {
                    continue;
                }
                let this = Some((number as u8, note.key, tick));
                if let Some(heard) = self.heard.iter_mut().find(|heard| **heard == this) {
                    *heard = None;
                } else if when::plays(note.when(), rounds, filled.is_some() || filling)
                    && self.chance(note.chance)
                {
                    if chords::plays_arp(track) {
                        self.arps[number].play(note, tick, late);
                        continue;
                    }
                    // A note that hasn't ended yet runs into this one.
                    let over = self.lead(number).is_some_and(|n| self.voices[n].ticks > 0);
                    let accident = fault::of(track, number, rounds, note);
                    let (key, glitch) =
                        accident.map_or((note.key, pattern.glitch(note)), |it| (it.key, it.glitch));
                    let struck = Struck {
                        key,
                        by: note.key,
                        velocity: note.velocity,
                        ticks: u32::from(note.length).max(1),
                        over,
                        together: 1,
                        glitch,
                    };
                    self.strike_note(source, number, struck);
                }
            }
            self.replay(source.project, (number, playing), (now, backwards));
        }
        self.tick += 1;
    }

    fn render(&mut self, source: &Source) {
        let nudged = i32::from(source.project.tempo) + self.nudge;
        let tempo = nudged.clamp(200, 3000) as u32;
        let mut done = 0;
        self.block = [[0.0; 2]; BLOCK];
        self.direct = [[[0.0; 2]; BLOCK]; 3];
        let tracks = &source.project.tracks;
        self.out_1_alone = tracks.iter().any(|track| track.output == OUT_1);
        self.fall();
        self.start_waiting(source);
        self.keys.start(source.project);
        // Each track that sounds, or whose effects may, is mixed apart from the others
        // first, a bit each.
        let mut apart = 0u32;
        for (track, chain) in source.project.inserts[..TRACKS].iter().enumerate() {
            let changed = chain
                .iter()
                .any(|insert| insert.on && effects::sounds(insert.kind));
            let shaped = !eq::is_flat(source.project.sends.eq[track]);
            let loops = self.fills[track].loops();
            if changed || shaped || loops || self.sends_of(source.project, track) != [0; 2] {
                apart |= 1 << track;
                self.buses[track] = [[0.0; 2]; BLOCK];
            }
        }
        // A track that is recorded by itself is mixed apart too.
        if let Some(track) = self.take.track() {
            if apart & (1 << track) == 0 {
                apart |= 1 << track;
                self.buses[track] = [[0.0; 2]; BLOCK];
            }
        }
        self.clock = self.clock.wrapping_add(BLOCK as u32);
        while done < BLOCK {
            let mut now = BLOCK - done;
            if self.playing || self.arps_run() {
                if self.count >= TICK {
                    self.count -= TICK;
                    let tick = self.arp_tick();
                    self.pass_tick(source.project);
                    if self.playing {
                        // Not while it counts in, when the ticks stand still.
                        if self.counting == 0 {
                            self.take.tick(self.tick, done);
                        }
                        self.run_tick(source);
                    } else {
                        self.idle = self.idle.wrapping_add(1);
                    }
                    self.run_arps(source, tick);
                }
                now = now.min(Self::frames_to_tick(self.count, tempo));
                self.count += now as u32 * tempo * BEAT;
            }
            apart = self.render_voices(source, apart, done, now);
            for out in &mut self.clicks[done..done + now] {
                *out = self.clicking.next();
            }
            done += now;
        }
        let fill = self.fill_now(source.project, tempo);
        self.run_effects(source, apart, fill);
        let peaks = self.limit();
        self.loud = source.project.sends.loud;
        self.record_take();
        self.turn_out(peaks);
    }

    /// Turn this block into what each pair of outputs gets, from how loud each mix is.
    fn turn_out(&mut self, peaks: [f32; 4]) {
        // At most `LOUDEST` percent, so this always fits.
        let full = self.loudness as f32 / 100.0 * 2_147_483_392.0;
        // Nothing goes to a jack alone, so the headphones get the master mix as it is.
        let master_alone = self.direct.iter().all(|mix| loudest(mix) == 0.0);
        for (place, peak) in peaks.into_iter().enumerate() {
            let click = usize::from(self.click.output) == place;
            // The clipper still rings after its input has gone quiet.
            if peak == 0.0 && !click && !self.loud {
                for moment in &mut self.frames {
                    moment[place] = [0; 2];
                }
                continue;
            }
            let volume = match place.checked_sub(1) {
                Some(jack) => self.master * self.outputs[jack],
                None => self.master,
            };
            let limiter = self.limiters[place];
            let mut clipper = self.clippers[place];
            for at in 0..BLOCK {
                let mix = match place {
                    0 if master_alone => self.block[at],
                    0 => self.everything(at),
                    _ => self.jacks(at)[place - 1],
                };
                let heard = if self.loud {
                    clip(&mut clipper, mix)
                } else {
                    let turned = limiter.at((at + 1) as f32 / BLOCK as f32);
                    mix.map(|x| soft(x * turned))
                };
                let click = if click { self.clicks[at] } else { 0.0 };
                self.frames[at][place] =
                    heard.map(|x| ((x * volume + click).clamp(-1.0, 1.0) * full) as i32);
            }
            self.clippers[place] = clipper;
        }
    }

    /// Add every voice that sounds to its track, `now` moments from `done` on. Returns the
    /// tracks that are mixed apart, with those of these voices.
    fn render_voices(&mut self, source: &Source, mut apart: u32, done: usize, now: usize) -> u32 {
        for number in 0..VOICES {
            if self.voices[number].stage == Stage::Off {
                continue;
            }
            let (track, note) = (self.voices[number].track, self.voices[number].note);
            let track = usize::from(track);
            let moved = self.moved(source.project, track, note);
            let voice = &mut self.voices[number];
            if apart & (1 << track) == 0 {
                apart |= 1 << track;
                self.buses[track] = [[0.0; 2]; BLOCK];
            }
            let out = &mut self.buses[track][done..done + now];
            let pad = usize::from(voice.slot) % PADS;
            // A voice that a compressor listens to is made by itself first.
            let keyed = self.keys.hears(track, pad);
            let mut alone = [[0.0; 2]; BLOCK];
            let into = if keyed { &mut alone[..now] } else { &mut *out };
            if is_made(source.project.tracks[track].kind) {
                voice.render_made(source, &mut self.made, number, &moved, into);
                if voice.stage == Stage::Off {
                    self.made.clouds.end(number);
                    self.made.rings.end(number);
                }
            } else {
                let hole = voice.render(source, (number, source.project.tempo), &moved, into);
                voice.starved |= hole;
                self.gaps += u32::from(hole);
            }
            if keyed {
                self.keys.hear(track, pad, done, &alone[..now]);
                for (out, added) in out.iter_mut().zip(&alone) {
                    out[0] += added[0];
                    out[1] += added[1];
                }
            }
        }
        apart
    }

    /// What this block adds to a take: what the headphones get at full volume, or a track.
    fn record_take(&mut self) {
        let track = self.take.track();
        // Out of the engine for a moment, so that it can be given the engine's mix.
        let mut take = core::mem::replace(&mut self.take, Take::NONE);
        let clipper = core::cell::Cell::new(self.clippers[4]);
        take.block(BLOCK, |at| match track {
            Some(track) => self.buses[track][at].map(soft),
            None if self.loud => {
                let mut sides = clipper.get();
                let heard = clip(&mut sides, self.everything(at));
                clipper.set(sides);
                heard
            }
            None => {
                let turned = self.limiters[0].at((at + 1) as f32 / BLOCK as f32);
                self.everything(at).map(|value| soft(value * turned))
            }
        });
        self.take = take;
        self.clippers[4] = clipper.get();
    }

    /// See how loud this block of each mix is: the master mix with all that goes to a jack
    /// alone, then Out 1 to 3.
    fn limit(&mut self) -> [f32; 4] {
        let first = if self.out_1_alone {
            &self.direct[0]
        } else {
            &self.block
        };
        let mut peaks = [
            0.0,
            loudest(first),
            loudest(&self.direct[1]),
            loudest(&self.direct[2]),
        ];
        peaks[0] = if self.direct.iter().all(|mix| loudest(mix) == 0.0) {
            loudest(&self.block)
        } else {
            (0..BLOCK).fold(0.0, |peak, at| {
                let all = self.everything(at);
                peak.max(libm::fabsf(all[0])).max(libm::fabsf(all[1]))
            })
        };
        for (limiter, peak) in self.limiters.iter_mut().zip(peaks) {
            limiter.block(peak);
        }
        peaks
    }

    /// The inserts of each track, then what comes back from the sends, then the master's
    /// inserts on everything together. A track without any that sound still runs, which makes
    /// its effects forget.
    fn run_effects(&mut self, source: &Source, apart: u32, (filling, time): (bool, fill::Time)) {
        let project = source.project;
        let way = self.way(project, self.tick.saturating_sub(1));
        for track in 0..TRACKS {
            // Nothing goes in, and for a while nothing has come out: its inserts have nothing
            // left to say, so they aren't run until something comes (#151).
            let silent = apart & (1 << track) == 0 || loudest(&self.buses[track]) <= sends::QUIET;
            let idle = silent && self.still[track] > sends::QUIET_FOR && !self.fills[track].loops();
            if apart & (1 << track) == 0 || idle {
                self.effects[track] = [effects::State::NONE; 2];
                let kind = project.sends.fill[track];
                self.fills[track].wait((kind, filling && project.tracks[track].mute == 0));
                self.eqs[track] = Eq::NONE;
                continue;
            }
            self.run_chain(project, track);
            self.run_fill(project, track, (filling, time));
            let goes = &project.tracks[track];
            let mix = mix_of(&mut self.block, &mut self.direct, goes);
            let out = meter_into(&mut self.levels[track], &self.buses[track], mix);
            self.still[track] = if silent && out <= sends::QUIET {
                self.still[track].saturating_add(BLOCK as u32)
            } else {
                0
            };
            if goes.output == MAIN {
                let shares = self.sends_of(project, track);
                self.returns.take(track, shares, &self.buses[track]);
                if let Some(Way::Echo(share)) = way {
                    self.returns
                        .throw(transition::thrown(share), &self.buses[track]);
                }
                if filling && project.sends.fill[track] == fill::ECHO {
                    self.returns
                        .throw(transition::thrown(1.0), &self.buses[track]);
                }
            }
        }
        let settings = Settings::of(project);
        let back = match self.wire.take() {
            Some(back) => {
                self.wire.send(self.returns.hand_over());
                sends::add(&settings, &back, &mut self.block)
            }
            None => {
                let line = delay_line(&mut self.delays, effects::DELAY_LINES - 1);
                let room = self.room.as_deref_mut();
                self.returns.give(&settings, &mut self.block, line, room)
            }
        };
        for (place, back) in [REVERB_METER, DELAY_METER].into_iter().zip(back) {
            for (level, back) in self.levels[place].iter_mut().zip(back) {
                *level = level.max(back);
            }
        }
        self.run_chain(project, TRACKS);
        self.run_sweep(project);
        self.run_fill(project, TRACKS, (filling, time));
        let raw = meter(&mut self.levels[MASTER_METER], &self.block, self.master);
        if raw > 1.0 {
            self.clipped = CLIP_SHOWN;
        }
    }

    /// Whether a fill is on for this block, and where in the bar it starts.
    #[inline(never)] // not in the fast memory, see fast-ram.x
    fn fill_now(&self, project: &Project, tempo: u32) -> (bool, fill::Time) {
        let playing = self.playing && self.counting == 0;
        let per_moment = (tempo * BEAT) as f32 / TICK as f32;
        let (ends, at) = if playing {
            let tick = self.tick.saturating_sub(1);
            let end = (tick % BAR) as f32 + self.count as f32 / TICK as f32;
            let start = end - BLOCK as f32 * per_moment;
            let at = (start + BAR as f32) % BAR as f32;
            (self.ends_a_section(project, tick), at)
        } else {
            let turns = u64::from(self.clock) * u64::from(tempo * BEAT);
            let turns = turns % (u64::from(TICK) * u64::from(BAR));
            (false, turns as f32 / TICK as f32)
        };
        (self.filling || ends, fill::Time { at, per_moment })
    }

    /// What a track, or the master, does during a fill. A muted track does nothing.
    #[inline(never)] // not in the fast memory, see fast-ram.x
    fn run_fill(&mut self, project: &Project, place: usize, (filling, time): (bool, fill::Time)) {
        let block = if place == TRACKS {
            &mut self.block
        } else {
            &mut self.buses[place]
        };
        let muted = place < TRACKS && project.tracks[place].mute != 0;
        let kind = (project.sends.fill[place], filling && !muted);
        // The stutters' memory is after the delays'.
        let memory = self.delays.as_deref_mut();
        let memory = memory.and_then(|memory| memory.get_mut(effects::MEMORY..));
        let slice = memory.and_then(|memory| fill::slice(memory, place));
        self.fills[place].run(kind, time, block, slice);
    }

    /// The sweep on the whole mix, on the way into a scene that asks for one.
    fn run_sweep(&mut self, project: &Project) {
        match self.way(project, self.tick.saturating_sub(1)) {
            Some(Way::Sweep(share)) => {
                let filter = transition::sweep(share);
                self.sweep.run(filter, project.tempo, &mut self.block, None);
            }
            _ => self.sweep = effects::State::NONE,
        }
    }

    fn run_chain(&mut self, project: &Project, place: usize) {
        let block = if place == TRACKS {
            &mut self.block
        } else {
            &mut self.buses[place]
        };
        let chain = project.inserts[place];
        for (n, (insert, state)) in chain.into_iter().zip(&mut self.effects[place]).enumerate() {
            let line = delay_line(&mut self.delays, place * 2 + n);
            match self.keys.of(place * 2 + n) {
                Some(key) => state.run_keyed(insert, block, key),
                None => state.run(insert, project.tempo, block, line),
            }
        }
        // The master has none for now (#176).
        if place < TRACKS {
            self.eqs[place].run(project.sends.eq[place], block);
        }
    }

    /// Each moment counts tempo times ticks per beat, and a minute of moments is one tick.
    fn frames_to_tick(count: u32, tempo: u32) -> usize {
        (TICK.saturating_sub(count)).div_ceil(tempo * BEAT).max(1) as usize
    }

    /// What Out 1 to 3 carry at one moment of the block.
    fn jacks(&self, at: usize) -> [[f32; 2]; 3] {
        // Not `self.direct.map`, which copies all of it first, for every moment.
        let first = if self.out_1_alone {
            self.direct[0][at]
        } else {
            self.block[at]
        };
        [first, self.direct[1][at], self.direct[2][at]]
    }

    /// The master mix and what goes to a jack alone, at one moment of the block.
    fn everything(&self, at: usize) -> [f32; 2] {
        let mut all = self.block[at];
        for mix in &self.direct {
            all[0] += mix[at][0];
            all[1] += mix[at][1];
        }
        all
    }

    /// The next moment for the headphones, left and right, full scale of the audio chip.
    /// They hear the master mix and what goes to Out 1 to 3 alone.
    pub fn next(&mut self, source: &Source) -> [i32; 2] {
        if self.block_at == BLOCK {
            self.render(source);
            self.block_at = 0;
        }
        let at = self.block_at;
        self.block_at += 1;
        self.frames[at][0]
    }

    /// For the moment that [`Engine::next`] just gave: what came back from the second chip,
    /// if it runs the sends, and returns what to send there. A block that got anything
    /// back leaves the sends of the next one to that chip.
    pub fn wire(&mut self, back: Option<[f32; 4]>) -> [f32; 4] {
        self.wire.pass(self.block_at.saturating_sub(1), back)
    }

    /// Whether the second chip ran the sends of the last block.
    pub fn sends_far(&self) -> bool {
        self.wire.used
    }

    /// Out 1 to 3 for the moment that [`Engine::next`] just gave.
    pub fn outputs(&self) -> [[i32; 2]; 3] {
        let [_, first, second, third] = self.frames[self.block_at.saturating_sub(1).min(BLOCK - 1)];
        [first, second, third]
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// Raise a meter to the loudest moment of a block, turned by `volume`. Returns how loud that
/// was before the volume.
///
/// Kept out of line, and not told how long a block is: unrolled for all of it, this took
/// 3 KB of the fast memory, which has none to spare.
#[inline(never)]
fn meter(level: &mut [f32; 2], block: &[[f32; 2]], volume: f32) -> f32 {
    let mut loudest = [0.0_f32; 2];
    // The compiler works the length out all the same, unless it is hidden.
    for moment in core::hint::black_box(block) {
        loudest[0] = loudest[0].max(libm::fabsf(moment[0]));
        loudest[1] = loudest[1].max(libm::fabsf(moment[1]));
    }
    for (level, loudest) in level.iter_mut().zip(loudest) {
        *level = level.max(loudest * volume);
    }
    loudest[0].max(loudest[1])
}

/// [`meter`] and adding to a mix, in one pass.
fn meter_into(level: &mut [f32; 2], block: &[[f32; 2]; BLOCK], mix: &mut [[f32; 2]; BLOCK]) -> f32 {
    let mut loudest = [0.0_f32; 2];
    for (out, moment) in mix.iter_mut().zip(block) {
        for side in 0..2 {
            loudest[side] = loudest[side].max(libm::fabsf(moment[side]));
            out[side] += moment[side];
        }
    }
    for (level, loudest) in level.iter_mut().zip(loudest) {
        *level = level.max(loudest);
    }
    loudest[0].max(loudest[1])
}

/// The loudest moment of a block, either side.
fn loudest(block: &[[f32; 2]]) -> f32 {
    block
        .iter()
        .flatten()
        .fold(0.0, |peak, value| peak.max(libm::fabsf(*value)))
}

/// The mix that a track's sound goes into.
fn mix_of<'a>(
    main: &'a mut [[f32; 2]; BLOCK],
    direct: &'a mut [[[f32; 2]; BLOCK]; 3],
    track: &Track,
) -> &'a mut [[f32; 2]; BLOCK] {
    match track.output {
        OUT_1 => &mut direct[0],
        OUT_2 => &mut direct[1],
        OUT_3 => &mut direct[2],
        _ => main,
    }
}

/// One delay's part of the memory for all of them.
fn delay_line<'a>(
    memory: &'a mut Option<&'static mut [i16]>,
    number: usize,
) -> Option<&'a mut [i16]> {
    let memory = memory.as_deref_mut()?;
    let (lines, _) = memory.as_chunks_mut::<{ effects::MEMORY / effects::DELAY_LINES }>();
    Some(lines.get_mut(number)?.as_mut_slice())
}

/// Both sides of a moment, with Loud on.
fn clip(clippers: &mut [Clipper; 2], mix: [f32; 2]) -> [f32; 2] {
    [clippers[0].moment(mix[0]), clippers[1].moment(mix[1])]
}

/// Untouched up to 0.8, then bent so that it never gets past 1.
fn soft(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let size = libm::fabsf(x);
    if size <= KNEE {
        return x;
    }
    let over = (size - KNEE) / (1.0 - KNEE);
    let bent = KNEE + (1.0 - KNEE) * over / (1.0 + over);
    libm::copysignf(bent, x)
}

fn kill(voice: &mut Voice) {
    if voice.sounds() {
        voice.stage = Stage::Kill;
        voice.fade = voice.level / KILL_FRAMES;
        voice.ticks = 0;
        voice.held = false;
    }
}

/// A voice of the lowest priority goes: those already let go first, then the oldest. False
/// if none of these sounds.
fn fade_first<'a>(voices: impl Iterator<Item = &'a mut Voice>) -> bool {
    let first = voices
        .filter(|voice| voice.sounds())
        .min_by_key(|voice| (voice.rank, voice.stage != Stage::Release, voice.age));
    let found = first.is_some();
    if let Some(voice) = first {
        kill(voice);
    }
    found
}

/// The latest that [`swing`] makes a note, at 75 %.
const MOST_LATE: u32 = STEP / 2;
const _: () = assert!(75 * 2 * STEP / 100 - STEP == MOST_LATE);

/// How late a note that starts here is played.
fn swing(percent: u8, start: u16) -> u32 {
    if (u32::from(start) / STEP).is_multiple_of(2) {
        return 0;
    }
    u32::from(percent.clamp(50, 75)) * 2 * STEP / 100 - STEP
}

/// Where a note has to start to sound at this tick of its pattern, or as near to it as swing
/// allows.
pub(crate) fn swing_back(percent: u8, tick: u32) -> u32 {
    let late = swing(percent, tick as u16);
    let into = tick % STEP;
    if into >= late {
        tick - late
    } else if into * 2 < late {
        // The last tick of the step before, which isn't late.
        tick - into - 1
    } else {
        tick - into
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
