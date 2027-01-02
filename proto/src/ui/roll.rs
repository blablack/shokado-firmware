//! The piano roll of the Seq page: what it shows of the pattern, and what fingers and
//! knobs do there. A kit's rows are its sounds. `pages/seq.rs` draws it.

use super::knobs::turned;
use super::*;
use crate::ui::pages::lane::LANE_LEFT;
use crate::when;

/// Where the rows start, under the ruler.
pub(super) const TOP: i32 = 28;
/// The room for the rows.
pub(super) const HIGH: i32 = 406;
/// What notes snap to, and how long a new one is.
pub(super) const GRIDS: [(&str, u32); 4] = [
    ("1/4", BEAT),
    ("1/8", BEAT / 2),
    ("1/16", STEP),
    ("1/32", STEP / 2),
];
/// How much time is on the screen.
pub(super) const SPANS: [(&str, u32); 6] = [
    ("1/2 bar", BAR / 2),
    ("1 bar", BAR),
    ("2 bars", 2 * BAR),
    ("4 bars", 4 * BAR),
    ("8 bars", 8 * BAR),
    ("16 bars", 16 * BAR),
];
/// How many rows are on the screen.
pub(super) const ROW_COUNTS: [u8; 4] = [8, 10, 12, 14];
/// Width of the end marker in the ruler, and how far from it a finger still gets it.
pub(super) const MARKER: i32 = 32;
const MARKER_REACH: i32 = 40;
/// A finger that moved less than this is still a tap.
const SLOP: i32 = 10;
/// A second tap on a note within this time takes it away.
const DOUBLE_MS: u32 = 400;

/// What one track's roll is set to.
#[derive(Debug, Clone, Copy)]
pub(super) struct Roll {
    /// The tick at the left edge.
    scroll: u16,
    /// The lowest note shown, once something has set it.
    low: Option<u8>,
    /// Number in [`SPANS`], once set.
    pub span: Option<u8>,
    /// Number in [`ROW_COUNTS`].
    pub rows: u8,
}

impl Roll {
    pub(super) const NEW: Self = Self {
        scroll: 0,
        low: None,
        span: None,
        rows: 3,
    };
}

/// Where everything of the roll is on the screen.
#[derive(Debug, Clone, Copy)]
pub(super) struct View {
    /// Where time starts, right of the names.
    pub left: i32,
    pub rows: i32,
    pub low: u8,
    pub scroll: u32,
    /// Ticks from the left edge to the right one.
    pub span: u32,
}

impl View {
    pub(super) fn wide(&self) -> i32 {
        WIDTH as i32 - self.left
    }

    pub(super) fn row_high(&self) -> i32 {
        HIGH / self.rows
    }

    pub(super) fn x(&self, tick: u32) -> i32 {
        self.left + (tick as i32 - self.scroll as i32) * self.wide() / self.span as i32
    }

    pub(super) fn tick(&self, x: i32) -> u32 {
        let tick = self.scroll as i32 + (x - self.left) * self.span as i32 / self.wide();
        tick.max(0) as u32
    }

    /// The top of this note's row, if it is shown.
    pub(super) fn y(&self, key: u8) -> Option<i32> {
        let row = i32::from(self.low) + self.rows - 1 - i32::from(key);
        (0..self.rows)
            .contains(&row)
            .then(|| TOP + row * self.row_high())
    }

    pub(super) fn key(&self, y: i32) -> u8 {
        let row = ((y - TOP) / self.row_high()).clamp(0, self.rows - 1);
        (i32::from(self.low) + self.rows - 1 - row).clamp(0, 127) as u8
    }
}

/// What a finger on the roll is holding.
#[derive(Debug, Clone, Copy)]
enum Grip {
    /// A note, as it was when the finger came: moved, or made longer at its right end.
    Note {
        start: u16,
        key: u8,
        length: u16,
        end: bool,
        /// The second tap on it: letting go without moving takes it away.
        again: bool,
    },
    /// Empty space: a tap adds a note, moving scrolls.
    Empty { tick: u32, key: u8 },
    /// With Select on: a tap chooses the note under it or lets it go, moving draws a box.
    Choose { place: Option<usize> },
    /// The ruler, away from the marker: moving scrolls.
    Ruler,
    /// The marker of the pattern's end.
    End,
}

