//! How much of a sample the waveform of a kit or a sampler shows (#127). Zoomed in, it
//! keeps the point that was last turned in the middle.

use super::*;

/// Each level shows half as much as the one before.
const LEVELS: u8 = 7;
/// No closer than this many moments, about a moment for each column of the waveform.
const FEWEST: u32 = 320;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    Start,
    End,
    LoopStart,
    LoopEnd,
    /// Where fingers on the waveform left it (#182).
    Held,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Zoom {
    level: u8,
    /// The track and sample that were zoomed. Any other is shown whole.
    of: (u8, u16),
    around: Point,
    /// The moment in the middle, if the fingers left it there.
    middle: u32,
}

/// Fingers on the waveform (#182): the moment of the sample under them, and the column it
/// was at when they took hold.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grab {
    moment: u32,
    from: i32,
    /// How far apart two fingers were at the last step of the zoom, or 0 for one.
    apart: i32,
}

/// Fingers closer than this count as this far apart.
const NEAREST: i32 = 60;
/// One finger takes hold of the waveform once it moved this far.
const SLACK: i32 = 12;

impl Zoom {
    pub(super) const NONE: Self = Self {
        level: 0,
        of: (0, 0),
        around: Point::Start,
        middle: 0,
    };
}

/// A part of a sample: its first moment and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct View {
    pub from: u32,
    pub len: u32,
}

impl Ui {
    fn zoom_key(&self, project: &Project) -> (u8, u16) {
        let chosen = usize::from(self.chosen[self.track]);
        let sample = project.tracks[self.track].slots[chosen].sample;
        (self.track as u8, sample)
    }

    /// Only the waveforms of a kit and a sampler can be zoomed.
    pub(super) fn zoom_level(&self, project: &Project) -> u8 {
        let kind = project.tracks[self.track].kind;
        if (kind == DRUMS || kind == SAMPLER) && self.zoom.of == self.zoom_key(project) {
            self.zoom.level
        } else {
            0
        }
    }

    /// The part of the chosen sound's sample that the waveform shows.
    pub(super) fn view_of(&self, studio: &Studio) -> View {
        let frames = self.sample_info(studio).map_or(0, |info| info.frames);
        let level = self.zoom_level(studio.project);
        let len = (frames >> level).max(FEWEST.min(frames));
        let chosen = usize::from(self.chosen[self.track]);
        let slot = studio.project.tracks[self.track].slots[chosen];
        let end = if slot.end > 0 { slot.end } else { frames };
        let looped = slot.loop_to > slot.loop_from;
        let middle = match self.zoom.around {
            Point::Start => slot.start,
            Point::End => end,
            Point::LoopStart if looped => slot.loop_from,
            Point::LoopEnd if looped => slot.loop_to,
            Point::LoopStart => slot.start,
            Point::LoopEnd => end,
            Point::Held => self.zoom.middle,
        };
        View {
            from: middle.saturating_sub(len / 2).min(frames - len),
            len,
        }
    }

    /// One step closer, or further away.
    pub(super) fn zoom_by(&mut self, closer: bool, studio: &Studio) {
        let frames = self.sample_info(studio).map_or(0, |info| info.frames);
        let level = self.zoom_level(studio.project);
        let level = if !closer {
            level.saturating_sub(1)
        } else if level < LEVELS && frames >> level > FEWEST {
            level + 1
        } else {
            level
        };
        self.zoom.level = level;
        self.zoom.of = self.zoom_key(studio.project);
    }

    /// A point of the sound is being turned: the waveform stays there.
    pub(super) fn zoom_around(&mut self, point: Point) {
        self.zoom.around = point;
    }

    /// Whether something lies over the page.
    pub(super) fn covered(&self) -> bool {
        self.menu_open
            || self.question.is_some()
            || self.naming.is_some()
            || self.asking.is_some()
            || self.missing.is_some()
    }

