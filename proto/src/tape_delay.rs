//! The delay send's tape echo: TapeDelay2 from Chris Johnson's Airwindows
//! (github.com/airwindows/airwindows), ported from C++.
//!
//! Copyright (c) 2018 Chris Johnson. Released under the MIT License:
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this
//! software and associated documentation files (the "Software"), to deal in the Software
//! without restriction, including without limitation the rights to use, copy, modify, merge,
//! publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
//! to whom the Software is furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all copies or
//! substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
//! INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
//! PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
//! FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
//! OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
//! DEALINGS IN THE
//! SOFTWARE.
//!
//! It works like a tape loop: a head goes round a line of sound, and the faster it goes the
//! sooner it comes round again. So a changed time bends the pitch of what is already there,
//! and the flutter is the head going a little faster and slower, the more the louder the
//! sound is.
//!
//! What is different here: numbers of half the size, in a line of 16 bit ones; no dry sound,
//! as it is a send; Reso has no knob; the time is turned into the head's speed, so that note
//! values work; and echoes that go from side to side.

use crate::modulation::sine;

/// A sample in the line, per 1.0: up to 4 fits.
const KEPT: f32 = 8192.0;
/// The plugin's Reso, which has no knob here. At 0 the filter hardly does anything.
const RESO: f32 = 0.3;
/// The head's speed at the shortest time, as in the plugin: 1 takes the whole line.
const FASTEST: f32 = 26.0;

/// What the knobs are at.
#[derive(Debug, Clone, Copy)]
pub struct Knobs {
    /// The time, in moments.
    pub moments: f32,
    /// All from 0 to 1.
    pub feedback: f32,
    pub tone: f32,
    pub flutter: f32,
    pub level: f32,
    pub ping_pong: bool,
}

/// A band pass filter's numbers.
#[derive(Debug, Clone, Copy)]
struct Band {
    a0: f32,
    b1: f32,
    b2: f32,
}

impl Band {
    fn new(frequency: f32, resonance: f32) -> Self {
        let warped = libm::tanf(core::f32::consts::PI * frequency);
        let norm = 1.0 / (1.0 + warped / resonance + warped * warped);
        Self {
            a0: warped / resonance * norm,
            b1: 2.0 * (warped * warped - 1.0) * norm,
            b2: (1.0 - warped / resonance + warped * warped) * norm,
        }
    }

    #[inline]
    fn pass(self, input: f32, memory: &mut [f32; 2]) -> f32 {
        let out = input * self.a0 + memory[0];
        memory[0] = memory[1] - out * self.b1;
        memory[1] = -input * self.a0 - out * self.b2;
        out
    }
}

/// One side's head and what it remembers.
#[derive(Debug, Clone, Copy)]
struct Side {
    /// Where the head is in the line. It goes down.
    head: f32,
    /// How much of the line has been written since the start: the rest is old.
    written: usize,
    last: f32,
    /// Where the flutter is, in turns.
    sway: f32,
    again: [f32; 2],
    out: [f32; 2],
}

impl Side {
    const START: Self = Self {
        head: 0.0,
        written: 0,
        last: 0.0,
        sway: 0.0,
        again: [0.0; 2],
        out: [0.0; 2],
    };

    /// What the line has where the head is: what it wrote a round ago, if it did.
    #[inline]
    fn read(&self, line: &[i16], side: usize) -> f32 {
        let moments = line.len() / 2;
        let at = (self.head as usize).min(moments - 1);
        let age = if at == 0 { 0 } else { moments - at };
        if age < self.written {
            f32::from(line[2 * at + side]) / KEPT
        } else {
            0.0
        }
    }

