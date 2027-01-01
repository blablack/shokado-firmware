//! The screens of the sampler, the granular, the wavetable and the resonator instrument.

use crate::instrument::*;
use crate::ui::canvas::*;
use crate::ui::draw::Style;
use crate::ui::wave::Wave;
use crate::ui::zoom::View;
use crate::ui::*;
use crate::{granular, rings, slices, wavetable};

/// The columns of a sampler's waveform.
const LEFT: i32 = 16;
const SPAN: i32 = 1248;
/// Slices narrower than this have no number.
const NARROW: i32 = 26;

/// A moment of a sample of so many, as a column of the waveform.
fn column(at: u32, frames: u32) -> i32 {
    LEFT + (u64::from(at.min(frames)) * SPAN as u64 / u64::from(frames.max(1))) as i32
}

/// The same in the part of a sample that is shown: what is beside it stays at the edge.
fn column_in(at: u32, view: View) -> i32 {
    column(at.saturating_sub(view.from), view.len)
}

impl Ui {
    /// The moment of the sample under a column of the waveform.
    pub(in crate::ui) fn moment_at(&self, x: i32, studio: &Studio) -> u32 {
        let view = self.view_of(studio);
        let part = (x - LEFT).clamp(0, SPAN) as u64;
        view.from + (part * u64::from(view.len) / SPAN as u64) as u32
    }

    /// The buttons that zoom the waveform, and how far it is zoomed.
    pub(super) fn draw_zoom(&mut self, canvas: &mut Canvas, studio: &Studio, x: i32, y: i32) {
        for (x, name, closer) in [(x, "Zoom -", false), (x + 104, "Zoom +", true)] {
            let rect = Rect::new(x, y, 96, 40);
            let label = (name, Face::B18);
            self.push_button(canvas, rect, label, Style::Plain, Tap::Zoom(closer));
        }
        let level = self.zoom_level(studio.project);
        if level > 0 {
            let times = text(format_args!("x{}", 1u32 << level));
            let at = Rect::new(x - 72, y, 64, 40);
            canvas.text(at, times.as_str(), Face::B18, DIM, Align::Right);
        }
    }

    pub(super) fn draw_sampler(&mut self, canvas: &mut Canvas, studio: &Studio) {
        canvas.round(Rect::new(4, 4, 1272, 432), 8, PANEL);
        let track = &studio.project.tracks[self.track];
        let frames = self.sample_info(studio).map_or(0, |info| info.frames);
        let count = slices::count(track);
        let chosen = usize::from(self.chosen[self.track]);
        let slot = track.slots[chosen];
        let end = if slot.end > 0 { slot.end } else { frames };
        let view = self.view_of(studio);
        let seen = |from: u32, to: u32| from <= view.from + view.len && to >= view.from;
        if frames > 0 && slot.sample != 0 && seen(slot.start, end) {
            let (from, to) = (column_in(slot.start, view), column_in(end, view));
            canvas.fill(Rect::new(from, 60, to - from, 330), rgb(0x0026_415F));
        }
        let wave = Wave {
            x: LEFT,
            span: SPAN,
            middle: 236,
            half: 140,
        };
        self.draw_chosen(canvas, studio, wave, TRACK_COLORS[self.track]);
        for (n, slice) in track.slots[..count].iter().enumerate() {
            let end = if slice.end > 0 { slice.end } else { frames };
            if !seen(slice.start, end) {
                continue;
            }
            let (from, to) = (column_in(slice.start, view), column_in(end, view));
            let line = if n == chosen { WHITE } else { DIM };
            if slice.start >= view.from {
                canvas.fill(Rect::new(from, 60, 2, 330), line);
            }
            if n == chosen && end <= view.from + view.len {
                canvas.fill(Rect::new(to - 2, 60, 2, 330), WHITE);
            }
            if to - from >= NARROW {
                let number = text(format_args!("{}", n + 1));
                let label = Rect::new(from + 6, 60, 40, 24);
                canvas.text(label, number.as_str(), Face::B18, TEXT, Align::Left);
            }
        }
        if slot.mode >= LOOP && slot.loop_to > slot.loop_from && seen(slot.loop_from, slot.loop_to)
        {
            let (from, to) = (
                column_in(slot.loop_from, view),
                column_in(slot.loop_to, view),
            );
            canvas.fill(Rect::new(from, 382, (to - from).max(4), 8), GREEN);
        }
        self.area(Rect::new(4, 56, 1272, 340), Tap::Slices);

        let seconds = |at: u32| {
            let rate = self.sample_info(studio).map_or(1, |info| info.rate.max(1));
            let ms = u64::from(at) * 1000 / u64::from(rate);
            text(format_args!("{}.{:03}", ms / 1000, ms % 1000))
        };
        let line = text(format_args!(
            "Slice {} of {count} | {} to {} s",
            chosen + 1,
            seconds(slot.start).as_str(),
            seconds(end).as_str()
        ));
        if count > 0 {
            let at = Rect::new(LEFT, 398, 900, 34);
            canvas.text(at, line.as_str(), Face::S22, TEXT, Align::Left);
        }
        if slot.sample != 0 {
            self.draw_zoom(canvas, studio, 1064, 394);
        }
        self.draw_title(canvas, studio, 680);
        for (x, wide, name, at_hits) in [
            (712, 124, "Cut evenly", false),
            (844, 128, "Cut at hits", true),
        ] {
            let rect = Rect::new(x, 10, wide, 40);
            let is_so = (track.own[SLICE_AT_HITS] != 0) == at_hits;
            let style = Style::on(is_so, Style::Plain);
            self.push_button(canvas, rect, (name, Face::B18), style, Tap::Cut(at_hits));
        }
        let mode = MODE_NAMES[usize::from(slot.mode.min(REPITCH))];
        self.small_button(canvas, 980, 104, mode, Tap::Mode);
        self.small_button(canvas, 1092, 140, "Load sample", Tap::LoadSample);
    }

