//! Drawing into a picture of 16 bit pixels, as the bento's screen takes them.

use super::faces;

/// 0xRRGGBB as a pixel.
pub const fn rgb(color: u32) -> u16 {
    ((color >> 8 & 0xF800) | (color >> 5 & 0x07E0) | (color >> 3 & 0x001F)) as u16
}

// The colours of the drawn screens, docs/shokado/canvas/.
pub const BACKGROUND: u16 = rgb(0x0000_0000);
pub const PANEL: u16 = rgb(0x0015_171B);
/// A note's row that is a black key, or an empty row.
pub const SHADE: u16 = rgb(0x000D_0F12);
/// The bottom bar, and the panels of the Play page.
pub const BAR_FILL: u16 = rgb(0x000E_1013);
pub const BUTTON: u16 = rgb(0x002A_2E36);
/// A lower button, on a panel.
pub const SOFT: u16 = rgb(0x0023_262D);
pub const POPUP: u16 = rgb(0x0020_242B);
pub const POPUP_EDGE: u16 = rgb(0x0056_5C66);
pub const LINE: u16 = rgb(0x0030_343C);
pub const TRACK_BED: u16 = rgb(0x0026_2A31);
pub const EDGE: u16 = rgb(0x0034_3A44);
pub const FAINT: u16 = rgb(0x003A_3F47);
pub const TEXT: u16 = rgb(0x00F4_F5F7);
pub const WHITE: u16 = rgb(0x00FF_FFFF);
pub const INK: u16 = rgb(0x0000_0000);
pub const DIM: u16 = rgb(0x009A_A3AF);
pub const AMBER: u16 = rgb(0x00FF_B02E);
pub const RED: u16 = rgb(0x00FF_5D5D);
pub const GREEN: u16 = rgb(0x005E_D16A);
/// One colour for each track.
pub const TRACK_COLORS: [u16; 8] = [
    rgb(0x00FF_5D5D),
    rgb(0x00FF_B02E),
    rgb(0x00FF_E14D),
    rgb(0x005E_D16A),
    rgb(0x003F_D0C9),
    rgb(0x004D_A3FF),
    rgb(0x009B_7BFF),
    rgb(0x00FF_6FB5),
];

/// `percent` of `color` over `under`.
pub fn shade(color: u16, under: u16, percent: u32) -> u16 {
    mix(under, color, (percent.min(100) * 15 / 100) as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub wide: i32,
    pub high: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, wide: i32, high: i32) -> Self {
        Self { x, y, wide, high }
    }

    pub fn holds(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.wide && y >= self.y && y < self.y + self.high
    }

    pub fn middle(&self) -> (i32, i32) {
        (self.x + self.wide / 2, self.y + self.high / 2)
    }

    /// The same, smaller by this much on every side.
    pub fn inside(&self, by: i32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            self.wide - 2 * by,
            self.high - 2 * by,
        )
    }
}

/// A size and weight of the font, Barlow Semi Condensed, named after its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    B14,
    M17,
    B18,
    S19,
    S22,
    B26,
    B31,
    B41,
    /// Only the letters of the effects' names.
    B52,
    /// Only the letters of the name, for the splash.
    B148,
    /// The icons of the tabs in place of letters, made by tools/icons.py.
    Icons,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

const FIRST: u8 = 32;
/// The characters after the printable ASCII ones, in the order of tools/font.py.
const EXTRA: [char; 2] = ['\u{203a}', '\u{b7}'];
const ASCII: usize = 95;
const CHARACTERS: usize = ASCII + EXTRA.len();
const ENTRY: usize = 8;

/// Where the letters of each font start among the turned ones, and how many pixels all
/// of them take.
const STARTS: [usize; faces::COUNT + 1] = {
    let mut starts = [0; faces::COUNT + 1];
    let mut face = 0;
    while face < faces::COUNT {
        starts[face + 1] = starts[face] + 2 * (faces::length(face) - PIXELS);
        face += 1;
    }
    starts
};
/// Where the pixels of a font start.
const PIXELS: usize = 1 + CHARACTERS * ENTRY;
pub const LETTERS: usize = STARTS[faces::COUNT] + Mask::START[Mask::ALL.len()];

/// A smooth circle that is drawn often. Made once and blended like a letter: measuring
/// and filling its edge every time is several times too slow on the bento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mask {
    /// The body of a knob.
    Knob,
    /// A mark of the scale round it.
    Dot,
    /// The sound in the middle of the reverb's rings.
    Hub,
}