/// A finger on the roll.
#[derive(Debug, Clone, Copy)]
pub(super) struct Press {
    grip: Grip,
    pub at: (i32, i32),
    /// The view as the finger found it.
    view: View,
    track: usize,
    pattern: usize,
    moved: bool,
    /// Where the finger is now.
    pub to: (i32, i32),
    /// A knob was turned meanwhile, so letting go is no tap.
    pub turned: bool,
    /// The selected note and the pattern's steps, before the finger came.
    selected: Option<(u16, u8)>,
    steps: u16,
}

impl Press {
    /// Whether it draws a box around notes.
    pub(super) fn drags_the_end(&self) -> bool {
        matches!(self.grip, Grip::End)
    }

    pub(super) fn is_box(&self) -> bool {
        self.moved && matches!(self.grip, Grip::Choose { .. })
    }
}

/// The kit's last row has to stay on the screen.
fn lowest_rows(kind: u8, rows: i32) -> (i32, i32) {
    if pads(kind) > 0 {
        let first = i32::from(FIRST_PAD);
        (first, first + pads(kind) as i32 - rows)
    } else {
        (0, 128 - rows)
    }
}

/// The furthest the roll scrolls: the pattern's end in the middle.
fn most_scroll(ticks: u32, span: u32) -> u32 {
    ticks.saturating_sub(span / 2)
}

/// The nearest whole number of grid steps.
fn snap(ticks: i32, grid: u32) -> i32 {
    let grid = grid as i32;
    (ticks + grid / 2).div_euclid(grid) * grid
}

impl Ui {
    pub(super) fn grid_ticks(&self) -> u32 {
        GRIDS[usize::from(self.grid) % GRIDS.len()].1
    }

    /// The roll of the chosen track, showing this pattern.
    pub(super) fn roll_view(&self, project: &Project, pattern: usize) -> View {
        let track = &project.tracks[self.track];
        let pattern = &track.patterns[pattern];
        let drums = pads(track.kind) > 0;
        let roll = self.roll[self.track];
        let rows = i32::from(ROW_COUNTS[usize::from(roll.rows) % ROW_COUNTS.len()]);
        let span = roll.span.unwrap_or(if drums { 1 } else { 2 });
        let span = SPANS[usize::from(span) % SPANS.len()].1;
        // Not set yet: where the pattern's notes are.
        let found = pattern.notes().iter().map(|note| note.key).min();
        let found = if drums {
            FIRST_PAD
        } else {
            found.unwrap_or(48)
        };
        let (from, to) = lowest_rows(track.kind, rows);
        let low = i32::from(roll.low.unwrap_or(found)).clamp(from, to) as u8;
        let mut scroll = u32::from(roll.scroll);
        if scroll >= pattern.ticks() {
            scroll = most_scroll(pattern.ticks(), span);
        }
        let names = if drums { 150 } else { 96 };
        View {
            left: if self.on_lanes() { LANE_LEFT } else { names },
            rows,
            low,
            scroll,
            span,
        }
    }

    /// The selected note, if this pattern has it.
    pub(super) fn selected(&self, pattern: &Pattern) -> Option<Note> {
        let (start, key) = self.note?;
        let found = pattern.notes().iter();
        found
            .copied()
            .find(|note| note.start == start && note.key == key)
    }

    fn change_selected(&mut self, pattern: &mut Pattern, change: impl FnOnce(&mut Note)) {
        let Some((start, key)) = self.note else {
            return;
        };
        let count = usize::from(pattern.count).min(NOTES);
        let found = pattern.notes[..count]
            .iter_mut()
            .find(|note| note.start == start && note.key == key);
        if let Some(note) = found {
            change(note);
            self.note = Some((note.start, note.key));
        }
    }

    pub(super) fn choose_key(&mut self, key: u8, project: &Project) {
        self.row_key[self.track] = key;
        let count = pads(project.tracks[self.track].kind) as u8;
        if count > 0 {
            let slot = key.saturating_sub(FIRST_PAD).min(count - 1);
            self.chosen[self.track] = slot;
        }
    }

