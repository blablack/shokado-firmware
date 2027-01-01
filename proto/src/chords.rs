//! What a pressed key of a track of keys plays: a chord of the project's scale (#14), and the
//! arpeggiator that runs through the held notes (#13). A pattern has the keys that were
//! pressed, so both can be changed afterwards.

use crate::project::*;

/// Name, and the notes above the root that belong to it, one bit each. A project keeps the
/// number of its scale, so new ones go at the end.
pub const SCALES: [(&str, u16); 13] = [
    ("Minor", 0b0101_1010_1101),
    ("Major", 0b1010_1011_0101),
    ("Dorian", 0b0110_1010_1101),
    ("Minor 5", 0b0100_1010_1001),
    ("Major 5", 0b0010_1001_0101),
    ("All", 0b1111_1111_1111),
    ("Phrygian", 0b0101_1010_1011),
    ("Lydian", 0b1010_1101_0101),
    ("Mixolydian", 0b0110_1011_0101),
    ("Locrian", 0b0101_0110_1011),
    ("Harm. minor", 0b1001_1010_1101),
    ("Mel. minor", 0b1010_1010_1101),
    ("Phryg. dom.", 0b0101_1011_0011),
];
/// "All", which is every note.
pub const ALL: u8 = 5;
/// The order that a knob goes through them in: those of seven notes, of five, then "All".
pub const SCALE_ORDER: [u8; SCALES.len()] = [0, 1, 2, 6, 7, 8, 9, 10, 11, 12, 3, 4, ALL];
const MAJOR: u16 = SCALES[1].1;

pub const CHORDS: [&str; 5] = ["Triad", "7th", "Sus2", "Sus4", "Power"];
/// Which steps of the scale are in each, from the key that was pressed.
const STEPS_OF: [&[usize]; CHORDS.len()] =
    [&[0, 2, 4], &[0, 2, 4, 6], &[0, 1, 4], &[0, 3, 4], &[0, 4]];
pub const INVERSIONS: [&str; 3] = ["Root", "1st", "2nd"];
pub const MODES: [&str; 5] = ["Up", "Down", "Up down", "Random", "Played"];
const DOWN: usize = 1;
const UP_DOWN: usize = 2;
const RANDOM: usize = 3;
const PLAYED: usize = 4;
pub const RATES: [&str; 6] = ["1/4", "1/8", "1/8 T", "1/16", "1/16 T", "1/32"];
/// Ticks from one note to the next.
const APART: [u32; RATES.len()] = [BEAT, BEAT / 2, BEAT / 3, STEP, BEAT / 6, BEAT / 8];
pub const OCTAVES: u8 = 4;
/// Of the strum, in steps of 5 ms.
pub const LONGEST_STRUM: u8 = 20;

/// The most notes of a chord.
const MOST: usize = 4;
/// Keys that the arpeggiator remembers at once.
const PRESSES: usize = 10;

/// The notes of one pressed key.
#[derive(Debug, Clone, Copy)]
pub struct Keys {
    keys: [u8; MOST],
    count: usize,
}

impl Keys {
    pub fn as_slice(&self) -> &[u8] {
        &self.keys[..self.count]
    }
}

/// Whether the track's pads are notes, and it plays chords.
pub fn plays_chords(track: &Track) -> bool {
    track.play.chords && pads(track.kind) == 0
}

pub fn plays_arp(track: &Track) -> bool {
    track.play.arp && pads(track.kind) == 0
}

/// What pressing this key plays, without the arpeggiator. Notes too high to exist are left
/// out.
pub fn keys(project: &Project, track: &Track, key: u8) -> Keys {
    let mut keys = Keys {
        keys: [key; MOST],
        count: 1,
    };
    if !plays_chords(track) {
        return keys;
    }
    let steps = STEPS_OF[usize::from(track.play.chord) % CHORDS.len()];
    let raised = usize::from(track.play.inversion) % INVERSIONS.len();
    keys.count = 0;
    // From the lowest: those that go up an octave come last.
    let order = (raised..steps.len()).chain(0..raised.min(steps.len()));
    for n in order {
        let up = if n < raised { 12 } else { 0 };
        let note = u32::from(key) + above(project, key, steps[n]) + up;
        if note < 128 {
            keys.keys[keys.count] = note as u8;
            keys.count += 1;
        }
    }
    keys
}

