//! What a track, or the whole mix, does while a fill is on (#189), after its inserts and EQ.

use crate::beeps::RATE;
use crate::cutoff;
use crate::project::{BAR, STEP, TRACKS};

pub const NONE: u8 = 0;
/// Silence. What rings in the sends goes on.
pub const KILL: u8 = 1;
/// The lows are taken out, as on a DJ's mixer.
pub const LOWS: u8 = 2;
/// On for half of each 1/16, off for the other half.
pub const GATE: u8 = 3;
/// The first 1/16 of the fill, again and again.
pub const STUTTER: u8 = 4;
/// A low pass that closes over each bar.
pub const FILTER: u8 = 5;
/// The track goes into the delay as well. Not for the whole mix, which comes after it.
pub const ECHO: u8 = 6;

pub const NAMES: [&str; 7] = [
    "None",
    "Kill",
    "Kill lows",
    "Gate",
    "Stutter",
    "Filter",
    "Echo throw",
];

/// The longest 1/16 that is repeated: at 40 beats a minute.
const SLICE: usize = (RATE * 60 / 40 / 4) as usize;
/// Values that the stutters keep: both sides of a slice for each track and the master.
pub const MEMORY: usize = (TRACKS + 1) * SLICE * 2;
/// A value of 1 in that memory, which leaves room for four times full scale.
const KEPT: f32 = 8192.0;
/// How far in or out a fill goes in a moment: all the way in 4 ms.
const FADE: f32 = 1.0 / 192.0;
/// The same for the gate and the ends of a slice: 1 ms.
const EDGE: usize = 48;
/// How far the low passes of [`LOWS`] go to their input in a moment: about 300 Hz.
const LOW: f32 = 0.038;

/// Where in the bar a piece of sound starts.
#[derive(Debug, Clone, Copy)]
pub struct Time {
    /// Ticks into the bar.
    pub at: f32,
    /// Ticks that go by in a moment.
    pub per_moment: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct State {
    kind: u8,
    /// How much of the fill is heard, 0 to 1.
    wet: f32,
    gate: f32,
    memory: [[f32; 2]; 2],
    /// Moments of the stutter's slice, how many are kept, and which is next.
    length: usize,
    kept: usize,
    at: usize,
}

impl State {
    pub const NONE: Self = Self {
        kind: NONE,
        wet: 0.0,
        gate: 1.0,
        memory: [[0.0; 2]; 2],
        length: 0,
        kept: 0,
        at: 0,
    };

    /// Whether it makes sound by itself now, from what it kept.
    pub fn loops(&self) -> bool {
        self.kind == STUTTER && self.wet > 0.0
    }

    /// Nothing comes to it. A fill that is on is there when something does, but a stutter
    /// waits for a sound to repeat.
    pub fn wait(&mut self, (kind, on): (u8, bool)) {
        let wet = if on && kind != NONE && kind != STUTTER {
            1.0
        } else {
            0.0
        };
        *self = Self {
            kind,
            wet,
            ..Self::NONE
        };
    }

    /// Change `block` if `on`, or while it still fades out. `slice` is the stutter's memory.
    pub fn run(
        &mut self,
        (kind, on): (u8, bool),
        time: Time,
        block: &mut [[f32; 2]],
        slice: Option<&mut [i16]>,
    ) {
        if kind != self.kind {
            *self = Self { kind, ..Self::NONE };
        }
        let to = if on && kind != NONE { 1.0 } else { 0.0 };
        if to == 0.0 && self.wet == 0.0 {
            return;
        }
        if self.wet == 0.0 {
            *self = Self { kind, ..Self::NONE };
            let sixteenth = STEP as f32 / time.per_moment.max(0.000_001);
            self.length = (sixteenth as usize).clamp(2 * EDGE, SLICE);
        }
        let mut slice = slice.filter(|slice| slice.len() >= 2 * SLICE);
        // The filter's corner, 90 to 35 over the bar.
        let cutoff = cutoff::warped(90 - (55.0 * time.at / BAR as f32) as u8);
        for (number, moment) in block.iter_mut().enumerate() {
            self.wet = if to > self.wet {
                (self.wet + FADE).min(to)
            } else {
                (self.wet - FADE).max(to)
            };
            let changed = match kind {
                KILL => [0.0; 2],
                LOWS => self.cut_lows(*moment),
                GATE => self.chop(*moment, time.at + number as f32 * time.per_moment),
                STUTTER => match &mut slice {
                    Some(slice) => self.stutter(*moment, slice),
                    None => *moment,
                },
                FILTER => self.close(*moment, cutoff),
                _ => *moment,
            };
            for (value, changed) in moment.iter_mut().zip(changed) {
                *value += (changed - *value) * self.wet;
            }
        }
    }