    fn press_on(&self, grip: Grip, at: (i32, i32), view: View, pattern: usize) -> Press {
        Press {
            grip,
            at,
            view,
            track: self.track,
            pattern,
            moved: false,
            to: at,
            turned: false,
            selected: self.note,
            steps: 0,
        }
    }

    /// A finger on the rows.
    pub(super) fn press_roll(&mut self, at: (i32, i32), studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let view = self.roll_view(studio.project, number);
        let selected = self.note;
        // The rows stay where they are while notes are put in and moved.
        self.roll[self.track].low = Some(view.low);
        self.roll[self.track].scroll = view.scroll as u16;
        let key = view.key(at.1);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        // The last one added lies on top.
        let found = pattern.notes().iter().enumerate().rev().find(|(_, note)| {
            let from = view.x(note.start.into());
            let to = view.x(u32::from(note.start) + u32::from(note.length));
            note.key == key && (from..to.max(from + 24)).contains(&at.0)
        });
        if self.selection.on {
            let grip = Grip::Choose {
                place: found.map(|(place, _)| place),
            };
            self.press = Some(self.press_on(grip, at, view, number));
            return;
        }
        let Some(note) = found.map(|(_, note)| *note) else {
            let tick = view.tick(at.0);
            self.press = Some(self.press_on(Grip::Empty { tick, key }, at, view, number));
            return;
        };
        let again = self.last_tap.take().is_some_and(|(when, start, last)| {
            (start, last) == (note.start, key) && self.now.wrapping_sub(when) < DOUBLE_MS
        });
        self.note = Some((note.start, key));
        (self.velocity, self.chance) = (note.velocity, note.chance);
        self.when = note.when();
        let from = view.x(note.start.into());
        let to = view.x(u32::from(note.start) + u32::from(note.length));
        let grip = Grip::Note {
            start: note.start,
            key,
            length: note.length,
            end: at.0 >= to - ((to - from) * 2 / 5).min(32),
            again,
        };
        let press = self.press_on(grip, at, view, number);
        self.press = Some(Press { selected, ..press });
        self.choose_key(key, studio.project);
    }

    /// A finger on the ruler, which may be on the marker of the pattern's end.
    pub(super) fn press_ruler(&mut self, at: (i32, i32), studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let view = self.roll_view(studio.project, number);
        self.roll[self.track].scroll = view.scroll as u16;
        let ticks = studio.project.tracks[self.track].patterns[number].ticks();
        // The handle is before the end.
        let marker = view.x(ticks) - MARKER / 2;
        let grip = if (at.0 - marker).abs() <= MARKER_REACH {
            Grip::End
        } else {
            Grip::Ruler
        };
        let steps = studio.project.tracks[self.track].patterns[number].steps;
        let press = self.press_on(grip, at, view, number);
        self.press = Some(Press { steps, ..press });
    }

    /// Forget the finger on the roll, and put back what it had moved.
    pub(super) fn take_back_press(&mut self, project: &mut Project) {
        let Some(press) = self.press.take() else {
            return;
        };
        let pattern = &mut project.tracks[press.track].patterns[press.pattern];
        match press.grip {
            Grip::Note {
                start, key, length, ..
            } => {
                if press.moved {
                    self.change_selected(pattern, |note| {
                        (note.start, note.key, note.length) = (start, key, length);
                    });
                }
                self.note = press.selected;
            }
            Grip::End if press.moved => pattern.steps = press.steps,
            _ => {}
        }
    }

    /// The lowest row shown, as near as the track's rows allow.
    pub(super) fn set_lowest(&mut self, project: &Project, low: i32) {
        let rows =
            i32::from(ROW_COUNTS[usize::from(self.roll[self.track].rows) % ROW_COUNTS.len()]);
        let (from, to) = lowest_rows(project.tracks[self.track].kind, rows);
        self.roll[self.track].low = Some(low.clamp(from, to) as u8);
    }

