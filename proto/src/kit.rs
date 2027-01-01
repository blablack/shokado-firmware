//! Making a track's sounds out of the samples of a folder.

use core::cmp::Ordering;

use crate::engine::{Bank, SampleInfo};
use crate::project::*;

/// The order of file names as people mean it: "2" comes before "10", and capitals don't
/// matter.
pub fn order(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.as_bytes(), right.as_bytes());
    loop {
        match (left.first(), right.first()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |text: &mut &[u8]| {
                    let len = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
                    let (digits, rest) = text.split_at(len);
                    *text = rest;
                    digits.iter().fold(0u64, |n, digit| {
                        n.saturating_mul(10).saturating_add(u64::from(digit - b'0'))
                    })
                };
                match number(&mut left).cmp(&number(&mut right)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => match x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()) {
                Ordering::Equal => (left, right) = (&left[1..], &right[1..]),
                other => return other,
            },
            (x, y) => return x.is_some().cmp(&y.is_some()),
        }
    }
}

/// Should this file of a folder be a sound? Macs leave hidden "._" files next to the real
/// ones.
pub fn is_sound(name: &str) -> bool {
    !name.starts_with('.')
        && name
            .len()
            .checked_sub(4)
            .and_then(|at| name.get(at..))
            .is_some_and(|end| end.eq_ignore_ascii_case(".wav"))
}

/// Keep the first names in [`order`], in order. `count` is how many there are.
pub fn keep_first(kept: &mut [SamplePath], count: &mut usize, new: SamplePath) {
    let at = kept[..*count]
        .iter()
        .position(|other| order(new.as_str(), other.as_str()) == Ordering::Less)
        .unwrap_or(*count);
    if at < kept.len() {
        *count = (*count + 1).min(kept.len());
        kept[at..*count].rotate_right(1);
        kept[at] = new;
    }
}

/// Give each sound of a track of keys the notes that are nearest to its root.
pub fn zones(slots: &mut [Slot; SOUNDS]) {
    // Sounds sorted by root. Only the first of each root gets notes.
    // Bytes, as the stack is small.
    let mut used = [0u8; SOUNDS];
    let mut count = 0;
    for (n, slot) in slots.iter_mut().enumerate() {
        if slot.sample != 0 {
            (used[count], count) = (n as u8, count + 1);
        }
        (slot.low, slot.high) = (1, 0); // none
    }
    let used = &mut used[..count];
    let place = |n: u8| (slots[usize::from(n)].root, n);
    crate::sort::by(used, |left, right| place(*left) < place(*right));
    let mut last: Option<usize> = None;
    for n in used.iter().copied().map(usize::from) {
        let root = slots[n].root;
        match last {
            None => slots[n].low = 0,
            Some(before) if slots[before].root == root => continue,
            Some(before) => {
                let middle = (u16::from(slots[before].root) + u16::from(root)) / 2;
                slots[before].high = middle as u8;
                slots[n].low = middle as u8 + 1;
            }
        }
        slots[n].high = 127;
        last = Some(n);
    }
}

/// Put a single sample on a track, as "Load sample" does (#55): on a kit's pad `chosen`,
/// as a zone of a multisample, or as the one sample of a sampler or granular track. A sound
/// that it replaces keeps its settings, but not where it starts, ends and loops. `root` is
/// the note the file names, `looped` whether it names a loop. `add`, for a kit: the pad's
/// sound stays, and the two take turns (#67). Says which sound to look at.
pub fn put_sample(
    track: &mut Track,
    chosen: usize,
    sample: u16,
    root: u8,
    looped: bool,
    add: bool,
) -> Result<usize, &'static str> {
    let fresh = |slot: Slot| Slot {
        sample,
        start: 0,
        end: 0,
        loop_from: 0,
        loop_to: 0,
        ..slot
    };
    match track.kind {
        DRUMS => {
            let at = chosen.min(PADS - 1);
            let old = track.slots[at];
            let empty = old.sample == 0;
            let new = fresh(if empty { Slot::EMPTY } else { old });
            let mut others = (at + PADS..SOUNDS).step_by(PADS);
            if add && !empty {
                let free = others.find(|n| track.slots[*n].sample == 0);
                track.slots[free.ok_or("that pad takes no more sounds")?] = new;
            } else {
                // In place of all that took turns there.
                others.for_each(|n| track.slots[n] = Slot::EMPTY);
                track.slots[at] = new;
            }
            Ok(at)
        }
        KEYS => {
            let same = |slot: &Slot| slot.sample != 0 && slot.root == root;
            if let Some(at) = track.slots.iter().position(same) {
                track.slots[at] = fresh(track.slots[at]);
                return Ok(at);
            }
            let free = track.slots.iter().position(|slot| slot.sample == 0);
            let at = free.ok_or("a track takes no more zones")?;
            track.slots[at] = Slot {
                sample,
                root,
                mode: if looped { LOOP } else { GATE },
                release: 100,
                ..Slot::EMPTY
            };
            give_keys(&mut track.slots, at);
            Ok(at)
        }
        SAMPLER | GRANULAR => {
            let old = track.slots[0];
            let first = if old.sample == 0 {
                Slot {
                    sample,
                    root,
                    mode: if track.kind == SAMPLER {
                        ONE_SHOT
                    } else {
                        GATE
                    },
                    attack: if track.kind == GRANULAR { 20 } else { 0 },
                    release: if track.kind == SAMPLER { 20 } else { 300 },
                    ..Slot::EMPTY
                }
            } else {
                Slot { root, ..fresh(old) }
            };
            track.slots.fill(Slot::EMPTY);
            track.slots[0] = first;
            track.preset = SamplePath::EMPTY;
            Ok(0)
        }
        WAVETABLE => {
            let at = chosen.min(1);
            // The table's own settings stay, or those of the other one.
            let old = [track.slots[at], track.slots[1 - at]];
            let old = old.into_iter().find(|slot| slot.sample != 0);
            let new = old.unwrap_or(Slot {
                mode: GATE,
                release: 300,
                ..Slot::EMPTY
            });
            track.slots[at] = Slot { sample, ..new };
            track.preset = SamplePath::EMPTY;
            Ok(at)
        }
        _ => Err("this kind of track takes no single sample"),
    }
}

