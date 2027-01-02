//! The insert effects: what their four knobs are, and what they do to a track's sound.
//! Filter, Drive and Delay sound. The others can be chosen and set, and do nothing yet.

use crate::beeps::RATE;
use crate::cutoff;
use crate::drum::Drum;
use crate::modulation::sine;
use crate::project::{Insert, BEAT, TRACKS};
use crate::sampler_filter::SamplerFilter;
use crate::sidechain::LOOK;
use crate::tape::{self, Tape};

pub const NONE: u8 = 0;
pub const DRIVE: u8 = 1;
pub const DELAY: u8 = 2;
pub const FILTER: u8 = 3;
pub const CHORUS: u8 = 4;
/// Not offered as an insert: the reverb is a send (#49).
pub const REVERB: u8 = 5;
pub const COMPRESSOR: u8 = 6;
pub const CRUSHER: u8 = 7;
pub const TAPE: u8 = 8;
pub const DRUM: u8 = 9;

pub const NAMES: [&str; 10] = [
    "None",
    "Drive",
    "Delay",
    "Filter",
    "Chorus",
    "Reverb",
    "Compressor",
    "Crusher",
    "Tape",
    "Drum",
];

/// Two for each track, and two for the master, which come last.
pub const CHAINS: usize = TRACKS + 1;

/// What all the inserts that are on may take together of the 5333 us that a piece of sound
/// has (#48). The rest is for the voices and the sends.
pub const BUDGET: u32 = 1500;

/// About what this insert takes, in us of each piece. Only Tape and Drum were timed on a
/// bento, and Filter, Drive and Delay together. The others are in proportion, from a PC.
const fn cost(insert: Insert) -> u32 {
    if !insert.on {
        return 0;
    }
    match insert.kind {
        DRIVE => 20,
        DELAY => 80,
        // The sampler's types are steeper.
        FILTER if insert.settings[0] >= 3 => 180,
        FILTER => 30,
        CHORUS => 70,
        COMPRESSOR => 40,
        CRUSHER => 25,
        TAPE => 190,
        DRUM => 100,
        _ => 0,
    }
}

/// May this insert take the place of number `n` of a chain? It may if all that are on then
/// still fit, or take no more than now: a project that has too many already stays as it is.
pub fn fits(inserts: &[[Insert; 2]; CHAINS], (chain, n): (usize, usize), new: Insert) -> bool {
    let now: u32 = inserts.iter().flatten().map(|&insert| cost(insert)).sum();
    let then = now - cost(inserts[chain][n]) + cost(new);
    then <= BUDGET || then <= now
}

/// The longest delay: 2 seconds.
const LINE: usize = 2 * RATE as usize;
/// Values that one delay keeps: both sides.
const LINE_VALUES: usize = 2 * LINE;
/// Values that all the delays keep, which [`crate::engine::Engine`] is given.
pub const MEMORY: usize = DELAY_LINES * LINE_VALUES;
/// Two for each chain of inserts, and one for the send.
pub const DELAY_LINES: usize = CHAINS * 2 + 1;
/// The highest value of a delay's time that is a note value.
pub const LAST_NOTE: u8 = NOTES.len() as u8 - 1;
/// A delayed value of 1 in the memory. It leaves room for four times full scale.
const KEPT: f32 = 8192.0;

pub const fn sounds(kind: u8) -> bool {
    matches!(
        kind,
        DRIVE | DELAY | FILTER | CHORUS | COMPRESSOR | CRUSHER | TAPE | DRUM
    )
}

/// One knob of an effect: its name, its highest value and where it starts.
#[derive(Debug, Clone, Copy)]
pub struct Knob {
    pub name: &'static str,
    pub most: u8,
    pub start: u8,
}

const fn knob(name: &'static str, most: u8, start: u8) -> Knob {
    Knob { name, most, start }
}

const fn percent(name: &'static str, start: u8) -> Knob {
    knob(name, 100, start)
}

const UNUSED: Knob = knob("", 0, 0);

pub const FILTER_TYPES: [&str; 6] = [
    "Low pass",
    "High pass",
    "Band pass",
    "Sampler low",
    "Sampler high",
    "Sampler band",
];

/// Note values that a delay's time goes through first, in ticks.
const NOTES: [(&str, u32); 11] = [
    ("1/32", 12),
    ("1/16T", 16),
    ("1/16", 24),
    ("1/8T", 32),
    ("1/16.", 36),
    ("1/8", 48),
    ("1/4T", 64),
    ("1/8.", 72),
    ("1/4", 96),
    ("1/4.", 144),
    ("1/2", 192),
];