    /// The finger that is on the screen moved.
    pub(super) fn drag_roll(&mut self, at: (i32, i32), studio: &mut Studio) {
        let Some(mut press) = self.press else {
            return;
        };
        let number = studio.engine.pattern(self.track);
        if (press.track, press.pattern) != (self.track, number) || self.page != Page::Seq {
            self.press = None;
            return;
        }
        let (dx, dy) = (at.0 - press.at.0, at.1 - press.at.1);
        if !press.moved && dx.abs() <= SLOP && dy.abs() <= SLOP {
            return;
        }
        (press.moved, press.to) = (true, at);
        self.press = Some(press);
        let view = press.view;
        let later = dx * view.span as i32 / view.wide();
        let kind = studio.project.tracks[self.track].kind;
        match press.grip {
            Grip::Note {
                start,
                length,
                end: true,
                ..
            } => self.resize(studio.project, number, (start, length), later),
            Grip::Note { start, key, .. } => {
                let up = i32::from(view.key(at.1)) - i32::from(view.key(press.at.1));
                let (from, to) = lowest_rows(kind, 1);
                let key = (i32::from(key) + up).clamp(from, to) as u8;
                self.move_note(studio.project, number, (start, later), key);
            }
            Grip::Empty { .. } => {
                let (from, to) = lowest_rows(kind, view.rows);
                let low = i32::from(view.low) + dy / view.row_high();
                self.roll[self.track].low = Some(low.clamp(from, to) as u8);
                self.scroll_to(studio.project, number, view.scroll as i32 - later);
            }
            Grip::Ruler => self.scroll_to(studio.project, number, view.scroll as i32 - later),
            // The box follows the finger, and takes its notes when it is let go.
            Grip::Choose { .. } => {}
            Grip::End => {
                let snap_to = self.grid_ticks().max(STEP);
                let end = snap(view.tick(at.0) as i32, snap_to).max(snap_to as i32);
                let steps = (end as u32 / STEP).clamp(1, STEPS) as u16;
                studio.project.tracks[self.track].patterns[number].steps = steps;
            }
        }
    }

    fn resize(&mut self, project: &mut Project, number: usize, was: (u16, u16), later: i32) {
        let grid = self.grid_ticks();
        let pattern = &mut project.tracks[self.track].patterns[number];
        let most = pattern.ticks().saturating_sub(was.0.into()).max(1) as i32;
        let least = grid.min(was.1.into()).max(1) as i32;
        let length = (i32::from(was.1) + snap(later, grid)).clamp(least, most.max(least));
        self.change_selected(pattern, |note| note.length = length as u16);
    }

    /// Move the selected note, which started here, to this much later and to this key.
    fn move_note(&mut self, project: &mut Project, number: usize, by: (u16, i32), key: u8) {
        let grid = self.grid_ticks();
        let pattern = &mut project.tracks[self.track].patterns[number];
        let most = pattern.ticks().saturating_sub(grid) as i32;
        // A note that is off the grid stays as far off it.
        let start = (i32::from(by.0) + snap(by.1, grid)).clamp(0, most.max(by.0.into())) as u16;
        // Two notes of one key can't start together.
        let taken = pattern
            .notes()
            .iter()
            .any(|note| note.start == start && note.key == key);
        if !taken {
            self.change_selected(pattern, |note| (note.start, note.key) = (start, key));
            self.choose_key(key, project);
        }
    }

    /// The finger is gone. If it didn't move, it was a tap.
    pub(super) fn release_roll(&mut self, studio: &mut Studio) {
        let Some(press) = self.press.take() else {
            return;
        };
        if press.track != self.track {
            return;
        }
        if let Grip::Choose { place } = press.grip {
            let of = (press.track, press.pattern);
            if press.moved {
                let pattern = &studio.project.tracks[of.0].patterns[of.1];
                self.select_box(&press.view, (press.at, press.to), pattern, of.1);
            } else if let Some(place) = place {
                self.selection.toggle(of, place);
            }
            return;
        }
        if press.moved || press.turned {
            return;
        }
        match press.grip {
            Grip::Note {
                start,
                key,
                again: true,
                ..
            } => {
                let pattern = &mut studio.project.tracks[self.track].patterns[press.pattern];
                pattern.remove(|there| there.key == key && there.start == start);
                self.note = None;
            }
            Grip::Note { start, key, .. } => self.last_tap = Some((self.now, start, key)),
            Grip::Empty { tick, key } => {
                let pattern = &mut studio.project.tracks[self.track].patterns[press.pattern];
                self.add_note(pattern, tick, key);
                self.choose_key(key, studio.project);
            }
            Grip::Choose { .. } | Grip::Ruler | Grip::End => {}
        }
    }

