//! The list that a track's, or the master's, effect during a fill is chosen from (#189).

use super::canvas::*;
use super::draw::BOTTOM;
use super::*;
use crate::fill;

impl Ui {
    /// The master's on the Mixer's Master tab, else the chosen track's.
    fn fill_place(&self) -> usize {
        if self.page == Page::Mixer {
            TRACKS
        } else {
            self.track
        }
    }

    /// Four to a row, and Cancel after them. The one that is set is in white. The master has
    /// no echo throw, as it comes after the delay.
    pub(super) fn draw_fill_question(&mut self, canvas: &mut Canvas, project: &Project) {
        // Nothing behind the question can be tapped.
        self.area_count = 0;
        canvas.dim(Rect::new(0, 0, WIDTH as i32, BOTTOM));
        canvas.round(Rect::new(240, 60, 800, 360), 12, POPUP);
        let place = self.fill_place();
        let title = if place == TRACKS {
            text(format_args!("Master, during a fill"))
        } else {
            text(format_args!("Track {}, during a fill", place + 1))
        };
        let at = Rect::new(268, 76, 744, 44);
        canvas.text(at, title.as_str(), Face::B31, TEXT, Align::Left);
        let at = Rect::new(268, 332, 744, 60);
        let line = "Fill is in the menu of Seq and Launch, and on before a scene changes.";
        canvas.text(at, line, Face::S19, DIM, Align::Left);
        let count = fill::NAMES.len() - usize::from(place == TRACKS);
        for n in 0..=count {
            let (label, tap) = match fill::NAMES[..count].get(n) {
                Some(&name) => (name, Tap::Choose(n as u8)),
                None => ("Cancel", Tap::Dismiss),
            };
            let (column, row) = ((n % 4) as i32, (n / 4) as i32);
            let rect = Rect::new(268 + column * 188, 140 + row * 92, 180, 80);
            let set = n < count && n == usize::from(project.sends.fill[place]);
            let (face, ink) = if set { (WHITE, INK) } else { (BUTTON, TEXT) };
            canvas.round(rect, 8, face);
            canvas.text(rect.inside(2), label, Face::S22, ink, Align::Center);
            self.area(rect, tap);
        }
    }

    pub(super) fn choose_fill(&mut self, choice: u8, project: &mut Project) {
        project.sends.fill[self.fill_place()] = choice.min(fill::ECHO);
    }
}
