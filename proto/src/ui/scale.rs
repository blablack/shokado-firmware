//! Root and scale (#53): the notes the pads of a track of keys play, and the key that a new
//! project gets.

use super::knobs::note_letter;
use super::{text, Text, ALL, SCALES, SCALE_ORDER};
use crate::project::Project;

/// The choices of a new project's key and mode. After the twelve notes and after the
/// scales comes one that is picked at random.
pub const ROOT_RANDOM: u8 = 12;
pub const SCALE_RANDOM: u8 = SCALES.len() as u8;

/// Where a choice of scale is in the knob's order, with "Random" after the last.
pub fn scale_place(choice: u8) -> usize {
    let place = SCALE_ORDER.iter().position(|scale| *scale == choice);
    place.unwrap_or(SCALE_ORDER.len())
}

/// The choice this many places from `choice`, up to the last scale or, with `random`, one
/// further.
pub fn scale_turned(choice: u8, steps: i32, random: bool) -> u8 {
    let last = SCALE_ORDER.len() - usize::from(!random);
    let place = scale_place(choice).saturating_add_signed(steps as isize);
    let place = place.min(last);
    SCALE_ORDER.get(place).copied().unwrap_or(SCALE_RANDOM)
}

fn notes(scale: u8) -> u16 {
    SCALES[usize::from(scale) % SCALES.len()].1
}

/// How far above the root a note is, from 0 to 11.
fn above(key: u8, root: u8) -> u8 {
    (key % 12 + 12 - root % 12) % 12
}

pub fn is_root(project: &Project, key: u8) -> bool {
    above(key, project.root) == 0
}

pub fn in_scale(project: &Project, key: u8) -> bool {
    notes(project.scale) >> above(key, project.root) & 1 != 0
}

/// The note of the pad this many places after the first one, which plays the root in this
/// octave. The pads go up the notes of the scale.
pub fn pad_key(project: &Project, place: usize, octave: i8) -> u8 {
    let notes = notes(project.scale);
    let count = notes.count_ones() as usize;
    let mut degrees = (0..12).filter(|note| notes >> note & 1 != 0);
    let degree = degrees.nth(place % count).unwrap_or(0);
    let octaves = i32::from(octave) + (place / count) as i32;
    let key = 48 + i32::from(project.root % 12) + 12 * octaves + degree;
    key.clamp(0, 127) as u8
}

/// The root and scale of a new project, for these choices. `random` is any number. A scale
/// picked at random is never "All".
pub fn new_key(root: u8, scale: u8, random: u32) -> (u8, u8) {
    let root = match root {
        ROOT_RANDOM.. => (random % 12) as u8,
        root => root,
    };
    let scale = match scale {
        // All but the last in the knob's order, which is "All".
        SCALE_RANDOM.. => SCALE_ORDER[(random / 12) as usize % (SCALE_ORDER.len() - 1)],
        scale => scale,
    };
    (root, scale)
}

/// The root and scale of the one choice that builds from before kept for both: each root
/// with each scale, then "All", then random.
pub fn from_old_choice(choice: u16) -> (u8, u8) {
    let per_root = u16::from(ALL);
    match choice.cmp(&(12 * per_root)) {
        core::cmp::Ordering::Less => ((choice / per_root) as u8, (choice % per_root) as u8),
        core::cmp::Ordering::Equal => (0, ALL),
        core::cmp::Ordering::Greater => (ROOT_RANDOM, SCALE_RANDOM),
    }
}

pub(super) fn root_name(choice: u8) -> Text {
    if choice >= ROOT_RANDOM {
        return text(format_args!("Random"));
    }
    text(format_args!("{}", note_letter(choice).as_str()))
}

pub(super) fn mode_name(choice: u8) -> Text {
    let scale = SCALES.get(usize::from(choice));
    text(format_args!("{}", scale.map_or("Random", |scale| scale.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::boxed;

    #[test]
    fn the_pads_go_up_the_scale_from_its_root() {
        let mut project = boxed();
        // D major 5: D, E, F#, A, B.
        (project.root, project.scale) = (2, 4);
        let keys: std::vec::Vec<u8> = (0..7).map(|place| pad_key(&project, place, 0)).collect();
        assert_eq!(keys, [50, 52, 54, 57, 59, 62, 64]);
        assert!(is_root(&project, 62) && !is_root(&project, 60));
        assert!(in_scale(&project, 54) && !in_scale(&project, 53));
        // "All" is chromatic.
        project.scale = ALL;
        assert_eq!(
            [0, 1, 13].map(|place| pad_key(&project, place, 1)),
            [62, 63, 75]
        );
        assert_eq!(pad_key(&project, 15, 6), 127);
    }

    #[test]
    fn every_scale_has_its_notes_and_a_place_on_the_knob() {
        let above = |name: &str| {
            let (_, notes) = SCALES.iter().find(|scale| scale.0 == name).unwrap();
            let above = (0..12).filter(|note| notes >> note & 1 != 0);
            above.collect::<std::vec::Vec<u8>>()
        };
        assert_eq!(above("Phrygian"), [0, 1, 3, 5, 7, 8, 10]);
        assert_eq!(above("Lydian"), [0, 2, 4, 6, 7, 9, 11]);
        assert_eq!(above("Mixolydian"), [0, 2, 4, 5, 7, 9, 10]);
        assert_eq!(above("Locrian"), [0, 1, 3, 5, 6, 8, 10]);
        assert_eq!(above("Harm. minor"), [0, 2, 3, 5, 7, 8, 11]);
        assert_eq!(above("Mel. minor"), [0, 2, 3, 5, 7, 9, 11]);
        assert_eq!(above("Phryg. dom."), [0, 1, 4, 5, 7, 8, 10]);
        for scale in 0..SCALE_RANDOM {
            assert_eq!(SCALE_ORDER[scale_place(scale)], scale);
        }
        assert_eq!(scale_turned(2, 1, false), 6);
        assert_eq!(scale_turned(ALL, 1, false), ALL);
        assert_eq!(scale_turned(ALL, 1, true), SCALE_RANDOM);
        assert_eq!(scale_turned(SCALE_RANDOM, -1, true), ALL);
        assert_eq!(scale_turned(0, -5, true), 0);
    }

    #[test]
    fn a_new_key_is_as_chosen_and_a_random_mode_is_never_all() {
        assert_eq!(new_key(0, 0, 9), (0, 0));
        assert_eq!(new_key(2, ALL, 9), (2, ALL));
        assert!((0..500).all(|random| {
            let (root, scale) = new_key(ROOT_RANDOM, SCALE_RANDOM, random);
            root < 12 && scale != ALL && scale < SCALE_RANDOM
        }));
        assert_eq!(root_name(1).as_str(), "C#");
        assert_eq!(root_name(ROOT_RANDOM).as_str(), "Random");
        assert_eq!(mode_name(ALL).as_str(), "All");
        assert_eq!(mode_name(SCALE_RANDOM).as_str(), "Random");
        // What builds from before kept: C# Major, "All" and "Random".
        assert_eq!(from_old_choice(u16::from(ALL) + 1), (1, 1));
        assert_eq!(from_old_choice(12 * u16::from(ALL)), (0, ALL));
        assert_eq!(
            from_old_choice(12 * u16::from(ALL) + 1),
            (ROOT_RANDOM, SCALE_RANDOM)
        );
    }
}
