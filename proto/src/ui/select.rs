//! Several notes of the piano roll at once, to copy, paste, duplicate and delete (#75), and
//! a whole pattern to copy from the Launch page.

use super::roll::View;
use super::*;
use crate::glitch::{Glitch, GLITCHES};
use crate::modulation::{Lane, LANES, POINTS};
use crate::moves;

/// The chosen notes of one pattern, and what was copied. The second core draws from a copy of
/// the screens' state, which has little room, so this is kept small.
pub(super) struct Selection {
    /// The piano roll's Select button is on.
    pub on: bool,
    /// Track and pattern that `chosen` is about.
    of: (usize, usize),
    /// The chosen notes, a bit for each place in the pattern's list.
    chosen: [u32; NOTES / 32],
    /// What was copied last, notes or a whole pattern, their starts counted from the first
    /// one's or from the pattern's.
    copied: [Note; NOTES],
    copied_count: usize,
    /// The steps of the pattern that was copied, 0 if only notes were.
    steps: u16,
    direction: u8,
    /// Of the pattern they are from: the copied notes name them by number.
    glitches: [Glitch; GLITCHES],
    lanes: [Lane; LANES],
}

const NO_NOTE: Note = Note {
    start: 0,
    length: 0,
    key: 0,
    velocity: 0,
    chance: 0,
    extra: 0,
};

/// Write them where they are to be: too big for the stack.
///
/// # Safety
///
/// `at` must be writable.
pub(super) unsafe fn write_new(at: *mut Selection) {
    write_fields! {
        at: Selection,
        apart: [],
        on: false,
        of: (0, 0),
        chosen: [0; NOTES / 32],
        copied: [NO_NOTE; NOTES],
        copied_count: 0,
        steps: 0,
        direction: 0,
        glitches: [Glitch::NONE; GLITCHES],
        lanes: [[0; POINTS]; LANES],
    }
}

impl Selection {
    pub(super) fn clear(&mut self) {
        self.chosen = [0; NOTES / 32];
    }

    /// Whether the note at this place of the pattern's list is chosen.
    pub(super) fn holds(&self, of: (usize, usize), place: usize) -> bool {
        self.of == of && place < NOTES && self.chosen[place / 32] >> (place % 32) & 1 != 0
    }

    pub(super) fn any(&self, of: (usize, usize), pattern: &Pattern) -> bool {
        (0..pattern.notes().len()).any(|place| self.holds(of, place))
    }

    pub(super) fn has_copy(&self) -> bool {
        self.copied_count > 0
    }

    /// What is chosen belongs to this pattern from now on.
    fn about(&mut self, of: (usize, usize)) {
        if self.of != of {
            self.of = of;
            self.clear();
        }
    }

    pub(super) fn add(&mut self, of: (usize, usize), place: usize) {
        self.about(of);
        self.chosen[place / 32] |= 1 << (place % 32);
    }

    pub(super) fn toggle(&mut self, of: (usize, usize), place: usize) {
        self.about(of);
        self.chosen[place / 32] ^= 1 << (place % 32);
    }

    /// Every note of a row, or if they are all chosen already, none of them.
    pub(super) fn toggle_row(&mut self, of: (usize, usize), pattern: &Pattern, key: u8) {
        self.about(of);
        let notes = pattern.notes().iter().enumerate();
        let row = notes.filter(|(_, note)| note.key == key);
        let all = row.clone().all(|(place, _)| self.holds(of, place));
        for (place, _) in row {
            if all == self.holds(of, place) {
                self.toggle(of, place);
            }
        }
    }

    /// Where the first chosen note starts.
    fn first(&self, of: (usize, usize), pattern: &Pattern) -> Option<u16> {
        let notes = pattern.notes().iter().enumerate();
        notes
            .filter(|(place, _)| self.holds(of, *place))
            .map(|(_, note)| note.start)
            .min()
    }

    pub(super) fn copy(&mut self, of: (usize, usize), pattern: &Pattern) {
        let Some(first) = self.first(of, pattern) else {
            return;
        };
        let mut count = 0;
        for (place, note) in pattern.notes().iter().enumerate() {
            if self.holds(of, place) {
                self.copied[count] = *note;
                self.copied[count].start -= first;
                count += 1;
            }
        }
        (self.copied_count, self.steps) = (count, 0);
        self.glitches = pattern.glitches;
    }

