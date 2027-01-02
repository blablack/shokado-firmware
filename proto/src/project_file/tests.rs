use super::*;
use crate::glitch::{Glitch, GLITCHES};
use crate::modulation::{Lfo, LANES};
use crate::project::boxed;

#[test]
fn kept_work_remembers_its_name() {
    for name in ["My song 2", ""] {
        let mut project = boxed();
        project.tempo = 97;
        let mut text = std::string::String::new();
        write_kept(&project, Some(name), &mut text).unwrap();
        let mut back = boxed();
        read(&mut back, &text).unwrap();
        assert_eq!((back.tempo, kept_name(&text).as_str()), (97, name));
    }
}

fn text(project: &Project) -> String {
    let mut out = String::new();
    write(project, &mut out).unwrap();
    out
}

fn matrix_and_lane(track: &mut Track) {
    track.modulation.amounts[7][3] = -100;
    track.modulation.lfos[1].rate = 18;
    track.modulation.attack = 40;
    track.patterns[5].lanes[1][15] = -100;
}

fn same_matrix_and_lane(back: &Project, project: &Project) {
    assert_eq!(back.tracks[7].modulation, project.tracks[7].modulation);
    assert_eq!(back.tracks[7].patterns[5].lanes[1][15], -100);
}

/// A sound with nothing as usual.
fn full_slot() -> Slot {
    Slot {
        sample: 2,
        start: 9,
        tune: -50,
        end: 900_000,
        loop_from: 10,
        loop_to: 800_000,
        loop_fade: 25,
        beats: 7,
        attack: 1,
        decay: 2,
        release: 3,
        root: 4,
        low: 5,
        high: 6,
        softest: 7,
        hardest: 8,
        mode: LOOP,
        choke: 2,
        volume: 150,
        pan: 33,
        sustain: 40,
        filter: BAND_PASS,
        cutoff: 41,
        resonance: 42,
    }
}

fn same_song(back: &Project, project: &Project) {
    assert_eq!(back.tracks[7].play, project.tracks[7].play);
    assert_eq!(back.mixes, project.mixes);
    let typed = back.track_names.iter().map(SamplePath::as_str);
    assert!(typed.eq(project.track_names.iter().map(SamplePath::as_str)));
    let typed = back.scene_names.iter().map(SamplePath::as_str);
    assert!(typed.eq(project.scene_names.iter().map(SamplePath::as_str)));
    assert_eq!(back.scenes, project.scenes);
    assert_eq!(back.song[..2], project.song[..2]);
    let preset = back.tracks[7].preset;
    assert_eq!(preset.as_str(), "/Presets/My own/Soft keys.json");
}

#[test]
fn there_and_back() {
    let mut project = boxed();
    (project.tempo, project.swing) = (1337, 60);
    (project.root, project.scale) = (7, 2);
    assert_eq!(project.sample("/Kits/My kit/Kick 1.wav"), Some(0));
    assert_eq!(project.sample("/Kits/Grüße.wav"), Some(1));
    assert_eq!(project.sample("/Kits/My kit/Kick 1.wav"), Some(0));
    let track = &mut project.tracks[7];
    (track.kind, track.volume, track.pan, track.mute) = (KEYS, 80, -100, 1);
    track.priority = crate::project::LOW_PRIORITY;
    track.fault = 45;
    (track.voicing, track.glide) = (LEGATO, 120);
    track.preset = SamplePath::new("/Presets/My own/Soft keys.json").unwrap();
    track.play = Play {
        chords: true,
        arp: true,
        hold: true,
        chord: 1,
        inversion: 2,
        mode: 3,
        rate: 4,
        strum: 5,
        octaves: 1,
        gate: 100,
    };
    project.track_names[7] = SamplePath::new("Low end").unwrap();
    project.scene_names[1] = SamplePath::new("Chorus_2").unwrap();
    let mix = &mut project.mixes[15];
    mix.sound.kept = 1;
    mix.sound.reverb[1] = 40;
    mix.sound.delay[7] = 12;
    mix.sound.eq[8] = [-100, 4, 100];
    mix.sound.inserts[8][1] = Insert {
        kind: crate::effects::TAPE,
        on: true,
        settings: [1, 2, 3, 4],
        ..Insert::EMPTY
    };
    (
        mix.saved,
        mix.muted,
        mix.keeps,
        mix.comes_in,
        mix.transition,
    ) = (1, 130, 5, 1, 3);
    (mix.volume[7], mix.pan[0]) = (200, -100);
    track.slots[15] = full_slot();
    track.patterns[7].steps = 64;
    track.patterns[7].add(Note {
        start: 1535,
        length: 1,
        key: 127,
        velocity: 1,
        chance: 100,
        extra: 12,
    });
    let glitch = Glitch {
        repeats: 16,
        spacing: 2,
        level: 1,
        start: 95,
        backwards: 1,
        drop: -24,
    };
    assert!(track.patterns[7].set_glitch(0, glitch));
    matrix_and_lane(track);
    // An empty pattern that has a direction is saved too.
    track.patterns[6].direction = 2;
    project.scenes[3] = [7, 0, 0, 0, 0, 0, 0, 7];
    project.scene_count = 4;
    project.song[1] = Part {
        scene: 3,
        repeats: 8,
    };
    project.song_len = 2;
    (project.song_from, project.song_to) = (1, 2);
    let first = text(&project);
    let mut back = boxed();
    back.tempo = 1; // must not stay
    read(&mut back, &first).unwrap();
    assert_eq!(text(&back), first);
    assert_eq!(back.tracks[7].patterns[7].notes()[0].when(), 12);
    assert_eq!(back.tracks[7].patterns[6].direction, 2);
    same_matrix_and_lane(&back, &project);
    let pattern = &back.tracks[7].patterns[7];
    assert_eq!(pattern.glitch(&pattern.notes()[0]), glitch);
    assert_eq!(back.song_loop(), (1, 2));
    same_song(&back, &project);
    // Samples are numbered as they are used, so one that no sound plays is gone.
    let slot = Slot {
        sample: 1,
        ..project.tracks[7].slots[15]
    };
    assert_eq!(back.tracks[7].slots[15], slot);
    assert_eq!(back.samples[0].as_str(), "/Kits/Grüße.wav");
    assert_eq!(back.sample_count, 1);
}