impl Mask {
    const ALL: [Self; 3] = [Self::Knob, Self::Dot, Self::Hub];
    /// Where each starts after the letters, and how many pixels all of them take.
    const START: [usize; 4] = {
        let mut starts = [0; 4];
        let mut n = 0;
        while n < Self::ALL.len() {
            let side = Self::ALL[n].side() as usize;
            starts[n + 1] = starts[n] + side * side;
            n += 1;
        }
        starts
    };

    /// How wide and high it is. Its middle is between pixels.
    const fn side(self) -> i32 {
        match self {
            Self::Knob => 70,
            Self::Dot => 6,
            Self::Hub => 20,
        }
    }

    fn radius(self) -> f32 {
        match self {
            Self::Knob => 34.0,
            Self::Dot => 2.5,
            Self::Hub => 9.0,
        }
    }

    /// How much of a pixel it covers, of 15. The same seen from any side.
    fn part(self, column: i32, row: i32) -> u8 {
        let middle = (self.side() / 2) as f32;
        let (across, down) = (column as f32 + 0.5 - middle, row as f32 + 0.5 - middle);
        let off = libm::sqrtf(across * across + down * down);
        ((self.radius() + 0.5 - off).clamp(0.0, 1.0) * 15.0 + 0.5) as u8
    }
}

/// Write all letters for a [`Painter`]: turned like the bento's panel, so a letter's right
/// column comes first, from the top down, with 0 to 255 for each pixel.
pub fn turn_letters(to: &mut [u8]) {
    for (mask, start) in Mask::ALL.into_iter().zip(Mask::START) {
        let side = mask.side();
        let pixels = &mut to[STARTS[faces::COUNT] + start..];
        for (n, pixel) in (0..side * side).zip(pixels) {
            *pixel = mask.part(n / side, n % side) * 17;
        }
    }
    for (face, start) in STARTS[..faces::COUNT].iter().enumerate() {
        let Some(font) = faces::font(face) else {
            return;
        };
        for number in 0..CHARACTERS {
            let glyph = entry(font, number);
            let (wide, high) = (glyph.width as usize, glyph.height as usize);
            for at in 0..wide * high {
                let (column, row) = (at % wide, at / wide);
                let part = glyph.pixels[at / 2] >> (4 * (1 - at % 2)) & 0xF;
                to[start + 2 * glyph.offset + (wide - 1 - column) * high + row] = part * 17;
            }
        }
    }
}

/// The part of a letter that is on the screen.
#[derive(Debug, Clone, Copy)]
pub struct Letter {
    /// Where it goes on the screen.
    pub rect: Rect,
    /// Its first pixel among the turned letters. A line there is a column of the screen.
    pub first: usize,
    /// How many pixels to leave out after each line.
    pub skip: usize,
}

/// A smooth line for [`Canvas::curve`].
#[derive(Debug, Clone, Copy)]
pub struct Line {
    pub left: i32,
    pub wide: i32,
    pub thick: i32,
    pub color: u16,
    /// What lies above and below it.
    pub above: u16,
    pub below: u16,
}

/// The columns on each side of one whose line can reach it, and all of them.
const NEAR_EACH: i32 = 2;
const NEAR: usize = 2 * NEAR_EACH as usize + 1;
/// A line whose slope changes by less than this from one column to the next goes straight
/// enough.
const BENT: f32 = 0.5;

/// The line around one column, for the pixels at its edges.
struct Around<'a> {
    line: &'a Line,
    near: &'a [f32; NEAR],
    /// For each piece of it, 1 over the square of how long it is.
    short: [f32; NEAR - 1],
    /// How far from the middle of the line a pixel's middle gets nothing any more.
    reach: f32,
}

impl<'a> Around<'a> {
    fn new(line: &'a Line, near: &'a [f32; NEAR]) -> Self {
        let short = core::array::from_fn(|n| {
            let down = near[n + 1] - near[n];
            1.0 / (1.0 + down * down)
        });
        Self {
            line,
            near,
            short,
            reach: line.thick as f32 / 2.0 + 0.5,
        }
    }