pub fn knobs(kind: u8) -> [Knob; 4] {
    let mix = percent("Mix", 100);
    match kind {
        DRIVE => [
            percent("Amount", 40),
            percent("Tone", 70),
            percent("Level", 70),
            mix,
        ],
        DELAY => [
            percent("Time", 7),
            percent("Feedback", 35),
            percent("Tone", 60),
            percent("Mix", 30),
        ],
        FILTER => [
            knob("Type", 5, 0),
            percent("Cutoff", 70),
            percent("Resonance", 20),
            mix,
        ],
        CHORUS => [
            percent("Rate", 30),
            percent("Depth", 40),
            percent("Tone", 70),
            percent("Mix", 50),
        ],
        COMPRESSOR => [
            percent("Threshold", 60),
            percent("Ratio", 30),
            percent("Release", 40),
            percent("Attack", 55),
        ],
        TAPE => [
            percent("Drive", 40),
            percent("Tone", 80),
            percent("Wobble", 30),
            mix,
        ],
        DRUM => [
            percent("Punch", 50),
            percent("Drive", 20),
            percent("Sub", 30),
            mix,
        ],
        CRUSHER => [
            percent("Bits", 60),
            percent("Sample rate", 60),
            percent("Tone", 80),
            mix,
        ],
        _ => [UNUSED; 4],
    }
}

/// What an insert can be, in the order of the list to choose from.
pub const OFFERED: [u8; 9] = [
    NONE, DRIVE, DELAY, FILTER, CHORUS, COMPRESSOR, CRUSHER, TAPE, DRUM,
];

/// An effect of this kind, on, with its knobs where they start.
pub fn chosen(kind: u8) -> Insert {
    let knobs = knobs(kind);
    Insert {
        kind,
        on: kind != NONE,
        settings: knobs.map(|knob| knob.start),
        ping_pong: false,
        key: 0,
    }
}

/// How long a delay is, in words or in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Time {
    Note(&'static str),
    Ms(u32),
}

/// The time that the knob's value stands for.
pub fn delay_time(value: u8) -> Time {
    match NOTES.get(usize::from(value)) {
        Some(&(name, _)) => Time::Note(name),
        None => Time::Ms(milliseconds(value)),
    }
}

/// From 10 ms to 2 s, each step longer than the last by the same share.
fn milliseconds(value: u8) -> u32 {
    let after = f32::from(value.min(100)) - NOTES.len() as f32;
    let part = after / (100.0 - NOTES.len() as f32);
    libm::roundf(10.0 * libm::powf(200.0, part)) as u32
}

/// Moments that the delay is long at this tempo, in tenths of a beat a minute.
pub(crate) fn delay_moments(value: u8, tempo: u16) -> f32 {
    let moments = match NOTES.get(usize::from(value)) {
        Some(&(_, ticks)) => {
            let minute = 600.0 * RATE as f32 / f32::from(tempo.max(1));
            ticks as f32 / BEAT as f32 * minute
        }
        None => (milliseconds(value) * (RATE / 1000)) as f32,
    };
    moments.clamp(1.0, (LINE - 2) as f32)
}

/// The same delay as near as can be in the other unit: a note value for milliseconds, or
/// milliseconds for a note value.
pub fn other_unit(value: u8, tempo: u16) -> u8 {
    let values = if value > LAST_NOTE {
        0..=LAST_NOTE
    } else {
        LAST_NOTE + 1..=100
    };
    let length = delay_moments(value, tempo);
    let off = |other: &u8| libm::fabsf(delay_moments(*other, tempo) - length) as u32;
    values.min_by_key(off).unwrap_or(value)
}

/// What moves with the sound in an effect's picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moving {
    /// Decibels that the compressor takes off.
    pub less: f32,
    /// How loud what it listens to was, 1 being full scale.
    pub heard: f32,
    /// Where the chorus is in its sway, 0 to 1.
    pub phase: f32,
}

