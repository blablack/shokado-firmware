//! The small picture of each effect, beside its name on the FX page. Made of boxes, as the
//! icons' font is in the flashed build.

use super::canvas::*;
use crate::effects;

/// How wide and high an icon is.
pub(super) const ICON: i32 = 48;

/// A part of an icon: left, top, width, height. The two top bits of the left say how it is
/// drawn, to keep it in four bytes: the build that is loaded over USB has little room.
type Part = [u8; 4];

/// Its short sides rounded off.
const ROUND: u8 = 0x40;
const RING: u8 = 0x80;

const fn square(x: u8, y: u8, wide: u8, high: u8) -> Part {
    [x, y, wide, high]
}

const fn round(x: u8, y: u8, wide: u8, high: u8) -> Part {
    [x | ROUND, y, wide, high]
}

const fn ring(x: u8, y: u8, wide: u8, high: u8) -> Part {
    [x | RING, y, wide, high]
}

/// A wave with its tops cut off.
const DRIVE: &[Part] = &[
    square(0, 22, 5, 8),
    square(5, 10, 5, 12),
    square(10, 6, 14, 6),
    square(24, 10, 5, 28),
    square(29, 36, 14, 6),
    square(43, 24, 5, 12),
];
/// A hit and its repeats, each weaker.
const DELAY: &[Part] = &[
    round(2, 4, 9, 40),
    round(16, 14, 8, 30),
    round(29, 24, 7, 20),
    round(41, 34, 6, 10),
];
/// The highs falling away.
const FILTER: &[Part] = &[
    round(2, 14, 22, 6),
    round(22, 16, 6, 6),
    round(26, 20, 6, 6),
    round(30, 25, 6, 6),
    round(34, 30, 6, 6),
    round(38, 35, 6, 6),
    round(42, 40, 6, 6),
];
/// One sound and another beside it.
const CHORUS: &[Part] = &[ring(2, 8, 30, 30), ring(16, 8, 30, 30)];
/// Squeezed from above and below.
const COMPRESSOR: &[Part] = &[
    round(4, 2, 40, 6),
    square(21, 8, 6, 10),
    round(16, 14, 16, 4),
    round(4, 22, 40, 4),
    round(16, 30, 16, 4),
    square(21, 30, 6, 10),
    round(4, 40, 40, 6),
];
/// Steps where there was a slope.
const CRUSHER: &[Part] = &[
    square(0, 36, 12, 8),
    square(12, 26, 12, 10),
    square(24, 16, 12, 10),
    square(36, 6, 12, 10),
];
/// Two reels and the tape between them.
const TAPE: &[Part] = &[
    ring(0, 8, 22, 22),
    ring(26, 8, 22, 22),
    round(8, 16, 6, 6),
    round(34, 16, 6, 6),
    round(10, 36, 28, 4),
];
/// A drum and two sticks.
const DRUM: &[Part] = &[
    round(6, 18, 36, 6),
    square(6, 24, 4, 18),
    square(22, 24, 4, 18),
    square(38, 24, 4, 18),
    round(6, 40, 36, 6),
    round(6, 2, 8, 8),
    round(34, 2, 8, 8),
    round(13, 8, 6, 6),
    round(29, 8, 6, 6),
];

fn parts(kind: u8) -> &'static [Part] {
    match kind {
        effects::DRIVE => DRIVE,
        effects::DELAY => DELAY,
        effects::FILTER => FILTER,
        effects::CHORUS => CHORUS,
        effects::COMPRESSOR => COMPRESSOR,
        effects::CRUSHER => CRUSHER,
        effects::TAPE => TAPE,
        effects::DRUM => DRUM,
        _ => &[],
    }
}

/// Is there a picture of this kind? None has no effect, and the reverb insert isn't offered.
pub(super) fn has_icon(kind: u8) -> bool {
    !parts(kind).is_empty()
}

pub(super) fn draw_icon(canvas: &mut Canvas, (left, top): (i32, i32), kind: u8, color: u16) {
    for &[x, y, wide, high] in parts(kind) {
        let left = left + i32::from(x & !(ROUND | RING));
        let rect = Rect::new(left, top + i32::from(y), wide.into(), high.into());
        let radius = rect.wide.min(rect.high) / 2;
        match x & (ROUND | RING) {
            ROUND => canvas.round(rect, radius, color),
            RING => canvas.outline(rect, radius, color, 4),
            _ => canvas.fill(rect, color),
        }
    }
}