    pub(super) fn delete(&mut self, of: (usize, usize), pattern: &mut Pattern) {
        let mut place = 0;
        pattern.remove(|_| {
            place += 1;
            self.holds(of, place - 1)
        });
        self.clear();
    }

    /// Put the copied notes in from this tick on, those with a key in `keys`, and choose
    /// them. A note of the same key and start goes. Returns how many didn't fit.
    pub(super) fn paste(
        &mut self,
        of: (usize, usize),
        pattern: &mut Pattern,
        at: u32,
        keys: (u8, u8),
    ) -> usize {
        self.about(of);
        self.clear();
        let ticks = pattern.ticks();
        let mut left_out = 0;
        let fits = |note: &Note| {
            at + u32::from(note.start) < ticks && (keys.0..=keys.1).contains(&note.key)
        };
        // Those in the way go first, so that the places of the new ones stay.
        let copied = &self.copied[..self.copied_count];
        pattern.remove(|there| {
            copied.iter().any(|note| {
                fits(note)
                    && note.key == there.key
                    && at + u32::from(note.start) == u32::from(there.start)
            })
        });
        for n in 0..self.copied_count {
            let mut note = self.copied[n];
            if !fits(&note) {
                left_out += 1;
                continue;
            }
            note.start += at as u16;
            let room = ticks - u32::from(note.start);
            note.length = u32::from(note.length).min(room) as u16;
            let place = pattern.notes().len();
            // Its number is of the list it was copied from.
            let glitch = match usize::from(note.glitch_number()).checked_sub(1) {
                Some(number) => self.glitches[number],
                None => Glitch::NONE,
            };
            note.set_glitch_number(0);
            if pattern.add(note) {
                pattern.set_glitch(place, glitch);
                self.add(of, place);
            } else {
                left_out += 1;
            }
        }
        left_out
    }

    /// Copy the chosen notes to right after themselves, a whole number of grid steps on.
    /// Returns how many didn't fit.
    pub(super) fn duplicate(
        &mut self,
        of: (usize, usize),
        pattern: &mut Pattern,
        grid: u32,
    ) -> usize {
        let Some(first) = self.first(of, pattern) else {
            return 0;
        };
        let notes = pattern.notes().iter().enumerate();
        let ends = notes
            .filter(|(place, _)| self.holds(of, *place))
            .map(|(_, note)| u32::from(note.start) + u32::from(note.length));
        let span = ends.max().unwrap_or_default() - u32::from(first);
        self.copy(of, pattern);
        let on = span.div_ceil(grid.max(1)).max(1) * grid.max(1);
        self.paste(of, pattern, u32::from(first) + on, (0, 127))
    }

    /// Copy a whole pattern.
    fn copy_all(&mut self, pattern: &Pattern) {
        let notes = pattern.notes();
        self.copied[..notes.len()].copy_from_slice(notes);
        (self.copied_count, self.steps) = (notes.len(), pattern.steps.max(1));
        (self.direction, self.glitches) = (pattern.direction, pattern.glitches);
        self.lanes = pattern.lanes;
    }

    /// Put the copied pattern in place of this one. False if no pattern was copied.
    fn paste_all(&mut self, pattern: &mut Pattern) -> bool {
        if self.steps == 0 {
            return false;
        }
        let count = self.copied_count;
        pattern.notes[..count].copy_from_slice(&self.copied[..count]);
        (pattern.steps, pattern.count) = (self.steps, count as u16);
        (pattern.direction, pattern.glitches) = (self.direction, self.glitches);
        pattern.lanes = self.lanes;
        self.clear();
        true
    }
}

/// The keys that a track can show.
fn keys_of(project: &Project, track: usize) -> (u8, u8) {
    let pads = pads(project.tracks[track].kind) as u8;
    if pads > 0 {
        (FIRST_PAD, FIRST_PAD + pads - 1)
    } else {
        (0, 127)
    }
}