/// What an effect remembers from one moment to the next.
#[derive(Debug, Clone, Copy)]
pub struct State {
    /// The effect that the memory below belongs to.
    kind: u8,
    filter: [[f32; 2]; 2],
    tone: [f32; 2],
    /// Where in the delay the next moment goes, and how many have gone in. Nothing older
    /// is read, so the memory never has to be wiped.
    at: usize,
    filled: usize,
    /// How long the delay is now, on its way to what the knob says.
    length: f32,
    /// Where the chorus is in its sway, or the crusher in the value it holds: 0 to 1.
    phase: f32,
    held: [f32; 2],
    /// How many decibels the compressor takes off now, and how loud what it listens to
    /// was in the last block.
    less: f32,
    heard: f32,
    /// The sampler types of the filter.
    sampler: SamplerFilter,
    tape: Tape,
    drum: Drum,
}

/// How long the chorus's delay is in the middle, and how far it sways at most.
const CHORUS_MIDDLE: f32 = 0.012 * RATE as f32;
const CHORUS_SWAY: f32 = 0.006 * RATE as f32;

impl State {
    pub const NONE: Self = Self {
        kind: NONE,
        filter: [[0.0; 2]; 2],
        tone: [0.0; 2],
        at: 0,
        filled: 0,
        length: 0.0,
        phase: 0.0,
        held: [0.0; 2],
        less: 0.0,
        heard: 0.0,
        sampler: SamplerFilter::NONE,
        tape: Tape::NONE,
        drum: Drum::NONE,
    };

    /// What the screen shows of it while it runs.
    pub fn now(&self) -> Moving {
        Moving {
            less: self.less,
            heard: self.heard,
            phase: self.phase,
        }
    }

    /// A compressor that listens to `key`, how loud that is for each [`LOOK`] moments of
    /// `block`, and turns `block` down by it.
    pub fn run_keyed(&mut self, insert: Insert, block: &mut [[f32; 2]], key: &[f32]) {
        if self.kind != COMPRESSOR {
            *self = Self {
                kind: COMPRESSOR,
                ..Self::NONE
            };
        }
        self.compress(insert.settings, block, Some(key));
    }

    /// Change `block` as `insert` says. `line` is this effect's delay memory.
    pub fn run(
        &mut self,
        insert: Insert,
        tempo: u16,
        block: &mut [[f32; 2]],
        line: Option<&mut [i16]>,
    ) {
        let kind = if insert.on && sounds(insert.kind) {
            insert.kind
        } else {
            NONE
        };
        if kind != self.kind {
            // Starting afresh: nothing left over from what was there before.
            *self = Self { kind, ..Self::NONE };
        }
        let settings = insert.settings;
        match kind {
            FILTER => self.filter(settings, block),
            DRIVE => self.drive(settings, block),
            COMPRESSOR => self.compress(settings, block, None),
            CRUSHER => self.crush(settings, block),
            DRUM => self.drum.run(settings, block),
            TAPE => {
                if let Some(line) = line.filter(|line| line.len() >= 2 * tape::LINE) {
                    let [drive, tone, wobble, mix] = settings;
                    self.tape
                        .run([drive, wobble, mix], one_pole(tone), block, line);
                }
            }
            CHORUS => {
                if let Some(line) = line.filter(|line| line.len() >= LINE_VALUES) {
                    self.chorus(settings, block, line);
                }
            }
            DELAY => {
                if let Some(line) = line.filter(|line| line.len() >= LINE_VALUES) {
                    let open = one_pole(insert.settings[2]);
                    self.delay(insert, (1.0, open), tempo, block, line);
                }
            }
            _ => {}
        }
    }

    /// The delay of the send: `block` is what is sent to it, and what comes back takes
    /// its place. `insert`'s mix is how loud it comes back.
    pub fn send_delay(
        &mut self,
        insert: Insert,
        open: f32,
        tempo: u16,
        block: &mut [[f32; 2]],
        line: &mut [i16],
    ) {
        self.kind = DELAY;
        if line.len() >= LINE_VALUES {
            self.delay(insert, (0.0, open), tempo, block, line);
        }
    }

    /// A state variable filter that stays stable while it is changed.
    fn filter(&mut self, settings: [u8; 4], block: &mut [[f32; 2]]) {
        let [kind, cutoff, resonance, mix] = settings;
        if let Some(kind) = kind.checked_sub(3) {
            self.sampler.run(kind, [cutoff, resonance, mix], block);
            return;
        }
        let warped = cutoff::warped(cutoff);
        let damping = 2.0 - 1.9 * part(resonance);
        let first = 1.0 / (1.0 + warped * (warped + damping));
        let [a1, a2, a3] = [first, warped * first, warped * warped * first];
        let mix = part(mix);
        for moment in block {
            for (value, memory) in moment.iter_mut().zip(&mut self.filter) {
                let x = *value;
                let v3 = x - memory[1];
                let v1 = a1 * memory[0] + a2 * v3;
                let v2 = memory[1] + a2 * memory[0] + a3 * v3;
                *memory = [2.0 * v1 - memory[0], 2.0 * v2 - memory[1]];
                let filtered = match kind {
                    0 => v2,
                    1 => x - damping * v1 - v2,
                    _ => v1,
                };
                *value = x + (filtered - x) * mix;
            }
        }
    }

