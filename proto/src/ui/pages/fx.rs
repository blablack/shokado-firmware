//! The FX page: two inserts, each with a picture of what it does (#193).

use super::effect_pictures::{self, Picture};
use crate::effects;
use crate::project::{DELAY_TYPES, REVERB_TYPES, TAPE_DELAY};
use crate::sidechain;
use crate::ui::canvas::*;
use crate::ui::draw::{name_face, Style, COLUMN};
use crate::ui::effect_icons::{draw_icon, has_icon, ICON};
use crate::ui::knobs::show_return;
use crate::ui::*;

impl Ui {
    pub(in crate::ui) fn draw_fx(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let project = &*studio.project;
        if self.shown_tab(project) == FX_SENDS_TAB {
            self.draw_send_cards(canvas, project);
            return;
        }
        let slot = self.effect_slot();
        for (n, insert) in project.inserts[slot].into_iter().enumerate() {
            let moving = studio.engine.insert_now(slot, n);
            self.draw_insert(canvas, project, (insert, moving), n);
        }
        // The master's effects are of no track, so there is none to choose (#177).
        if slot == TRACKS {
            return;
        }
        for (number, color) in TRACK_COLORS.into_iter().enumerate() {
            let rect = Rect::new(number as i32 * COLUMN + 4, 340, 152, 92);
            let name = self.track_name(project, number);
            let style = if slot == number {
                Style::Chosen(color)
            } else {
                Style::Panel
            };
            let tap = Tap::Track(number as u8);
            self.push_button(canvas, rect, (name.as_str(), Face::B26), style, tap);
            if slot != number {
                let line = Rect::new(rect.x + 12, 344, 128, 5);
                canvas.fill(line, color);
            }
        }
    }

    /// The reverb's and the delay's card: the type, its settings in the order of the knobs,
    /// and its switches.
    fn draw_send_cards(&mut self, canvas: &mut Canvas, project: &Project) {
        let sends = &project.sends;
        let value = |n: usize| show_return(sends, n).1;
        let percent = |value: u8| text(format_args!("{value} %"));
        let tape = sends.delay_type == TAPE_DELAY;
        let reverb = [
            Some(("Size", value(1))),
            Some(("Tone", value(2))),
            sends.cloud.then(|| ("Shimmer", percent(sends.shimmer))),
            None,
        ];
        let delay = [
            Some(("Time", value(4))),
            Some(("Feedback", value(5))),
            tape.then(|| ("Flutter", percent(sends.flutter))),
            tape.then(|| ("Tone", percent(sends.delay_tone))),
        ];
        let reverb_type = REVERB_TYPES[usize::from(sends.cloud)];
        let delay_type = DELAY_TYPES[usize::from(sends.delay_type) % DELAY_TYPES.len()];
        for (x, title, kind, color, settings) in [
            (4, "Reverb send", reverb_type, TRACK_COLORS[5], reverb),
            (644, "Delay send", delay_type, TRACK_COLORS[4], delay),
        ] {
            canvas.round(Rect::new(x, 4, 632, 432), 8, PANEL);
            let at = Rect::new(x + 20, 16, 200, 28);
            canvas.text(at, title, Face::S22, DIM, Align::Left);
            let at = Rect::new(x, 66, 632, 70);
            canvas.text(at, kind, Face::B41, color, Align::Center);
            for (n, setting) in settings.into_iter().enumerate() {
                let rect = Rect::new(x + 20 + n as i32 * 150, 170, 142, 120);
                canvas.round(rect, 8, SOFT);
                if let Some((name, value)) = setting {
                    let at = Rect::new(rect.x, 186, 142, 28);
                    canvas.text(at, name, Face::S19, DIM, Align::Center);
                    let at = Rect::new(rect.x, 220, 142, 56);
                    canvas.text(at, value.as_str(), Face::B41, TEXT, Align::Center);
                }
            }
        }
        let change = ("Change effect", Face::S22);
        let rect = Rect::new(24, 364, 290, 56);
        self.push_button(
            canvas,
            rect,
            change,
            Style::Plain,
            Tap::Send(SendTap::ReverbType),
        );
        if sends.cloud {
            let rect = Rect::new(326, 364, 290, 56);
            let style = Style::on(sends.freeze, Style::Plain);
            self.push_button(
                canvas,
                rect,
                ("Freeze", Face::S22),
                style,
                Tap::Send(SendTap::Freeze),
            );
        }
        let rect = Rect::new(664, 364, 189, 56);
        self.push_button(
            canvas,
            rect,
            change,
            Style::Plain,
            Tap::Send(SendTap::DelayType),
        );
        let rect = Rect::new(865, 364, 189, 56);
        let style = Style::on(sends.ping_pong, Style::Plain);
        let label = ("Ping-pong", Face::S22);
        self.push_button(canvas, rect, label, style, Tap::Send(SendTap::PingPong));
        let unit = if sends.returns[4] <= effects::LAST_NOTE {
            "Notes"
        } else {
            "ms"
        };
        let rect = Rect::new(1066, 364, 189, 56);
        let label = (unit, Face::S22);
        self.push_button(canvas, rect, label, Style::Plain, Tap::Send(SendTap::Unit));
    }