    /// The name of the sample and how long it is.
    fn draw_title(&self, canvas: &mut Canvas, studio: &Studio, wide: i32) {
        let facts = self.facts(studio);
        let name = fitting(facts.as_str(), Face::S22, wide);
        let at = Rect::new(16, 10, wide, 40);
        canvas.text(at, name, Face::S22, TEXT, Align::Left);
    }

    pub(super) fn draw_granular(&mut self, canvas: &mut Canvas, studio: &Studio) {
        canvas.round(Rect::new(4, 4, 1272, 344), 8, PANEL);
        let wave = Wave {
            x: LEFT,
            span: SPAN,
            middle: 196,
            half: 110,
        };
        self.draw_chosen(canvas, studio, wave, POPUP_EDGE);
        let own = studio.project.tracks[self.track].own;
        let info = self.sample_info(studio).unwrap_or_default();
        let frames = info.frames.max(1);
        // Where grains can start, and how long they are.
        let long = granular::milliseconds(own[GRAIN_SIZE]) * info.rate / 1000;
        let long = long.min(frames);
        let free = frames - long;
        let middle = (u64::from(own[POSITION].min(1000)) * u64::from(free) / 1000) as u32;
        let jitter = u32::from(own[JITTER].min(100));
        let away = (u64::from(info.rate) * u64::from(jitter * jitter) / 10_000) as u32;
        let from = column(middle.saturating_sub(away), frames);
        let to = column((middle + away).min(free) + long, frames).max(from + 6);
        canvas.outline(Rect::new(from, 72, to - from, 248), 6, GREEN, 2);
        let wide = (column(long, frames) - LEFT).max(6);
        // Some grains, as many as the cloud is thick, spread as they are.
        let many = 2 + i32::from(own[DENSITY].min(100)) / 12;
        let room = (to - from - wide).max(0);
        let spread = i32::from(own[GRAIN_SPREAD].min(100));
        for n in 0..many {
            let x = from + room * (n * 37 % 100) / 100;
            let side = (n * 61 % 100 - 50) * spread / 100;
            let grain = Rect::new(x, 193 + side * 2, wide, 7);
            canvas.round(grain, 4, GREEN);
        }
        canvas.fill(Rect::new(column(middle, frames), 66, 4, 260), WHITE);
        for (y, side) in [(78, "Left"), (300, "Right")] {
            let at = Rect::new(20, y, 70, 22);
            canvas.text(at, side, Face::M17, DIM, Align::Left);
        }
        self.draw_title(canvas, studio, 860);
        let label = if own[MOVES] != 0 {
            "Position: moves"
        } else {
            "Position: stays"
        };
        self.small_button(canvas, 940, 178, label, Tap::Switch(MOVES as u8));
        self.small_button(canvas, 1126, 140, "Load sample", Tap::LoadSample);
        self.draw_note_buttons(canvas, studio);
    }