const HEAD: &str = r#""shokado": "project", "version": 1"#;

#[test]
fn unknown_things_are_skipped() {
    let mut project = boxed();
    let file = format!(
        r#"{{{HEAD}, "reverb": 5, "tracks": [{{"track": 1, "colour": [3], "type": "multisample"}}],
            "tempo": 90.0}}"#
    );
    read(&mut project, &file).unwrap();
    assert_eq!((project.tempo, project.tracks[0].kind), (900, KEYS));
}

#[test]
fn damage_is_noticed() {
    let mut project = boxed();
    for bad in [
        "",
        "shokado 1\ntempo 900\n",
        "{}",
        r#"{"shokado": "project", "version": 2}"#,
        r#"{"shokado": "drumkit", "version": 1, "pads": []}"#,
    ] {
        assert!(read(&mut project, bad).is_err(), "{bad:?}");
    }
    for bad in [
        r#""tracks": [{"track": 9}]"#,
        r#""tracks": [{"type": "drumkit"}]"#,
        r#""tracks": [{"track": 1, "sound": {"pads": [{"slot": 257}]}}]"#,
        r#""tracks": [{"track": 1, "sound": {"pads": [{"sample": "/a.wav"}]}}]"#,
        r#""tracks": [{"track": 1, "patterns": [{"pattern": 1, "notes": [[0, 1]]}]}]"#,
        r#""scenes": [{"scene": 1, "patterns": [9]}]"#,
        r#""tempo": x"#,
        r#""swing": 999"#,
    ] {
        let file = format!("{{{HEAD}, {bad}}}");
        assert!(read(&mut project, &file).is_err(), "{bad}");
    }
    // Cut off anywhere, it is damaged.
    let file = text(&project);
    for length in 0..file.len() - 1 {
        if file.is_char_boundary(length) {
            assert!(read(&mut project, &file[..length]).is_err(), "{length}");
        }
    }
}