    /// Two high passes, one after the other.
    fn cut_lows(&mut self, moment: [f32; 2]) -> [f32; 2] {
        let mut out = moment;
        for memory in &mut self.memory {
            for (value, low) in out.iter_mut().zip(memory) {
                *low += (*value - *low) * LOW;
                *value -= *low;
            }
        }
        out
    }

    fn chop(&mut self, moment: [f32; 2], tick: f32) -> [f32; 2] {
        let open = (tick as u32 % STEP) < STEP / 2;
        let step = 1.0 / EDGE as f32;
        self.gate = if open {
            (self.gate + step).min(1.0)
        } else {
            (self.gate - step).max(0.0)
        };
        moment.map(|value| value * self.gate)
    }

    fn stutter(&mut self, moment: [f32; 2], slice: &mut [i16]) -> [f32; 2] {
        // Each track has its own stretch of the memory, given by the caller.
        if self.kept < self.length {
            for (side, value) in moment.iter().enumerate() {
                slice[2 * self.kept + side] = (value * KEPT) as i16;
            }
            self.kept += 1;
            return moment;
        }
        let at = self.at;
        self.at = (at + 1) % self.length;
        // Faded at both ends, so that going round doesn't click.
        let end = at.min(self.length - 1 - at);
        let level = (end as f32 / EDGE as f32).min(1.0);
        [0, 1].map(|side| f32::from(slice[2 * at + side]) / KEPT * level)
    }

    fn close(&mut self, moment: [f32; 2], warped: f32) -> [f32; 2] {
        let first = 1.0 / (1.0 + warped * (warped + 1.0));
        let [a1, a2, a3] = [first, warped * first, warped * warped * first];
        let mut out = moment;
        for (value, memory) in out.iter_mut().zip(&mut self.memory) {
            let v3 = *value - memory[1];
            let v1 = a1 * memory[0] + a2 * v3;
            let v2 = memory[1] + a2 * memory[0] + a3 * v3;
            *memory = [2.0 * v1 - memory[0], 2.0 * v2 - memory[1]];
            *value = v2;
        }
        out
    }
}

/// The stretch of the stutters' memory that belongs to track `number`, or to the master.
pub fn slice(memory: &mut [i16], number: usize) -> Option<&mut [i16]> {
    memory
        .as_chunks_mut::<{ 2 * SLICE }>()
        .0
        .get_mut(number)
        .map(|slice| slice.as_mut_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    /// 120 beats a minute.
    const TIME: Time = Time {
        at: 0.0,
        per_moment: 192.0 / RATE as f32,
    };

    /// How much of a steady wave of this many hertz is left after the fill has settled.
    fn left(kind: u8, hertz: f32) -> f32 {
        let (mut state, mut most) = (State::NONE, 0.0_f32);
        for n in 0..4800 {
            let wave = libm::sinf(n as f32 * hertz * core::f32::consts::TAU / RATE as f32);
            let mut block = [[wave; 2]];
            state.run((kind, true), TIME, &mut block, None);
            if n > 2400 {
                most = most.max(libm::fabsf(block[0][0]));
            }
        }
        most
    }

    #[test]
    fn kill_is_silent_and_kill_lows_keeps_the_highs() {
        assert!(left(KILL, 1000.0) < 0.000_1);
        assert!(left(LOWS, 50.0) < 0.1);
        assert!(left(LOWS, 5000.0) > 0.8);
        assert!(left(NONE, 50.0) > 0.99);
    }

    #[test]
    fn the_gate_is_open_and_shut_in_turns_and_lets_go_after() {
        let mut state = State::NONE;
        // A 1/16 at 120 beats a minute is 6000 moments.
        let mut block = vec![[1.0f32; 2]; 6000];
        state.run((GATE, true), TIME, &mut block, None);
        assert_eq!(block[2000][0], 1.0);
        assert_eq!(block[5000][0], 0.0);
        let mut block = vec![[1.0f32; 2]; 6000];
        state.run((GATE, false), TIME, &mut block, None);
        assert_eq!(block[5000][0], 1.0);
    }

    #[test]
    fn the_stutter_repeats_the_first_sixteenth_even_when_silence_follows() {
        let mut state = State::NONE;
        let mut memory = vec![0i16; 2 * SLICE];
        let mut block = vec![[0.5f32; 2]; 6000];
        state.run((STUTTER, true), TIME, &mut block, Some(&mut memory));
        assert!(state.loops());
        let mut block = vec![[0.0f32; 2]; 6000];
        state.run((STUTTER, true), TIME, &mut block, Some(&mut memory));
        assert!((block[3000][0] - 0.5).abs() < 0.001);
        assert!(block[0][0].abs() < 0.02, "faded at the seam");
    }
}