    /// What this row gets, if anything: by how far it is from the line.
    fn pixel(&self, row: i32) -> Option<u16> {
        let y = row as f32 + 0.5;
        let mut least = self.reach * self.reach;
        for (n, two) in self.near.windows(2).enumerate() {
            let (left, from, down) = ((n as i32 - NEAR_EACH) as f32, two[0], two[1] - two[0]);
            let along = ((y - from) * down - left) * self.short[n];
            let along = along.clamp(0.0, 1.0);
            let (across, above) = (left + along, from + down * along - y);
            least = least.min(across * across + above * above);
        }
        if least >= self.reach * self.reach {
            return None;
        }
        let part = ((self.reach - libm::sqrtf(least)) * 15.0 + 0.5).min(15.0) as u8;
        let line = self.line;
        let below = y > self.near[NEAR_EACH as usize];
        let ground = if below { line.below } else { line.above };
        (part > 0).then(|| mix(ground, line.color, part))
    }
}

/// Draws boxes and letters by itself, as the bento's blitter does. All it is given is on
/// the screen, and not empty.
pub trait Painter {
    fn fill(&mut self, rect: Rect, color: u16);
    fn letter(&mut self, letter: Letter, color: u16);
    /// Darken what is there, to about a quarter.
    fn dim(&mut self, rect: Rect);
}

struct Glyph<'a> {
    /// Where its pixels are in the font's.
    offset: usize,
    advance: i32,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    pixels: &'a [u8],
}

fn number(character: char) -> usize {
    if let Some(n) = EXTRA.iter().position(|extra| *extra == character) {
        return ASCII + n;
    }
    let code = u8::try_from(character).unwrap_or(b'?');
    let code = if (FIRST..127).contains(&code) {
        code
    } else {
        b'?'
    };
    usize::from(code - FIRST)
}

fn glyph(font: &[u8], character: char) -> Glyph<'_> {
    entry(font, number(character))
}

fn entry(font: &[u8], number: usize) -> Glyph<'_> {
    let entry = &font[1 + number * ENTRY..][..ENTRY];
    let offset = u32::from_le_bytes([entry[5], entry[6], entry[7], 0]) as usize;
    Glyph {
        offset,
        advance: i32::from(entry[0]),
        left: i32::from(entry[1] as i8),
        top: i32::from(entry[2] as i8),
        width: i32::from(entry[3]),
        height: i32::from(entry[4]),
        pixels: &font[PIXELS + offset..],
    }
}

/// How wide this text is.
pub fn width(text: &str, face: Face) -> i32 {
    let Some(font) = faces::font(face as usize) else {
        return 0;
    };
    text.chars()
        .map(|character| glyph(font, character).advance)
        .sum()
}

/// The beginning of a text that is no wider than this.
pub fn fitting(text: &str, face: Face, wide: i32) -> &str {
    let Some(font) = faces::font(face as usize) else {
        return text;
    };
    let mut used = 0;
    for (at, character) in text.char_indices() {
        used += glyph(font, character).advance;
        if used > wide {
            return &text[..at];
        }
    }
    text
}

/// `part` of 15 parts of `color` over `under`.
fn mix(under: u16, color: u16, part: u8) -> u16 {
    let part = u32::from(part);
    let channel = |shift: u16, bits: u16| {
        let mask = (1u16 << bits) - 1;
        let (from, to) = (under >> shift & mask, color >> shift & mask);
        let value = (u32::from(from) * (15 - part) + u32::from(to) * part) / 15;
        (value as u16) << shift
    };
    channel(11, 5) | channel(5, 6) | channel(0, 5)
}

enum Target<'a> {
    /// Row after row.
    Pixels(&'a mut [u16]),
    Painter(&'a mut dyn Painter),
}

/// A picture to draw into. Whatever is outside it is left out.
pub struct Canvas<'a> {
    target: Target<'a>,
    width: i32,
    height: i32,
    /// The row of the screen that the first row of `pixels` is. Not 0 for a strip.
    top: i32,
}

impl<'a> Canvas<'a> {
    /// `pixels` has `width * height` of them, row after row.
    pub fn new(pixels: &'a mut [u16], width: usize, height: usize) -> Self {
        let height = height.min(pixels.len() / width.max(1));
        Self {
            target: Target::Pixels(pixels),
            width: width as i32,
            height: height as i32,
            top: 0,
        }
    }

    /// Only the rows of the screen from `top` on, as many as `pixels` holds. Drawing uses
    /// the screen's coordinates, and everything else is left out.
    pub fn strip(pixels: &'a mut [u16], width: usize, top: usize) -> Self {
        let rows = pixels.len() / width.max(1);
        Self {
            target: Target::Pixels(pixels),
            width: width as i32,
            height: (top + rows) as i32,
            top: top as i32,
        }
    }