    /// Move the head on by `speed`, and write all that it passes, sliding to `new`.
    #[inline]
    fn write(&mut self, line: &mut [i16], side: usize, speed: f32, new: f32) {
        let moments = line.len() / 2;
        let mut at = (self.head as usize).min(moments - 1);
        self.head -= speed;
        if self.head < 0.0 {
            self.head += moments as f32;
        }
        if self.head >= moments as f32 {
            self.head = 0.0;
        }
        let to = self.head as usize;
        let step = (new - self.last) / speed;
        let mut value = self.last;
        let passed = if at >= to { at - to } else { at + moments - to };
        for _ in 0..passed {
            line[2 * at + side] = (value * KEPT) as i16;
            value += step;
            at = if at == 0 { moments - 1 } else { at - 1 };
        }
        self.written = (self.written + passed).min(moments);
        self.last = new;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct State {
    sides: [Side; 2],
    /// The two filters for the tone they were last worked out for: that takes long, and the
    /// second chip asks every other moment.
    filters: Option<(f32, [Band; 2])>,
}

impl State {
    pub const NONE: Self = Self {
        sides: [Side::START; 2],
        filters: None,
    };

    /// `block` comes in as what is sent and goes out as the echoes alone. `line` holds both
    /// sides, as many moments each as the longest time.
    pub fn run(&mut self, knobs: Knobs, block: &mut [[f32; 2]], line: &mut [i16]) {
        let moments = line.len() / 2;
        if moments < 2 {
            return;
        }
        let base = (moments as f32 / knobs.moments.max(1.0)).clamp(1.0, FASTEST);
        let tone = knobs.tone;
        let frequency = tone * tone * tone * 0.4 + 0.0001;
        let [again, out] = match self.filters {
            Some((last, filters)) if last == tone => filters,
            _ => {
                let resonance = RESO * RESO + 0.01;
                let filters = [1.0, core::f32::consts::GOLDEN_RATIO]
                    .map(|by| Band::new(frequency, resonance * by));
                self.filters = Some((tone, filters));
                filters
            }
        };
        let squared = knobs.flutter * knobs.flutter;
        let flutter = squared * squared * knobs.flutter * base * (frequency * 0.09 + 0.025);
        let feedback = knobs.feedback * knobs.feedback;
        for moment in block {
            let mut dry = *moment;
            // What each head finds: the echo that comes round now.
            let found = [0, 1].map(|side| self.sides[side].read(line, side));
            let from = if knobs.ping_pong {
                dry = [(dry[0] + dry[1]) * 0.5, 0.0];
                [found[1], found[0]]
            } else {
                found
            };
            for side in 0..2 {
                // With ping-pong the right side has no sound of its own: both heads sway
                // with the left, so that they stay together.
                let loud = if knobs.ping_pong { dry[0] } else { dry[side] };
                let head = &mut self.sides[side];
                let speed = base + flutter * (sine(head.sway) + 1.0);
                head.sway += 0.05 / core::f32::consts::TAU * loud * loud;
                if head.sway >= 1.0 {
                    head.sway -= 1.0;
                }
                let new = again.pass(dry[side] + from[side] * feedback, &mut head.again);
                head.write(line, side, speed, new);
                let heard = head.read(line, side);
                moment[side] = out.pass(heard, &mut head.out) * knobs.level;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: usize = 96_000;

    fn knobs() -> Knobs {
        Knobs {
            moments: 12_000.0,
            feedback: 0.7,
            tone: 0.5,
            flutter: 0.0,
            level: 1.0,
            ping_pong: false,
        }
    }

    /// How loud each side is in each piece of 1000 moments, after a short burst on the left.
    fn echoes(knobs: Knobs, pieces: usize) -> std::vec::Vec<[f32; 2]> {
        // Full of noise from before, which must not be heard.
        let mut line = std::vec![20_000i16; 2 * LINE];
        let mut state = State::NONE;
        (0..pieces)
            .map(|piece| {
                let mut block = [[0.0f32; 2]; 1000];
                if piece == 0 {
                    for (n, moment) in block.iter_mut().enumerate().take(480) {
                        moment[0] = if n / 24 % 2 == 0 { 0.5 } else { -0.5 };
                    }
                }
                state.run(knobs, &mut block, &mut line);
                [0, 1].map(|side| {
                    block
                        .iter()
                        .fold(0.0f32, |most, moment| most.max(moment[side].abs()))
                })
            })
            .collect()
    }

    #[test]
    fn a_burst_comes_back_after_the_time_and_dies_away() {
        let heard = echoes(knobs(), 40);
        assert!(heard[..11].iter().all(|piece| piece[0] < 0.01), "too soon");
        let (first, second) = (heard[12][0], heard[24][0]);
        assert!(first > 0.05, "no echo: {first}");
        assert!(second > 0.005 && second < first, "{first} {second}");
        assert!(heard.iter().all(|piece| piece[1] == 0.0), "right side");
    }

    #[test]
    fn with_ping_pong_the_echoes_change_sides() {
        let mut both = knobs();
        both.ping_pong = true;
        let heard = echoes(both, 30);
        assert!(
            heard[12][0] > 0.02 && heard[12][1] < 0.01,
            "{:?}",
            heard[12]
        );
        assert!(
            heard[24][1] > 0.002 && heard[24][0] < heard[24][1],
            "{:?}",
            heard[24]
        );
    }

    #[test]
    fn nothing_grows_out_of_bounds() {
        for moments in [1.0, 480.0, 3700.0, 95_998.0, 200_000.0] {
            for (feedback, tone, flutter) in [(1.0, 0.0, 1.0), (1.0, 1.0, 1.0), (0.5, 0.5, 0.5)] {
                let all = Knobs {
                    moments,
                    feedback,
                    tone,
                    flutter,
                    level: 1.0,
                    ping_pong: false,
                };
                let heard = echoes(all, 300);
                let most = heard
                    .iter()
                    .flatten()
                    .fold(0.0f32, |most, piece| most.max(*piece));
                assert!(most.is_finite() && most < 8.0, "{moments} {most}");
            }
        }
    }
}