    /// Whether a finger here is on the waveform, with nothing lying over it.
    fn on_waveform(&self, (x, y): (i32, i32), project: &Project) -> bool {
        let track = &project.tracks[self.track];
        let rows = match track.kind {
            DRUMS => 52..268,
            SAMPLER => 56..396,
            _ => return false,
        };
        let sample = track.slots[usize::from(self.chosen[self.track])].sample;
        self.page == Page::Inst
            && self.shown_tab(project) == 0
            && !self.covered()
            && sample != 0
            && (0..WIDTH as i32).contains(&x)
            && rows.contains(&y)
    }

    /// Leave the waveform so that this moment is under this column.
    fn hold_at(&mut self, moment: u32, x: i32, studio: &Studio) {
        let (left, span) = if studio.project.tracks[self.track].kind == DRUMS {
            (20, 1240)
        } else {
            (16, 1248)
        };
        let len = self.view_of(studio).len;
        let before = (x - left).clamp(0, span) as u64 * u64::from(len) / span as u64;
        let from = moment.saturating_sub(before as u32);
        self.zoom.around = Point::Held;
        self.zoom.middle = from + len / 2;
        self.zoom.of = self.zoom_key(studio.project);
    }

    /// Keep what is shown where it is, when a tap would move it.
    pub(super) fn hold_view(&mut self, studio: &Studio) {
        if self.zoom_level(studio.project) > 0 {
            let view = self.view_of(studio);
            self.zoom.around = Point::Held;
            self.zoom.middle = view.from + view.len / 2;
        }
    }

    /// One finger landed: on a zoomed waveform it may move along the sample.
    pub(super) fn grab_waveform(&mut self, at: (i32, i32), studio: &Studio) {
        let zoomed = self.zoom_level(studio.project) > 0;
        self.grab = (zoomed && self.on_waveform(at, studio.project)).then(|| Grab {
            moment: self.moment_at(at.0, studio),
            from: at.0,
            apart: 0,
        });
    }

    /// The finger moved along the waveform: what it holds goes with it.
    pub(super) fn drag_waveform(&mut self, x: i32, studio: &Studio) {
        let Some(grab) = self.grab.filter(|grab| grab.apart == 0) else {
            return;
        };
        if (x - grab.from).abs() > SLACK {
            // From here on it follows however little it moves.
            self.grab = Some(Grab {
                from: -(WIDTH as i32),
                ..grab
            });
            self.hold_at(grab.moment, x, studio);
        }
    }

    /// Two fingers on the screen, or not any more. Spread on the waveform or on Seq they
    /// zoom in, pinched they zoom out, and what is between them stays there.
    pub fn pinch(&mut self, fingers: Option<[(i32, i32); 2]>, studio: &mut Studio) {
        if let (Some(fingers), Page::Seq) = (fingers, self.page) {
            self.navigate_roll(fingers, studio);
            return;
        }
        let Some([one, other]) = fingers else {
            self.end_navigating();
            // The finger that stays doesn't take hold again.
            self.grab = self.grab.filter(|grab| grab.apart == 0);
            return;
        };
        let on = |finger| self.on_waveform(finger, studio.project);
        let middle = (one.0 + other.0) / 2;
        let apart = (one.0 - other.0)
            .abs()
            .max((one.1 - other.1).abs())
            .max(NEAREST);
        let held = self.grab.filter(|grab| grab.apart > 0);
        let Some(mut grab) = held else {
            self.grab = (on(one) && on(other)).then(|| Grab {
                moment: self.moment_at(middle, studio),
                from: middle,
                apart,
            });
            return;
        };
        // Each step shows half or twice as much, after half as far apart again.
        let closer = apart * 2 >= grab.apart * 3;
        if closer || apart * 3 <= grab.apart * 2 {
            self.zoom_by(closer, studio);
            grab.apart = apart;
            self.grab = Some(grab);
        }
        self.hold_at(grab.moment, middle, studio);
    }
}