/// A new zone takes the keys nearest to its root from the zones next to it. What else was
/// set of those stays, also layers of one root.
fn give_keys(slots: &mut [Slot; SOUNDS], new: usize) {
    let root = slots[new].root;
    let others = || {
        let with_root = slots.iter().enumerate();
        let used = with_root.filter(move |(n, slot)| *n != new && slot.sample != 0);
        used.map(|(_, slot)| slot.root)
    };
    let below = others().filter(|other| *other < root).max();
    let above = others().filter(|other| *other > root).min();
    let middle = |low: u8, high: u8| ((u16::from(low) + u16::from(high)) / 2) as u8;
    let low = below.map_or(0, |below| middle(below, root) + 1);
    let high = above.map_or(127, |above| middle(root, above));
    for (n, slot) in slots.iter_mut().enumerate() {
        if n == new {
            (slot.low, slot.high) = (low, high);
        } else if slot.sample != 0 && Some(slot.root) == below {
            slot.high = slot.high.min(low.saturating_sub(1));
        } else if slot.sample != 0 && Some(slot.root) == above {
            slot.low = slot.low.max(high.saturating_add(1));
        }
    }
}

/// Forget the samples that no sound uses, and close the gaps they leave in the buffer.
/// Nothing may be sounding. Returns how much of the buffer is used now.
pub fn tidy(project: &mut Project, bank: &mut Bank, data: &mut [i16]) -> usize {
    let count = usize::from(project.sample_count).min(SAMPLES);
    // Which samples stay, a bit for each: the stack is too small for a table of numbers.
    let mut stays = [0u32; SAMPLES.div_ceil(32)];
    let number = |sample: u16| usize::from(sample).checked_sub(1).filter(|n| *n < count);
    for slot in project.tracks.iter().flat_map(|track| &track.slots) {
        if let Some(n) = number(slot.sample) {
            stays[n / 32] |= 1 << (n % 32);
        }
    }
    let mut kept = 0;
    for n in 0..count {
        if stays[n / 32] >> (n % 32) & 1 != 0 {
            project.samples[kept] = project.samples[n];
            bank[kept] = bank[n]; // never ahead of n
            kept += 1;
        }
    }
    // A sample's new number is how many of those before it stay.
    for slot in project.tracks.iter_mut().flat_map(|track| &mut track.slots) {
        let before = |n: usize| {
            let whole: u32 = stays[..n / 32].iter().map(|word| word.count_ones()).sum();
            whole + (stays[n / 32] & ((1 << (n % 32)) - 1)).count_ones()
        };
        slot.sample = number(slot.sample).map_or(0, |n| before(n) as u16 + 1);
    }
    bank[kept..].fill(SampleInfo::default());
    project.sample_count = kept as u16;
    // The names of those that went would count as a change of the project (#122).
    project.samples[kept..].fill(SamplePath::EMPTY);
    compact(&mut bank[..kept], data)
}