    /// What a compressor listens to, and for a kit which of its sounds.
    fn draw_key(&mut self, canvas: &mut Canvas, project: &Project, key: u8, n: usize) {
        let x = 4 + n as i32 * 640;
        let heard = sidechain::heard(key);
        let track = heard.map_or_else(
            || text(format_args!("Key: off")),
            |(track, _)| text(format_args!("Key: track {}", track + 1)),
        );
        let button = Rect::new(x + 322, 86, 290, 52);
        let style = Style::on(heard.is_some(), Style::Plain);
        let label = (track.as_str(), Face::S22);
        self.push_button(canvas, button, label, style, Tap::SideTrack(n as u8));
        let Some((track, pad)) = heard.filter(|(track, _)| project.tracks[*track].kind == DRUMS)
        else {
            return;
        };
        let sound = pad.map_or_else(
            || text(format_args!("All of track {}", track + 1)),
            |pad| text(format_args!("Only pad {}", pad + 1)),
        );
        let button = Rect::new(x + 322, 150, 290, 52);
        let label = (sound.as_str(), Face::S22);
        self.push_button(canvas, button, label, Style::Plain, Tap::SideSound(n as u8));
    }

    fn draw_insert(
        &mut self,
        canvas: &mut Canvas,
        project: &Project,
        (insert, moving): (Insert, effects::Moving),
        n: usize,
    ) {
        let x = 4 + n as i32 * 640;
        let card = Rect::new(x, 4, 632, 300);
        canvas.round(card, 8, PANEL);
        if n == self.insert {
            canvas.outline(card, 8, WHITE, 4);
        }
        self.area(card, Tap::Insert(n as u8));
        let title = text(format_args!("Insert {}", n + 1));
        let at = Rect::new(x + 20, 16, 200, 28);
        canvas.text(at, title.as_str(), Face::S22, DIM, Align::Left);
        let name = effects::NAMES[usize::from(insert.kind) % effects::NAMES.len()];
        if !effects::sounds(insert.kind) {
            let at = Rect::new(x, 90, 632, 70);
            canvas.text(at, name, name_face(insert.kind), TEXT, Align::Center);
            if insert.kind != effects::NONE {
                let at = Rect::new(x, 172, 632, 40);
                let note = "Makes no sound yet";
                canvas.text(at, note, Face::S22, DIM, Align::Center);
            }
        } else {
            let mut at = Rect::new(x, 8, 632, 50);
            if has_icon(insert.kind) {
                // The icon and the name, centred as one.
                const GAP: i32 = 14;
                let wide = width(name, Face::B41);
                let left = x + (632 - ICON - GAP - wide) / 2;
                let top = at.y + (at.high - ICON) / 2;
                draw_icon(canvas, (left, top), insert.kind, TEXT);
                at = Rect::new(left + ICON + GAP, at.y, wide, at.high);
            }
            canvas.text(at, name, Face::B41, TEXT, Align::Center);
            let slot = self.effect_slot();
            let color = match TRACK_COLORS.get(slot) {
                _ if !insert.on => DIM,
                Some(&color) => color,
                None => TEXT,
            };
            let picture = Picture {
                insert,
                moving,
                tempo: project.tempo,
                color,
            };
            effect_pictures::draw(canvas, Rect::new(x + 20, 64, 592, 156), &picture);
        }
        if insert.kind == effects::DELAY {
            let button = Rect::new(x + 462, 10, 150, 46);
            let style = Style::on(insert.ping_pong, Style::Plain);
            let label = ("Ping-pong", Face::S22);
            self.push_button(canvas, button, label, style, Tap::PingPong(n as u8));
        } else if insert.kind == effects::COMPRESSOR {
            self.draw_key(canvas, project, insert.key, n);
        }
        let change = Rect::new(x + 20, 228, 290, 56);
        let tap = Tap::ChangeEffect(n as u8);
        let label = ("Change effect", Face::S22);
        self.push_button(canvas, change, label, Style::Plain, tap);
        let toggle = Rect::new(x + 322, 228, 290, 56);
        let label = if insert.on { "On" } else { "Off" };
        let style = Style::on(insert.on, Style::Plain);
        let tap = Tap::ToggleEffect(n as u8);
        self.push_button(canvas, toggle, (label, Face::S22), style, tap);
    }
}