/// What a button over the roll does with the chosen notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteAction {
    Copy,
    Paste,
    Duplicate,
    Delete,
}

impl Ui {
    /// The Select button: on, or off with nothing chosen.
    pub(super) fn toggle_select(&mut self) {
        self.selection.on = !self.selection.on;
        self.selection.clear();
        self.note = None;
    }

    pub(super) fn note_action(&mut self, action: NoteAction, studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let of = (self.track, number);
        let view = self.roll_view(studio.project, number);
        let grid = self.grid_ticks();
        let keys = keys_of(studio.project, self.track);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        let left_out = match action {
            NoteAction::Copy => {
                if self.selection.any(of, pattern) {
                    self.selection.copy(of, pattern);
                    self.say("Copied");
                }
                0
            }
            NoteAction::Paste => {
                // The first line of the grid that is on the screen.
                let at = view.scroll.div_ceil(grid) * grid;
                self.selection.paste(of, pattern, at, keys)
            }
            NoteAction::Duplicate => self.selection.duplicate(of, pattern, grid),
            NoteAction::Delete => {
                self.selection.delete(of, pattern);
                0
            }
        };
        if left_out > 0 {
            let message = text(format_args!("{left_out} notes didn't fit"));
            self.say(message.as_str());
        }
    }

    /// Choose the notes that a box drawn on the roll touches.
    pub(super) fn select_box(
        &mut self,
        view: &View,
        (from, to): ((i32, i32), (i32, i32)),
        pattern: &Pattern,
        number: usize,
    ) {
        let ticks = [view.tick(from.0), view.tick(to.0)];
        let keys = [view.key(from.1), view.key(to.1)];
        let (early, late) = (ticks[0].min(ticks[1]), ticks[0].max(ticks[1]));
        let (low, high) = (keys[0].min(keys[1]), keys[0].max(keys[1]));
        for (place, note) in pattern.notes().iter().enumerate() {
            let start = u32::from(note.start);
            let end = start + u32::from(note.length);
            if start <= late && end > early && (low..=high).contains(&note.key) {
                self.selection.add((self.track, number), place);
            }
        }
    }

    /// The pattern of the chosen track that the Launch page's menu is about: the one that
    /// was last asked for.
    fn launch_pattern(&self, studio: &Studio) -> usize {
        let queued = studio.engine.queued(self.track);
        queued.unwrap_or_else(|| studio.engine.pattern(self.track))
    }

    pub(super) fn copy_pattern(&mut self, studio: &mut Studio) {
        let number = self.launch_pattern(studio);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        self.selection.copy_all(pattern);
        let from = moves::place(self.track, number);
        studio.project.moves.copy(from, moves::COPIED);
        let message = text(format_args!("Copied pattern {}", letter(number)));
        self.say(message.as_str());
    }

    /// Put the copied pattern over the chosen one, asking first if that has notes.
    pub(super) fn paste_pattern(&mut self, studio: &mut Studio, sure: bool) {
        let number = self.launch_pattern(studio);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        if self.selection.steps > 0 && !sure && !pattern.notes().is_empty() {
            self.question = Some(Question::ReplacePattern);
            return;
        }
        let message = if self.selection.paste_all(pattern) {
            let to = moves::place(self.track, number);
            studio.project.moves.copy(moves::COPIED, to);
            text(format_args!("Pasted into pattern {}", letter(number)))
        } else {
            text(format_args!("Copy a pattern first"))
        };
        self.say(message.as_str());
    }
}

/// The letter of a pattern.
pub(super) fn letter(number: usize) -> char {
    (b'A' + number as u8) as char
}

impl Ui {
    /// Take every note of the pattern away (#190), with the bends and pressure recorded with
    /// them. Its length, lanes, direction and glitches stay.
    pub(super) fn clear_notes(&mut self, studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let pattern = &mut studio.project.tracks[self.track].patterns[number];
        if pattern.remove(|_| true) == 0 {
            self.say("This pattern has no notes");
            return;
        }
        let place = moves::place(self.track, number);
        studio.project.moves.remove(|one| one.place == place);
        self.note = None;
        self.selection.clear();
        self.say("Cleared the notes");
    }
}
