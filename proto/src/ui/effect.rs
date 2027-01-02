//! The list that an insert's effect is chosen from (#179).

use super::canvas::*;
use super::draw::BOTTOM;
use super::*;
use crate::effects;
use crate::project::{DELAY_TYPES, REVERB_TYPES, TAPE_DELAY};

impl Ui {
    /// The effects, four to a row, and Cancel after them. The one that is there is in white,
    /// and those that there is no time for (#48) are dim.
    pub(super) fn draw_effect_question(&mut self, canvas: &mut Canvas, project: &Project) {
        // Nothing behind the question can be tapped.
        self.area_count = 0;
        canvas.dim(Rect::new(0, 0, WIDTH as i32, BOTTOM));
        canvas.round(Rect::new(240, 60, 800, 360), 12, POPUP);
        let slot = self.effect_slot();
        let title = if slot == TRACKS {
            text(format_args!("Master, insert {}", self.insert + 1))
        } else {
            text(format_args!(
                "Track {}, insert {}",
                slot + 1,
                self.insert + 1
            ))
        };
        let at = Rect::new(268, 76, 744, 44);
        canvas.text(at, title.as_str(), Face::B31, TEXT, Align::Left);
        let now = project.inserts[slot][self.insert].kind;
        for n in 0..=effects::OFFERED.len() {
            let kind = effects::OFFERED.get(n).copied();
            let (label, tap) = match kind {
                Some(kind) => (effects::NAMES[usize::from(kind)], Tap::Choose(n as u8)),
                None => ("Cancel", Tap::Dismiss),
            };
            let (column, row) = ((n % 4) as i32, (n / 4) as i32);
            let rect = Rect::new(268 + column * 188, 140 + row * 92, 180, 80);
            let (fill, ink) = match kind {
                Some(kind) if kind == now => (WHITE, INK),
                Some(kind) => {
                    let new = effects::chosen(kind);
                    let fits = effects::fits(&project.inserts, (slot, self.insert), new);
                    (BUTTON, if fits { TEXT } else { FAINT })
                }
                None => (BUTTON, TEXT),
            };
            canvas.round(rect, 8, fill);
            canvas.text(rect.inside(2), label, Face::S22, ink, Align::Center);
            self.area(rect, tap);
        }
    }

    /// The types of the reverb or the delay send. The one that is there is in white.
    pub(super) fn draw_send_question(
        &mut self,
        canvas: &mut Canvas,
        project: &Project,
        delay: bool,
    ) {
        let sends = &project.sends;
        let (title, names, now) = if delay {
            ("Delay send", DELAY_TYPES, usize::from(sends.delay_type))
        } else {
            ("Reverb send", REVERB_TYPES, usize::from(sends.cloud))
        };
        let choices = [
            (names[0], Tap::Choose(0)),
            (names[1], Tap::Choose(1)),
            ("Cancel", Tap::Dismiss),
        ];
        let now = Some(now);
        self.draw_choices(canvas, title, "Pick an effect.", &choices, now);
    }

    pub(super) fn choose_send(&mut self, question: Question, choice: u8, project: &mut Project) {
        let sends = &mut project.sends;
        if question == Question::DelayType {
            sends.delay_type = choice.min(TAPE_DELAY);
        } else if sends.cloud != (choice == 1) {
            // Nothing is held over into another type.
            (sends.cloud, sends.freeze) = (choice == 1, false);
        }
    }

    /// Put the effect of this place in the list into the chosen insert. The one that is
    /// there stays as it is, with its knobs.
    pub(super) fn choose_effect(&mut self, choice: u8, project: &mut Project) {
        let Some(&kind) = effects::OFFERED.get(usize::from(choice)) else {
            return;
        };
        if project.inserts[self.effect_slot()][self.insert].kind != kind {
            self.put_insert(effects::chosen(kind), project);
        }
    }
}
