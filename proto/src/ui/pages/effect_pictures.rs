//! What each insert effect does, drawn from its knobs (#193). The compressor's and the
//! chorus's move with the sound. They are pictures to set by, not measurements.

use crate::beeps::RATE;
use crate::cutoff;
use crate::effects::{self, Moving};
use crate::modulation::sine;
use crate::project::Insert;
use crate::sampler_filter;
use crate::ui::canvas::*;
use crate::ui::text;

/// One insert as it is to be drawn.
pub(super) struct Picture {
    pub insert: Insert,
    pub moving: Moving,
    pub tempo: u16,
    pub color: u16,
}

/// How wide each step of a curve is.
const STEP: i32 = 4;
/// How thick a curve is.
const THICK: i32 = 3;

pub(super) fn draw(canvas: &mut Canvas, rect: Rect, picture: &Picture) {
    let settings = picture.insert.settings.map(part);
    match picture.insert.kind {
        effects::COMPRESSOR => compressor(canvas, rect, picture),
        effects::FILTER => filter(canvas, rect, picture),
        effects::DRIVE => drive(canvas, rect, settings, picture.color),
        effects::DELAY => delay(canvas, rect, picture),
        effects::CRUSHER => crusher(canvas, rect, settings, picture.color),
        effects::CHORUS => chorus(canvas, rect, settings, picture),
        effects::TAPE => tape(canvas, rect, settings, picture.color),
        effects::DRUM => drum(canvas, rect, settings, picture.color),
        _ => {}
    }
}

