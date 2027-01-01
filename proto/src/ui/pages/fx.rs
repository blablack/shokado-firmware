//! The FX page: two inserts, each with a picture of what it does (#193).

use super::effect_pictures::{self, Picture};
use crate::effects;
use crate::sidechain;
use crate::ui::canvas::*;
use crate::ui::draw::{name_face, Style, COLUMN};
use crate::ui::effect_icons::{draw_icon, has_icon, ICON};
use crate::ui::*;

impl Ui {
    pub(in crate::ui) fn draw_fx(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let project = &*studio.project;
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