    /// All of the screen, drawn by something else.
    pub fn painter(painter: &'a mut dyn Painter, width: usize, height: usize) -> Self {
        Self {
            target: Target::Painter(painter),
            width: width as i32,
            height: height as i32,
            top: 0,
        }
    }

    /// Whether this holds the top of the screen: once for each picture drawn in strips.
    pub fn at_top(&self) -> bool {
        self.top == 0
    }

    /// Which rows of a box, counted from its top, are in what is drawn into. A strip has
    /// only a few, and looking at the others would take longer than drawing.
    fn rows(&self, y: i32, high: i32) -> core::ops::Range<i32> {
        (self.top - y).max(0)..(self.height - y).min(high)
    }

    fn row(&self, y: i32) -> usize {
        ((y - self.top) * self.width) as usize
    }

    /// The part of a box that is in what is drawn into.
    fn visible(&self, rect: Rect) -> Option<Rect> {
        let (left, top) = (rect.x.max(0), rect.y.max(self.top));
        let right = (rect.x + rect.wide).min(self.width);
        let bottom = (rect.y + rect.high).min(self.height);
        (left < right && top < bottom).then(|| Rect::new(left, top, right - left, bottom - top))
    }

    pub fn fill(&mut self, rect: Rect, color: u16) {
        let Some(rect) = self.visible(rect) else {
            return;
        };
        let start = self.row(rect.y) + rect.x as usize;
        match &mut self.target {
            Target::Painter(painter) => painter.fill(rect, color),
            Target::Pixels(pixels) => {
                for row in pixels[start..]
                    .chunks_mut(self.width as usize)
                    .take(rect.high as usize)
                {
                    paint(&mut row[..rect.wide as usize], color);
                }
            }
        }
    }

    /// Split the rows of a box into runs that `look` says the same of, and draw each run at
    /// once. `look` gets how far a row is from the nearer of top and bottom.
    fn runs<Look: PartialEq>(
        &mut self,
        rect: Rect,
        look: impl Fn(i32) -> Look,
        mut draw: impl FnMut(&mut Self, Look, i32, i32),
    ) {
        let mut rows = self.rows(rect.y, rect.high);
        let look = |row: i32| look(row.min(rect.high - 1 - row));
        while let Some(first) = rows.next() {
            let this = look(first);
            while !rows.is_empty() && look(rows.start) == this {
                rows.start += 1;
            }
            draw(self, this, rect.y + first, rows.start - first);
        }
    }

    /// A box with corners rounded this far.
    pub fn round(&mut self, rect: Rect, radius: i32, color: u16) {
        let radius = radius.min(rect.wide / 2).min(rect.high / 2).max(0);
        self.runs(
            rect,
            |from_end| corner(radius, from_end),
            |canvas, inset, y, high| {
                let run = Rect::new(rect.x + inset, y, rect.wide - 2 * inset, high);
                canvas.fill(run, color);
            },
        );
    }

    /// A rounded box with a border of this thickness, and nothing inside it.
    pub fn outline(&mut self, rect: Rect, radius: i32, color: u16, thick: i32) {
        let radius = radius.min(rect.wide / 2).min(rect.high / 2).max(0);
        let inner = (radius - thick).max(0);
        let look = |from_end| {
            let outer = corner(radius, from_end);
            // How wide each side is, or nothing where the border goes all the way.
            let side = (from_end >= thick).then(|| thick + corner(inner, from_end - thick) - outer);
            (outer, side)
        };
        self.runs(rect, look, |canvas, (outer, side), y, high| {
            let (left, wide) = (rect.x + outer, rect.wide - 2 * outer);
            let Some(side) = side else {
                canvas.fill(Rect::new(left, y, wide, high), color);
                return;
            };
            canvas.fill(Rect::new(left, y, side, high), color);
            canvas.fill(Rect::new(left + wide - side, y, side, high), color);
        });
    }

    /// A triangle that points right, as wide and high as the box.
    pub fn play_mark(&mut self, rect: Rect, color: u16) {
        for row in self.rows(rect.y, rect.high) {
            let from_end = row.min(rect.high - 1 - row);
            let wide = (from_end + 1) * rect.wide / ((rect.high + 1) / 2);
            self.fill(Rect::new(rect.x, rect.y + row, wide, 1), color);
        }
    }

