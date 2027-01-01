//! The envelope and the filter of the chosen sound: their settings under the knobs, and what
//! they do as a curve below.

use crate::ui::canvas::*;
use crate::ui::draw::{draw_tile, Style, Tile, COLUMN};
use crate::ui::*;

/// Where the curves are drawn.
const PLOT: Rect = Rect::new(4, 162, 1272, 274);
/// The rows of a curve's highest and lowest point.
const TOP: i32 = PLOT.y + 44;
const BOTTOM: i32 = PLOT.y + PLOT.high - 36;
const LEFT: i32 = PLOT.x + 16;
const SPAN: i32 = PLOT.wide - 32;
/// How thick a curve is.
const THICK: i32 = 4;

/// The widest that attack, decay and release get, and how wide the note is held for.
const STAGE: i32 = 310;
const HOLD: i32 = SPAN - 3 * STAGE;

/// The lowest and the highest that the filter's curve shows, in dB.
const DB_LOW: f32 = -36.0;
const DB_HIGH: f32 = 24.0;

/// Loudness, 0 to 1, along a note that is held for a while.
struct Envelope {
    /// Where attack, decay and the release end or start, from the left.
    attack: i32,
    decay: i32,
    release: i32,
    end: i32,
    sustain: f32,
}

impl Envelope {
    fn new(slot: &Slot) -> Self {
        let wide = |ms: u16| i32::from(knobs::time_amount(ms)) * STAGE / 100;
        let attack = wide(slot.attack);
        let decay = attack + wide(slot.decay);
        let release = decay + HOLD;
        // Without a decay it stays at full loudness.
        let sustain = if slot.decay == 0 { 100 } else { slot.sustain };
        Self {
            attack,
            decay,
            release,
            end: release + wide(slot.release),
            sustain: f32::from(sustain.min(100)) / 100.0,
        }
    }

    fn at(&self, x: f32) -> f32 {
        // As the engine does it: the attack is a line, the others get slower and slower.
        let falls = |x: f32, wide: i32| libm::expf(-5.0 * x / wide.max(1) as f32);
        let [attack, decay, release, end] =
            [self.attack, self.decay, self.release, self.end].map(|x| x as f32);
        if x < attack {
            x / attack
        } else if x < decay {
            let left = falls(x - attack, self.decay - self.attack);
            self.sustain + (1.0 - self.sustain) * left
        } else if x < release {
            self.sustain
        } else if x < end {
            self.sustain * falls(x - release, self.end - self.release)
        } else {
            0.0
        }
    }
}

/// How much of a tone this many times above the cutoff the filter lets through, in dB.
fn passes(slot: &Slot, times: f32) -> f32 {
    let square = times * times;
    let damping = 2.0 - 1.9 * f32::from(slot.resonance.min(100)) / 100.0;
    let under = (1.0 - square) * (1.0 - square) + damping * damping * square;
    let over = match slot.filter {
        LOW_PASS => 1.0,
        HIGH_PASS => square * square,
        BAND_PASS => square,
        _ => return 0.0,
    };
    // 3.01 dB for each doubling of the power.
    3.0103 * libm::log2f((over / under).max(1e-9))
}

/// The filter's cutoff in Hz, as the engine has it.
fn hertz(cutoff: u8) -> u32 {
    let hz = 20.0 * libm::expf(f32::from(cutoff.min(100)) / 100.0 * 6.907_755);
    (hz.min(20_000.0) + 0.5) as u32
}

impl Ui {
    pub(in crate::ui) fn draw_envelope(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let slot = self.chosen_slot(studio.project);
        let envelope = Envelope::new(&slot);
        self.draw_setting_tiles(canvas, studio, |_| "");
        let note = match (slot.mode, slot.decay) {
            (ONE_SHOT, _) => "A one shot plays to its end, so the release does nothing",
            (_, 0) => "Without a decay it stays at full loudness while it is held",
            _ => "",
        };
        self.draw_whose(canvas, studio, 4, note);
        canvas.round(PLOT, 8, PANEL);
        let color = TRACK_COLORS[self.track];
        for (from, to, name) in [
            (0, envelope.attack, "Attack"),
            (envelope.attack, envelope.decay, "Decay"),
            (envelope.decay, envelope.release, "Held"),
            (envelope.release, envelope.end, "Release"),
        ] {
            let label = Rect::new(LEFT + from + 8, PLOT.y + 10, 90, 24);
            if to - from >= 70 {
                canvas.text(label, name, Face::S19, DIM, Align::Left);
            }
            if to > from && from > 0 {
                let mark = Rect::new(LEFT + from, PLOT.y + 10, 2, BOTTOM - PLOT.y - 10);
                canvas.fill(mark, LINE);
            }
        }
        canvas.fill(Rect::new(LEFT, BOTTOM, SPAN, 2), LINE);
        let row = |x: f32| BOTTOM as f32 - envelope.at(x) * (BOTTOM - TOP) as f32;
        draw_curve(canvas, row, color);
    }

