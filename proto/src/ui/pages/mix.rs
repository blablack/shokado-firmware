//! Mixer and FX.

use super::tracks::{meter, shown_level};
use crate::effects;
use crate::engine::{DELAY_METER, MASTER_METER, REVERB_METER};
use crate::modulation::sine;
use crate::ui::canvas::*;
use crate::ui::draw::{Style, COLUMN};
use crate::ui::*;

impl Ui {
    pub(in crate::ui) fn draw_mixer(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let tab = self.shown_tab(studio.project);
        if tab == MASTER_TAB {
            self.draw_sends(canvas, studio);
            return;
        }
        if tab == EQ_TAB {
            self.draw_eq(canvas, studio);
            return;
        }
        for number in 0..TRACKS {
            if tab == 0 {
                self.draw_strip(canvas, studio, number);
            } else {
                self.draw_shares(canvas, studio, number);
            }
        }
        // What the knobs turn.
        let row = match self.shown_row(tab) {
            0 => Rect::new(2, 42, 1276, 260),
            1 => Rect::new(2, 303, 1276, 34),
            2 => Rect::new(2, 40, 1276, 166),
            3 => Rect::new(2, 208, 1276, 119),
            _ => Rect::new(2, 329, 1276, 109),
        };
        canvas.outline(row, 8, WHITE, 2);
    }

    /// The row whose value the knobs turn on this tab of the Mixer: volume or pan of the
    /// tracks, or what they send to the reverb, to the delay, or their fault.
    /// On the EQ tab: low, mid or high of the tracks, or the master's three.
    pub(in crate::ui) fn shown_row(&self, tab: usize) -> u8 {
        match (tab, self.mix_row) {
            (EQ_TAB, row @ 5..=7) => row,
            (EQ_TAB, _) => 5,
            (0, row @ 0..=1) => row,
            (0, _) => 0,
            (_, row @ 2..=4) => row,
            _ => 2,
        }
    }

    /// One track, in the column of its knob and pads.
    fn draw_strip(&mut self, canvas: &mut Canvas, studio: &Studio, number: usize) {
        let track = &studio.project.tracks[number];
        let x = number as i32 * COLUMN + 4;
        let color = TRACK_COLORS[number];
        let column = Rect::new(x, 4, 152, 432);
        canvas.round(column, 8, PANEL);
        self.area(column, Tap::Track(number as u8));
        let chip = Rect::new(x + 8, 10, 136, 28);
        canvas.round(chip, 6, color);
        let name = self.track_name(studio.project, number);
        canvas.text(chip, name.as_str(), Face::S22, INK, Align::Center);
        let volume = f32::from(track.volume) / 200.0;
        meter(canvas, Rect::new(x + 64, 46, 24, 250), volume, color);
        // What is heard of the track, beside what its volume is set to.
        for (left, level) in [114, 126].into_iter().zip(studio.engine.level(number)) {
            let bar = Rect::new(x + left, 46, 8, 250);
            meter(canvas, bar, shown_level(level), color);
        }
        let cap = 46 + 250 - 250 * i32::from(track.volume.min(200)) / 200;
        canvas.round(Rect::new(x + 46, cap - 3, 60, 7), 3, WHITE);
        self.area(Rect::new(x, 44, 152, 256), Tap::MixRow(0));
        let pan = match track.pan {
            0 => text(format_args!("Center")),
            1.. => text(format_args!("R {}", track.pan)),
            _ => text(format_args!("L {}", -i16::from(track.pan))),
        };
        let rect = Rect::new(x + 8, 305, 136, 30);
        canvas.round(rect, 4, SOFT);
        let inner = Rect::new(rect.x + 6, rect.y, rect.wide - 12, rect.high);
        canvas.text(inner, "Pan", Face::M17, DIM, Align::Left);
        canvas.text(inner, pan.as_str(), Face::B18, TEXT, Align::Right);
        self.area(rect, Tap::MixRow(1));
        let mute = Rect::new(x + 8, 342, 136, 46);
        let muted = self.muted >> number & 1 != 0;
        let style = Style::on(muted, Style::Soft);
        let tap = Tap::Mute(number as u8);
        self.push_button(canvas, mute, ("Mute", Face::S22), style, tap);
        let solo = Rect::new(x + 8, 390, 136, 42);
        let soloed = self.soloed >> number & 1 != 0;
        let style = Style::on(soloed, Style::Soft);
        let tap = Tap::Solo(number as u8);
        self.push_button(canvas, solo, ("Solo", Face::S22), style, tap);
    }