    /// A note one grid step long, in the grid step that was tapped.
    fn add_note(&mut self, pattern: &mut Pattern, tick: u32, key: u8) {
        let grid = self.grid_ticks();
        let start = tick / grid * grid;
        if start >= pattern.ticks() {
            return;
        }
        // One that starts there already is selected, not doubled.
        let there = pattern.notes().iter();
        if there
            .into_iter()
            .any(|note| u32::from(note.start) == start && note.key == key)
        {
            self.note = Some((start as u16, key));
            return;
        }
        let note = Note {
            start: start as u16,
            length: grid.min(pattern.ticks() - start) as u16,
            key,
            velocity: self.velocity,
            chance: self.chance,
            extra: self.when,
        };
        if pattern.add(note) {
            self.note = Some((note.start, key));
            self.last_tap = Some((self.now, note.start, key));
        } else {
            self.say("This pattern is full");
        }
    }

    pub(super) fn scroll_to(&mut self, project: &Project, number: usize, tick: i32) {
        let span = self.roll_view(project, number).span;
        let ticks = project.tracks[self.track].patterns[number].ticks();
        let most = most_scroll(ticks, span) as i32;
        self.roll[self.track].scroll = tick.clamp(0, most) as u16;
    }

    /// Left and Right: to the start of the bar before or after.
    pub(super) fn step_bar(&mut self, forward: bool, project: &Project, number: usize) {
        let scroll = self.roll_view(project, number).scroll;
        let bar = if forward {
            scroll / BAR + 1
        } else {
            scroll.saturating_sub(1) / BAR
        };
        self.scroll_to(project, number, (bar * BAR) as i32);
    }

    /// Up and Down: an octave, or on a kit a screen of sounds.
    pub(super) fn step_rows(&mut self, up: bool, project: &Project, number: usize) {
        let view = self.roll_view(project, number);
        let kind = project.tracks[self.track].kind;
        let by = if pads(kind) > 0 { view.rows } else { 12 };
        let (from, to) = lowest_rows(kind, view.rows);
        let low = i32::from(view.low) + if up { by } else { -by };
        self.roll[self.track].low = Some(low.clamp(from, to) as u8);
    }

    /// The four knobs that move around.
    pub(super) fn turn_view(
        &mut self,
        setting: Setting,
        steps: i32,
        project: &Project,
        number: usize,
    ) {
        let view = self.roll_view(project, number);
        let kind = project.tracks[self.track].kind;
        let span = SPANS.iter().position(|span| span.1 == view.span);
        let roll = &mut self.roll[self.track];
        match setting {
            Setting::ScrollTime => {
                let tick = view.scroll as i32 + steps * BEAT as i32;
                self.scroll_to(project, number, tick);
            }
            Setting::ScrollPitch => {
                let (from, to) = lowest_rows(kind, view.rows);
                let low = i32::from(view.low).saturating_add(steps).clamp(from, to);
                roll.low = Some(low as u8);
            }
            Setting::ZoomTime => {
                // Turning right zooms in: less time on the screen.
                let now = span.unwrap_or(1) as i32;
                roll.span = Some(turned(now, -steps, 1, 0, SPANS.len() as i32 - 1) as u8);
            }
            _ => {
                let most = ROW_COUNTS.len() as i32 - 1;
                // Right zooms in here too: fewer rows.
                roll.rows = turned(roll.rows.into(), -steps, 1, 0, most) as u8;
            }
        }
    }

