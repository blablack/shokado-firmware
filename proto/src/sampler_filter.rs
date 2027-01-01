//! Low, high and band pass in the style of an old sampler's filters (#168), as more choices of
//! the Filter effect's type.
//!
//! Ported from ZLowpass2, ZHighpass2 and ZBandpass2 of Airwindows
//! (<https://github.com/airwindows/airwindows>), which come with this notice:
//!
//! Copyright (c) 2018 Chris Johnson
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//!
//! Ours: in single precision, for 48 kHz only, without dither or their input, output and pole
//! controls (all four stages run). The resonance knob, and making up for the level that they
//! take off first, are ours.

use crate::modulation::sine;
use core::f32::consts::FRAC_1_SQRT_2;

const STAGES: usize = 4;
const RATE: f32 = 48_000.0;

/// What sets the three apart.
struct Shape {
    /// The cutoff goes from `lowest` to about `highest` Hz, by this power of the knob.
    lowest: f32,
    highest: f32,
    power: i32,
    resonance: f32,
    /// Each stage's input is raised by 1 over this, more at low cutoffs.
    drive: (f32, f32),
}

const SHAPES: [Shape; 3] = [
    Shape {
        lowest: 0.001_62,
        highest: 18_930.0,
        power: 3,
        resonance: FRAC_1_SQRT_2,
        drive: (1.212, 0.496),
    },
    Shape {
        lowest: 0.000_76,
        highest: 9500.0,
        power: 4,
        resonance: 1.0,
        drive: (1.0, 0.0),
    },
    Shape {
        lowest: 0.000_79,
        highest: 14_300.0,
        power: 4,
        resonance: 0.314,
        drive: (1.0, 0.304),
    },
];

/// A filter of second order: its coefficients.
#[derive(Clone, Copy)]
struct Second {
    forward: [f32; 3],
    back: [f32; 2],
}

impl Second {
    /// `kind` 0 is a low pass, 1 a high pass, 2 a band pass. `at` is a part of the rate.
    fn new(kind: usize, at: f32, resonance: f32) -> Self {
        // The tangent of half a turn times `at`, without `libm`'s 64 bit maths.
        let warped = sine(0.5 * at) / sine(0.5 * at + 0.25);
        let norm = 1.0 / (1.0 + warped / resonance + warped * warped);
        let forward = match kind {
            0 => [
                warped * warped * norm,
                2.0 * warped * warped * norm,
                warped * warped * norm,
            ],
            1 => [norm, -2.0 * norm, norm],
            _ => [warped / resonance * norm, 0.0, -warped / resonance * norm],
        };
        let back = [
            2.0 * (warped * warped - 1.0) * norm,
            (1.0 - warped / resonance + warped * warped) * norm,
        ];
        Self { forward, back }
    }

    fn run(&self, state: &mut [f32; 2], input: f32) -> f32 {
        let out = (input * self.forward[0] + state[0]).clamp(-1.0, 1.0);
        state[0] = input * self.forward[1] - out * self.back[0] + state[1];
        state[1] = input * self.forward[2] - out * self.back[1];
        out
    }
}

/// What one side carries over.
#[derive(Debug, Clone, Copy)]
struct Side {
    stages: [[f32; 2]; STAGES],
    /// What doesn't move at all, which is taken out.
    still: f32,
    /// Two filters that take out what is above hearing, before and after the last bend.
    top: [[f32; 2]; 2],
}

impl Side {
    const NONE: Self = Self {
        stages: [[0.0; 2]; STAGES],
        still: 0.0,
        top: [[0.0; 2]; 2],
    };
}

/// Where the corner of type `kind` is, as a part of the rate, and how sharp each stage is.
pub fn corner(kind: usize, cutoff: u8, resonance: u8) -> (f32, f32) {
    let shape = &SHAPES[kind.min(2)];
    let part = |value: u8| f32::from(value.min(100)) / 100.0;
    let cutoff = part(cutoff);
    let squared = cutoff * cutoff;
    let curve = if shape.power == 3 {
        squared * cutoff
    } else {
        squared * squared
    };
    let at = curve * shape.highest / RATE + shape.lowest;
    let sharp = shape.resonance * (1.0 + 3.0 * part(resonance) * part(resonance));
    (at, sharp)
}

#[derive(Debug, Clone, Copy)]
pub struct SamplerFilter {
    sides: [Side; 2],
}

impl SamplerFilter {
    pub const NONE: Self = Self {
        sides: [Side::NONE; 2],
    };

    /// `kind` is 0 for low, 1 for high and 2 for band pass. The rest is percent.
    #[inline(never)]
    pub fn run(&mut self, kind: u8, [cutoff, resonance, mix]: [u8; 3], block: &mut [[f32; 2]]) {
        let kind = usize::from(kind).min(2);
        let shape = &SHAPES[kind];
        let part = |value: u8| f32::from(value.min(100)) / 100.0;
        let (at, sharp) = corner(kind, cutoff, resonance);
        let cutoff = part(cutoff);
        let stage = Second::new(kind, at, sharp);
        let top = Second::new(0, 15_500.0 / RATE, 0.935);
        let drive = 1.0 / (shape.drive.0 - (1.0 - cutoff) * shape.drive.1);
        let trim = 0.1 + 3.712 * at;
        let mix = part(mix);
        for moment in block {
            for (value, side) in moment.iter_mut().zip(&mut self.sides) {
                let mut sound = value.clamp(-1.0, 1.0) * trim;
                for state in &mut side.stages {
                    sound = stage.run(state, sound * drive);
                }
                sound *= drive;
                side.still += (sound - side.still) * 0.000_634;
                sound = top
                    .run(&mut side.top[0], sound - side.still)
                    .clamp(-1.0, 1.0);
                sound -= sound * sound * sound * sound * sound * 0.176_8;
                sound = top.run(&mut side.top[1], sound) / trim;
                *value += (sound - *value) * mix;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a quiet wave of this many hertz comes out, 1 being as it went in.
    fn loudness(kind: u8, cutoff: u8, hertz: f32) -> f32 {
        let mut filter = SamplerFilter::NONE;
        let mut most = 0.0_f32;
        for n in 0..48_000 {
            let wave = 0.1 * libm::sinf(n as f32 * hertz * core::f32::consts::TAU / RATE);
            let mut moment = [[wave; 2]];
            filter.run(kind, [cutoff, 0, 100], &mut moment);
            if n > 24_000 {
                most = most.max(libm::fabsf(moment[0][0]));
            }
        }
        most / 0.1
    }

    #[test]
    fn each_type_passes_its_own_part() {
        assert!(loudness(0, 50, 100.0) > 0.7 && loudness(0, 50, 10_000.0) < 0.05);
        assert!(loudness(1, 60, 8000.0) > 0.5 && loudness(1, 60, 100.0) < 0.05);
        let middle = loudness(2, 50, 900.0);
        assert!(middle > loudness(2, 50, 60.0) * 4.0 && middle > loudness(2, 50, 12_000.0) * 4.0);
    }

    #[test]
    fn it_stays_in_bounds_whatever_the_knobs_say() {
        for kind in 0..3 {
            for cutoff in [0, 50, 100] {
                let mut filter = SamplerFilter::NONE;
                let mut block = [[1.5, -1.5]; 64];
                for _ in 0..100 {
                    filter.run(kind, [cutoff, 100, 100], &mut block);
                    for value in block.as_flattened() {
                        assert!(value.is_finite() && libm::fabsf(*value) < 20.0, "{value}");
                    }
                    block = [[1.5, -1.5]; 64];
                }
            }
        }
    }
}