    /// What one track sends to the reverb and the delay, and its fault, each drawn as what
    /// it does (#181).
    fn draw_shares(&mut self, canvas: &mut Canvas, studio: &Studio, number: usize) {
        let project = &*studio.project;
        let x = number as i32 * COLUMN + 4;
        let color = TRACK_COLORS[number];
        let column = Rect::new(x, 4, 152, 432);
        canvas.round(column, 8, PANEL);
        self.area(column, Tap::Track(number as u8));
        let chip = Rect::new(x + 8, 10, 136, 28);
        canvas.round(chip, 6, color);
        let name = self.track_name(project, number);
        canvas.text(chip, name.as_str(), Face::S22, INK, Align::Center);
        let rows = [
            ("Reverb", project.sends.reverb[number], 40, 167),
            ("Delay", project.sends.delay[number], 207, 121),
            ("Fault", project.tracks[number].fault, 328, 108),
        ];
        for (n, (label, value, y, high)) in rows.into_iter().enumerate() {
            let at = Rect::new(x + 10, y + 4, 132, 24);
            canvas.text(at, label, Face::S19, DIM, Align::Left);
            let shown = text(format_args!("{value}"));
            canvas.text(at, shown.as_str(), Face::B26, TEXT, Align::Right);
            if n > 0 {
                canvas.fill(Rect::new(x + 8, y, 136, 1), TRACK_BED);
            }
            self.area(Rect::new(x, y, 152, high), Tap::MixRow(n as u8 + 2));
        }
        draw_room(canvas, x + 76, project.sends.reverb[number], color);
        draw_repeats(canvas, x, project.sends.delay[number], color);
        draw_breaking(canvas, (x, number), project.tracks[number].fault, color);
    }

    /// Each track as a channel strip: the knobs of its high, mid and low.
    fn draw_eq(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let project = &*studio.project;
        for number in 0..TRACKS {
            let x = number as i32 * COLUMN + 4;
            let color = TRACK_COLORS[number];
            let column = Rect::new(x, 4, 152, 432);
            canvas.round(column, 8, PANEL);
            self.area(column, Tap::Track(number as u8));
            let chip = Rect::new(x + 8, 10, 136, 28);
            canvas.round(chip, 6, color);
            let name = self.track_name(project, number);
            canvas.text(chip, name.as_str(), Face::S22, INK, Align::Center);
            for (n, (label, band)) in [("High", 2), ("Mid", 1), ("Low", 0)]
                .into_iter()
                .enumerate()
            {
                let rect = Rect::new(x + 8, 46 + n as i32 * 130, 136, 128);
                draw_knob(canvas, rect, label, project.sends.eq[number][band], color);
                self.area(rect, Tap::MixRow(5 + band as u8));
            }
        }
        // What the knobs turn.
        let band = self.shown_row(EQ_TAB);
        let row = Rect::new(2, 44 + i32::from(7 - band) * 130, 1276, 132);
        canvas.outline(row, 8, WHITE, 2);
    }