/// Close the gaps in the buffer that samples left which are in the bank no more. Returns how
/// much of the buffer is used now.
pub fn compact(bank: &mut [SampleInfo], data: &mut [i16]) -> usize {
    // Move the data down, lowest first, so nothing is written over before it moved.
    // Everything that was not moved yet starts at `from` or later.
    let (mut used, mut from) = (0, 0);
    loop {
        let next = (0..bank.len())
            .filter(|n| bank[*n].channels > 0 && bank[*n].start as usize >= from)
            .min_by_key(|n| bank[*n].start);
        let Some(n) = next else {
            break;
        };
        let (start, len) = (bank[n].start as usize, bank[n].values());
        data.copy_within(start..start + len, used);
        bank[n].start = used as u32;
        used += len;
        from = start + len.max(1);
    }
    used
}

/// The project has another list of samples than the bank was made for, as after an undo:
/// move each loaded sample to its new number. Those that weren't loaded are left empty, for
/// the caller to load.
pub fn rearrange(old: &[SamplePath], old_bank: &Bank, project: &Project, bank: &mut Bank) {
    let count = usize::from(project.sample_count).min(SAMPLES);
    bank.fill(SampleInfo::default());
    for (info, path) in bank.iter_mut().zip(&project.samples[..count]) {
        let was = old.iter().position(|old| old.as_str() == path.as_str());
        if let Some(was) = was {
            *info = old_bank[was];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EMPTY_BANK;
    use crate::project::boxed;

    #[test]
    fn names_in_order() {
        let mut names = ["b", "Kit 10", "kit 2", "A", "kit", "kit 02 x", ""];
        names.sort_by(|left, right| order(left, right));
        assert_eq!(names, ["", "A", "b", "kit", "kit 2", "kit 02 x", "Kit 10"]);
        // Numbers too long to count are all the same.
        let long = "99999999999999999999999.wav";
        assert_eq!(order(long, long), Ordering::Equal);
        assert_eq!(order("7.wav", long), Ordering::Less);
        assert!(is_sound("a.WAV"));
        for no in ["._a.wav", "wav", ".wav", "a.aif", "aöwav"] {
            assert!(!is_sound(no), "{no}");
        }
    }

    #[test]
    fn the_first_names_stay() {
        let mut kept = [SamplePath::EMPTY; 3];
        let mut count = 0;
        for name in ["5", "3", "9", "1", "4", "10"] {
            keep_first(&mut kept, &mut count, SamplePath::new(name).unwrap());
        }
        assert_eq!(kept.map(|path| path.as_str().to_string()), ["1", "3", "4"]);
    }

    #[test]
    fn a_new_zone_takes_keys_from_its_neighbours() {
        let mut project = boxed();
        let track = &mut project.tracks[0];
        track.kind = KEYS;
        for (n, root) in [48, 72, 72].into_iter().enumerate() {
            (track.slots[n].sample, track.slots[n].root) = (n as u16 + 1, root);
        }
        zones(&mut track.slots);
        // A second layer of the upper root.
        (track.slots[2].low, track.slots[2].high) = (track.slots[1].low, track.slots[1].high);
        track.slots[0].volume = 50;
        let at = put_sample(track, 0, 4, 60, true, false).unwrap();
        assert_eq!(at, 3);
        let got: Vec<_> = track.slots[..4]
            .iter()
            .map(|slot| (slot.low, slot.high))
            .collect();
        assert_eq!(got, [(0, 54), (67, 127), (67, 127), (55, 66)]);
        assert_eq!(track.slots[3].mode, LOOP);
        // One of a root that is there takes that zone's place, with its settings.
        track.slots[0].start = 10;
        assert_eq!(put_sample(track, 0, 5, 48, false, false), Ok(0));
        let first = track.slots[0];
        assert_eq!((first.sample, first.start, first.volume), (5, 0, 50));
        assert_eq!((first.low, first.high), (0, 54));
    }

    #[test]
    fn a_pad_keeps_its_settings_for_a_new_sample() {
        let mut project = boxed();
        let track = &mut project.tracks[0];
        track.kind = DRUMS;
        track.slots[3] = Slot {
            sample: 1,
            start: 5,
            end: 9,
            tune: 2,
            choke: 3,
            ..Slot::EMPTY
        };
        assert_eq!(put_sample(track, 3, 2, 60, false, false), Ok(3));
        let slot = track.slots[3];
        assert_eq!((slot.sample, slot.start, slot.end), (2, 0, 0));
        assert_eq!((slot.tune, slot.choke), (2, 3));
        assert_eq!(put_sample(track, 4, 2, 60, false, false), Ok(4));
        assert_eq!(track.slots[4].sample, 2);
        // Another sound for pad 4, which takes turns with it.
        assert_eq!(put_sample(track, 3, 9, 60, false, true), Ok(3));
        let other = track.slots[3 + PADS];
        assert_eq!((other.sample, other.tune, other.choke), (9, 2, 3));
        assert_eq!((track.turns(3), track.turns(4)), (2, 1));
        let mut last = u16::MAX;
        let mut before = None;
        for random in 0..20 {
            let picked = track.pick(3, random * 7 + 1, &mut last);
            assert!([3, 3 + PADS].contains(&picked));
            assert_ne!(before, Some(picked), "twice in a row");
            before = Some(picked);
        }
        // Replacing leaves only the new one.
        assert_eq!(put_sample(track, 3, 5, 60, false, false), Ok(3));
        assert_eq!(track.turns(3), 1);
    }

    #[test]
    fn keys_get_zones() {
        let mut slots = [Slot::EMPTY; SOUNDS];
        for (n, root) in [72, 48, 60, 60].into_iter().enumerate() {
            (slots[n].sample, slots[n].root) = (n as u16 + 1, root);
        }
        zones(&mut slots);
        let got: Vec<_> = slots[..4]
            .iter()
            .map(|slot| (slot.low, slot.high))
            .collect();
        assert_eq!(got, [(67, 127), (0, 54), (55, 66), (1, 0)]);
    }

    #[test]
    fn unused_samples_go() {
        let mut project = boxed();
        let mut bank = EMPTY_BANK;
        let mut data = vec![0; 100];
        // Loaded in another order than they are listed.
        for (name, start) in [("a", 20), ("b", 0), ("c", 50)] {
            let n = project.sample(name).unwrap();
            bank[n] = SampleInfo {
                start,
                frames: 5,
                channels: 2,
                ..SampleInfo::default()
            };
            data[start as usize..start as usize + 10].fill(n as i16 + 1);
        }
        project.tracks[0].slots[0].sample = 3;
        project.tracks[1].slots[0].sample = 1;
        assert_eq!(tidy(&mut project, &mut bank, &mut data), 20);
        assert_eq!(project.sample_count, 2);
        assert_eq!(project.samples[1].as_str(), "c");
        assert_eq!(project.tracks[0].slots[0].sample, 2);
        assert_eq!(project.tracks[1].slots[0].sample, 1);
        assert_eq!((bank[0].start, bank[1].start), (0, 10));
        assert_eq!(data[..20], [[1; 10], [3; 10]].concat());
    }

    #[test]
    fn a_project_is_as_before_once_a_trials_samples_are_gone() {
        let mut project = boxed();
        let mut bank = EMPTY_BANK;
        for (n, name) in ["/kick.wav", "/snare.wav"].into_iter().enumerate() {
            project.sample(name);
            project.tracks[0].slots[n].sample = n as u16 + 1;
        }
        let before = project.samples.map(|sample| sample.as_str().to_string());
        project.sample("/tried.wav");
        tidy(&mut project, &mut bank, &mut []);
        let after = project.samples.map(|sample| sample.as_str().to_string());
        assert!(before == after, "it would count as a change (#122)");
        assert_eq!(project.sample_count, 2);
    }

    /// More samples than one word of bits: the new numbers must still be right.
    #[test]
    fn many_samples_are_renumbered() {
        let mut project = boxed();
        let mut bank = EMPTY_BANK;
        let mut data = vec![0; 200];
        for n in 0..100 {
            assert_eq!(project.sample(&format!("{n}")), Some(n));
            bank[n] = SampleInfo {
                start: n as u32,
                frames: 1,
                channels: 1,
                ..SampleInfo::default()
            };
            data[n] = n as i16;
        }
        // Every third stays.
        let track = &mut project.tracks[0];
        for (place, n) in (0..100).step_by(3).enumerate() {
            track.slots[place].sample = n as u16 + 1;
        }
        assert_eq!(tidy(&mut project, &mut bank, &mut data), 34);
        for (place, n) in (0..100).step_by(3).enumerate() {
            let number = usize::from(project.tracks[0].slots[place].sample) - 1;
            assert_eq!(number, place);
            assert_eq!(project.samples[number].as_str(), format!("{n}"));
            assert_eq!(data[bank[number].start as usize], n as i16);
        }
    }

    #[test]
    fn samples_keep_their_place_when_the_list_changes() {
        let mut project = boxed();
        let old = ["/a.wav", "/b.wav"].map(|path| SamplePath::new(path).unwrap());
        let mut old_bank = EMPTY_BANK;
        (old_bank[0].channels, old_bank[0].start) = (1, 0);
        (old_bank[1].channels, old_bank[1].start) = (1, 100);
        // An undo gave a list with one of them at another number, and a third.
        project.sample("/b.wav").unwrap();
        project.sample("/c.wav").unwrap();
        let mut bank = EMPTY_BANK;
        rearrange(&old, &old_bank, &project, &mut bank);
        assert_eq!((bank[0].channels, bank[0].start), (1, 100));
        assert_eq!(bank[1].channels, 0);
    }
}