    /// Pushed into a soft ceiling, then dulled by as much as the tone says.
    fn drive(&mut self, settings: [u8; 4], block: &mut [[f32; 2]]) {
        let [amount, tone, level, mix] = settings;
        let gain = 1.0 + 30.0 * part(amount) * part(amount);
        let open = one_pole(tone);
        let (level, mix) = (1.4 * part(level), part(mix));
        for moment in block {
            for (value, tone) in moment.iter_mut().zip(&mut self.tone) {
                let pushed = *value * gain;
                let bent = pushed / (1.0 + libm::fabsf(pushed));
                *tone += (bent - *tone) * open;
                *value += (*tone * level - *value) * mix;
            }
        }
    }

    /// What is louder than the threshold is turned down, both sides alike. With a key it is
    /// the key that has to be loud.
    fn compress(&mut self, settings: [u8; 4], block: &mut [[f32; 2]], key: Option<&[f32]>) {
        let [threshold, ratio, release, attack] = settings.map(part);
        // -60 to 0 dB, 1:1 to 20:1, 20 ms to 1 s, 0.1 to 100 ms.
        let threshold = 60.0 * threshold - 60.0;
        let share = 1.0 - 1.0 / (1.0 + 19.0 * ratio * ratio);
        let step = |seconds: f32| 1.0 - libm::expf(-(LOOK as f32) / (seconds * RATE as f32));
        let down = step(0.000_1 * libm::powf(1000.0, attack));
        let up = step(0.02 * libm::powf(50.0, release));
        // Made up for: half of what is taken off a sound at full scale. Not with a key,
        // where the point is to get out of the way.
        let gain = match key {
            Some(_) => 0.0,
            None => (-0.5 * threshold * share).min(24.0),
        };
        let factor = |less: f32| libm::powf(10.0, (gain - less) / 20.0);
        let mut now = factor(self.less);
        self.heard = 0.0;
        for (n, piece) in block.chunks_mut(LOOK).enumerate() {
            let loudest = match key {
                Some(key) => key.get(n).copied().unwrap_or(0.0),
                None => piece
                    .iter()
                    .flatten()
                    .fold(0.0f32, |peak, value| peak.max(libm::fabsf(*value))),
            };
            self.heard = self.heard.max(loudest);
            let over = (20.0 * libm::log10f(loudest.max(0.000_001)) - threshold).max(0.0);
            let target = over * share;
            let speed = if target > self.less { down } else { up };
            self.less += (target - self.less) * speed;
            let then = factor(self.less);
            let change = (then - now) / piece.len() as f32;
            for moment in piece {
                now += change;
                moment.iter_mut().for_each(|value| *value *= now);
            }
        }
    }

    /// Fewer steps from quiet to loud, and each value held for longer.
    fn crush(&mut self, settings: [u8; 4], block: &mut [[f32; 2]]) {
        let [bits, rate, tone, mix] = settings;
        // 2 to 16 bits, 500 to 48000 values a second.
        let steps = libm::powf(2.0, 1.0 + 14.0 * part(bits));
        let speed = libm::powf(96.0, part(rate) - 1.0);
        let open = one_pole(tone);
        let mix = part(mix);
        for moment in block {
            self.phase += speed;
            if self.phase >= 0.999 {
                self.phase = (self.phase - 1.0).max(0.0);
                self.held = moment.map(|value| {
                    let half = if value < 0.0 { -0.5 } else { 0.5 };
                    (value * steps + half) as i32 as f32 / steps
                });
            }
            for ((value, tone), held) in moment.iter_mut().zip(&mut self.tone).zip(self.held) {
                *tone += (held - *tone) * open;
                *value += (*tone - *value) * mix;
            }
        }
    }