    pub(in crate::ui) fn draw_filter(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let slot = self.chosen_slot(studio.project);
        let cutoff = text(format_args!("{} Hz", hertz(slot.cutoff)));
        self.draw_setting_tiles(canvas, studio, |column| match column {
            1 => cutoff.as_str(),
            _ => "",
        });
        self.draw_whose(canvas, studio, 3, "");
        for (n, name) in ["Off", "Low pass", "High pass", "Band pass"]
            .into_iter()
            .enumerate()
        {
            let rect = Rect::new(500 + n as i32 * 192, 84, 184, 58);
            let style = Style::on(usize::from(slot.filter) == n, Style::Plain);
            let label = (name, Face::S22);
            self.push_button(canvas, rect, label, style, Tap::Filter(n as u8));
        }
        canvas.round(PLOT, 8, PANEL);
        let level = |db: f32| {
            let up = (db.clamp(DB_LOW, DB_HIGH) - DB_LOW) / (DB_HIGH - DB_LOW);
            BOTTOM as f32 - up * (BOTTOM - TOP) as f32
        };
        canvas.fill(Rect::new(LEFT, level(0.0) as i32, SPAN, 2), LINE);
        for (hz, name) in [(100.0, "100 Hz"), (1000.0, "1 kHz"), (10_000.0, "10 kHz")] {
            let x = LEFT + (libm::log10f(hz / 20.0) / 3.0 * SPAN as f32) as i32;
            canvas.fill(Rect::new(x, TOP, 2, BOTTOM - TOP), LINE);
            let label = Rect::new(x - 50, BOTTOM + 6, 100, 24);
            canvas.text(label, name, Face::M17, DIM, Align::Center);
        }
        let color = if slot.filter == NO_FILTER {
            DIM
        } else {
            TRACK_COLORS[self.track]
        };
        let middle = f32::from(slot.cutoff.min(100)) / 100.0;
        let row = |x: f32| {
            let away = x / SPAN as f32 - middle;
            level(passes(&slot, libm::expf(away * 6.907_755)))
        };
        draw_curve(canvas, row, color);
    }

    fn chosen_slot(&self, project: &Project) -> Slot {
        project.tracks[self.track].slots[usize::from(self.chosen[self.track])]
    }

    /// The settings of the knobs, each in the column of its knob.
    pub(in crate::ui) fn draw_setting_tiles<'a>(
        &self,
        canvas: &mut Canvas,
        studio: &Studio,
        unit: impl Fn(usize) -> &'a str,
    ) {
        let color = TRACK_COLORS[self.track];
        for (column, setting) in self.settings(studio.project).into_iter().enumerate() {
            if setting == knobs::Setting::Nothing {
                continue;
            }
            let shown = self.show(setting, studio);
            let tile = Tile {
                name: shown.name.as_str(),
                value: shown.value.as_str(),
                unit: unit(column),
                amount: shown.amount,
                colors: (TEXT, color),
            };
            let rect = Rect::new(column as i32 * COLUMN + 4, 4, COLUMN - 8, 150);
            draw_tile(canvas, rect, &tile);
        }
    }

    /// Whose settings these are, right of the tiles, from this column on.
    fn draw_whose(&self, canvas: &mut Canvas, studio: &Studio, column: i32, note: &str) {
        let left = column * COLUMN + 4;
        let panel = Rect::new(left, 4, WIDTH as i32 - 4 - left, 150);
        canvas.round(panel, 8, PANEL);
        let line = |y| Rect::new(left + 16, y, panel.wide - 24, 34);
        let chosen = usize::from(self.chosen[self.track]);
        let title = if studio.project.tracks[self.track].kind == DRUMS {
            text(format_args!(
                "Sound {}: {}",
                chosen + 1,
                self.chosen_name(studio.project)
            ))
        } else {
            text(format_args!("All sounds of the track"))
        };
        let title = fitting(title.as_str(), Face::B26, panel.wide - 24);
        canvas.text(line(16), title, Face::B26, TEXT, Align::Left);
        canvas.text(line(58), note, Face::S19, DIM, Align::Left);
    }
}

/// A curve across the plot: `row` says where it is, from how far it is along.
fn draw_curve(canvas: &mut Canvas, row: impl Fn(f32) -> f32, color: u16) {
    let under = shade(color, PANEL, 28);
    for x in 0..SPAN {
        let here = row(x as f32 + 0.5) as i32 + THICK / 2;
        canvas.fill(Rect::new(LEFT + x, here, 1, BOTTOM - here), under);
    }
    let line = Line {
        left: LEFT,
        wide: SPAN,
        thick: THICK,
        color,
        above: PANEL,
        below: under,
    };
    canvas.curve(&line, &row);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_envelope_goes_up_down_and_away() {
        let slot = Slot {
            attack: 100,
            decay: 400,
            sustain: 40,
            release: 1000,
            ..Slot::EMPTY
        };
        let shape = Envelope::new(&slot);
        assert_eq!(shape.at(0.0), 0.0);
        assert!(shape.at(shape.attack as f32) > 0.99);
        assert!((shape.at(shape.decay as f32) - 0.4).abs() < 0.01);
        assert!((shape.at((shape.release - 1) as f32) - 0.4).abs() < 0.01);
        assert!(shape.at((shape.end - 1) as f32) < 0.01);
        let longest = Slot {
            attack: 10_000,
            decay: 10_000,
            release: 10_000,
            ..slot
        };
        assert!(Envelope::new(&longest).end <= SPAN, "it always fits");
    }

    #[test]
    fn the_filter_curve_is_flat_where_it_lets_through() {
        let filter = |kind, resonance| Slot {
            filter: kind,
            resonance,
            ..Slot::EMPTY
        };
        assert!(passes(&filter(LOW_PASS, 0), 0.01).abs() < 0.1);
        assert!(passes(&filter(LOW_PASS, 0), 10.0) < -35.0);
        assert!(passes(&filter(HIGH_PASS, 0), 100.0).abs() < 0.1);
        assert!(passes(&filter(LOW_PASS, 100), 1.0) > 18.0, "it rings");
        assert_eq!(passes(&filter(NO_FILTER, 100), 1.0), 0.0);
        assert_eq!((hertz(0), hertz(100)), (20, 20_000));
    }
}
