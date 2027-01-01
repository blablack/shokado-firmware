//! The piano roll of the chosen track's pattern. `ui/roll.rs` has what it does.

use core::fmt::Write;

use crate::glitch::{Glitch, CUT};
use crate::ui::canvas::*;
use crate::ui::draw::Style;
use crate::ui::knobs::note_name;
use crate::ui::roll::{View, MARKER, TOP};
use crate::ui::*;
use crate::when;

/// A white key.
const IVORY: u16 = rgb(0x00B9_BEC6);
/// Grid lines: the finest, the beats and the bars.
const FINE: u16 = rgb(0x0027_2B32);
const BEATS: u16 = rgb(0x003A_3F48);
const BARS: u16 = rgb(0x0059_606B);
/// Grid lines closer than this are left out.
const CLOSEST: i32 = 14;

impl Ui {
    /// A row's name: the sound of a kit, or the note.
    pub(in crate::ui) fn row_name(&self, project: &Project, key: u8) -> Text {
        self.sound_name(project, key, 8)
    }

    /// The same, with this many letters of a sound's name.
    fn sound_name(&self, project: &Project, key: u8, letters: usize) -> Text {
        let track = &project.tracks[self.track];
        let count = pads(track.kind);
        if count == 0 {
            return note_name(key);
        }
        let slot = usize::from(key.saturating_sub(FIRST_PAD)).min(count - 1);
        if track.kind == SAMPLER {
            return text(format_args!("Slice {}", slot + 1));
        }
        match usize::from(track.slots[slot].sample).checked_sub(1) {
            Some(n) => {
                let path = project.samples[n].as_str();
                let name = path.rsplit('/').next().unwrap_or(path);
                let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
                text(format_args!("{name:.letters$}"))
            }
            None => text(format_args!("Pad {}", slot + 1)),
        }
    }

    pub(in crate::ui) fn draw_seq(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let number = studio.engine.pattern(self.track);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        let view = self.roll_view(studio.project, number);
        if self.on_lanes() {
            self.draw_lane_view(canvas, studio, &view, number);
        } else {
            self.draw_rows(canvas, studio, &view);
            self.draw_grid(canvas, &view);
            self.draw_notes(canvas, pattern, (self.track, number), &view);
        }
        // Where it is once for each picture, so that strips drawn later don't show it
        // further on. Issue #30.
        if canvas.at_top() {
            self.shown_tick = studio
                .engine
                .playing()
                .then(|| studio.engine.position(studio.project, self.track));
        }
        let head = self.shown_tick.map(|tick| view.x(tick));
        if let Some(x) = head.filter(|x| (view.left..WIDTH as i32 - 2).contains(x)) {
            canvas.fill(Rect::new(x, TOP, 3, view.rows * view.row_high()), GREEN);
        }
        self.draw_end(canvas, pattern.steps, view.x(pattern.ticks()), &view);
        let end = view.x(pattern.ticks());
        if self.press.is_some_and(|press| press.drags_the_end()) {
            let words = length_words(pattern.steps);
            let wide = width(words.as_str(), Face::B26) + 32;
            let left = (end - wide).clamp(view.left, WIDTH as i32 - wide);
            let label = Rect::new(left, TOP + 6, wide, 40);
            canvas.round(label, 8, WHITE);
            canvas.text(label, words.as_str(), Face::B26, INK, Align::Center);
        }
        let ruler = Rect::new(view.left, 0, view.wide(), TOP);
        self.area(ruler, Tap::Ruler);
        if self.on_lanes() {
            return;
        }
        let rows = view.rows * view.row_high();
        self.area(Rect::new(view.left, TOP, view.wide(), rows), Tap::Grid);
        self.draw_selecting(canvas, pattern, (self.track, number), &view);
    }

    /// What is after the pattern's end, the line and the handle there that can be dragged,
    /// and how long the pattern is.
    fn draw_end(&self, canvas: &mut Canvas, steps: u16, end: i32, view: &View) {
        let color = TRACK_COLORS[self.track];
        let high = view.rows * view.row_high();
        if end < WIDTH as i32 {
            let from = end.max(view.left);
            canvas.dim(Rect::new(from, TOP, WIDTH as i32 - from, high));
        }
        let words = length_words(steps);
        let wide = width(words.as_str(), Face::B18) + 16;
        let shown = (view.left + MARKER..=WIDTH as i32).contains(&end);
        if shown {
            canvas.fill(Rect::new(end - 3, TOP, 3, high), color);
            let handle = Rect::new(end - MARKER, 1, MARKER, TOP - 2);
            canvas.round(handle, 5, color);
            // Grip lines, as on things that are dragged.
            for n in 0..3 {
                let line = Rect::new(handle.x + 8 + n * 7, 7, 3, TOP - 14);
                canvas.fill(line, INK);
            }
        }
        // Past the handle where there is room, else before it. With the end off the screen,
        // at the right edge.
        let left = match (shown, end + 8 + wide <= WIDTH as i32) {
            (true, true) => end + 8,
            (true, false) => end - MARKER - 8 - wide,
            (false, _) => WIDTH as i32 - wide - 4,
        };
        if left >= view.left {
            let label = Rect::new(left, 2, wide, TOP - 4);
            canvas.round(label, 5, BACKGROUND);
            canvas.text(label, words.as_str(), Face::B18, TEXT, Align::Center);
        }
    }