    /// The two sends and the master, each over the knobs that turn it.
    fn draw_sends(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let project = &*studio.project;
        let returns = project.sends.returns;
        let master = self.extras.master;
        for (x, wide, name, color, level, heard) in [
            (
                4,
                472,
                "Reverb send",
                TRACK_COLORS[5],
                returns[0],
                REVERB_METER,
            ),
            (
                484,
                472,
                "Delay send",
                TRACK_COLORS[4],
                returns[3],
                DELAY_METER,
            ),
            (964, 312, "Master", WHITE, master, MASTER_METER),
        ] {
            canvas.round(Rect::new(x, 4, wide, 432), 8, PANEL);
            let chip = Rect::new(x + 8, 10, wide - 16, 34);
            canvas.round(chip, 6, color);
            canvas.text(chip, name, Face::B26, INK, Align::Center);
            // The master's effects are named above its meters, so those are shorter.
            let top = if heard == MASTER_METER { 108 } else { 60 };
            let high = 420 - top;
            // What the knob is set to, and beside it what is heard, left and right.
            let set = Rect::new(x + wide / 2 - 40, top, 36, high);
            meter(canvas, set, f32::from(level) / 100.0, color);
            // The same handle as on a track's volume, to be dragged.
            let cap = top + high - high * i32::from(level.min(100)) / 100;
            // Centred on the bar, which is 36 wide.
            canvas.round(Rect::new(set.x - 12, cap - 3, 60, 7), 3, WHITE);
            let number = match heard {
                REVERB_METER => 0,
                DELAY_METER => 1,
                _ => 2,
            };
            let finger = Rect::new(set.x - 24, top - 2, 84, high + 4);
            self.area(finger, Tap::Level(number));
            for (side, level) in [12, 32].into_iter().zip(studio.engine.level(heard)) {
                let bar = Rect::new(x + wide / 2 + side, top, 16, high);
                meter(canvas, bar, shown_level(level), color);
            }
        }
        self.draw_master_effects(canvas, studio);
        let style = Style::on(project.sends.loud, Style::Plain);
        let rect = Rect::new(1180, 372, 88, 54);
        self.push_button(canvas, rect, ("Loud", Face::S22), style, Tap::Loud);
        let cloud = project.sends.cloud;
        let rect = Rect::new(328, 372, 140, 54);
        let label = (if cloud { "Cloud" } else { "Room" }, Face::S22);
        self.push_button(canvas, rect, label, Style::Plain, Tap::Cloud);
        if cloud {
            let style = Style::on(project.sends.freeze, Style::Plain);
            let rect = Rect::new(328, 312, 140, 54);
            self.push_button(canvas, rect, ("Freeze", Face::S22), style, Tap::Freeze);
        }
        let style = Style::on(project.sends.ping_pong, Style::Plain);
        let rect = Rect::new(808, 312, 140, 54);
        let label = ("Ping-pong", Face::S22);
        self.push_button(canvas, rect, label, style, Tap::SendPingPong);
        let unit = if returns[4] <= effects::LAST_NOTE {
            "Notes"
        } else {
            "ms"
        };
        let rect = Rect::new(808, 372, 140, 54);
        let label = (unit, Face::S22);
        self.push_button(canvas, rect, label, Style::Plain, Tap::SendUnit);
    }

    /// The names of the master's two effects, which lead to them, and whether the mix was
    /// too loud.
    fn draw_master_effects(&mut self, canvas: &mut Canvas, studio: &Studio) {
        for (n, insert) in studio.project.inserts[TRACKS].iter().enumerate() {
            let name = effects::NAMES[usize::from(insert.kind) % effects::NAMES.len()];
            let line = match (insert.kind, insert.on) {
                (effects::NONE, _) => "no effect",
                _ => name,
            };
            let color = if insert.on { TEXT } else { DIM };
            let at = Rect::new(972, 50 + n as i32 * 26, 296, 24);
            canvas.text(at, line, Face::S22, color, Align::Center);
        }
        self.area(Rect::new(972, 46, 296, 58), Tap::MasterEffects);
        if studio.engine.clipping() {
            let at = Rect::new(1188, 108, 72, 28);
            canvas.round(at, 4, TRACK_COLORS[0]);
            canvas.text(at, "CLIP", Face::B18, INK, Align::Center);
        }
    }
}