/// The largest file that a project can make still fits where it is put together.
#[test]
fn the_fullest_project_fits() {
    let mut project = boxed();
    for n in 0..SAMPLES {
        let path = format!("/{n:0>width$}", width = SAMPLE_PATH - 1);
        assert_eq!(project.sample(&path), Some(n));
    }
    (project.tempo, project.swing) = (u16::MAX, u8::MAX);
    let slot = Slot {
        sample: u16::MAX,
        start: i32::MAX as u32,
        tune: i16::MIN,
        end: i32::MAX as u32,
        loop_from: i32::MAX as u32,
        loop_to: i32::MAX as u32,
        loop_fade: u8::MAX,
        beats: u8::MAX,
        attack: u16::MAX,
        decay: u16::MAX,
        release: u16::MAX,
        root: u8::MAX,
        low: u8::MAX,
        high: u8::MAX,
        softest: u8::MAX,
        hardest: u8::MAX,
        mode: u8::MAX,
        choke: u8::MAX,
        volume: u8::MAX,
        pan: i8::MIN,
        sustain: u8::MAX,
        filter: u8::MAX,
        cutoff: u8::MAX,
        resonance: u8::MAX,
    };
    let note = Note {
        start: u16::MAX,
        length: u16::MAX,
        key: u8::MAX,
        velocity: u8::MAX,
        chance: u8::MAX,
        extra: 0,
    };
    for track in &mut project.tracks {
        (track.kind, track.volume, track.pan, track.mute) = (u8::MAX, u8::MAX, i8::MIN, u8::MAX);
        track.slots = [slot; SOUNDS];
        track.modulation = Modulation {
            pressure: 3,
            slide: 0,
            amounts: [[-100; 8]; 8],
            lfos: [Lfo {
                shape: 255,
                rate: 255,
                restart: 255,
            }; 2],
            attack: u16::MAX,
            decay: u16::MAX,
        };
        for pattern in &mut track.patterns {
            pattern.steps = u16::MAX;
            pattern.direction = u8::MAX;
            pattern.lanes = [[-100; POINTS]; LANES];
            while pattern.add(note) {}
            // Every note glitched in every way.
            let glitch = Glitch {
                repeats: 16,
                spacing: 2,
                level: 2,
                start: 95,
                backwards: 1,
                drop: -24,
            };
            assert!(pattern.set_glitch(0, glitch));
            pattern.glitches = [glitch; GLITCHES];
            for (at, note) in pattern.notes.iter_mut().enumerate() {
                note.set_glitch_number((at % GLITCHES) as u8 + 1);
            }
        }
    }
    project.scenes = [[u8::MAX; TRACKS]; SCENES];
    project.scene_count = SCENES as u8;
    let part = Part {
        scene: u8::MAX,
        repeats: u8::MAX,
    };
    (project.song, project.song_len) = ([part; SONG], SONG as u8);
    let length = text(&project).len();
    assert!(length <= TEXT_MAX, "{length}");
}

#[test]
fn what_the_screens_add_is_kept() {
    let mut project = boxed();
    (project.solo, project.tempo) = (0b1000_0001, 1337);
    project.inserts[8][1] = Insert {
        kind: crate::effects::COMPRESSOR,
        on: true,
        settings: [1, 2, 3, 100],
        ping_pong: true,
        key: 5,
    };
    project.sends.reverb[7] = 100;
    project.sends.delay[0] = 3;
    (project.sends.returns, project.sends.ping_pong) = ([1, 2, 3, 4, 5, 6], true);
    project.sends.loud = true;
    (project.sends.delay_type, project.sends.flutter) = (1, 30);
    project.sends.delay_tone = 60;
    (project.sends.fill[2], project.sends.fill[8]) = (6, 1);
    (project.sends.eq[0], project.sends.eq[8]) = ([-100, 4, 100], [8, 0, -8]);
    let track = &mut project.tracks[2];
    (track.kind, track.output, track.volume) = (WAVETABLE, OUT_1, 0);
    track.own = crate::instrument::usual(WAVETABLE);
    track.own[0] = 123;
    let mut back = boxed();
    read(&mut back, &text(&project)).unwrap();
    assert_eq!((back.solo, back.tempo), (project.solo, 1337));
    assert_eq!(back.inserts, project.inserts);
    assert_eq!(back.sends, project.sends);
    let again = &back.tracks[2];
    assert_eq!(
        (again.kind, again.output, again.volume),
        (WAVETABLE, OUT_1, 0)
    );
    assert_eq!(again.own, project.tracks[2].own);
    for volume in 0..=200 {
        project.tracks[0].volume = volume;
        read(&mut back, &text(&project)).unwrap();
        assert_eq!(back.tracks[0].volume, volume);
    }
}

/// A new project is a JSON file that any tool can read.
#[test]
fn a_project_is_json() {
    let written = text(&boxed());
    assert!(
        written.starts_with("{\n\"shokado\": \"project\",\n\"version\": 1,"),
        "{written}"
    );
}

#[test]
fn a_resonator_comes_back_from_the_file() {
    let mut project = boxed();
    project.tracks[2].make_resonator();
    project.tracks[2].own[crate::instrument::MODEL] = 2;
    project.tracks[2].slots[0].volume = 80;
    let mut read_back = boxed();
    read(&mut read_back, &text(&project)).expect("reads");
    let (was, is) = (&project.tracks[2], &read_back.tracks[2]);
    assert_eq!((is.kind, is.own), (was.kind, was.own));
    assert!(is.slots[0] == was.slots[0]);
}

/// Another project is opened into the same memory, and has nothing of the one before.
#[test]
fn nothing_of_the_project_before_stays() {
    let mut project = boxed();
    let pattern = &mut project.tracks[1].patterns[3];
    pattern.direction = crate::when::BACKWARDS;
    pattern.glitches[2].repeats = 4;
    read(&mut project, &text(&boxed())).unwrap();
    assert!(crate::history::bytes(&project) == crate::history::bytes(&boxed()));
}