    /// The Select button in the corner, and while it is on, the box being drawn and what can
    /// be done with the chosen notes.
    fn draw_selecting(
        &mut self,
        canvas: &mut Canvas,
        pattern: &Pattern,
        of: (usize, usize),
        view: &View,
    ) {
        let on = self.selection.on;
        let corner = Rect::new(2, 1, view.left - 6, TOP - 3);
        canvas.round(corner, 6, if on { WHITE } else { BUTTON });
        let ink = if on { INK } else { TEXT };
        canvas.text(corner, "Select", Face::B18, ink, Align::Center);
        // A finger is bigger than the ruler is high.
        self.area(Rect::new(0, 0, view.left, TOP + 8), Tap::Select);
        if !on {
            return;
        }
        if let Some(press) = self.press.filter(|press| press.is_box()) {
            let (from, to) = (press.at, press.to);
            let size = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
            let area = Rect::new(from.0.min(to.0), from.1.min(to.1), size.0, size.1);
            canvas.outline(area, 2, WHITE, 2);
        }
        let any = self.selection.any(of, pattern);
        let buttons = [
            ("Copy", NoteAction::Copy, any),
            ("Paste", NoteAction::Paste, self.selection.has_copy()),
            ("Duplicate", NoteAction::Duplicate, any),
            ("Delete", NoteAction::Delete, any),
        ];
        for (n, (label, action, usable)) in buttons.into_iter().enumerate() {
            let rect = Rect::new(724 + n as i32 * 138, TOP + 4, 132, 50);
            if usable {
                let button = (label, Face::S22);
                self.push_button(canvas, rect, button, Style::Plain, Tap::Notes(action));
            } else {
                canvas.round(rect, 6, PANEL);
                canvas.text(rect, label, Face::S22, DIM, Align::Center);
                // Nothing under it takes the tap.
                self.area(rect, Tap::Nothing);
            }
        }
    }

    /// The names on the left and the stripes of the rows.
    fn draw_rows(&mut self, canvas: &mut Canvas, studio: &Studio, view: &View) {
        canvas.fill(Rect::new(0, 0, WIDTH as i32, TOP), BAR_FILL);
        let chosen = self.row_note(studio.project);
        let drums = pads(studio.project.tracks[self.track].kind) > 0;
        let high = view.row_high();
        for row in 0..view.rows {
            let key = (i32::from(view.low) + view.rows - 1 - row).min(127) as u8;
            let y = TOP + row * high;
            let black = !drums && [1, 3, 6, 8, 10].contains(&(key % 12));
            // The scale's rows are lighter, and the root's stand out. With "All" the
            // black keys' rows are the darker ones.
            let project = &*studio.project;
            let root = !drums && scale::is_root(project, key);
            let all = SCALES[usize::from(project.scale) % SCALES.len()].1 == 0xFFF;
            let dark = if all {
                black
            } else {
                !drums && !scale::in_scale(project, key)
            };
            let stripe = Rect::new(view.left, y, view.wide(), high - 1);
            let fill = if root {
                BUTTON
            } else if dark {
                SHADE
            } else {
                PANEL
            };
            canvas.fill(stripe, fill);
            let label = Rect::new(0, y, view.left - 2, high - 1);
            let (fill, ink) = match (key == chosen, drums, black) {
                (true, ..) => (WHITE, INK),
                (false, true, _) => (BUTTON, TEXT),
                (false, false, true) => (SOFT, TEXT),
                (false, false, false) => (IVORY, INK),
            };
            canvas.round(label, 3, fill);
            let at = Rect::new(10, y, view.left - 18, high - 1);
            if drums {
                let name = self.sound_name(studio.project, key, 14);
                canvas.text(at, name.as_str(), Face::B18, ink, Align::Left);
            } else if key.is_multiple_of(12) || root {
                canvas.text(at, note_name(key).as_str(), Face::B18, ink, Align::Right);
            }
            self.area(label, Tap::Row(key));
        }
    }