/// A knob of the EQ, from -100 to 100, with its value beside it.
fn draw_knob(canvas: &mut Canvas, rect: Rect, label: &str, value: i8, color: u16) {
    const RADIUS: i32 = 34;
    canvas.round(rect, 6, SOFT);
    let inner = Rect::new(rect.x + 8, rect.y + 4, rect.wide - 16, 26);
    canvas.text(inner, label, Face::S19, DIM, Align::Left);
    let shown = text(format_args!("{value}"));
    canvas.text(inner, shown.as_str(), Face::B18, TEXT, Align::Right);
    let (x, y) = (rect.x + rect.wide / 2, rect.y + 82);
    let body = Rect::new(x - RADIUS, y - RADIUS, 2 * RADIUS, 2 * RADIUS);
    canvas.round(body, RADIUS, PANEL);
    // Where this much of the way is, at this far from the middle: 0 is at the top, and the
    // ends are 135 degrees to each side.
    let place = |hundredths: i32, out: i32| {
        let turn = (hundredths as f32 * 0.003_75 + 1.0) % 1.0;
        let across = sine(turn) * out as f32;
        let up = sine((turn + 0.25) % 1.0) * out as f32;
        (x + across as i32, y - up as i32)
    };
    for step in -10..=10 {
        let at = step * 10;
        let (dot_x, dot_y) = place(at, RADIUS + 8);
        let lit =
            at == 0 || at.signum() == i32::from(value).signum() && at.abs() <= value.abs().into();
        canvas.fill(
            Rect::new(dot_x - 2, dot_y - 2, 5, 5),
            if lit { color } else { PANEL },
        );
    }
    for out in (10..RADIUS - 3).step_by(3) {
        let (dot_x, dot_y) = place(value.into(), out);
        canvas.fill(Rect::new(dot_x - 2, dot_y - 2, 5, 5), WHITE);
    }
}

/// The reverb: a room round the sound, with a ring for each fifth of the way up.
fn draw_room(canvas: &mut Canvas, middle: i32, value: u8, color: u16) {
    // The widest ring stays in its column and under the row's name.
    const AT: i32 = 136;
    let value = i32::from(value.min(100));
    for ring in (1..=(value + 19) / 20).rev() {
        let wide = 20 + ring * value * 21 / 100;
        let high = 16 + ring * value * 22 / 100;
        let rect = Rect::new(middle - wide / 2, AT - high / 2, wide, high);
        let faded = shade(color, PANEL, (100 - (ring - 1) * 17) as u32);
        canvas.outline(rect, wide.min(high) / 2, faded, 2);
    }
    canvas.round(Rect::new(middle - 9, AT - 9, 18, 18), 9, color);
}

/// The delay: the hit and its repeats, each as much weaker as less is sent.
fn draw_repeats(canvas: &mut Canvas, x: i32, value: u8, color: u16) {
    const FLOOR: i32 = 318;
    const HIT: i32 = 72;
    // In thousandths of the hit.
    let mut level = 1000;
    for repeat in 0..7 {
        let (high, fill) = if repeat == 0 || level > 80 {
            let faded = shade(color, PANEL, (level / 10).max(25) as u32);
            ((HIT * level / 1000).max(4), faded)
        } else {
            (4, TRACK_BED)
        };
        let bar = Rect::new(x + 14 + repeat * 18, FLOOR - high, 12, high);
        canvas.round(bar, 4, fill);
        level = level * i32::from(value.min(100)) / 100;
    }
}

/// The fault: a line in pieces, which jump further apart the more there is of it.
fn draw_breaking(canvas: &mut Canvas, (x, track): (i32, usize), value: u8, color: u16) {
    // Where each piece jumps to, in tenths of the most.
    const JUMPS: [i32; 8] = [0, -10, 6, 10, -4, -9, 8, -2];
    let value = i32::from(value.min(100));
    let gap = 1 + value / 20;
    for piece in 0..8 {
        let jump = JUMPS[(piece + track) % JUMPS.len()] * value * 28 / 1000;
        let rect = Rect::new(x + 12 + piece as i32 * 16, 392 + jump, 16 - gap, 12);
        canvas.round(rect, 2, color);
    }
}
