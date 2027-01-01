//! The Mod and LFO tabs of Inst (#59): the matrix, and what its sources are set to.

use crate::modulation::*;
use crate::ui::canvas::*;
use crate::ui::draw::Style;
use crate::ui::draw::COLUMN;
use crate::ui::modulate::{LANE, LANE_APART};
use crate::ui::*;

/// The names of the sources, left of the matrix.
const NAMES_WIDE: i32 = 128;
const CELL_WIDE: i32 = (WIDTH as i32 - NAMES_WIDE - 8) / DESTINATIONS as i32;
const HEAD: i32 = 36;
const ROW: i32 = 50;

impl Ui {
    pub(in crate::ui) fn draw_matrix(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let amounts = &studio.project.tracks[self.track].modulation.amounts;
        let color = TRACK_COLORS[self.track];
        for (to, name) in DESTINATION_NAMES.iter().enumerate() {
            let at = NAMES_WIDE + to as i32 * CELL_WIDE;
            let rect = Rect::new(at, 2, CELL_WIDE, HEAD - 4);
            canvas.text(rect, name, Face::S19, DIM, Align::Center);
        }
        for (source, row) in amounts.iter().enumerate() {
            let y = HEAD + source as i32 * ROW;
            let chosen = usize::from(self.mod_row) == source;
            let name = Rect::new(4, y + 2, NAMES_WIDE - 8, ROW - 4);
            let (fill, ink) = if chosen { (WHITE, INK) } else { (PANEL, TEXT) };
            canvas.round(name, 6, fill);
            canvas.text(name, SOURCE_NAMES[source], Face::S19, ink, Align::Center);
            for (to, &amount) in row.iter().enumerate() {
                let at = NAMES_WIDE + to as i32 * CELL_WIDE;
                let cell = Rect::new(at + 2, y + 2, CELL_WIDE - 4, ROW - 4);
                canvas.round(cell, 6, PANEL);
                if chosen {
                    canvas.outline(cell, 6, WHITE, 2);
                }
                if amount != 0 {
                    draw_share(canvas, cell, amount, color);
                }
            }
            let whole = Rect::new(0, y, WIDTH as i32, ROW);
            self.area(whole, Tap::Source(source as u8));
        }
    }

    pub(in crate::ui) fn draw_lfos(&mut self, canvas: &mut Canvas, studio: &Studio) {
        self.draw_setting_tiles(canvas, studio, |_| "");
        let of = &studio.project.tracks[self.track].modulation;
        let color = TRACK_COLORS[self.track];
        // Two rounds of each LFO, and the envelope's two seconds, over their knobs.
        for (n, lfo) in of.lfos.iter().enumerate() {
            let rect = Rect::new(n as i32 * 3 * COLUMN + 4, 160, 3 * COLUMN - 8, 86);
            canvas.round(rect, 8, PANEL);
            let period = lfo.period(studio.project.tempo);
            let seed = (self.track * 2 + n) as u32;
            draw_line(canvas, rect, color, |part| {
                let moments = (u64::from(period) * 2 * u64::from(part) / 1000) as u32;
                lfo.value(moments, studio.project.tempo, seed)
            });
        }
        let rect = Rect::new(6 * COLUMN + 4, 160, 2 * COLUMN - 8, 86);
        canvas.round(rect, 8, PANEL);
        draw_line(canvas, rect, color, |part| {
            envelope(of.attack, of.decay, part * 96) * 2.0 - 1.0
        });
        let number = studio.engine.pattern(self.track);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        for (n, lane) in pattern.lanes.iter().enumerate() {
            let rect = Rect::new(LANE.x, LANE.y + n as i32 * LANE_APART, LANE.wide, LANE.high);
            canvas.round(rect, 8, PANEL);
            let middle = rect.y + rect.high / 2;
            canvas.fill(Rect::new(rect.x, middle, rect.wide, 1), LINE);
            let steps = i32::from(pattern.steps).clamp(1, POINTS as i32);
            let x = |at: i32| rect.x + at * rect.wide / steps;
            for (at, &value) in (0..steps).zip(lane) {
                let high = i32::from(value) * (rect.high / 2 - 6) / i32::from(LANE_MOST);
                let top = middle - high.max(0);
                let bar = Rect::new(x(at), top, (x(at + 1) - x(at) - 1).max(1), high.abs());
                if value != 0 {
                    canvas.fill(bar, color);
                }
            }
            let name = Rect::new(4, rect.y, LANE.x - 8, rect.high / 2);
            let letter = SOURCE_NAMES[LANE_A + n];
            canvas.text(name, letter, Face::S19, DIM, Align::Center);
            if lane.iter().any(|value| *value != 0) {
                let clear = Rect::new(8, rect.y + 44, LANE.x - 16, 40);
                let label = ("Clear", Face::B18);
                self.push_button(canvas, clear, label, Style::Panel, Tap::ClearLane(n as u8));
            }
            self.area(rect, Tap::Lane(n as u8));
        }
    }
}

/// An amount in its cell: the number, and a bar from the middle to the left or right.
fn draw_share(canvas: &mut Canvas, cell: Rect, amount: i8, color: u16) {
    let half = cell.wide / 2 - 8;
    let long = (i32::from(amount.unsigned_abs()) * half / 100).max(2);
    let middle = cell.x + cell.wide / 2;
    let from = if amount < 0 { middle - long } else { middle };
    canvas.fill(Rect::new(from, cell.y + cell.high - 11, long, 6), color);
    canvas.fill(Rect::new(middle, cell.y + cell.high - 13, 2, 10), DIM);
    let words = text(format_args!("{amount:+}"));
    let at = Rect::new(cell.x, cell.y + 2, cell.wide, cell.high - 16);
    canvas.text(at, words.as_str(), Face::B18, TEXT, Align::Center);
}

/// A curve across `rect`, of a value from -1 to 1 at each thousandth of the way.
fn draw_line(canvas: &mut Canvas, rect: Rect, color: u16, value: impl Fn(u32) -> f32) {
    let (left, wide) = (rect.x + 8, rect.wide - 16);
    let middle = rect.y + rect.high / 2;
    let high = (rect.high / 2 - 8) as f32;
    let line = Line {
        left,
        wide,
        thick: 3,
        color,
        above: PANEL,
        below: PANEL,
    };
    canvas.curve(&line, &|x| {
        middle as f32 - value((x * 1000.0 / wide as f32) as u32) * high
    });
}