    /// A resonator: what its model is, and where it is struck.
    pub(super) fn draw_resonator(&mut self, canvas: &mut Canvas, studio: &Studio) {
        canvas.round(Rect::new(4, 4, 1272, 336), 8, PANEL);
        let own = studio.project.tracks[self.track].own;
        let color = TRACK_COLORS[self.track];
        let model = usize::from(own[MODEL].min(rings::STRING));
        let at = Rect::new(16, 12, 900, 40);
        let title = [
            "A struck plate or tube",
            "A plucked string, and one that rings along",
            "A plucked string, stiff or buzzing",
        ][model];
        canvas.text(at, title, Face::B26, TEXT, Align::Left);
        // A string from end to end, pulled where it is struck.
        let pulled = 140 + i32::from(own[POSITION_OF_STRIKE].min(100)) * 10;
        for x in (140..=1140).step_by(4) {
            let (along, whole) = if x < pulled {
                (x - 140, pulled - 140)
            } else {
                (1140 - x, 1140 - pulled)
            };
            let y = 210 - 90 * along / whole.max(1);
            canvas.fill(Rect::new(x, y, 4, 6), color);
        }
        for x in [132, 1144] {
            canvas.fill(Rect::new(x, 170, 8, 80), DIM);
        }
        canvas.fill(Rect::new(pulled - 2, 100, 4, 160), WHITE);
        let at = Rect::new(16, 290, 900, 36);
        let line = "Each note strikes it. Four ring at once.";
        canvas.text(at, line, Face::S22, DIM, Align::Left);
        for (n, name) in rings::MODELS.into_iter().enumerate() {
            let rect = Rect::new(4 + 428 * n as i32, 348, 416, 88);
            let style = Style::on(model == n, Style::Plain);
            self.push_button(canvas, rect, (name, Face::B31), style, Tap::Model(n as u8));
        }
    }

    pub(super) fn draw_wavetable(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let own = studio.project.tracks[self.track].own;
        for second in [false, true] {
            self.draw_oscillator(canvas, studio, second);
        }
        let random = Rect::new(4, 348, 472, 88);
        let label = ("Random", Face::B31);
        self.push_button(canvas, random, label, Style::Main, Tap::Make(WAVETABLE));
        let back = Rect::new(484, 348, 312, 88);
        let label = ("Step back", Face::B26);
        self.push_button(canvas, back, label, Style::Plain, Tap::StepBack);
        let way = text(format_args!("Moves: {}", WAYS[usize::from(own[WAY] != 0)]));
        let label = (way.as_str(), Face::B26);
        let rect = Rect::new(804, 348, 472, 88);
        self.push_button(canvas, rect, label, Style::Plain, Tap::Switch(WAY as u8));
    }

    /// One of the two tables: its name, the wave where a note starts, and how far it moves.
    fn draw_oscillator(&mut self, canvas: &mut Canvas, studio: &Studio, second: bool) {
        let left = if second { 644 } else { 4 };
        let panel = Rect::new(left, 4, 632, 336);
        canvas.round(panel, 8, PANEL);
        let track = &studio.project.tracks[self.track];
        let slot = track.slots[usize::from(second)];
        let number = usize::from(slot.sample).checked_sub(1);
        let info = number.and_then(|n| studio.bank.get(n));
        let table = info.filter(|info| info.waves > 0).and_then(|info| {
            let data = studio.data.get(info.start as usize..)?;
            data.get(..info.values())
        });
        let letter = if second { "B" } else { "A" };
        let name = number.map_or("no table", |n| {
            super::inst::stem(studio.project.samples[n].as_str())
        });
        let title = text(format_args!("{letter}  {name}"));
        let title = fitting(title.as_str(), Face::B26, 440);
        let at = Rect::new(left + 16, 12, 440, 36);
        canvas.text(at, title, Face::B26, TEXT, Align::Left);
        let load = Tap::LoadTable(u8::from(second));
        self.small_button(canvas, left + 476, 140, "Load", load);
        let Some(table) = table else {
            let at = Rect::new(left + 16, 160, 600, 36);
            let line = if number.is_some() {
                "This file didn't load as a wavetable"
            } else {
                "Load one, or Random picks one"
            };
            canvas.text(at, line, Face::S22, DIM, Align::Center);
            return;
        };
        let color = TRACK_COLORS[self.track];
        let place = wavetable::place(&track.own, second, 0);
        // Twice as high as it is loud: most tables are far from full scale.
        let row = |x: i32| {
            let value = wavetable::look(table, place, x as f32 / 600.0);
            178 - ((value * 240.0) as i32).clamp(-124, 124)
        };
        canvas.fill(Rect::new(left + 16, 178, 600, 2), LINE);
        let mut before = row(0);
        for x in (0..600).step_by(2) {
            let here = row(x);
            let (high, low) = (here.min(before), here.max(before));
            canvas.fill(Rect::new(left + 16 + x, high, 2, low - high + 4), color);
            before = here;
        }
        // From where to where it moves through the table.
        let bed = Rect::new(left + 16, 314, 600, 8);
        canvas.round(bed, 3, LINE);
        let start = (place * 600.0) as i32;
        let far = i32::from(track.own[MOVE].min(100)) * 6;
        let (from, to) = if start + far > 600 {
            // It turns around at the end.
            (start.min(1200 - start - far), 600)
        } else {
            (start, start + far)
        };
        canvas.round(
            Rect::new(left + 16 + from, 314, (to - from).max(4), 8),
            3,
            color,
        );
        canvas.fill(Rect::new(left + 14 + start, 308, 4, 20), WHITE);
    }
}