fn part(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

/// A line from left to right. `height` says how high it is, 0 at the bottom of `rect` and 1
/// at its top, for a place from 0 to 1 across.
#[inline(never)]
fn curve(canvas: &mut Canvas, rect: Rect, color: u16, height: &dyn Fn(f32) -> f32) {
    let row = |x: i32| {
        let up = height(x as f32 / rect.wide as f32).clamp(0.0, 1.0);
        rect.y + ((rect.high - THICK) as f32 * (1.0 - up)) as i32
    };
    let mut before = row(0);
    for x in (0..rect.wide).step_by(STEP as usize) {
        let now = row(x + STEP / 2);
        let (top, bottom) = (before.min(now), before.max(now));
        let wide = STEP.min(rect.wide - x);
        canvas.fill(
            Rect::new(rect.x + x, top, wide, bottom - top + THICK),
            color,
        );
        before = now;
    }
}

/// The dark ground that a picture lies on, and the room inside it.
#[inline(never)]
fn ground(canvas: &mut Canvas, rect: Rect) -> Rect {
    canvas.round(rect, 6, BAR_FILL);
    rect.inside(8)
}

/// What comes out for what goes in, both from -1 to 1, against what goes in unchanged.
#[inline(never)]
fn transfer(canvas: &mut Canvas, rect: Rect, color: u16, out: &dyn Fn(f32) -> f32) {
    let inner = ground(canvas, rect);
    canvas.fill(
        Rect::new(inner.x, inner.y + inner.high / 2, inner.wide, 1),
        EDGE,
    );
    canvas.fill(
        Rect::new(inner.x + inner.wide / 2, inner.y, 1, inner.high),
        EDGE,
    );
    curve(canvas, inner, FAINT, &|across| across);
    curve(canvas, inner, color, &|across| {
        0.5 + 0.5 * out(2.0 * across - 1.0)
    });
}

/// What comes out for what goes in, in decibels, with a dot where the sound is, and beside
/// it how much is taken off now.
fn compressor(canvas: &mut Canvas, rect: Rect, picture: &Picture) {
    /// The quietest that is shown, and the most that the meter holds.
    const FLOOR: f32 = -60.0;
    const MOST: f32 = 24.0;
    let [threshold, ratio, _, _] = picture.insert.settings.map(part);
    let threshold = 60.0 * threshold + FLOOR;
    let share = 1.0 - 1.0 / (1.0 + 19.0 * ratio * ratio);
    let keyed = picture.insert.key != 0;
    let gain = if keyed {
        0.0
    } else {
        (-0.5 * threshold * share).min(MOST)
    };
    let out = |level: f32| level - (level - threshold).max(0.0) * share + gain;
    let up = |level: f32| (level - FLOOR) / -FLOOR;
    let square = ground(canvas, Rect::new(rect.x, rect.y, rect.high, rect.high));
    let at = square.x + (up(threshold) * square.wide as f32) as i32;
    canvas.fill(Rect::new(at, square.y, 1, square.high), EDGE);
    curve(canvas, square, FAINT, &|across| across);
    curve(canvas, square, picture.color, &|across| {
        up(out(FLOOR * (1.0 - across)))
    });
    let heard = 20.0 * libm::log10f(picture.moving.heard.max(0.000_001));
    // With a key the curve is of the key, not of what comes out.
    if heard > FLOOR && !keyed && picture.insert.on {
        let across = up(heard).min(1.0);
        let x = square.x + (across * (square.wide - 10) as f32) as i32;
        let high = up(out(heard)).clamp(0.0, 1.0);
        let y = square.y + ((1.0 - high) * (square.high - 10) as f32) as i32;
        canvas.round(Rect::new(x, y, 10, 10), 5, WHITE);
    }
    let less = if picture.insert.on {
        picture.moving.less
    } else {
        0.0
    };
    let left = rect.x + rect.high + 24;
    let bed = Rect::new(left, rect.y + 4, 36, rect.high - 8);
    canvas.round(bed, 4, TRACK_BED);
    let lit = (bed.high as f32 * (less / MOST).clamp(0.0, 1.0)) as i32;
    canvas.fill(Rect::new(bed.x, bed.y, bed.wide, lit), AMBER);
    let label = Rect::new(left + 46, rect.y + 44, 70, 24);
    canvas.text(label, "Takes", Face::S19, DIM, Align::Left);
    let label = Rect::new(left + 46, rect.y + 68, 80, 32);
    let shown = text(format_args!("{} dB", libm::roundf(less) as i32));
    canvas.text(label, shown.as_str(), Face::B26, TEXT, Align::Left);
}

/// How loud each pitch comes out, from 20 Hz to 20 kHz.
fn filter(canvas: &mut Canvas, rect: Rect, picture: &Picture) {
    let [kind, cutoff, resonance, mix] = picture.insert.settings;
    let sampler = kind >= 3;
    let (corner, sharp, stages) = if sampler {
        let (at, sharp) = sampler_filter::corner(usize::from(kind - 3), cutoff, resonance);
        (tangent(at), sharp, 4)
    } else {
        let damping = 2.0 - 1.9 * part(resonance);
        (cutoff::warped(cutoff), 1.0 / damping, 1)
    };
    let kind = kind % 3;
    let mix = part(mix);
    let inner = ground(canvas, rect);
    // The loudness as it went in: 0 dB, a third from the top of -36 to +18.
    let shown = |decibels: f32| (decibels + 36.0) / 54.0;
    let as_in = inner.y + (inner.high as f32 * (1.0 - shown(0.0))) as i32;
    canvas.fill(Rect::new(inner.x, as_in, inner.wide, 1), EDGE);
    curve(canvas, inner, picture.color, &|across| {
        let hertz = 20.0 * libm::powf(1000.0, across);
        let turned = tangent((hertz / RATE as f32).min(0.49)) / corner;
        // One stage is 1 over (real + i imaginary), times what its type lets through.
        let (real, imaginary) = (1.0 - turned * turned, turned / sharp);
        let under = (real * real + imaginary * imaginary).max(0.000_000_1);
        // The sampler's band pass is as loud at its corner however sharp it is.
        let (top_real, top_imaginary) = match kind {
            0 => (1.0, 0.0),
            1 => (-turned * turned, 0.0),
            _ if sampler => (0.0, turned / sharp),
            _ => (0.0, turned),
        };
        let mut through = (1.0, 0.0);
        let stage = (
            (top_real * real + top_imaginary * imaginary) / under,
            (top_imaginary * real - top_real * imaginary) / under,
        );
        for _ in 0..stages {
            through = (
                through.0 * stage.0 - through.1 * stage.1,
                through.0 * stage.1 + through.1 * stage.0,
            );
        }
        let real = 1.0 + (through.0 - 1.0) * mix;
        let imaginary = through.1 * mix;
        let size = libm::sqrtf(real * real + imaginary * imaginary);
        shown(20.0 * libm::log10f(size.max(0.000_1)))
    });
}

/// The tangent of half a turn times `at`.
fn tangent(at: f32) -> f32 {
    sine(0.5 * at) / sine(0.5 * at + 0.25)
}

fn drive(canvas: &mut Canvas, rect: Rect, [amount, _, level, mix]: [f32; 4], color: u16) {
    let gain = 1.0 + 30.0 * amount * amount;
    transfer(canvas, rect, color, &|x| {
        let pushed = x * gain;
        let bent = pushed / (1.0 + libm::fabsf(pushed)) * 1.4 * level;
        x + (bent - x) * mix
    });
}

/// The hit and its echoes over four seconds. With ping-pong they go from above to below.
fn delay(canvas: &mut Canvas, rect: Rect, picture: &Picture) {
    const SECONDS: f32 = 4.0;
    let [time, feedback, _, mix] = picture.insert.settings;
    let apart = effects::delay_moments(time, picture.tempo) / RATE as f32;
    let inner = ground(canvas, rect);
    let middle = inner.y + inner.high / 2;
    canvas.fill(Rect::new(inner.x, middle, inner.wide, 1), EDGE);
    let half = (inner.high / 2) as f32;
    let mut bar = |at: f32, size: f32, side: Option<bool>, color: u16| {
        let x = inner.x + (at / SECONDS * (inner.wide - 6) as f32) as i32;
        let high = (half * size).max(2.0) as i32;
        let (top, high) = match side {
            None => (middle - high, 2 * high),
            Some(true) => (middle - high, high),
            Some(false) => (middle, high),
        };
        canvas.fill(Rect::new(x, top, 6, high), color);
    };
    bar(0.0, 1.0, None, TEXT);
    let mut size = part(mix);
    let mut at = apart;
    let mut number = 0;
    while at <= SECONDS && size > 0.03 && number < 64 {
        let side = picture.insert.ping_pong.then_some(number % 2 == 0);
        // Quiet echoes are drawn taller than they are, to be seen.
        bar(at, libm::sqrtf(size), side, picture.color);
        size *= 0.95 * part(feedback);
        at += apart;
        number += 1;
    }
}

/// Two waves, with as few steps and as long a hold as the knobs say.
fn crusher(canvas: &mut Canvas, rect: Rect, [bits, rate, _, mix]: [f32; 4], color: u16) {
    /// Moments of sound across the picture.
    const MOMENTS: f32 = 96.0;
    let steps = libm::powf(2.0, 1.0 + 14.0 * bits);
    let hold = libm::powf(96.0, 1.0 - rate);
    let inner = ground(canvas, rect);
    let wave = |moment: f32| 0.9 * sine(moment * 2.0 / MOMENTS);
    curve(canvas, inner, FAINT, &|across| {
        0.5 + 0.5 * wave(across * MOMENTS)
    });
    curve(canvas, inner, color, &|across| {
        let moment = across * MOMENTS;
        let held = wave(libm::floorf(moment / hold) * hold);
        let stepped = libm::roundf(held * steps) / steps;
        let clean = wave(moment);
        0.5 + 0.5 * (clean + (stepped - clean) * mix)
    });
}

/// How late each side's copy is over the next four seconds, which runs while it plays.
fn chorus(canvas: &mut Canvas, rect: Rect, [rate, depth, _, mix]: [f32; 4], picture: &Picture) {
    const SECONDS: f32 = 4.0;
    let hertz = 0.05 * libm::powf(100.0, rate);
    let inner = ground(canvas, rect);
    let middle = inner.y + inner.high / 2;
    canvas.fill(Rect::new(inner.x, middle, inner.wide, 1), EDGE);
    let faint = shade(picture.color, BAR_FILL, 20 + (mix * 60.0) as u32);
    for (apart, color) in [(0.25, faint), (0.0, picture.color)] {
        curve(canvas, inner, color, &|across| {
            let turns = picture.moving.phase + apart + hertz * SECONDS * across;
            0.5 + 0.45 * depth * sine(turns)
        });
    }
}

/// The tape's saturation, and beside it how its speed wobbles.
fn tape(canvas: &mut Canvas, rect: Rect, [drive, _, wobble, mix]: [f32; 4], color: u16) {
    let gain = 1.0 + 9.0 * drive * drive;
    let level = 0.923_9 / libm::sqrtf(gain);
    let square = Rect::new(rect.x, rect.y, 240, rect.high);
    transfer(canvas, square, color, &|x| {
        // The sine that the tape bends with, up to where it has its top.
        let bent = sine((x * gain).clamp(-2.305_929, 2.305_929) / core::f32::consts::TAU);
        x + (bent * level - x) * mix
    });
    let beside = Rect::new(rect.x + 248, rect.y, rect.wide - 248, rect.high);
    let inner = ground(canvas, beside);
    let label = Rect::new(inner.x, inner.y, 120, 24);
    canvas.text(label, "Speed", Face::S19, DIM, Align::Left);
    let depth = wobble * wobble;
    curve(canvas, inner, color, &|across| {
        let uneven = sine(across * 3.0) * 0.7 + sine(across * 7.3) * 0.3;
        0.4 + 0.4 * depth * uneven
    });
}

/// One hit: punch raises its start, drive makes it fuller, and the sub sounds on under it.
fn drum(canvas: &mut Canvas, rect: Rect, [punch, drive, sub, mix]: [f32; 4], color: u16) {
    let inner = ground(canvas, rect);
    let middle = inner.y + inner.high / 2;
    let gain = 1.0 + 9.0 * drive * drive;
    for x in (0..inner.wide).step_by(6) {
        let across = x as f32 / inner.wide as f32;
        let fading = libm::expf(-6.0 * across);
        let raised = 0.45 * fading * (1.0 + punch * libm::expf(-30.0 * across));
        let pushed = raised * gain / (1.0 + (gain - 1.0) * raised.min(1.0));
        let size = raised + (pushed - raised) * mix;
        let high = ((inner.high / 2) as f32 * size.min(1.0)) as i32;
        canvas.fill(
            Rect::new(inner.x + x, middle - high, 4, 2 * high + 1),
            color,
        );
    }
    curve(canvas, inner, TEXT, &|across| {
        0.5 + 0.45 * sub * mix * libm::expf(-2.5 * across) * sine(across * 6.0)
    });
}