    /// A smooth line from `line.left` to the right (#195). `top` gives the row of its upper
    /// edge, between rows too, for a place in pixels from the left. A painter can't read
    /// pixels back, so those at the edges are mixed with what the line is said to lie on.
    ///
    /// It is drawn again and again while a picture moves: the line is asked for once in a
    /// column, and only the pixels at its edges are measured.
    pub fn curve(&mut self, line: &Line, top: &dyn Fn(f32) -> f32) {
        let half = line.thick as f32 / 2.0;
        // The middle of the line at the middle of a column.
        let at = |column: i32| top(column.clamp(0, line.wide - 1) as f32 + 0.5) + half;
        // Of the column that is drawn, and of two on each side of it.
        let mut near: [f32; NEAR] = core::array::from_fn(|n| at(n as i32 - NEAR_EACH));
        for column in 0..line.wide {
            if column > 0 {
                near.copy_within(1.., 0);
                near[NEAR - 1] = at(column + NEAR_EACH);
            }
            self.column_of_curve(line, column, &near);
        }
    }

    fn column_of_curve(&mut self, line: &Line, column: i32, near: &[f32; NEAR]) {
        let [before, middle, after] = [near[1], near[2], near[3]];
        // Where it hardly bends, which is nearly everywhere, its slope says enough.
        if libm::fabsf(before - 2.0 * middle + after) < BENT {
            self.column_of_slope(line, column, middle, 0.5 * (after - before));
            return;
        }
        let around = Around::new(line, near);
        // What is sure to be full: around where the line goes through this column.
        let (into, out) = (0.5 * (before + middle), 0.5 * (middle + after));
        let core = line.thick as f32 / 2.0 - 0.5;
        let full_from = libm::ceilf(middle.min(into).min(out) - core - 0.5) as i32;
        let full_to = libm::floorf(middle.max(into).max(out) + core - 0.5) as i32 + 1;
        let (mut high, mut low) = (middle, middle);
        for &y in &near[1..NEAR - 1] {
            (high, low) = (high.min(y), low.max(y));
        }
        let first = libm::floorf(high - around.reach) as i32;
        let end = libm::ceilf(low + around.reach) as i32;
        self.runs_of_colors(line.left + column, (first, end), |row| {
            if row >= full_from && row < full_to {
                (Some(line.color), full_to)
            } else {
                (around.pixel(row), row + 1)
            }
        });
    }

    /// A column of a line that goes straight on here, with this slope.
    fn column_of_slope(&mut self, line: &Line, column: i32, middle: f32, slope: f32) {
        let reach = line.thick as f32 / 2.0 + 0.5;
        let long = libm::sqrtf(1.0 + slope * slope);
        // A pixel's distance from the line is this much of its distance from it downwards.
        let across = 1.0 / long;
        let first = libm::floorf(middle - reach * long) as i32;
        let end = libm::ceilf(middle + reach * long) as i32;
        // The rows that are sure to be full, drawn without looking at each.
        let core = (reach - 1.0) * long;
        let full_from = libm::ceilf(middle - core - 0.5) as i32;
        let full_to = libm::floorf(middle + core - 0.5) as i32 + 1;
        self.runs_of_colors(line.left + column, (first, end), |row| {
            if row >= full_from && row < full_to {
                return (Some(line.color), full_to);
            }
            let y = row as f32 + 0.5;
            let part = (reach - libm::fabsf(y - middle) * across).min(1.0);
            let ground = if y > middle { line.below } else { line.above };
            let part = (part * 15.0 + 0.5) as i32;
            let color = (part > 0).then(|| mix(ground, line.color, part as u8));
            (color, row + 1)
        });
    }

    /// Fill a column from row `first` to `end`: `look` says what a row gets, and from which
    /// row on that may differ. Rows of the same colour are drawn at once.
    fn runs_of_colors(
        &mut self,
        x: i32,
        (first, end): (i32, i32),
        look: impl Fn(i32) -> (Option<u16>, i32),
    ) {
        let (mut from, mut color, mut row) = (first, None, first);
        while row <= end {
            let (next, after) = if row < end {
                look(row)
            } else {
                (None, row + 1)
            };
            if next != color {
                if let Some(color) = color {
                    self.fill(Rect::new(x, from, 1, row - from), color);
                }
                (from, color) = (row, next);
            }
            row = after;
        }
    }