/// How many semitones it is from this key up to the one this many steps of the scale higher.
/// A scale of five notes borrows the steps of the one of seven that it is a part of. With all
/// twelve every key has a major scale of its own. A key between two steps has the chord of
/// the lower one, moved.
fn above(project: &Project, key: u8, steps: usize) -> u32 {
    let own = SCALES[usize::from(project.scale) % SCALES.len()].1;
    let seven = SCALES.map(|scale| scale.1).into_iter();
    let mut seven = seven.filter(|notes| notes.count_ones() == 7);
    let whole = seven.find(|notes| notes & own == own);
    let place = match whole {
        Some(_) => (u32::from(key) + 12 - u32::from(project.root % 12)) % 12,
        None => 0,
    };
    let notes = whole.unwrap_or(MAJOR);
    let mut of_scale = (0..36).filter(|note| notes >> (note % 12) & 1 != 0);
    let from = of_scale.clone().take_while(|note| *note <= place).count() - 1;
    let start = of_scale.clone().nth(from).unwrap_or(0);
    of_scale.nth(from + steps).unwrap_or(start) - start
}

/// A key that the arpeggiator runs over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Press {
    key: u8,
    velocity: u8,
    /// It was let go, and only Hold keeps it.
    let_go: bool,
    /// Ticks until the sequencer lets go. 0 is a finger's.
    ticks: u32,
}

/// The arpeggiator of one track.
#[derive(Debug, Clone, Copy)]
pub struct Arp {
    presses: [Press; PRESSES],
    count: usize,
    /// Its steps are counted from this tick, and that one is this far into a pattern: the
    /// swing needs to know.
    origin: u32,
    into: u32,
    /// The next note, counted from the first.
    at: u32,
    /// The first note doesn't wait for a step.
    hurry: bool,
    /// The place of the last note, so that Random doesn't play it again.
    last: usize,
}

impl Arp {
    pub const NONE: Self = Self {
        presses: [Press {
            key: 0,
            velocity: 0,
            let_go: false,
            ticks: 0,
        }; PRESSES],
        count: 0,
        origin: 0,
        into: 0,
        at: 0,
        hurry: false,
        last: 0,
    };

    pub fn runs(&self) -> bool {
        self.count > 0
    }

    fn keep(&mut self, mut stays: impl FnMut(&Press) -> bool) {
        let mut kept = 0;
        for n in 0..self.count {
            if stays(&self.presses[n]) {
                self.presses[kept] = self.presses[n];
                kept += 1;
            }
        }
        self.count = kept;
    }

    fn push(&mut self, press: Press) {
        let finger = press.ticks == 0;
        self.keep(|old| old.key != press.key || (old.ticks == 0) != finger);
        if self.count == PRESSES {
            self.presses.copy_within(1.., 0);
            self.count -= 1;
        }
        self.presses[self.count] = press;
        self.count += 1;
    }

    /// A finger presses a key. `tick` is the one that comes next.
    pub fn press(&mut self, key: u8, velocity: u8, tick: u32, play: &Play) {
        if self.count == 0 {
            (self.origin, self.into, self.at) = (0, 0, 0);
            // A little late is not worth waiting for the next step.
            let apart = apart(play);
            self.hurry = tick % apart <= apart / 3;
        } else if self.presses[..self.count].iter().all(|press| press.let_go) {
            // What Hold kept makes room for the new ones.
            (self.count, self.at) = (0, 0);
        }
        self.push(Press {
            key,
            velocity,
            let_go: false,
            ticks: 0,
        });
    }

