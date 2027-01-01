use super::*;

fn path(path: &str) -> SamplePath {
    SamplePath::new(path).unwrap()
}

#[test]
fn each_part_gets_a_preset_that_suits_it() {
    let mut picks = Picks::NONE;
    let mut dice = Dice::new(3);
    for (name, kind) in [
        ("/Presets/Kits/One.json", DRUMS),
        ("/Presets/Deep Bass.json", KEYS),
        ("/Presets/Warm Pad.json", KEYS),
        ("/Presets/Choir.json", KEYS),
    ] {
        picks.offer(&mut dice, path(name), kind);
    }
    let chosen = picks.chosen.map(|path| {
        let name = path.as_str().rsplit('/').next().unwrap();
        name.to_string()
    });
    // Nothing says it is a lead: the one that isn't made for something else.
    let want = ["One.json", "Deep Bass.json", "Warm Pad.json", "Choir.json"];
    assert_eq!(chosen, want);
    assert!((0..PARTS).all(|part| picks.found(part)));
    assert!(!Picks::NONE.found(0));
}

fn record(seed: u32) -> Record {
    Record {
        seed,
        parts: [1, 2, 3, 4].map(|part| seed * 7 + part),
        paths: [SamplePath::EMPTY; PARTS],
    }
}

#[test]
fn parts_that_are_kept_stay_and_an_idea_comes_back_the_same() {
    let mut project = crate::project::boxed();
    project.clear();
    let notes =
        |project: &Project| [1, 2, 3].map(|part| project.tracks[part].patterns[0].notes().to_vec());
    let first = record(5);
    compose(&mut project, &first, [false, true, true, true], true);
    let (before, tempo) = (notes(&project), project.tempo);
    // Only the lead is written again.
    let mut second = first;
    second.parts[3] += 100;
    compose(&mut project, &second, [false, false, false, true], false);
    let after = notes(&project);
    assert_eq!(after[..2], before[..2]);
    assert_ne!(after[2], before[2]);
    assert_eq!(project.tempo, tempo);
    // And back.
    compose(&mut project, &first, [false, false, false, true], false);
    assert_eq!(notes(&project), before);
}

#[test]
fn hits_are_spread_evenly() {
    let hits = |of| {
        (0..16)
            .filter(|&step| euclid(step, of, 16, 0))
            .collect::<Vec<_>>()
    };
    assert_eq!(hits(4), [0, 4, 8, 12]);
    assert_eq!(hits(3), [0, 6, 11]);
}

#[test]
fn ideas_are_in_their_key_and_differ() {
    let mut project = crate::project::boxed();
    let mut tempos = Vec::new();
    for seed in 0..50 {
        project.clear();
        let track = &mut project.tracks[0];
        for (number, slot) in (1..).zip(&mut track.slots[..3]) {
            slot.sample = number;
        }
        project.samples[0] = path("/Kits/A/Hat.wav");
        project.samples[1] = path("/Kits/A/Kick 1.wav");
        project.samples[2] = path("/Kits/A/Snare.wav");
        compose(&mut project, &record(seed), [true; PARTS], true);
        tempos.push(project.tempo);
        // The snare is on the second and fourth beat, whichever pad it is on.
        let notes = project.tracks[0].patterns[0].notes();
        let snare = notes.iter().filter(|note| note.key == FIRST_PAD + 2);
        let starts = snare.map(|note| u32::from(note.start) / STEP);
        assert!(starts.eq([4, 12]));
        let scale = SCALES[usize::from(project.scale)].1;
        for track in &project.tracks[1..PARTS] {
            let pattern = &track.patterns[0];
            assert!(!pattern.notes().is_empty(), "{seed}");
            for note in pattern.notes() {
                assert!(u32::from(note.start) < pattern.ticks());
                let above = (note.key + 12 - project.root) % 12;
                assert!(scale >> above & 1 != 0, "{seed}: {}", note.key);
            }
        }
        assert!(project.tracks[PARTS].patterns[0].notes().is_empty());
    }
    tempos.sort_unstable();
    tempos.dedup();
    assert!(tempos.len() > 20);
}
