//! Choose tracks and see what is on them.

use crate::chords;
use crate::effects;
use crate::ui::canvas::*;
use crate::ui::draw::{draw_badge, Style, COLUMN};
use crate::ui::*;

/// A level from 0 to 1 as a thin upright bar.
pub(super) fn meter(canvas: &mut Canvas, rect: Rect, level: f32, color: u16) {
    canvas.round(rect, 3, TRACK_BED);
    let lit = (rect.high as f32 * level.clamp(0.0, 1.0)) as i32;
    let top = rect.y + rect.high - lit;
    canvas.round(Rect::new(rect.x, top, rect.wide, lit), 3, color);
}

/// How far up a meter is lit for a level of 1 at most: in decibels, from -48 up.
pub(in crate::ui) fn shown_level(level: f32) -> f32 {
    20.0 * libm::log10f(level.max(0.001)) / 48.0 + 1.0
}

/// Where a pattern drawn small goes, and how big the dots of a kit's notes are.
pub(super) struct Mini {
    pub x: i32,
    /// The top of the highest row.
    pub y: i32,
    pub wide: i32,
    pub dot: i32,
    pub color: u16,
}

/// The first bar of a kit as three rows of dots, or the notes of a melody as short lines.
pub(super) fn small_notes(canvas: &mut Canvas, pattern: &Pattern, drums: bool, at: Mini) {
    if drums {
        for note in pattern.notes() {
            let step = (u32::from(note.start) / STEP) as i32;
            // Nothing past the pattern's end plays.
            if step >= 16 || u32::from(note.start) >= pattern.ticks() {
                continue;
            }
            // The kick at the bottom, the snare above it, everything else on top.
            let row = 2 - i32::from(note.key.saturating_sub(FIRST_PAD).min(2));
            let x = at.x + step * at.wide / 16;
            let dot = Rect::new(x, at.y + 1 + row * 10, at.dot, 7);
            canvas.fill(dot, at.color);
        }
        return;
    }
    let low = pattern.notes().iter().map(|note| note.key).min();
    let high = pattern.notes().iter().map(|note| note.key).max();
    let (Some(low), Some(high)) = (low, high) else {
        return;
    };
    let span = i32::from(high - low).max(1);
    let ticks = pattern.ticks().max(1) as i32;
    for note in pattern.notes() {
        if i32::from(note.start) >= ticks {
            continue;
        }
        let x = i32::from(note.start) * at.wide / ticks;
        let y = at.y + 22 - i32::from(note.key - low) * 22 / span;
        let long = i32::from(note.length) * at.wide / ticks - 2;
        let line = Rect::new(at.x + x, y, long.min(at.wide - x).max(4), 4);
        canvas.fill(line, at.color);
    }
}

impl Ui {
    pub(in crate::ui) fn draw_tracks(&mut self, canvas: &mut Canvas, studio: &Studio) {
        for number in 0..TRACKS {
            let x = number as i32 * COLUMN + 4;
            let rect = Rect::new(x, 4, 152, 432);
            canvas.round(rect, 8, PANEL);
            self.area(rect, Tap::Track(number as u8));
            self.draw_track_head(canvas, studio, number, x);
            self.draw_levels(canvas, studio, number, x);
            self.draw_track_foot(canvas, studio, number, x);
            if number == self.track {
                canvas.outline(rect, 8, WHITE, 4);
            }
            if let Some(right) = self.right_track() {
                let side = if number == right {
                    canvas.outline(rect, 8, DIM, 4);
                    "Right pads"
                } else if number == self.track {
                    "Left pads"
                } else {
                    continue;
                };
                // Over what kind of track it is, for as long as the split lasts.
                let label = Rect::new(x + 8, 66, 136, 26);
                canvas.round(label, 6, WHITE);
                canvas.text(label, side, Face::M17, INK, Align::Center);
            }
        }
    }

    fn draw_track_head(&self, canvas: &mut Canvas, studio: &Studio, number: usize, x: i32) {
        let color = TRACK_COLORS[number];
        canvas.round(Rect::new(x, 4, 152, 56), 8, color);
        let track = &studio.project.tracks[number];
        let look = self.look(studio.project, number);
        let (kind, left) = if looks::is_empty(track) {
            ("Empty", 12)
        } else {
            look.draw_icon(canvas, (x + 10, 21), (INK, color));
            (look.name(), 40)
        };
        // The preset's name, as much of it as fits.
        let name = self.track_name(studio.project, number);
        let at = Rect::new(x + left, 4, 148 - left, 56);
        canvas.text(at, name.as_str(), Face::B31, INK, Align::Left);
        let at = Rect::new(x + 12, 66, 136, 22);
        canvas.text(at, kind, Face::M17, DIM, Align::Left);
        // Split pads are named where this badge goes.
        let split = self
            .right_track()
            .is_some_and(|right| number == right || number == self.track);
        if split {
        } else if chords::plays_arp(track) {
            draw_badge(canvas, x + 100, 67, "ARP");
        } else if chords::plays_chords(track) {
            draw_badge(canvas, x + 100, 67, "CHORD");
        }
        // The other tracks are silent, so it has to be seen here too.
        if self.soloed >> number & 1 != 0 {
            draw_badge(canvas, x + 102, 96, "SOLO");
        }
    }

    fn draw_levels(&mut self, canvas: &mut Canvas, studio: &Studio, number: usize, x: i32) {
        for (left, level) in [48, 80].into_iter().zip(studio.engine.level(number)) {
            let bar = Rect::new(x + left, 96, 24, 198);
            meter(canvas, bar, shown_level(level), TRACK_COLORS[number]);
        }
    }

    fn draw_track_foot(&mut self, canvas: &mut Canvas, studio: &Studio, number: usize, x: i32) {
        let track = &studio.project.tracks[number];
        canvas.round(Rect::new(x + 8, 304, 136, 40), 6, SHADE);
        let at = Mini {
            x: x + 12,
            y: 309,
            wide: 128,
            dot: 6,
            color: TRACK_COLORS[number],
        };
        let pattern = &track.patterns[studio.engine.pattern(number)];
        small_notes(canvas, pattern, pads(track.kind) > 0, at);
        for (n, insert) in studio.project.inserts[number].iter().enumerate() {
            let name = effects::NAMES[usize::from(insert.kind) % effects::NAMES.len()];
            let line = match (insert.kind, insert.on) {
                (0, _) => "no effect",
                _ => name,
            };
            let color = if insert.on { TEXT } else { DIM };
            let at = Rect::new(x + 12, 350 + n as i32 * 21, 132, 21);
            canvas.text(at, line, Face::M17, color, Align::Left);
        }
        let preset = Rect::new(x + 8, 394, 136, 36);
        let tap = Tap::Preset(number as u8);
        self.push_button(canvas, preset, ("Preset", Face::B18), Style::Soft, tap);
    }
}