    /// The sequencer plays a note at this tick. `late` is how much of that is swing.
    pub fn play(&mut self, note: &Note, tick: u32, late: u32) {
        if self.count == 0 {
            (self.origin, self.at) = (tick.saturating_sub(late), 0);
            (self.into, self.hurry) = (note.start.into(), true);
        }
        self.push(Press {
            key: note.key,
            velocity: note.velocity,
            let_go: false,
            ticks: u32::from(note.length).max(1),
        });
    }

    /// A finger lets go of a key.
    pub fn let_go(&mut self, key: u8, hold: bool) {
        if !hold {
            self.keep(|press| press.key != key || press.ticks > 0);
        }
        for press in &mut self.presses[..self.count] {
            press.let_go |= press.key == key && press.ticks == 0;
        }
    }

    /// A tick has passed. `hold` keeps the keys that were let go.
    pub fn pass(&mut self, hold: bool) {
        for press in &mut self.presses[..self.count] {
            press.let_go |= press.ticks == 1;
            press.ticks = press
                .ticks
                .saturating_sub(1)
                .max(u32::from(press.ticks == 1));
        }
        self.keep(|press| !press.let_go || (hold && press.ticks == 0));
    }

    /// Whether a note starts at this tick. Every second sixteenth comes `swing` ticks late,
    /// which triplets don't.
    fn due(&self, tick: u32, swing: u32, play: &Play) -> bool {
        let apart = apart(play);
        let straight = apart.is_multiple_of(STEP) || STEP.is_multiple_of(apart);
        let since = tick.saturating_sub(self.origin);
        [0, swing].into_iter().any(|late| {
            let Some(at) = since.checked_sub(late) else {
                return false;
            };
            let odd = !((at + self.into) / STEP).is_multiple_of(2);
            let expected = if straight && odd { swing } else { 0 };
            at.is_multiple_of(apart) && late == expected
        })
    }

    /// The note that starts at this tick, if one does: its key, velocity and length in ticks.
    pub fn next(
        &mut self,
        project: &Project,
        track: &Track,
        tick: u32,
        swing: u32,
        random: u32,
    ) -> Option<(u8, u8, u32)> {
        let play = &track.play;
        let due = self.due(tick, swing, play);
        if self.count == 0 || !(core::mem::take(&mut self.hurry) || due) {
            return None;
        }
        let mut notes = [(0, 0); PRESSES * MOST];
        let mut count = 0;
        for press in &self.presses[..self.count] {
            for key in keys(project, track, press.key).as_slice() {
                if notes[..count].iter().all(|note: &(u8, u8)| note.0 != *key) {
                    notes[count] = (*key, press.velocity);
                    count += 1;
                }
            }
        }
        let mode = usize::from(play.mode) % MODES.len();
        if mode != PLAYED {
            crate::sort::by(&mut notes[..count], |left, right| left < right);
        }
        let places = count * usize::from(play.octaves.clamp(1, OCTAVES));
        let place = self.place(mode, places, random);
        self.at = self.at.wrapping_add(1);
        self.last = place;
        let &(key, velocity) = notes[..count].get(place % count.max(1))?;
        let mut key = usize::from(key) + place / count * 12;
        while key > 127 {
            key -= 12;
        }
        let gate = u32::from(play.gate.clamp(1, 100));
        // All of it runs into the next note, for legato and glide.
        let length = (apart(play) * gate / 100).max(1) + u32::from(gate == 100);
        Some((key as u8, velocity, length))
    }

    /// Which of so many notes, the lowest first, is next.
    fn place(&self, mode: usize, places: usize, random: u32) -> usize {
        if places < 2 {
            return 0;
        }
        let at = self.at as usize;
        match mode {
            DOWN => places - 1 - at % places,
            UP_DOWN => {
                // The highest and the lowest once each.
                let at = at % (2 * places - 2);
                at.min(2 * places - 2 - at)
            }
            RANDOM => {
                let picked = random as usize % (places - 1);
                (self.last + 1 + picked) % places
            }
            _ => at % places,
        }
    }
}

fn apart(play: &Play) -> u32 {
    APART[usize::from(play.rate) % APART.len()]
}

#[cfg(test)]
#[path = "chords_tests.rs"]
mod tests;
