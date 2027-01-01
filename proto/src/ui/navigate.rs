//! Two fingers on Seq (#192): moved together they scroll the piano roll, and spread or
//! pinched they zoom it. What is between them stays there. In the automation view they do
//! this in time only.

use super::roll::{View, HIGH, ROW_COUNTS, SPANS, TOP};
use super::*;
use crate::modulation::POINTS;
use crate::ui::pages::lane::VELOCITY_ROW;

/// The second finger has to move this far before the two mean this, so that one resting on
/// the screen leaves the first to its note.
const MOVED: i32 = 20;
/// Along one direction, fingers closer than this count as this far apart.
const NEAREST: i32 = 80;

/// Two fingers on the roll.
#[derive(Debug, Clone, Copy)]
struct Two {
    /// Where the second one landed.
    second: (i32, i32),
    anchor: Option<Anchor>,
}

/// What the two hold since they started to move.
#[derive(Debug, Clone, Copy)]
struct Anchor {
    /// The moment and the key between them.
    tick: i32,
    key: i32,
    /// How far apart they were at the last step of each zoom, across and down.
    apart: (i32, i32),
}

/// What a lane view's values were before a finger drew, as long as the longest lane and
/// the most notes.
const KEPT: usize = if POINTS > NOTES { POINTS } else { NOTES };

#[derive(Debug, Clone, Copy)]
pub(super) struct Navigate {
    two: Option<Two>,
    before: [u8; KEPT],
}

impl Navigate {
    pub(super) const NONE: Self = Self {
        two: None,
        before: [0; KEPT],
    };
}

/// One step closer (1), further (-1) or neither, as far apart as the fingers are now.
fn step(apart: i32, before: i32) -> i32 {
    if apart * 2 >= before * 3 {
        1
    } else if apart * 3 <= before * 2 {
        -1
    } else {
        0
    }
}

fn apart((one, other): ((i32, i32), (i32, i32))) -> (i32, i32) {
    let across = (one.0 - other.0).abs().max(NEAREST);
    (across, (one.1 - other.1).abs().max(NEAREST))
}

impl Ui {
    /// The two fingers are gone, or one of them.
    pub(super) fn end_navigating(&mut self) {
        self.navigate.two = None;
    }

    /// Two fingers on Seq, each where it is now.
    pub(super) fn navigate_roll(&mut self, [one, other]: [(i32, i32); 2], studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let view = self.roll_view(studio.project, number);
        let two = match self.navigate.two {
            Some(two) => two,
            None => {
                let on_roll = |(x, y): (i32, i32)| {
                    (view.left..WIDTH as i32).contains(&x) && (TOP..TOP + HIGH).contains(&y)
                };
                if self.covered() || !on_roll(one) || !on_roll(other) {
                    return;
                }
                Two {
                    second: other,
                    anchor: None,
                }
            }
        };
        self.navigate.two = Some(two);
        let middle = ((one.0 + other.0) / 2, (one.1 + other.1) / 2);
        let Some(mut anchor) = two.anchor else {
            let moved = (other.0 - two.second.0)
                .abs()
                .max((other.1 - two.second.1).abs());
            if moved > MOVED {
                self.take_back_first(studio);
                let view = self.roll_view(studio.project, number);
                let anchor = Anchor {
                    tick: view.tick(middle.0) as i32,
                    key: view.key(middle.1).into(),
                    apart: apart((one, other)),
                };
                self.navigate.two = Some(Two {
                    anchor: Some(anchor),
                    ..two
                });
            }
            return;
        };
        let now = apart((one, other));
        let rows = self.lane_row == 0;
        self.zoom_roll(&mut anchor, now, &view, rows);
        self.navigate.two = Some(Two {
            anchor: Some(anchor),
            ..two
        });
        self.place_under(anchor, middle, studio.project, number, rows);
    }

    /// Show half or twice as much time, and fewer or more rows, as the fingers spread.
    fn zoom_roll(&mut self, anchor: &mut Anchor, now: (i32, i32), view: &View, rows: bool) {
        let across = step(now.0, anchor.apart.0);
        if across != 0 {
            let span = SPANS.iter().position(|span| span.1 == view.span);
            let span = span.unwrap_or(1) as i32 - across;
            self.roll[self.track].span = Some(span.clamp(0, SPANS.len() as i32 - 1) as u8);
            anchor.apart.0 = now.0;
        }
        let down = step(now.1, anchor.apart.1);
        if down != 0 && rows {
            let count = i32::from(self.roll[self.track].rows) - down;
            let most = ROW_COUNTS.len() as i32 - 1;
            self.roll[self.track].rows = count.clamp(0, most) as u8;
            anchor.apart.1 = now.1;
        }
    }

    /// Scroll so that what the fingers hold is between them.
    fn place_under(
        &mut self,
        anchor: Anchor,
        (x, y): (i32, i32),
        project: &Project,
        number: usize,
        rows: bool,
    ) {
        let view = self.roll_view(project, number);
        let along = (x - view.left).clamp(0, view.wide());
        let before = along * view.span as i32 / view.wide();
        self.scroll_to(project, number, anchor.tick - before);
        if rows {
            let row = ((y - TOP) / view.row_high()).clamp(0, view.rows - 1);
            let low = anchor.key - (view.rows - 1 - row);
            self.set_lowest(project, low);
        }
    }

    /// The first finger meant to be one of two: undo what it had begun.
    fn take_back_first(&mut self, studio: &mut Studio) {
        self.take_back_press(studio.project);
        let Some((lane, drawn)) = self.pencil.take() else {
            return;
        };
        if self.page != Page::Seq || drawn.is_none() {
            return;
        }
        let number = studio.engine.pattern(self.track);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        let before = &self.navigate.before;
        if lane == VELOCITY_ROW {
            let count = usize::from(pattern.count).min(NOTES);
            for (note, &velocity) in pattern.notes[..count].iter_mut().zip(before) {
                note.velocity = velocity;
            }
        } else {
            for (value, &was) in pattern.lanes[lane].iter_mut().zip(before) {
                *value = was as i8;
            }
        }
    }

    /// Keep what a finger is about to draw over in Seq's lane view.
    pub(super) fn keep_lane(&mut self, lane: usize, studio: &Studio) {
        if self.page != Page::Seq {
            return;
        }
        let number = studio.engine.pattern(self.track);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        let before = &mut self.navigate.before;
        if lane == VELOCITY_ROW {
            for (kept, note) in before.iter_mut().zip(pattern.notes()) {
                *kept = note.velocity;
            }
        } else {
            for (kept, &value) in before.iter_mut().zip(&pattern.lanes[lane]) {
                *kept = value as u8;
            }
        }
    }
}