    /// A copy a little later, whose lateness sways, a quarter of a turn apart on each side.
    fn chorus(&mut self, settings: [u8; 4], block: &mut [[f32; 2]], line: &mut [i16]) {
        let [rate, depth, tone, mix] = settings;
        let hz = 0.05 * libm::powf(100.0, part(rate));
        let sway = CHORUS_SWAY * part(depth);
        let open = one_pole(tone);
        let mix = part(mix);
        let late = |phase: f32| [0.0, 0.25].map(|apart| CHORUS_MIDDLE + sway * sine(phase + apart));
        let mut now = late(self.phase);
        self.phase = (self.phase + hz * block.len() as f32 / RATE as f32) % 1.0;
        let then = late(self.phase);
        let change = [0, 1].map(|side| (then[side] - now[side]) / block.len() as f32);
        for moment in block {
            for (side, value) in moment.iter().enumerate() {
                line[2 * self.at + side] = (value * KEPT) as i16;
            }
            self.at = (self.at + 1) % LINE;
            self.filled = (self.filled + 1).min(LINE);
            for (side, value) in moment.iter_mut().enumerate() {
                now[side] += change[side];
                let copy = self.echo(line, now[side], side);
                self.tone[side] += (copy - self.tone[side]) * open;
                *value += (self.tone[side] - *value) * mix;
            }
        }
    }

    /// The echoes are added to the sound, of which `dry` stays. With ping-pong they go from
    /// side to side.
    fn delay(
        &mut self,
        insert: Insert,
        (dry, open): (f32, f32),
        tempo: u16,
        block: &mut [[f32; 2]],
        line: &mut [i16],
    ) {
        let [time, feedback, _, mix] = insert.settings;
        let target = delay_moments(time, tempo);
        if self.filled == 0 {
            self.length = target;
        }
        let back = 0.95 * part(feedback);
        let mix = part(mix);
        for moment in block {
            // A changed time glides there, so that it bends and doesn't click.
            self.length += ((target - self.length) * 0.0005).clamp(-0.5, 0.5);
            let echo = self.echoes(line, self.length);
            for (value, tone) in echo.iter().zip(&mut self.tone) {
                *tone += (value - *tone) * open;
            }
            let [left, right] = *moment;
            let [first, second] = self.tone;
            let into = if insert.ping_pong {
                [(left + right) * 0.5 + second * back, first * back]
            } else {
                [left + first * back, right + second * back]
            };
            for (side, value) in into.iter().enumerate() {
                line[2 * self.at + side] = (value * KEPT) as i16;
            }
            self.at = if self.at + 1 == LINE { 0 } else { self.at + 1 };
            self.filled = (self.filled + 1).min(LINE);
            *moment = [left * dry + first * mix, right * dry + second * mix];
        }
    }

    /// [`Self::echo`] of both sides, working out where to read only once: the same, and much
    /// quicker.
    #[inline]
    fn echoes(&self, line: &[i16], length: f32) -> [f32; 2] {
        let whole = length as usize;
        // Right at the start of the line, where not all of it has anything yet.
        if whole == 0 || whole >= self.filled {
            return [0, 1].map(|side| self.echo(line, length, side));
        }
        let between = length - whole as f32;
        let near = if whole > self.at {
            self.at + LINE - whole
        } else {
            self.at - whole
        };
        let far = if near == 0 { LINE - 1 } else { near - 1 };
        let pair = |at: usize| {
            let pair = &line[2 * at..2 * at + 2];
            [f32::from(pair[0]) / KEPT, f32::from(pair[1]) / KEPT]
        };
        let (near, far) = (pair(near), pair(far));
        [0, 1].map(|side| near[side] + (far[side] - near[side]) * between)
    }

    /// What went into one side `length` moments ago. Silence from before anything did.
    fn echo(&self, line: &[i16], length: f32, side: usize) -> f32 {
        let whole = length as usize;
        let between = length - whole as f32;
        let read = |ago: usize| {
            if ago == 0 || ago > self.filled {
                return 0.0;
            }
            let at = if ago > self.at {
                self.at + LINE - ago
            } else {
                self.at - ago
            };
            f32::from(line[2 * at + side]) / KEPT
        };
        let near = read(whole);
        near + (read(whole + 1) - near) * between
    }
}

pub(crate) fn part(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

/// How much of the way to the input a simple low pass goes each moment, for a tone knob.
#[inline]
pub(crate) fn one_pole(tone: u8) -> f32 {
    let hz = 500.0 * libm::powf(36.0, part(tone));
    1.0 - libm::expf(-core::f32::consts::TAU * hz / RATE as f32)
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
