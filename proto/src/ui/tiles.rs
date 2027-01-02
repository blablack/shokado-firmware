//! Painting only what changed. The screen is cut into tiles. A picture is first written
//! down, as the boxes and letters that the screens ask for, with a number for each tile of
//! all that falls on it. Then that list is painted, only in the tiles whose number isn't
//! the one that the picture being drawn into was painted with. The screens know nothing of
//! it: they draw everything, as always, and start with the background. They are gone
//! through once, which on the bento takes about as long as painting does.

use super::canvas::{Canvas, Letter, Painter, Rect};
use super::{HEIGHT, WIDTH};

const SIDE: i32 = 80;
const ACROSS: i32 = WIDTH as i32 / SIDE;
const TILES: usize = (ACROSS * (HEIGHT as i32 / SIDE)) as usize;

/// A number for each tile of what was painted there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prints([u32; TILES]);

impl Prints {
    pub const NONE: Self = Self([0; TILES]);

    /// Add what is painted on the tiles that `rect` touches.
    fn add(&mut self, rect: Rect, words: [u32; 2]) {
        let place = [
            (rect.x as u32) << 16 | rect.y as u32,
            (rect.wide as u32) << 16 | rect.high as u32,
        ];
        for row in rect.y / SIDE..=(rect.y + rect.high - 1) / SIDE {
            for column in rect.x / SIDE..=(rect.x + rect.wide - 1) / SIDE {
                let print = &mut self.0[(row * ACROSS + column) as usize];
                for word in place.into_iter().chain(words) {
                    *print = (*print ^ word).wrapping_mul(0x0100_0193);
                }
            }
        }
    }
}

/// A box or a letter that a picture is made of.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Op {
    rect: [u16; 4],
    /// Of a letter, its first pixel. [`FILL`] and [`DIM`] are no letters.
    first: u32,
    color: u16,
    skip: u16,
}

const FILL: u32 = u32::MAX;
const DIM: u32 = u32::MAX - 1;

impl Op {
    pub const NONE: Self = Self {
        rect: [0; 4],
        first: FILL,
        color: 0,
        skip: 0,
    };

    fn rect(&self) -> Rect {
        let [x, y, wide, high] = self.rect.map(i32::from);
        Rect::new(x, y, wide, high)
    }

    /// Paint the part of it that is in `part`.
    fn paint(&self, painter: &mut dyn Painter, part: Rect) {
        match self.first {
            FILL => painter.fill(part, self.color),
            DIM => painter.dim(part),
            first => {
                // A letter's pixels are turned like the panel: the right column first,
                // from the top down.
                let whole = self.rect();
                let line = whole.high as usize + usize::from(self.skip);
                let column = (whole.x + whole.wide - part.x - part.wide) as usize;
                let letter = Letter {
                    rect: part,
                    first: first as usize + column * line + (part.y - whole.y) as usize,
                    skip: line - part.high as usize,
                };
                painter.letter(letter, self.color);
            }
        }
    }
}

/// Writes down what is asked for.
struct List<'a> {
    ops: &'a mut [Op],
    len: usize,
    /// More was asked for than it holds.
    full: bool,
    prints: Prints,
}

impl List<'_> {
    fn add(&mut self, rect: Rect, first: u32, color: u16, skip: usize) {
        let skip = skip as u16;
        self.prints
            .add(rect, [first, u32::from(color) << 16 | u32::from(skip)]);
        let Some(free) = self.ops.get_mut(self.len) else {
            self.full = true;
            return;
        };
        let rect = [rect.x, rect.y, rect.wide, rect.high].map(|part| part as u16);
        *free = Op {
            rect,
            first,
            color,
            skip,
        };
        self.len += 1;
    }
}

impl Painter for List<'_> {
    fn fill(&mut self, rect: Rect, color: u16) {
        self.add(rect, FILL, color, 0);
    }

    fn letter(&mut self, letter: Letter, color: u16) {
        self.add(letter.rect, letter.first as u32, color, letter.skip);
    }

    fn dim(&mut self, rect: Rect) {
        self.add(rect, DIM, 0, 0);
    }
}

/// Paint the parts of `op` that are in `changed` tiles: all of it, or a run of tiles at a
/// time.
fn paint_in(changed: u128, op: &Op, painter: &mut dyn Painter) {
    let rect = op.rect();
    let columns = rect.x / SIDE..(rect.x + rect.wide - 1) / SIDE + 1;
    let rows = rect.y / SIDE..(rect.y + rect.high - 1) / SIDE + 1;
    let across = (1u128 << columns.len()) - 1;
    let touched = rows.clone().fold(0, |touched, row| {
        touched | across << (row * ACROSS + columns.start)
    });
    if changed & touched == touched {
        op.paint(painter, rect);
        return;
    }
    if changed & touched == 0 {
        return;
    }
    for row in rows {
        let top = rect.y.max(row * SIDE);
        let bottom = (rect.y + rect.high).min((row + 1) * SIDE);
        let mut from = None;
        for column in columns.start..=columns.end {
            let on = column < columns.end && changed >> (row * ACROSS + column) & 1 != 0;
            if on {
                from = from.or(Some(rect.x.max(column * SIDE)));
            } else if let Some(left) = from.take() {
                let right = (rect.x + rect.wide).min(column * SIDE);
                op.paint(painter, Rect::new(left, top, right - left, bottom - top));
            }
        }
    }
}

/// Paint what `draw` draws, but only the tiles in which it differs from `painted`, which
/// says what this picture holds. Unless it is `known`, all of it is painted. `ops` is room
/// for the list: if that is too little, `draw` is called again to paint all of it.
pub fn paint_changes(
    painted: &mut Prints,
    known: bool,
    ops: &mut [Op],
    painter: &mut dyn Painter,
    mut draw: impl FnMut(&mut Canvas),
) {
    let mut list = List {
        ops,
        len: 0,
        full: false,
        prints: Prints::NONE,
    };
    draw(&mut Canvas::painter(&mut list, WIDTH, HEIGHT));
    if list.full {
        *painted = Prints::NONE;
        draw(&mut Canvas::painter(painter, WIDTH, HEIGHT));
        return;
    }
    let changed = (0..TILES).fold(0, |changed, n| {
        let differs = !known || list.prints.0[n] != painted.0[n];
        changed | u128::from(differs) << n
    });
    if changed != 0 {
        for op in &list.ops[..list.len] {
            paint_in(changed, op, painter);
        }
    }
    *painted = list.prints;
}