    /// A smooth straight line with round ends, on `ground`.
    pub fn stroke(&mut self, ends: [(f32, f32); 2], thick: f32, color: u16, ground: u16) {
        let [(x, y), (to_x, to_y)] = ends;
        let (along_x, along_y) = (to_x - x, to_y - y);
        let short = 1.0 / (along_x * along_x + along_y * along_y).max(0.001);
        // How far from the middle of the line a pixel's middle gets nothing any more.
        let reach = thick / 2.0 + 0.5;
        let left = libm::floorf(x.min(to_x) - reach) as i32;
        let right = libm::ceilf(x.max(to_x) + reach) as i32;
        let first = libm::floorf(y.min(to_y) - reach) as i32;
        let end = libm::ceilf(y.max(to_y) + reach) as i32;
        for column in left..right {
            let across = column as f32 + 0.5 - x;
            self.runs_of_colors(column, (first, end), |row| {
                let down = row as f32 + 0.5 - y;
                let near = ((across * along_x + down * along_y) * short).clamp(0.0, 1.0);
                let (off_x, off_y) = (across - near * along_x, down - near * along_y);
                let off = libm::sqrtf(off_x * off_x + off_y * off_y);
                (smooth(reach - off, color, ground), row + 1)
            });
        }
    }

    /// A smooth circle, on `ground`. Only its edge is measured.
    pub fn disc(&mut self, (x, y): (f32, f32), radius: f32, color: u16, ground: u16) {
        let (reach, core) = (radius + 0.5, (radius - 0.5).max(0.0));
        let left = libm::floorf(x - reach) as i32;
        let right = libm::ceilf(x + reach) as i32;
        for column in left..right {
            let across = column as f32 + 0.5 - x;
            let far = reach * reach - across * across;
            if far <= 0.0 {
                continue;
            }
            let half = libm::sqrtf(far);
            let full = libm::sqrtf((core * core - across * across).max(0.0));
            let full_from = libm::ceilf(y - full - 0.5) as i32;
            let full_to = libm::floorf(y + full - 0.5) as i32 + 1;
            let rows = (libm::floorf(y - half) as i32, libm::ceilf(y + half) as i32);
            self.runs_of_colors(column, rows, |row| {
                if row >= full_from && row < full_to {
                    return (Some(color), full_to);
                }
                let down = row as f32 + 0.5 - y;
                let off = libm::sqrtf(across * across + down * down);
                (smooth(reach - off, color, ground), row + 1)
            });
        }
    }

    /// Darken what is there, to about a quarter.
    pub fn dim(&mut self, rect: Rect) {
        let Some(rect) = self.visible(rect) else {
            return;
        };
        let start = self.row(rect.y) + rect.x as usize;
        match &mut self.target {
            Target::Painter(painter) => painter.dim(rect),
            Target::Pixels(pixels) => {
                for row in pixels[start..]
                    .chunks_mut(self.width as usize)
                    .take(rect.high as usize)
                {
                    for pixel in &mut row[..rect.wide as usize] {
                        *pixel = *pixel >> 2 & 0x39E7;
                    }
                }
            }
        }
    }

    /// Text in a box: in the middle from top to bottom, and at the side or middle that
    /// `align` says. What doesn't fit the box is left out.
    pub fn text(&mut self, rect: Rect, text: &str, face: Face, color: u16, align: Align) {
        let Some(font) = faces::font(face as usize) else {
            return;
        };
        let y = rect.y + (rect.high - i32::from(font[0])) / 2;
        if y >= self.height || y + i32::from(font[0]) * 2 <= self.top {
            return;
        }
        let text = fitting(text, face, rect.wide);
        let mut x = match align {
            Align::Left => rect.x,
            Align::Center => rect.x + (rect.wide - width(text, face)) / 2,
            Align::Right => rect.x + rect.wide - width(text, face),
        };
        for character in text.chars() {
            let glyph = glyph(font, character);
            self.stamp(&glyph, face, (x + glyph.left, y + glyph.top), color);
            x += glyph.advance;
        }
    }

    /// A circle of this kind with its middle there.
    pub fn mask(&mut self, mask: Mask, (x, y): (i32, i32), color: u16) {
        let side = mask.side();
        let (left, top) = (x - side / 2, y - side / 2);
        let Some(rect) = self.visible(Rect::new(left, top, side, side)) else {
            return;
        };
        let (column, row) = (rect.x - left, rect.y - top);
        let start = self.row(rect.y) + rect.x as usize;
        let pixels = match &mut self.target {
            Target::Pixels(pixels) => pixels,
            Target::Painter(painter) => {
                let after = side - column - rect.wide;
                let first = STARTS[faces::COUNT] + Mask::START[mask as usize];
                let letter = Letter {
                    rect,
                    first: first + (after * side + row) as usize,
                    skip: (side - rect.high) as usize,
                };
                painter.letter(letter, color);
                return;
            }
        };
        let lines = pixels[start..].chunks_mut(self.width as usize);
        for (row, line) in (row..row + rect.high).zip(lines) {
            for (pixel, column) in line[..rect.wide as usize].iter_mut().zip(column..) {
                let part = mask.part(column, row);
                if part > 0 {
                    *pixel = mix(*pixel, color, part);
                }
            }
        }
    }