    /// A button of the question that a menu asked.
    pub(super) fn answer(&mut self, choice: u8, studio: &mut Studio) {
        let Some(question) = self.question.take() else {
            return;
        };
        if question == Question::ReplacePattern {
            self.paste_pattern(studio, true);
            return;
        }
        if question == Question::Keep {
            let bars = super::played::BARS[usize::from(choice.min(2))];
            self.keep_played(bars, studio);
            return;
        }
        if question == Question::NewKind {
            self.new_instrument(choice, studio);
            return;
        }
        if question == Question::Effect {
            self.choose_effect(choice, studio.project);
            return;
        }
        if question == Question::FillEffect {
            self.choose_fill(choice, studio.project);
            return;
        }
        if matches!(question, Question::ReverbType | Question::DelayType) {
            self.choose_send(question, choice, studio.project);
            return;
        }
        if question == Question::Target {
            self.set_target(choice.into(), studio.project);
            return;
        }
        let grid = self.grid_ticks();
        let number = studio.engine.pattern(self.track);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        let strength = usize::from(choice.min(2));
        match question {
            Question::Quantize => pattern.quantize(grid, [100, 50, 25][strength]),
            Question::Humanize => {
                // When the choice was tapped is random enough.
                let mut random = self.now.wrapping_mul(0x9E37_79B9) | 1;
                let (ticks, velocity) = [(2, 5), (4, 10), (8, 20)][strength];
                pattern.humanize(ticks, velocity, &mut random);
            }
            Question::Priority => {
                let priority = [HIGH_PRIORITY, NORMAL, LOW_PRIORITY][strength];
                studio.project.tracks[self.track].priority = priority;
                return;
            }
            Question::Output => {
                let choice = usize::from(choice).min(OUTPUT_CHOICES.len() - 1);
                studio.project.tracks[self.track].output = OUTPUT_CHOICES[choice].1;
                return;
            }
            Question::Direction => {
                pattern.direction = choice.min(when::BOTH_WAYS);
                return;
            }
            Question::Keep
            | Question::ReplacePattern
            | Question::Target
            | Question::NewKind
            | Question::Effect
            | Question::FillEffect
            | Question::ReverbType
            | Question::DelayType => {}
        }
        // The selected notes may have moved.
        self.note = None;
        self.selection.clear();
    }

    /// The length knob while a finger holds the pattern's end: by as much as the grid.
    fn turn_end(&mut self, steps: i32, pattern: &mut Pattern) {
        let by = (self.grid_ticks() / STEP).max(1) as i32;
        let now = i32::from(pattern.steps);
        pattern.steps = turned(now, steps, by, 1, STEPS as i32) as u16;
    }

    /// Is a finger on the handle of the pattern's end?
    pub(super) fn holds_the_end(&self) -> bool {
        self.page == Page::Seq && self.press.is_some_and(|press| press.drags_the_end())
    }

    /// Velocity, length and chance of the selected note. Velocity and chance are also what
    /// new notes get.
    pub(super) fn turn_note(&mut self, setting: Setting, steps: i32, pattern: &mut Pattern) {
        if setting == Setting::Length && self.holds_the_end() {
            self.turn_end(steps, pattern);
            return;
        }
        let hidden = |(start, _): (u16, u8)| u32::from(start) >= pattern.ticks();
        if self.note.is_some_and(hidden) {
            self.note = None;
        }
        match setting {
            Setting::Velocity => {
                self.velocity = turned(self.velocity.into(), steps, 2, 1, 127) as u8;
                let velocity = self.velocity;
                self.change_selected(pattern, |note| note.velocity = velocity);
            }
            Setting::Chance => {
                (self.chance, self.when) = when::turn(self.chance, self.when, steps);
                let (chance, when) = (self.chance, self.when);
                self.change_selected(pattern, |note| {
                    note.chance = chance;
                    note.set_when(when);
                });
            }
            _ => {
                let grid = self.grid_ticks() as i32;
                let ticks = pattern.ticks() as i32;
                self.change_selected(pattern, |note| {
                    let most = (ticks - i32::from(note.start)).max(1);
                    let least = grid.min(note.length.into()).min(most);
                    let length = i32::from(note.length).saturating_add(steps * grid);
                    note.length = length.clamp(least, most) as u16;
                });
            }
        }
    }
}