    /// The lines of the grid, and the bars and beats above them.
    pub(in crate::ui) fn draw_grid(&self, canvas: &mut Canvas, view: &View) {
        let apart = |ticks: u32| ticks as i32 * view.wide() / view.span as i32;
        let mut every = self.grid_ticks();
        while apart(every) < CLOSEST {
            every *= 2;
        }
        let mut tick = view.scroll.div_ceil(every) * every;
        while tick < view.scroll + view.span {
            let color = if tick.is_multiple_of(BAR) {
                BARS
            } else if tick.is_multiple_of(BEAT) {
                BEATS
            } else {
                FINE
            };
            let x = view.x(tick);
            canvas.fill(Rect::new(x, TOP, 1, view.rows * view.row_high()), color);
            tick += every;
        }
        let mut tick = view.scroll.div_ceil(BEAT) * BEAT;
        while tick < view.scroll + view.span {
            let at = text(format_args!("{}.{}", tick / BAR + 1, tick % BAR / BEAT + 1));
            let rect = Rect::new(view.x(tick) + 6, 0, 60, TOP);
            canvas.text(rect, at.as_str(), Face::B14, DIM, Align::Left);
            tick += BEAT;
        }
    }

    fn draw_notes(&self, canvas: &mut Canvas, pattern: &Pattern, of: (usize, usize), view: &View) {
        let high = view.row_high();
        for (place, note) in pattern.notes().iter().enumerate() {
            let start = u32::from(note.start);
            let Some(y) = view.y(note.key).filter(|_| start < pattern.ticks()) else {
                continue;
            };
            let end = (start + u32::from(note.length)).min(pattern.ticks());
            let from = (view.x(start) + 2).max(view.left);
            let to = (view.x(end) - 1).min(WIDTH as i32);
            if to - from < 2 {
                continue;
            }
            let bar = Rect::new(from, y + 2, to - from, high - 5);
            // Softer notes are darker.
            let strength = 40 + u32::from(note.velocity) * 60 / 127;
            let color = shade(TRACK_COLORS[self.track], BACKGROUND, strength);
            canvas.round(bar, 4, color);
            let mut room = bar.wide - 8;
            if self.selection.holds(of, place) {
                canvas.outline(bar.inside(-3), 6, WHITE, 3);
            }
            // The note that the knobs change, with a handle on the end that resizes it.
            if self.note == Some((note.start, note.key)) {
                canvas.outline(bar.inside(-3), 6, WHITE, 3);
                if bar.wide >= 28 {
                    for x in [bar.x + bar.wide - 14, bar.x + bar.wide - 8] {
                        canvas.fill(Rect::new(x, bar.y + 4, 3, bar.high - 8), INK);
                    }
                    room -= 16;
                }
            }
            let glitch = pattern.glitch(note);
            if !glitch.is_none() {
                draw_glitch(canvas, bar, &glitch);
            }
            if (note.chance < 100 || note.when() != when::ALWAYS) && room >= 36 {
                let chance = match note.when() {
                    when::ALWAYS => text(format_args!("{} %", note.chance)),
                    of_round => text(format_args!("{}", when::words(of_round))),
                };
                let at = Rect::new(bar.x, bar.y, room, bar.high);
                canvas.text(at, chance.as_str(), Face::B14, INK, Align::Right);
            }
        }
    }
}

/// The lines of a note's repeats are only drawn where each repeat gets this many columns,
/// or they would cover the note.
const COLUMNS_A_REPEAT: i32 = 4;

/// Over a glitched note: a line where it is struck again, and a mark for the rest, under
/// its top edge.
fn draw_glitch(canvas: &mut Canvas, bar: Rect, glitch: &Glitch) {
    let room = bar.wide >= i32::from(glitch.repeats) * COLUMNS_A_REPEAT;
    let lines = if room { glitch.repeats } else { 1 };
    for n in 1..lines {
        let at = glitch.time(n, bar.wide.max(0) as u32) as i32;
        canvas.fill(Rect::new(bar.x + at - 1, bar.y, 2, bar.high), INK);
    }
    // Backwards, started late, cut off, or falling or rising: a stripe along the top.
    if glitch.repeats == CUT || glitch.backwards != 0 || glitch.start > 0 || glitch.drop != 0 {
        canvas.fill(Rect::new(bar.x + 2, bar.y, bar.wide - 4, 4), WHITE);
    }
}

/// A pattern's length as a musician says it, such as "7 bars 3 beats". A step is a 16th.
pub(in crate::ui) fn length_words(steps: u16) -> Text {
    let mut words = Text::EMPTY;
    let parts = [
        (steps / 16, "bar", "bars"),
        (steps % 16 / 4, "beat", "beats"),
        (steps % 4, "step", "steps"),
    ];
    for (count, one, more) in parts.into_iter().filter(|part| part.0 > 0) {
        let space = if words.as_str().is_empty() { "" } else { " " };
        let name = if count == 1 { one } else { more };
        // The longest, "3 bars 3 beats 3 steps", fits.
        let _ = write!(words, "{space}{count} {name}");
    }
    words
}

#[cfg(test)]
mod tests {
    use super::length_words;

    #[test]
    fn lengths_in_words() {
        for (steps, words) in [
            (16, "1 bar"),
            (64, "4 bars"),
            (60, "3 bars 3 beats"),
            (5, "1 beat 1 step"),
            (63, "3 bars 3 beats 3 steps"),
        ] {
            assert_eq!(length_words(steps).as_str(), words);
        }
    }
}