    /// A letter with its top left corner there. Most of the time of a picture with much
    /// text goes here, so what is outside is left out once, not pixel by pixel.
    fn stamp(&mut self, glyph: &Glyph, face: Face, (left, top): (i32, i32), color: u16) {
        let Some(rect) = self.visible(Rect::new(left, top, glyph.width, glyph.height)) else {
            return;
        };
        let (column, row) = (rect.x - left, rect.y - top);
        let start = self.row(rect.y) + rect.x as usize;
        let pixels = match &mut self.target {
            Target::Pixels(pixels) => pixels,
            Target::Painter(painter) => {
                let after = glyph.width - column - rect.wide;
                let first = STARTS[face as usize] + 2 * glyph.offset;
                let letter = Letter {
                    rect,
                    first: first + (after * glyph.height + row) as usize,
                    skip: (glyph.height - rect.high) as usize,
                };
                painter.letter(letter, color);
                return;
            }
        };
        let lines = pixels[start..].chunks_mut(self.width as usize);
        for (row, line) in (row..row + rect.high).zip(lines) {
            let first = (row * glyph.width + column) as usize;
            let line = &mut line[..rect.wide as usize];
            for (pixel, n) in line.iter_mut().zip(first..) {
                let part = glyph.pixels[n / 2] >> (4 * (1 - n % 2)) & 0xF;
                if part == 0 {
                    continue;
                }
                *pixel = if part == 15 {
                    color
                } else {
                    mix(*pixel, color, part)
                };
            }
        }
    }
}

/// Set a run of pixels to one colour, many at a time: most of a picture is such runs, and
/// one at a time is slow on the second core.
fn paint(run: &mut [u16], color: u16) {
    // Safe: any bits are a u32, and align_to_mut leaves out what isn't aligned.
    let (first, words, rest) = unsafe { run.align_to_mut::<u32>() };
    first.fill(color);
    rest.fill(color);
    let word = u32::from(color) * 0x0001_0001;
    let (eights, few) = words.as_chunks_mut::<8>();
    for eight in eights {
        *eight = [word; 8];
    }
    few.fill(word);
}

/// Copy a strip into a picture that lies turned by a quarter, as the bento's panel wants
/// it: the screen's right column comes first, each column from the top down. The strip is
/// `width` wide, `2 * PAIRS` rows high and starts at the screen's row `top`, which is even.
/// The picture is `width` rows of `height` pixels, two in each word.
pub fn turn<const PAIRS: usize>(
    strip: &[u16],
    width: usize,
    picture: &mut [u32],
    height: usize,
    top: usize,
) {
    let rows: [[&[[u16; 2]]; 2]; PAIRS] = core::array::from_fn(|pair| {
        [0, 1].map(|row| strip[(2 * pair + row) * width..][..width].as_chunks().0)
    });
    let column = height / 2;
    let columns = picture[..width * column].chunks_exact_mut(2 * column);
    // Two columns at a time: two pixels side by side are read as one word.
    for (two, columns) in columns.rev().enumerate() {
        let (right, left) = columns.split_at_mut(column);
        let (left, right) = (&mut left[top / 2..], &mut right[top / 2..]);
        for ((left, right), [upper, lower]) in left.iter_mut().zip(right).zip(&rows) {
            let (upper, lower) = (upper[two], lower[two]);
            *left = u32::from(upper[0]) | u32::from(lower[0]) << 16;
            *right = u32::from(upper[1]) | u32::from(lower[1]) << 16;
        }
    }
}

/// A pixel of which this much is covered, if any of it is.
fn smooth(part: f32, color: u16, ground: u16) -> Option<u16> {
    let part = (part.clamp(0.0, 1.0) * 15.0 + 0.5) as u8;
    (part > 0).then(|| mix(ground, color, part))
}

/// A number that changes when the pixels do, to see whether a strip of the screen is as it
/// was. Sixteen at a time, which is faster.
pub fn sum(pixels: &[u16]) -> u32 {
    let mix = |sum: u32, two: &[u16; 2]| {
        let two = u32::from(two[0]) | u32::from(two[1]) << 16;
        (sum ^ two).wrapping_mul(0x0100_0193)
    };
    let (sixteens, rest) = pixels.as_chunks::<16>();
    let sum = sixteens.iter().fold(0x811C_9DC5, |sum, sixteen| {
        sixteen.as_chunks::<2>().0.iter().fold(sum, mix)
    });
    rest.as_chunks::<2>().0.iter().fold(sum, mix)
}

/// How far a line that is `from_end` rows from the top or bottom starts in.
fn corner(radius: i32, from_end: i32) -> i32 {
    if from_end >= radius {
        return 0;
    }
    let up = (radius - from_end) as f32 - 0.5;
    radius - libm::roundf(libm::sqrtf((radius * radius) as f32 - up * up)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circles_and_lines_are_smooth_at_their_edges() {
        let mut pixels = vec![BACKGROUND; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20);
        canvas.disc((10.0, 10.0), 5.0, WHITE, BACKGROUND);
        let at = |x: usize, y: usize| pixels[y * 20 + x];
        assert_eq!((at(10, 10), at(3, 10)), (WHITE, BACKGROUND));
        assert!(![BACKGROUND, WHITE].contains(&at(6, 6)), "part of a pixel");
        // The same at all four sides.
        assert_eq!((at(6, 6), at(6, 6)), (at(13, 6), at(13, 13)));
        let mut pixels = vec![BACKGROUND; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20);
        canvas.stroke([(2.0, 10.0), (18.0, 10.0)], 3.0, WHITE, BACKGROUND);
        let column: Vec<_> = (7..13).map(|y| pixels[y * 20 + 8]).collect();
        assert_eq!(column[2..4], [WHITE; 2]);
        assert_eq!((column[0], column[5]), (BACKGROUND, BACKGROUND));
        assert_eq!(column[1], column[4]);
        assert!(![BACKGROUND, WHITE].contains(&column[1]), "half a pixel");
    }

    #[test]
    fn a_curve_is_smooth_at_its_edges_and_whole_where_it_jumps() {
        let line = Line {
            left: 0,
            wide: 20,
            thick: 3,
            color: WHITE,
            above: BACKGROUND,
            below: BACKGROUND,
        };
        let mut pixels = vec![BACKGROUND; 20 * 40];
        // Flat from row 5.5, then straight down.
        Canvas::new(&mut pixels, 20, 40).curve(&line, &|x| if x < 10.0 { 5.5 } else { 30.0 });
        let column = |x: usize| (0..40).map(|y| pixels[y * 20 + x]).collect::<Vec<_>>();
        let flat = column(3);
        assert_eq!(flat[6..8], [WHITE; 2]);
        assert!(![BACKGROUND, WHITE].contains(&flat[5]), "half a pixel");
        assert!(![BACKGROUND, WHITE].contains(&flat[8]), "half a pixel");
        assert_eq!((flat[4], flat[9]), (BACKGROUND, BACKGROUND));
        assert!((8..31).all(|y| column(9)[y] == WHITE || column(10)[y] == WHITE));
    }

    #[test]
    fn a_fill_of_any_length_from_anywhere_paints_just_that() {
        for from in 0..5 {
            for long in 0..40 {
                let mut pixels = [1_u16; 48];
                Canvas::new(&mut pixels, 48, 1).fill(Rect::new(from, 0, long, 1), 7);
                for (at, pixel) in pixels.iter().enumerate() {
                    let inside = (from..from + long).contains(&(at as i32));
                    assert_eq!(*pixel, if inside { 7 } else { 1 }, "{from} {long} {at}");
                }
            }
        }
    }

    #[test]
    fn a_turned_strip_has_each_pixel_in_its_place() {
        const WIDE: usize = 10;
        const HIGH: usize = 12;
        let strip: Vec<u16> = (1..=(WIDE * 4) as u16).collect();
        let mut picture = vec![0_u32; WIDE * HIGH / 2];
        turn::<2>(&strip, WIDE, &mut picture, HIGH, 6);
        let pixel = |at: usize| (picture[at / 2] >> (at % 2 * 16)) as u16;
        for x in 0..WIDE {
            for y in 0..HIGH {
                let at = (WIDE - 1 - x) * HIGH + y;
                let want = if (6..10).contains(&y) {
                    strip[(y - 6) * WIDE + x]
                } else {
                    0
                };
                assert_eq!(pixel(at), want, "{x} {y}");
            }
        }
    }
}
