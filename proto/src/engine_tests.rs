use super::*;
use crate::click;
use crate::glitch::Glitch;
use crate::modulation as matrix;
use crate::project::boxed;
use crate::sidechain::code;
use crate::transition::{Coming, Way};
use crate::{instrument, slices, transition, when};

const HIGH: i16 = 16384;

/// A project with a kit on track 0: pad 0 is a long steady value, pad 1 a short one, and
/// pad 2 a ramp.
struct Setup {
    project: Box<Project>,
    bank: Bank,
    data: Vec<i16>,
    engine: Box<Engine>,
}

impl Setup {
    fn new() -> Self {
        let mut project = boxed();
        let mut bank = EMPTY_BANK;
        let mut data = Vec::new();
        let ramp: Vec<i16> = (0..1000).map(|n| n * 16).collect();
        for (n, sample) in [vec![HIGH; 96_000], vec![HIGH; 100], ramp]
            .into_iter()
            .enumerate()
        {
            bank[n] = SampleInfo {
                start: data.len() as u32,
                frames: sample.len() as u32,
                channels: 1,
                loop_start: 0,
                loop_end: 0,
                rate: 48_000,
                file_rate: 48_000,
                head: 0,
                stored: 0,
                waves: 0,
            };
            data.extend(sample);
            project.tracks[0].slots[n].sample = n as u16 + 1;
        }
        let mut engine = Box::new(Engine::new());
        engine.set_loudness(20);
        Self {
            project,
            bank,
            data,
            engine,
        }
    }

    /// The left side of the next moments, with 1 as full scale of the sample.
    fn hear(&mut self, count: usize) -> Vec<f32> {
        let source = Source {
            project: &self.project,
            bank: &self.bank,
            data: &self.data,
            streamed: crate::stream::Streamed::NONE,
        };
        (0..count)
            .map(|_| self.engine.next(&source)[0] as f32 / (0.2 * 2_147_483_392.0))
            .collect()
    }

    fn on(&mut self, key: u8) {
        self.on_track(0, key);
    }

    fn on_track(&mut self, track: usize, key: u8) {
        let source = Source {
            project: &self.project,
            bank: &self.bank,
            data: &self.data,
            streamed: crate::stream::Streamed::NONE,
        };
        self.engine.note_on(&source, track, key, 127);
    }

    fn off(&mut self, key: u8) {
        let source = Source {
            project: &self.project,
            bank: &self.bank,
            data: &self.data,
            streamed: crate::stream::Streamed::NONE,
        };
        self.engine.note_off(&source, 0, key);
    }

    /// Track 0 as keys: one long sound over all of them, at its own speed on key 60.
    fn keys(voicing: u8, glide: u16) -> Self {
        let mut setup = Self::new();
        let track = &mut setup.project.tracks[0];
        (track.kind, track.voicing, track.glide) = (KEYS, voicing, glide);
        track.slots.fill(Slot::EMPTY);
        track.slots[0] = Slot {
            sample: 1,
            mode: GATE,
            ..Slot::EMPTY
        };
        setup
    }

    /// The notes being played, not those dying away, with their voices' ages.
    fn playing_now(&self) -> Vec<(u8, u32)> {
        let voices = self.engine.voices.iter();
        let mut now: Vec<(u8, u32)> = voices
            .filter(|voice| voice.sounds() && voice.stage != Stage::Release)
            .map(|voice| (voice.key, voice.age))
            .collect();
        now.sort_unstable();
        now
    }

    /// How many octaves above its own speed the newest note runs.
    fn octaves(&self) -> f32 {
        let voice = self.engine.voices.iter().max_by_key(|voice| voice.age);
        (voice.unwrap().step as f32 / 4_294_967_296.0).log2()
    }

    fn sounding(&self) -> usize {
        self.engine
            .voices
            .iter()
            .filter(|voice| voice.stage != Stage::Off)
            .count()
    }

    fn note(&mut self, pattern: usize, step: u32, key: u8) {
        self.project.tracks[0].patterns[pattern].add(Note {
            start: (step * STEP) as u16,
            length: STEP as u16,
            key,
            velocity: 127,
            chance: 100,
            extra: 0,
        });
    }

    /// The moments at which a sound starts.
    fn starts(&mut self, count: usize) -> Vec<usize> {
        let out = self.hear(count);
        (0..count)
            .filter(|n| out[*n] > 0.25 && (*n == 0 || out[n - 1] <= 0.25))
            .collect()
    }
}

#[test]
fn the_engine_built_in_place() {
    // Over memory that holds rubbish, so that a field that isn't written shows.
    let mut place = Box::new(core::mem::MaybeUninit::<Engine>::uninit());
    // Safe: any bytes are fine where nothing is read yet.
    unsafe { place.as_mut_ptr().write_bytes(0x01, 1) };
    let built = format!("{:?}", Engine::new_in(&mut place));
    assert_eq!(built, format!("{:?}", Engine::new()));
}

#[test]
fn a_sample_plays_once_as_it_is() {
    let mut setup = Setup::new();
    setup.on(FIRST_PAD + 1);
    let out = setup.hear(200);
    assert!(
        out[..100].iter().all(|x| (x - 0.5).abs() < 0.001),
        "{out:?}"
    );
    assert!(out[100..].iter().all(|x| *x == 0.0));
    assert_eq!(setup.sounding(), 0);
}

#[test]
fn loudness_never_passes_the_limit() {
    let mut setup = Setup::new();
    setup.engine.set_loudness(100);
    for _ in 0..30 {
        setup.on(FIRST_PAD);
    }
    let out = setup.hear(1000);
    assert!(out.iter().all(|x| *x <= 1.0));
    assert!((0.78..0.82).contains(&out[999]), "turned down, not bent");
}

#[test]
fn silent_pads_and_tracks() {
    let mut setup = Setup::new();
    setup.on(FIRST_PAD + 9);
    setup.on(3);
    assert_eq!(setup.sounding(), 0);
    setup.project.tracks[0].mute = 1;
    setup.on(FIRST_PAD);
    assert!(setup.hear(100).iter().all(|x| *x == 0.0));
}

#[test]
fn tuning_changes_the_speed() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[2].tune = 1200;
    setup.on(FIRST_PAD + 2);
    let out = setup.hear(400);
    // Twice as fast, so twice as steep.
    let want = |n: usize| (n * 2 * 16) as f32 / 32768.0;
    assert!((out[100] - want(100)).abs() < 0.001, "{}", out[100]);
    setup.hear(200);
    assert_eq!(setup.sounding(), 0);
}

#[test]
fn keys_follow_the_note() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    for (n, slot) in setup.project.tracks[0].slots.iter_mut().enumerate().take(3) {
        (slot.low, slot.high, slot.root) = ((n as u8) * 20, n as u8 * 20 + 19, 50);
    }
    // Key 45 is in the third zone, the ramp, five semitones below its root.
    setup.on(45);
    assert_eq!(setup.project.tracks[0].slot_for(45, 100), Some(2));
    let out = setup.hear(300);
    let want = 200.0 * 2f32.powf(-5.0 / 12.0) * 16.0 / 32768.0;
    assert!((out[200] - want).abs() < 0.001, "{}", out[200]);
}

#[test]
fn a_held_sound_stops_when_let_go() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[0].mode = GATE;
    setup.on(FIRST_PAD);
    setup.hear(1000);
    setup.off(FIRST_PAD);
    let out = setup.hear(2000);
    assert!(out.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 0.02));
    assert_eq!(setup.sounding(), 0);
}

#[test]
fn a_loop_goes_on() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[1].mode = LOOP;
    setup.on(FIRST_PAD + 1);
    let out = setup.hear(5000);
    // It only dips where it goes round, as it is a loop over the whole file.
    assert!(out.iter().all(|x| *x < 0.501));
    let level = out.iter().filter(|x| (*x - 0.5).abs() < 0.001).count();
    assert!(level > out.len() * 3 / 4, "{level}");
    assert_eq!(setup.sounding(), 1);
    setup.off(FIRST_PAD + 1);
    setup.hear(2000);
    assert_eq!(setup.sounding(), 0);
}

/// The end of a loop is blended into what leads up to its start.
#[test]
fn a_loop_is_crossfaded() {
    let mut setup = Setup::new();
    let slot = &mut setup.project.tracks[0].slots[2];
    (slot.mode, slot.loop_from, slot.loop_to) = (LOOP, 200, 600);
    let step = 16.0 / 32768.0;
    let jumps = |out: &[f32]| {
        out.windows(2)
            .filter(|two| two[1] < two[0] - 2.0 * step)
            .count()
    };
    // Without asking for it there is a short one, over an eighth of this short loop, so
    // there is no jump all at once back to the start (#67).
    setup.on(FIRST_PAD + 2);
    let least = setup.hear(3000);
    let biggest = least
        .windows(2)
        .map(|two| two[0] - two[1])
        .fold(0.0f32, f32::max);
    assert!(biggest < 20.0 * step, "{}", biggest / step);
    assert!(jumps(&least) > 6);

    // A quarter of the loop: from 500 on, what leads up to 200 comes in.
    let mut setup = Setup::new();
    let slot = &mut setup.project.tracks[0].slots[2];
    (slot.mode, slot.loop_from, slot.loop_to, slot.loop_fade) = (LOOP, 200, 600, 25);
    setup.on(FIRST_PAD + 2);
    let soft = setup.hear(3000);
    assert_eq!(soft[..250], least[..250], "as it was before the crossfade");
    assert!((soft[599] - 199.0 * step).abs() < 0.001, "{}", soft[599]);
    assert!((soft[600] - 200.0 * step).abs() < 0.001, "{}", soft[600]);
    // No step is bigger than the fade's own way down: 400 moments of ramp over 100.
    let steepest = soft.windows(2).map(|two| (two[1] - two[0]).abs());
    assert!(steepest.fold(0.0, f32::max) < 5.0 * step);

    // Nothing to blend with before a loop at the very start: it fades out and in again.
    let mut setup = Setup::new();
    let slot = &mut setup.project.tracks[0].slots[2];
    (slot.mode, slot.loop_from, slot.loop_to, slot.loop_fade) = (LOOP, 0, 400, 25);
    setup.on(FIRST_PAD + 2);
    let out = setup.hear(1000);
    assert!((out[200] - 200.0 * step).abs() < 0.001, "{}", out[200]);
    assert!(
        out[399].abs() < 0.001 && out[400].abs() < 0.001,
        "{}",
        out[399]
    );
    let biggest = out.windows(2).map(|two| (two[1] - two[0]).abs());
    assert!(biggest.fold(0.0, f32::max) < 5.0 * step);
}

/// A sound can end early, and have a loop of its own.
#[test]
fn a_sound_has_its_own_end_and_loop() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[2].end = 100;
    setup.on(FIRST_PAD + 2);
    let out = setup.hear(300);
    assert!(out[99] > 0.0);
    assert!(out[100..].iter().all(|x| *x == 0.0));

    let slot = &mut setup.project.tracks[0].slots[2];
    (slot.end, slot.mode, slot.loop_from, slot.loop_to) = (0, LOOP, 10, 20);
    setup.on(FIRST_PAD + 2);
    let out = setup.hear(1000);
    // The ramp rises by 16 a moment.
    let top = 20.0 * 16.0 / 32768.0;
    assert!(out[500..].iter().all(|x| *x > 0.0 && *x < top));
}

#[test]
fn envelope() {
    let mut setup = Setup::new();
    let slot = &mut setup.project.tracks[0].slots[0];
    (slot.attack, slot.decay, slot.sustain) = (10, 20, 50);
    setup.on(FIRST_PAD);
    let out = setup.hear(3000);
    assert!((out[240] - 0.25).abs() < 0.01, "half way up: {}", out[240]);
    assert!((out[480] - 0.5).abs() < 0.01, "the top: {}", out[480]);
    assert!((out[2999] - 0.25).abs() < 0.01, "the rest: {}", out[2999]);
}

#[test]
fn choke() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[0].choke = 1;
    setup.project.tracks[0].slots[2].choke = 1;
    setup.on(FIRST_PAD);
    setup.hear(100);
    setup.on(FIRST_PAD + 2);
    setup.hear(200);
    assert_eq!(setup.sounding(), 1);
}

#[test]
fn too_many_fade_the_oldest() {
    let mut setup = Setup::new();
    for n in 0..100 {
        setup.on(FIRST_PAD);
        setup.hear(10);
        assert!(setup.sounding() <= VOICES, "{n}");
    }
    setup.hear(200);
    assert_eq!(setup.sounding(), MOST);
}

#[test]
fn taking_too_long_fades_out_the_oldest() {
    let mut setup = Setup::new();
    for key in 0..16_u8 {
        setup.project.tracks[0].slots[usize::from(key)].sample = 1;
        setup.on(FIRST_PAD + key);
    }
    setup.hear(32);
    // Half over the time there is: 16 * 75 / 150 are left.
    setup.engine.keep_up(150);
    assert_eq!(setup.engine.dropped(), 8);
    // The next timing still has the fade in it.
    setup.engine.keep_up(150);
    assert_eq!(setup.engine.dropped(), 8);
    setup.hear(200);
    assert_eq!(setup.sounding(), 8);
    assert!(setup
        .engine
        .voices
        .iter()
        .all(|voice| voice.stage == Stage::Off || voice.key >= FIRST_PAD + 8));
    // And no more than that are started.
    setup.on(FIRST_PAD);
    setup.hear(200);
    assert_eq!(setup.sounding(), 8);
}

#[test]
fn a_few_sounds_are_never_faded_out() {
    let mut setup = Setup::new();
    for key in 0..8_u8 {
        setup.project.tracks[0].slots[usize::from(key)].sample = 1;
        setup.on(FIRST_PAD + key);
    }
    setup.hear(32);
    setup.engine.keep_up(1000);
    setup.hear(200);
    assert_eq!(setup.sounding(), FEWEST);
}

#[test]
fn room_to_spare_allows_more_again() {
    let mut setup = Setup::new();
    for key in 0..16_u8 {
        setup.project.tracks[0].slots[usize::from(key)].sample = 1;
    }
    (0..8).for_each(|key| setup.on(FIRST_PAD + key));
    setup.hear(32);
    setup.engine.keep_up(100);
    setup.engine.keep_up(100);
    setup.hear(200);
    let most = setup.sounding();
    assert_eq!(most, 6);
    // Nothing is learned from a quiet moment that isn't at the limit.
    setup.engine.cut();
    setup.engine.keep_up(1);
    (0..16).for_each(|key| setup.on(FIRST_PAD + key));
    setup.hear(200);
    assert_eq!(setup.sounding(), most);
    setup.engine.keep_up(30);
    (0..16).for_each(|key| setup.on(FIRST_PAD + key));
    setup.hear(200);
    assert_eq!(setup.sounding(), most + 1);
}

#[test]
fn filters_let_the_right_part_through() {
    // A steady value is as low as it gets.
    for (filter, want) in [(LOW_PASS, 0.5), (HIGH_PASS, 0.0), (BAND_PASS, 0.0)] {
        let mut setup = Setup::new();
        let slot = &mut setup.project.tracks[0].slots[0];
        (slot.filter, slot.cutoff, slot.resonance) = (filter, 50, 50);
        setup.on(FIRST_PAD);
        let out = setup.hear(9000);
        assert!((out[8999] - want).abs() < 0.01, "{filter}: {}", out[8999]);
    }
}

#[test]
fn steps_are_on_time() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.note(0, 4, FIRST_PAD + 1);
    setup.engine.play(&setup.project, false);
    // At 120 a step is 6000 moments, and the pattern of 16 steps 96000.
    assert_eq!(setup.starts(150_000), [0, 24_000, 96_000, 120_000]);
}

#[test]
fn odd_tempo_does_not_drift() {
    let mut setup = Setup::new();
    setup.project.tempo = 1337;
    setup.note(0, 0, FIRST_PAD + 1);
    setup.engine.play(&setup.project, false);
    let starts = setup.starts(1_000_000);
    let bar = 48_000.0 * 60.0 * 4.0 / 133.7;
    for (n, at) in starts.iter().enumerate() {
        assert!((*at as f64 - n as f64 * bar).abs() <= 1.0, "{n}: {at}");
    }
    assert_eq!(starts.len(), 12);
}

#[test]
fn notes_past_a_shortened_patterns_end_are_silent() {
    let mut setup = Setup::new();
    let pattern = &mut setup.project.tracks[0].patterns[0];
    pattern.add(Note {
        start: (18 * STEP) as u16,
        length: STEP as u16,
        key: FIRST_PAD,
        velocity: 127,
        chance: 100,
        extra: 0,
    });
    setup.engine.play(&setup.project, false);
    // Two bars at 120: the note would come round in both.
    assert!(setup.hear(192_000).iter().all(|value| *value == 0.0));
}

#[test]
fn swing_delays_every_second_step() {
    let mut setup = Setup::new();
    setup.project.swing = 75;
    for step in 0..4 {
        setup.note(0, step, FIRST_PAD + 1);
    }
    setup.engine.play(&setup.project, false);
    assert_eq!(setup.starts(24_000), [0, 9000, 12_000, 21_000]);
}

/// Which parts a song of five plays, one after the other, from this one on.
fn parts_of(from: u8, to: u8, first: usize) -> Vec<usize> {
    let mut setup = Setup::new();
    setup.project.song_len = 5;
    (setup.project.song_from, setup.project.song_to) = (from, to);
    setup.engine.play(&setup.project, true);
    setup.engine.seek(&setup.project, first as u32 * BAR);
    setup.hear(100);
    let mut parts = Vec::new();
    for _ in 0..8 {
        parts.extend(setup.engine.part());
        setup.hear(96_000);
    }
    parts
}

#[test]
fn a_song_repeats_what_the_loop_says() {
    assert_eq!(parts_of(0, 0, 0), [0, 1, 2, 3, 4, 0, 1, 2]);
    assert_eq!(parts_of(1, 3, 0), [0, 1, 2, 1, 2, 1, 2, 1]);
    assert_eq!(parts_of(2, 0, 0), [0, 1, 2, 3, 4, 2, 3, 4]);
    assert_eq!(parts_of(3, 4, 0), [0, 1, 2, 3, 3, 3, 3, 3]);
    // Started behind it, the song goes on to its end, then into the loop.
    assert_eq!(parts_of(0, 2, 3), [3, 4, 0, 1, 0, 1, 0, 1]);
    // Numbers from a file, or from before parts were removed.
    assert_eq!(parts_of(9, 3, 0), [0, 1, 2, 3, 4, 4, 4, 4]);
    assert_eq!(parts_of(3, 2, 0), [0, 1, 2, 3, 3, 3, 3, 3]);
}

#[test]
fn a_new_pattern_waits_for_the_end() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.note(1, 8, FIRST_PAD + 1);
    setup.engine.play(&setup.project, false);
    let mut starts = setup.starts(30_000);
    setup.engine.queue(0, 1);
    starts.extend(setup.starts(120_000).iter().map(|n| n + 30_000));
    assert_eq!(starts, [0, 96_000 + 48_000]);
}

#[test]
fn a_song_goes_through_its_scenes() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.note(1, 4, FIRST_PAD + 1);
    setup.project.scenes[1][0] = 1;
    setup.project.song[0] = Part {
        scene: 0,
        repeats: 2,
    };
    setup.project.song[1] = Part {
        scene: 1,
        repeats: 1,
    };
    setup.project.song_len = 2;
    setup.engine.play(&setup.project, true);
    assert_eq!(
        setup.starts(390_000),
        [0, 96_000, 192_000 + 24_000, 288_000, 384_000]
    );
}

#[test]
fn stopping_stops() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.engine.play(&setup.project, false);
    setup.hear(100);
    setup.engine.stop();
    assert!(setup.starts(200_000).is_empty());
}

#[test]
fn recording() {
    for (when, step) in [(100, 0), (6100, 1), (8000, 1), (95_000, 0)] {
        let mut setup = Setup::new();
        setup.engine.play(&setup.project, false);
        let mut heard = setup.starts(when);
        setup.on(FIRST_PAD + 1);
        let start = (step * STEP) as u16;
        let got = setup
            .engine
            .record(&mut setup.project, 0, (FIRST_PAD + 1, 127), Timing::Grid);
        assert_eq!(got, Some((0, start)));
        heard.extend(setup.starts(200_000 - when).iter().map(|n| n + when));
        // Once as played, then on the step in each later round, and not twice in the first.
        let at = step as usize * 6000;
        // Sound is made 32 moments at a time.
        let mut want = vec![when.next_multiple_of(BLOCK)];
        // A hit just before the start of a round stands for that round.
        want.extend(
            [96_000 + at, 192_000 + at]
                .into_iter()
                .filter(|n| *n > when + 3000),
        );
        assert_eq!(heard, want, "{when}");
    }
}

/// Hit a pad after this many moments and record it as played. Returns when it sounded, then
/// and in the next round.
fn recorded(when: usize, swing: u8) -> (Setup, Vec<usize>) {
    let mut setup = Setup::new();
    setup.project.swing = swing;
    setup.engine.play(&setup.project, false);
    setup.hear(when);
    setup.on(FIRST_PAD + 1);
    let hit = (FIRST_PAD + 1, 127);
    let got = setup
        .engine
        .record(&mut setup.project, 0, hit, Timing::Played);
    assert!(got.is_some());
    let after = setup.starts(192_000 - when);
    let starts = after.iter().map(|n| n + when).collect();
    (setup, starts)
}

#[test]
fn as_played_a_note_stays_where_it_was() {
    // A tick is 250 moments, and a bar 96,000.
    for when in [3_100, 8_100, 94_900] {
        let (setup, starts) = recorded(when, 50);
        let start = setup.project.tracks[0].patterns[0].notes()[0].start;
        assert_eq!(usize::from(start), when / 250, "{when}");
        assert_eq!(
            starts.len(),
            2,
            "once as played, once a round later: {when}"
        );
        assert!((starts[1] - starts[0]).abs_diff(96_000) <= 250, "{when}");
    }
}

#[test]
fn swing_moves_no_note_that_was_recorded_as_played() {
    // The second sixteenth comes 12 ticks late at the most swing. A hit in those 12 ticks
    // goes to whichever is nearer, everything else back to where it was.
    for tick in 0..48 {
        let when = tick * 250 + 100;
        let (_, starts) = recorded(when, 75);
        assert_eq!(starts.len(), 2, "tick {tick}: {starts:?}");
        let moved = (starts[1] - starts[0]).abs_diff(96_000);
        let most = if (24..36).contains(&tick) { 7 } else { 1 };
        assert!(moved <= most * 250, "tick {tick}: {moved}");
    }
}

#[test]
fn what_was_just_recorded_is_not_heard_twice() {
    // A chord a little early, and with swing a hit after an off-beat's place but before its
    // sound.
    let chord = [FIRST_PAD + 1, FIRST_PAD + 2, FIRST_PAD + 3];
    for (when, swing) in [(5_000, 50), (6_600, 75), (8_600, 75), (95_000, 60)] {
        for timing in [Timing::Grid, Timing::Played] {
            let mut setup = Setup::new();
            setup.project.tracks[0].slots[3].sample = 1;
            setup.project.swing = swing;
            setup.engine.play(&setup.project, false);
            setup.hear(when);
            for key in chord {
                setup.on(key);
                let hit = (key, 127);
                setup.engine.record(&mut setup.project, 0, hit, timing);
            }
            // Each strike makes the engine a little older.
            setup.hear(6_000);
            assert_eq!(setup.engine.age, 3, "{when} {timing:?}");
            setup.hear(96_000);
            assert_eq!(setup.engine.age, 6, "a round later: {when} {timing:?}");
        }
    }
}

#[test]
fn as_played_the_same_hit_again_takes_the_place_of_the_first() {
    let mut setup = Setup::new();
    setup.engine.play(&setup.project, false);
    let mut now = 0;
    // Twice nearly the same, across the end of the round, then a different one.
    for (when, count) in [(95_500, 1), (96_700, 1), (99_700, 2)] {
        setup.hear(when - now);
        now = when;
        let hit = (FIRST_PAD, 100);
        setup
            .engine
            .record(&mut setup.project, 0, hit, Timing::Played);
        let notes = setup.project.tracks[0].patterns[0].notes();
        assert_eq!(notes.len(), count, "{when}");
    }
}

#[test]
fn nothing_is_recorded_when_stopped() {
    let mut setup = Setup::new();
    assert_eq!(
        setup
            .engine
            .record(&mut setup.project, 0, (FIRST_PAD, 100), Timing::Grid),
        None
    );
}

/// A project file can be edited by hand. Any number that is accepted must be safe to play.
#[test]
fn any_numbers_from_a_project_file_can_be_played() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    for round in 0..300 {
        let mut setup = Setup::new();
        // The smallest and largest numbers that fit, and some in between.
        let mut any =
            |most: u64| [0, 1, 2, most / 2, most - 1, most, random(most + 1)][random(7) as usize];
        let project = &mut setup.project;
        project.clear();
        (project.tempo, project.swing) = (any(65535) as u16, any(255) as u8);
        for n in 0..3 {
            assert_eq!(project.sample(&format!("/{n}.wav")), Some(n));
        }
        let track = &mut project.tracks[0];
        (track.kind, track.volume, track.pan) = (any(255) as u8, any(255) as u8, any(127) as i8);
        for slot in &mut track.slots[..3] {
            *slot = Slot {
                sample: any(128) as u16,
                tune: any(32767) as i16,
                attack: any(65535) as u16,
                decay: any(65535) as u16,
                release: any(65535) as u16,
                root: any(255) as u8,
                low: any(255) as u8,
                high: any(255) as u8,
                mode: any(255) as u8,
                choke: any(255) as u8,
                volume: any(255) as u8,
                pan: -(any(127) as i8),
                sustain: any(255) as u8,
                filter: any(255) as u8,
                cutoff: any(255) as u8,
                resonance: any(255) as u8,
                ..Slot::EMPTY
            };
        }
        track.patterns[0].steps = any(65535) as u16;
        for _ in 0..6 {
            assert!(track.patterns[0].add(Note {
                start: any(65535) as u16,
                length: any(65535) as u16,
                key: any(255) as u8,
                velocity: any(255) as u8,
                chance: any(255) as u8,
                extra: 0,
            }));
        }
        project.scene_count = 1;
        project.song_len = 1;
        project.song[0] = Part {
            scene: any(255) as u8,
            repeats: any(255) as u8,
        };

        let song = round % 2 == 0;
        setup.engine.play(&setup.project, song);
        for key in [0, FIRST_PAD, FIRST_PAD + 1, 255] {
            setup.on(key);
        }
        setup.hear(3000);
        setup.engine.queue_scene(&setup.project, 0);
        setup.off(FIRST_PAD);
        setup.hear(3000);
    }
}

#[test]
fn a_sample_plays_at_its_own_rate() {
    let mut setup = Setup::new();
    setup.bank[1].rate = 24_000;
    setup.on(FIRST_PAD + 1);
    // 100 moments at half the speed last 200.
    let out = setup.hear(300);
    let last = out.iter().rposition(|value| *value != 0.0).unwrap();
    assert!((190..=200).contains(&last), "{last}");
}

#[test]
fn a_hurried_pattern_starts_at_the_next_bar() {
    let mut setup = Setup::new();
    setup.project.tracks[0].patterns[0].steps = 64;
    setup.engine.play(&setup.project, false);
    setup.hear(1_000);
    setup.engine.queue(0, 1);
    setup.engine.at_next_bar();
    // Two seconds are a bar at 120 beats a minute, and the pattern is four.
    setup.hear(94_000);
    assert_eq!(setup.engine.pattern(0), 0);
    setup.hear(2_000);
    assert_eq!(setup.engine.pattern(0), 1);
}

fn keys_of(notes: &[(u8, u32)]) -> Vec<u8> {
    notes.iter().map(|note| note.0).collect()
}

#[test]
fn poly_plays_every_note() {
    let mut setup = Setup::keys(POLY, 500);
    setup.on(60);
    setup.on(64);
    assert_eq!(keys_of(&setup.playing_now()), [60, 64]);
    assert!((setup.octaves() - 4.0 / 12.0).abs() < 0.001, "no glide");
}

#[test]
fn mono_plays_one_note_and_drops_back() {
    let mut setup = Setup::keys(MONO, 0);
    setup.on(60);
    setup.hear(100);
    setup.on(64);
    setup.on(67);
    assert_eq!(keys_of(&setup.playing_now()), [67]);
    setup.hear(500);
    assert_eq!(setup.sounding(), 1, "the others have faded out");
    // The latest of those still held takes over, and starts again.
    let age = setup.playing_now()[0].1;
    setup.off(67);
    let [(key, newer)] = setup.playing_now()[..] else {
        panic!("one note");
    };
    assert!(key == 64 && newer > age);
    // Letting go of one that doesn't sound changes nothing.
    setup.off(60);
    assert_eq!(keys_of(&setup.playing_now()), [64]);
    setup.off(64);
    assert_eq!(setup.playing_now(), []);
}

#[test]
fn legato_goes_on_at_the_new_pitch() {
    let mut setup = Setup::keys(LEGATO, 0);
    setup.on(60);
    setup.hear(1000);
    let first = setup.playing_now()[0].1;
    setup.on(72);
    assert_eq!(setup.playing_now(), [(72, first)]);
    assert!((setup.octaves() - 1.0).abs() < 0.001);
    assert!(setup
        .engine
        .voices
        .iter()
        .any(|voice| voice.position >> 32 >= 1000));
    setup.off(72);
    assert_eq!(setup.playing_now(), [(60, first)]);
    assert!(setup.octaves().abs() < 0.001);
    setup.off(60);
    assert_eq!(setup.playing_now(), []);
    // With nothing held, the next one starts afresh.
    setup.on(72);
    assert!(setup.playing_now()[0].1 > first);
}

#[test]
fn glide_slides_between_held_notes() {
    for voicing in [MONO, LEGATO] {
        let mut setup = Setup::keys(voicing, 10);
        setup.on(60);
        setup.hear(1024);
        assert!(
            setup.octaves().abs() < 0.001,
            "the first has nowhere to come from"
        );
        setup.on(72);
        // 10 ms are 480 moments.
        setup.hear(256);
        let half_way = setup.octaves();
        assert!((0.3..0.8).contains(&half_way), "{voicing} {half_way}");
        setup.hear(512);
        assert!((setup.octaves() - 1.0).abs() < 0.001);
        // And back down.
        setup.off(72);
        setup.hear(1024);
        assert!(setup.octaves().abs() < 0.001);
        // Not from a note that was let go.
        setup.off(60);
        setup.on(48);
        assert!((setup.octaves() + 1.0).abs() < 0.001);
    }
}

/// In the sequencer it takes a note that runs into the next one.
#[test]
fn legato_in_the_sequencer() {
    for (length, one_voice) in [(STEP, false), (STEP + 1, true)] {
        let mut setup = Setup::keys(LEGATO, 0);
        for (start, key) in [(0, 60), (STEP, 72)] {
            setup.project.tracks[0].patterns[0].add(Note {
                start: start as u16,
                length: length as u16,
                key,
                velocity: 127,
                chance: 100,
                extra: 0,
            });
        }
        setup.engine.play(&setup.project, false);
        setup.hear(100);
        let first = setup.playing_now()[0].1;
        setup.hear(6000);
        let [(key, age)] = setup.playing_now()[..] else {
            panic!("one note");
        };
        assert_eq!((key, age == first), (72, one_voice), "length {length}");
    }
}

#[test]
fn a_tracks_insert_changes_only_that_track() {
    let dry = |insert: Insert, place: usize| {
        let mut setup = Setup::new();
        setup.project.inserts[place][0] = insert;
        setup.on(FIRST_PAD + 1);
        setup.hear(100)
    };
    let low = Insert {
        settings: [0, 0, 0, 100],
        ..crate::effects::chosen(crate::effects::FILTER)
    };
    let plain = dry(Insert::EMPTY, 0);
    let loudest = |sound: &[f32]| sound.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    // The filter on the track that plays, then on one that doesn't, then on the master.
    assert!(loudest(&dry(low, 0)) < 0.1 * loudest(&plain));
    assert_eq!(dry(low, 1), plain);
    assert!(loudest(&dry(low, TRACKS)) < 0.1 * loudest(&plain));
}

#[test]
fn a_silent_tracks_inserts_sleep_only_once_they_have_nothing_left_to_say() {
    let mut setup = Setup::new();
    setup.project.inserts[0][0] = crate::effects::chosen(crate::effects::DELAY);
    setup.engine.set_delay_memory(Box::leak(
        vec![0; crate::effects::MEMORY].into_boxed_slice(),
    ));
    let loudest = |sound: &[f32]| sound.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    setup.on(FIRST_PAD + 1);
    let first = setup.hear(400_000);
    // The echoes go on after the sound has gone, then die away.
    assert!(loudest(&first[10_000..100_000]) > 0.001);
    assert!(loudest(&first[390_000..]) < 0.000_1);
    // After the sleep, a new sound gets its echoes again, and nothing of the old ones.
    setup.on(FIRST_PAD + 1);
    let again = setup.hear(100_000);
    assert!(loudest(&again[10_000..]) > 0.001);
}

/// How loud pad 2 is after half a second, with this insert on a chain and pad 1 as well.
fn pad_2_with(insert: Insert, place: usize, kick: bool) -> Vec<f32> {
    let mut setup = Setup::new();
    setup.project.inserts[place][0] = insert;
    if kick {
        setup.on(FIRST_PAD);
    }
    setup.on(FIRST_PAD + 1);
    setup.hear(100)
}

#[test]
fn a_compressor_ducks_to_its_key() {
    let squeeze = |key: u8| Insert {
        settings: [0, 100, 50, 0],
        key,
        ..crate::effects::chosen(crate::effects::COMPRESSOR)
    };
    // Once the compressor has had a moment to act.
    let loudest = |sound: &[f32]| sound[48..].iter().fold(0.0f32, |most, x| most.max(x.abs()));
    let plain = pad_2_with(Insert::EMPTY, TRACKS, false);
    // Keyed to a pad that stays silent, and to a track that does: nothing happens.
    for key in [code(0, Some(5)), code(1, None)] {
        assert_eq!(pad_2_with(squeeze(key), TRACKS, false), plain);
        assert_eq!(pad_2_with(squeeze(key), 0, false), plain);
    }
    // Keyed to the pad itself, or to the whole track: it goes down, on track and master.
    for key in [code(0, Some(1)), code(0, None)] {
        for place in [0, TRACKS] {
            let ducked = pad_2_with(squeeze(key), place, false);
            assert!(loudest(&ducked) < 0.5 * loudest(&plain), "{key} {place}");
        }
    }
}

/// A take of `source`, as long as `bars`, of one steady pad on track 0.
fn take_of(source: u8, bars: u8, stop_after: Option<usize>) -> (usize, Vec<i16>) {
    let mut setup = Setup::new();
    let memory = Box::leak(vec![0; 2 * crate::resample::MOST_FRAMES].into_boxed_slice());
    // Safe: only read once the engine is done with it.
    let kept = unsafe { core::slice::from_raw_parts(memory.as_ptr(), memory.len()) };
    setup.engine.take.set_memory(memory);
    setup.engine.take.arm(source, bars);
    assert_eq!(setup.engine.take.finished(), None);
    setup.engine.play(&setup.project, false);
    setup.on(FIRST_PAD);
    match stop_after {
        Some(moments) => {
            setup.hear(moments);
            setup.engine.stop();
        }
        None => drop(setup.hear(400_000)),
    }
    let frames = setup.engine.take.finished().unwrap_or(0);
    (frames, kept[..2 * frames].to_vec())
}

#[test]
fn a_take_is_as_long_as_its_bars() {
    // A bar at 120 beats a minute is 2 seconds.
    for (bars, long) in [(1, 96_000), (2, 192_000)] {
        let (frames, sound) = take_of(crate::resample::MIX, bars, None);
        assert_eq!(frames, long);
        assert!(sound[200] > 1000, "{}", sound[200]);
    }
    // Track 1 by itself has the pad, track 2 has nothing.
    assert!(take_of(1, 1, None).1[200] > 1000);
    assert!(take_of(2, 1, None).1.iter().all(|value| *value == 0));
}

#[test]
fn stopping_ends_a_take() {
    let (frames, _) = take_of(crate::resample::MIX, 0, Some(5000));
    assert!((4900..=5100).contains(&frames), "{frames}");
}

#[test]
fn a_send_comes_back_after_the_sound_has_gone() {
    let later = |reverb: u8, delay: u8| {
        let mut setup = Setup::new();
        (setup.project.sends.reverb[0], setup.project.sends.delay[0]) = (reverb, delay);
        setup.engine.set_reverb_memory(Box::leak(
            vec![0.0; crate::reverb::MEMORY].into_boxed_slice(),
        ));
        setup.engine.set_delay_memory(Box::leak(
            vec![0; crate::effects::MEMORY].into_boxed_slice(),
        ));
        setup.on(FIRST_PAD + 1);
        let out = setup.hear(30_000);
        out[10_000..]
            .iter()
            .fold(0.0f32, |most, x| most.max(x.abs()))
    };
    assert_eq!(later(0, 0), 0.0);
    assert!(later(100, 0) > 0.001);
    assert!(later(0, 100) > 0.001);
}

#[test]
fn low_priority_goes_first_and_high_stays() {
    let mut setup = Setup::new();
    for (track, priority) in [HIGH_PRIORITY, NORMAL, LOW_PRIORITY]
        .into_iter()
        .enumerate()
    {
        setup.project.tracks[track].priority = priority;
        for key in 0..4_u8 {
            setup.project.tracks[track].slots[usize::from(key)].sample = 1;
            setup.on_track(track, FIRST_PAD + key);
        }
    }
    setup.hear(32);
    // 12 sounds, taking half over the time there is: 6 stay.
    setup.engine.keep_up(150);
    setup.hear(200);
    let left = |track| {
        let voices = setup.engine.voices.iter();
        voices
            .filter(|voice| voice.stage != Stage::Off && voice.track == track)
            .count()
    };
    assert_eq!([left(0), left(1), left(2)], [4, 2, 0]);
}

/// A beat at 120 BPM, in moments.
const BEAT_MOMENTS: usize = 24_000;

fn clicks(level: u8, count_in: u8, output: u8) -> click::Settings {
    click::Settings::new(level, count_in, output)
}

/// In which beats of what was heard there is any sound.
fn loud_beats(heard: &[f32]) -> Vec<bool> {
    heard
        .chunks(BEAT_MOMENTS)
        .map(|beat| beat.iter().any(|value| value.abs() > 0.01))
        .collect()
}

#[test]
fn the_metronome_clicks_on_every_beat_while_playing() {
    let mut setup = Setup::new();
    assert!(setup.hear(100).iter().all(|value| *value == 0.0));
    setup.engine.set_click(clicks(100, 0, 0));
    setup.engine.play(&setup.project, false);
    let heard = setup.hear(3 * BEAT_MOMENTS);
    assert_eq!(loud_beats(&heard), [true; 3]);
    // Short, so most of the beat is quiet.
    assert!(heard[2000..BEAT_MOMENTS].iter().all(|value| *value == 0.0));
    setup.engine.stop();
    setup.hear(2000);
    assert!(setup.hear(BEAT_MOMENTS).iter().all(|value| *value == 0.0));
}

#[test]
fn a_count_in_comes_before_the_first_tick() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[0].sample = 1;
    setup.note(0, 0, FIRST_PAD);
    // The metronome off: only the count-in clicks.
    setup.engine.set_click(clicks(0, 1, 0));
    setup.engine.play(&setup.project, false);
    setup.engine.count_in();
    let heard = setup.hear(4 * BEAT_MOMENTS - 100);
    assert_eq!(loud_beats(&heard), [true; 4]);
    assert!(heard[2000..BEAT_MOMENTS].iter().all(|value| *value == 0.0));
    assert_eq!((setup.engine.ticks(), setup.sounding()), (0, 0));
    setup.hear(1000);
    assert_eq!((setup.engine.counting(), setup.sounding()), (0, 1));
}

#[test]
fn a_note_just_before_the_end_of_a_count_in_is_recorded_as_the_first() {
    let mut setup = Setup::new();
    setup.engine.set_click(clicks(0, 1, 0));
    setup.engine.play(&setup.project, false);
    setup.engine.count_in();
    setup.hear(3 * BEAT_MOMENTS);
    let early = setup
        .engine
        .record(&mut setup.project, 0, (FIRST_PAD, 100), Timing::Grid);
    assert_eq!(early, None, "a whole beat early");
    setup.hear(BEAT_MOMENTS - 1000);
    let close = setup
        .engine
        .record(&mut setup.project, 0, (FIRST_PAD, 100), Timing::Grid);
    assert_eq!(close, Some((0, 0)));
}

#[test]
fn the_click_can_go_to_another_output() {
    let mut setup = Setup::new();
    setup.engine.set_click(clicks(100, 0, 2));
    setup.engine.play(&setup.project, false);
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    let mut apart = 0;
    for _ in 0..1000 {
        assert_eq!(setup.engine.next(&source), [0, 0]);
        let [first, second, third] = setup.engine.outputs();
        assert_eq!((first, third), ([0, 0], [0, 0]));
        apart += u32::from(second != [0, 0]);
    }
    assert!(apart > 500);
}

#[test]
fn a_track_sent_to_out_2_leaves_the_master_mix() {
    let mut setup = Setup::new();
    setup.project.tracks[0].output = OUT_2;
    setup.engine.set_loudness(50);
    setup.engine.set_volumes(100, [100, 100, 100]);
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    setup.engine.note_on(&source, 0, FIRST_PAD, 100);
    let mut heard = 0;
    for _ in 0..200 {
        let phones = setup.engine.next(&source);
        let [first, second, third] = setup.engine.outputs();
        assert_eq!((first, third), ([0, 0], [0, 0]));
        assert_eq!(second, phones, "the headphones hear it too");
        heard += u32::from(second != [0, 0]);
    }
    assert!(heard > 0);
}

#[test]
fn a_track_sent_to_out_1_takes_that_jack_from_the_master_mix() {
    let mut setup = Setup::new();
    setup.project.tracks[1].output = OUT_1;
    setup.engine.set_loudness(50);
    setup.engine.set_volumes(100, [100, 100, 100]);
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    // A track on Main plays: only the headphones hear it, though nothing plays on Out 1.
    setup.engine.note_on(&source, 0, FIRST_PAD, 100);
    let mut heard = 0;
    for _ in 0..200 {
        let phones = setup.engine.next(&source);
        assert_eq!(setup.engine.outputs(), [[0, 0]; 3]);
        heard += u32::from(phones != [0, 0]);
    }
    assert!(heard > 0);
}

#[test]
fn what_is_sent_to_out_1_is_on_it_and_on_the_headphones() {
    let mut setup = Setup::new();
    setup.project.tracks[0].output = OUT_1;
    setup.engine.set_loudness(50);
    setup.engine.set_volumes(100, [100, 100, 100]);
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    setup.engine.note_on(&source, 0, FIRST_PAD, 100);
    let mut heard = 0;
    for _ in 0..200 {
        let phones = setup.engine.next(&source);
        let [first, second, third] = setup.engine.outputs();
        assert_eq!((second, third), ([0, 0], [0, 0]));
        assert_eq!(first, phones);
        heard += u32::from(first != [0, 0]);
    }
    assert!(heard > 0);
}

#[test]
fn a_meter_shows_its_track_after_the_volume_and_then_falls() {
    let loudest = |volume: u8, pan: i8| {
        let mut setup = Setup::new();
        (setup.project.tracks[0].volume, setup.project.tracks[0].pan) = (volume, pan);
        setup.engine.set_volumes(100, [100, 100, 100]);
        let source = Source {
            project: &setup.project,
            bank: &setup.bank,
            data: &setup.data,
            streamed: crate::stream::Streamed::NONE,
        };
        setup.engine.note_on(&source, 0, FIRST_PAD, 100);
        for _ in 0..200 {
            setup.engine.next(&source);
        }
        assert_eq!(setup.engine.level(1), [0.0, 0.0], "nothing on that track");
        assert_eq!(setup.engine.level(REVERB_METER), [0.0, 0.0]);
        assert!(!setup.engine.clipping());
        (setup.engine.level(0), setup.engine.level(MASTER_METER))
    };
    let (full, master) = loudest(100, 0);
    assert!(full[0] > 0.0 && full == master);
    let (half, _) = loudest(50, 0);
    assert!(half[0] < full[0] * 0.6);
    let (left, _) = loudest(100, -100);
    assert!(left[0] > 0.0 && left[1] == 0.0);

    let mut setup = Setup::new();
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    setup.engine.note_on(&source, 0, FIRST_PAD, 100);
    for _ in 0..200 {
        setup.engine.next(&source);
    }
    let was = setup.engine.level(0)[0];
    // Cut off, its meter is 40 decibels down a second later.
    setup.engine.cut();
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    for _ in 0..48_000 {
        setup.engine.next(&source);
    }
    assert!(setup.engine.level(0)[0] < was * 0.02);
}

#[test]
fn each_output_has_its_volume_and_the_master_turns_all_of_them() {
    let mut setup = Setup::new();
    setup.engine.set_loudness(50);
    setup.engine.set_volumes(50, [50, 100, 100]);
    let source = Source {
        project: &setup.project,
        bank: &setup.bank,
        data: &setup.data,
        streamed: crate::stream::Streamed::NONE,
    };
    setup.engine.note_on(&source, 0, FIRST_PAD, 100);
    for _ in 0..100 {
        setup.engine.next(&source);
    }
    let phones = setup.engine.next(&source);
    let [first, ..] = setup.engine.outputs();
    assert!(phones[0] > 1000);
    assert!(
        (first[0] - phones[0] / 2).abs() <= 1,
        "{first:?} {phones:?}"
    );
}

#[test]
fn a_sound_starts_and_ends_where_it_is_told_to() {
    let mut setup = Setup::new();
    let slot = &mut setup.project.tracks[0].slots[2];
    (slot.start, slot.end) = (400, 800);
    setup.on(FIRST_PAD + 2);
    let heard = setup.hear(600);
    // The ramp's value there, once the click at the start is faded away.
    let ramp = |n: usize| (400 + n) as f32 * 16.0 / 32_768.0;
    let part = heard[100] / ramp(100);
    assert!((heard[200] / ramp(200) - part).abs() < 0.01 * part);
    assert!(
        heard[0].abs() < heard[60].abs() / 10.0,
        "no click at the start"
    );
    let jump = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(
        jump.fold(0.0, f32::max) < heard[200] / 20.0,
        "nor at the end"
    );
    assert_eq!(setup.sounding(), 0);
    assert!(heard[410..].iter().all(|value| value.abs() < 0.001));
}

#[test]
fn slices_are_played_by_the_pads() {
    let mut setup = Setup::new();
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (SAMPLER, instrument::usual(SAMPLER));
    track.slots.fill(Slot::EMPTY);
    track.slots[0].sample = 3;
    track.own[..2].copy_from_slice(&[0, 20]);
    slices::cut(track, &setup.bank[2], &setup.data);
    assert_eq!(slices::count(track), 20);
    setup.on(FIRST_PAD + 19);
    assert_eq!(setup.sounding(), 1, "more slices than pads are fine");
    setup.on(FIRST_PAD + 20);
    assert_eq!(setup.sounding(), 1, "there is no such slice");
    // Its own speed, and one slice stops the other.
    assert!(setup.octaves().abs() < 0.001);
    setup.on(FIRST_PAD);
    let first = setup.playing_now();
    assert_eq!(first.iter().filter(|note| note.0 == FIRST_PAD).count(), 1);
    setup.hear(200);
    assert_eq!(setup.sounding(), 0, "a slice is 50 moments long");
}

/// The loudest of the next moments.
fn loudest(heard: &[f32]) -> f32 {
    heard.iter().fold(0.0, |most, value| most.max(value.abs()))
}

#[test]
fn grains_sound_until_the_key_is_let_go() {
    let mut setup = Setup::keys(POLY, 0);
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (GRANULAR, instrument::usual(GRANULAR));
    track.slots[0].release = 10;
    setup.on(60);
    setup.on(67);
    // Longer than the sample itself: it never ends.
    let heard = setup.hear(150_000);
    assert!(loudest(&heard[140_000..]) > 0.05);
    assert!(loudest(&heard) < 4.0);
    assert_eq!(setup.sounding(), 2);
    let voices = 0..VOICES;
    let need = |voice| {
        setup
            .engine
            .need(voice, &setup.project, &setup.bank)
            .is_some()
    };
    assert!(!voices.into_iter().any(need), "the card isn't needed");
    setup.off(60);
    setup.off(67);
    setup.hear(2000);
    assert_eq!(setup.sounding(), 0);
    assert_eq!(loudest(&setup.hear(100)), 0.0);
    // Nothing of them is left to take the grains of the next notes.
    assert_eq!(setup.engine.made.clouds.count(), 0);
    setup.on(60);
    setup.hear(5000);
    setup.engine.cut();
    assert_eq!(setup.engine.made.clouds.count(), 0);
}

#[test]
fn a_wavetable_track_plays_in_tune_and_glides() {
    let mut setup = Setup::keys(MONO, 0);
    // One wave, a sine, as the only table.
    let sine = |n: usize| (n as f32 / 2048.0 * core::f32::consts::TAU).sin();
    let file: Vec<u8> = (0..2048).flat_map(|n| sine(n).to_le_bytes()).collect();
    let wav = crate::wav::Wav {
        rate: 48_000,
        channels: 1,
        sample: crate::wav::Sample::Float32,
        data: 0,
        frames: 2048,
    };
    let mut table = vec![0i16; crate::wavetable::FULL];
    let loaded = crate::wavetable::load(&wav, None, &mut table, |from, len| {
        Ok(&file[from..from + len])
    });
    assert_eq!(loaded, Ok(1));
    setup.bank[0] = SampleInfo {
        start: setup.data.len() as u32,
        frames: 2048,
        channels: 1,
        waves: 1,
        ..setup.bank[0]
    };
    setup.data.extend(table);
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (WAVETABLE, instrument::usual(WAVETABLE));
    track.own[instrument::MIX] = 0;
    let ups = |heard: &[f32]| {
        let up = heard
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0);
        up.count()
    };
    setup.on(45);
    let heard = setup.hear(48_000);
    let count = ups(&heard);
    assert!(
        (109..=111).contains(&count),
        "{count} for 110 Hz, {}",
        loudest(&heard)
    );
    setup.project.tracks[0].slots[0].tune = -1200;
    setup.on(45);
    assert!((54..=56).contains(&ups(&setup.hear(48_000))));
    setup.project.tracks[0].slots[0].tune = 0;
    setup.project.tracks[0].glide = 500;
    setup.on(57);
    let sliding = ups(&setup.hear(48_000));
    assert!(
        (150..218).contains(&sliding),
        "{sliding}: from 110 to 220 Hz"
    );
    assert!(ups(&setup.hear(48_000)) >= 219);
    // Without a table it is silent, not broken.
    setup.project.tracks[0].slots[0].sample = 0;
    setup.on(57);
    assert_eq!(loudest(&setup.hear(500)[100..]), 0.0);
}

/// A track of keys, played in these ways.
fn played(change: impl FnOnce(&mut Play)) -> Setup {
    let mut setup = Setup::keys(POLY, 0);
    change(&mut setup.project.tracks[0].play);
    setup
}

/// The speeds of what sounds and wasn't let go, as semitones from middle C.
fn semitones(setup: &Setup) -> Vec<i32> {
    let playing = |voice: &&Voice| matches!(voice.stage, Stage::Attack | Stage::Decay);
    let voices = setup.engine.voices.iter().filter(playing);
    let away = |voice: &Voice| (voice.target as f64 / (1_u64 << 32) as f64).log2() * 12.0;
    let mut found: Vec<i32> = voices.map(|voice| away(voice).round() as i32).collect();
    found.sort_unstable();
    found
}

#[test]
fn a_pad_plays_a_chord_and_lets_go_of_all_of_it() {
    let mut setup = played(|play| play.chords = true);
    setup.on(60);
    setup.hear(480);
    assert_eq!(semitones(&setup), [0, 3, 7]);
    setup.off(60);
    setup.hear(480);
    assert_eq!(semitones(&setup), []);
}

#[test]
fn a_strum_starts_one_after_the_other() {
    let mut setup = played(|play| (play.chords, play.strum) = (true, 4));
    setup.on(60);
    setup.hear(480);
    assert_eq!(semitones(&setup), [0]);
    setup.hear(960);
    assert_eq!(semitones(&setup), [0, 3]);
    // Let go before the last one.
    setup.off(60);
    setup.hear(4800);
    assert_eq!(semitones(&setup), []);
}

#[test]
fn mono_plays_one_chord_at_a_time_and_goes_back() {
    let mut setup = played(|play| play.chords = true);
    setup.project.tracks[0].voicing = MONO;
    setup.on(60);
    setup.hear(480);
    setup.on(62);
    setup.hear(480);
    assert_eq!(semitones(&setup), [2, 5, 8]);
    setup.off(62);
    setup.hear(480);
    assert_eq!(semitones(&setup), [0, 3, 7]);
}

#[test]
fn a_pattern_keeps_the_pad_and_plays_its_chord() {
    let mut setup = played(|play| play.chords = true);
    setup.note(0, 0, 60);
    setup.engine.play(&setup.project, false);
    setup.hear(480);
    assert_eq!(semitones(&setup), [0, 3, 7]);
    // The chord can be changed afterwards.
    setup.engine.stop();
    setup.project.tracks[0].play.chord = 4;
    setup.engine.play(&setup.project, false);
    setup.hear(480);
    assert_eq!(semitones(&setup), [0, 7]);
}

#[test]
fn the_arpeggiator_runs_while_the_sequencer_is_stopped() {
    let mut setup = played(|play| (play.arp, play.octaves, play.gate) = (true, 1, 50));
    setup.on(60);
    setup.on(64);
    // 120 beats a minute: a sixteenth is 6000 moments.
    let mut heard = Vec::new();
    for _ in 0..4 {
        setup.hear(1000);
        heard.push(semitones(&setup));
        setup.hear(3000);
        assert_eq!(semitones(&setup), [], "half of it is silent");
        setup.hear(2000);
    }
    assert_eq!(heard, [[0], [4], [0], [4]]);
    setup.off(60);
    setup.off(64);
    setup.hear(12_000);
    assert_eq!(semitones(&setup), []);
    assert!(!setup.engine.arps_run());
}

#[test]
fn hold_goes_on_until_stop() {
    let mut setup = played(|play| (play.arp, play.hold, play.gate) = (true, true, 100));
    setup.on(60);
    setup.hear(100);
    setup.off(60);
    setup.hear(49_000);
    assert_eq!(semitones(&setup).len(), 1);
    setup.engine.silence();
    setup.hear(48_000);
    assert_eq!(semitones(&setup), []);
}

#[test]
fn a_pattern_runs_the_arpeggiator() {
    let mut setup = played(|play| (play.arp, play.octaves, play.gate) = (true, 1, 90));
    setup.note(0, 0, 60);
    setup.note(0, 0, 67);
    for note in &mut setup.project.tracks[0].patterns[0].notes[..2] {
        note.length = 96;
    }
    setup.engine.play(&setup.project, false);
    let mut heard = Vec::new();
    for _ in 0..6 {
        setup.hear(1000);
        heard.push(semitones(&setup));
        setup.hear(5000);
    }
    assert_eq!(heard, [vec![0], vec![7], vec![0], vec![7], vec![], vec![]]);
}

#[test]
fn legato_glides_through_an_arpeggio() {
    let mut setup = played(|play| (play.arp, play.octaves, play.gate) = (true, 1, 100));
    (
        setup.project.tracks[0].voicing,
        setup.project.tracks[0].glide,
    ) = (LEGATO, 20);
    setup.on(60);
    setup.on(64);
    setup.hear(1000);
    let age = setup.engine.age;
    setup.hear(24_000);
    assert_eq!(setup.engine.age, age, "still the first sound");
}

#[test]
fn a_wavetable_note_starts_without_a_click() {
    let mut setup = played(|_| {});
    // A wave that starts at its loudest.
    let full: Vec<i16> = (0..crate::wavetable::FULL)
        .map(|n| ((std::f32::consts::TAU * n as f32 / 2048.0).cos() * 12_000.0) as i16)
        .collect();
    (setup.bank[0].waves, setup.data) = (1, full);
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (WAVETABLE, crate::instrument::usual(WAVETABLE));
    track.slots[1] = track.slots[0];
    setup.on(36);
    let heard = setup.hear(200);
    assert!(heard[0].abs() < 0.02 && heard[150].abs() > 0.1);
    let steps = heard.windows(2).map(|two| (two[1] - two[0]).abs());
    assert!(steps.fold(0.0, f32::max) < 0.02);
}

#[test]
fn a_chord_is_not_as_loud_as_all_its_notes() {
    let mut setup = played(|play| play.chords = true);
    setup.project.tracks[0].slots[0].volume = 50;
    setup.on(60);
    let level = setup.hear(480)[400];
    let one = f32::from(HIGH) / 32_768.0 * 0.5;
    assert!((level - one * 3.0 / 3.0_f32.sqrt()).abs() < 0.01, "{level}");
}

#[test]
fn many_loud_notes_are_turned_down_and_not_bent() {
    let mut setup = played(|play| play.chords = true);
    for key in [48, 52, 55, 59] {
        setup.on(key);
    }
    setup.hear(4800);
    let mix = setup.engine.block[0][0];
    assert!(mix > 1.5, "{mix}");
    let turned = mix * setup.engine.limiters[0].at(1.0);
    assert!((turned - crate::limiter::LOUDEST).abs() < 0.001);
}

/// A song of one bar of one scene, then one of another that comes in with this.
fn two_parts(transition: u8) -> Setup {
    let mut setup = Setup::new();
    let project = &mut setup.project;
    project.scene_count = 2;
    project.scenes[1] = [1; TRACKS];
    project.mixes[1].transition = transition;
    project.song_len = 2;
    project.song[0] = Part {
        scene: 0,
        repeats: 1,
    };
    project.song[1] = Part {
        scene: 1,
        repeats: 1,
    };
    setup
}

/// Ticks that go by in so many moments at the tempo of a new project.
fn moments(project: &Project, ticks: u32) -> usize {
    (u64::from(ticks) * u64::from(RATE) * 600 / (u64::from(project.tempo) * u64::from(BEAT)))
        as usize
}

#[test]
fn a_drum_fill_leads_into_its_scene() {
    let mut setup = two_parts(transition::FILL);
    setup.project.mixes[1].fill = 2;
    setup.project.mixes[1].length = 0; // half a bar
                                       // The fill is a pattern of a bar with the short sound on its last step.
    setup.note(2, 15, FIRST_PAD + 1);
    setup.engine.play(&setup.project, true);
    let bar = moments(&setup.project, BAR);
    let step = moments(&setup.project, STEP);
    let first = setup.hear(bar);
    let loud = |heard: &[f32]| heard.iter().position(|value| *value > 0.25);
    let at = loud(&first).expect("no fill");
    assert!(at.abs_diff(bar - step) < 2 * BLOCK, "{at}");
    // In the new scene nothing is played.
    let second = setup.hear(bar);
    assert_eq!(loud(&second[2 * BLOCK..]), None);
}

#[test]
fn the_ways_in_are_heard_only_on_the_way() {
    let project = two_parts(transition::SWEEP).project;
    let coming = Coming {
        scene: 1,
        end: 2 * BAR,
        known: 0,
    };
    assert_eq!(coming.way(&project, BAR - 1), None);
    assert!(matches!(coming.way(&project, BAR), Some(Way::Sweep(_))));
    assert_eq!(coming.way(&project, 2 * BAR - 1), Some(Way::Sweep(1.0)));
    assert_eq!(coming.way(&project, 2 * BAR), None);
    // Asked for late, it takes what there is.
    let late = Coming {
        known: 2 * BAR - 10,
        ..coming
    };
    assert_eq!(late.way(&project, 2 * BAR - 11), None);
    assert!(late.way(&project, 2 * BAR - 10).is_some());
}

#[test]
fn the_sweep_takes_the_low_end_and_the_echo_rings_on() {
    let loudness = |transition| {
        let mut setup = two_parts(transition);
        setup.project.mixes[1].length = 1;
        let mut memory = vec![0i16; effects::MEMORY].into_boxed_slice();
        memory.fill(0);
        setup.engine.set_delay_memory(Box::leak(memory));
        setup.engine.play(&setup.project, true);
        // A long steady value: all low end.
        setup.on(FIRST_PAD);
        let bar = moments(&setup.project, BAR);
        let before = setup.hear(bar - 4 * BLOCK);
        let level = |heard: &[f32]| heard.iter().map(|value| value.abs()).sum::<f32>();
        let late = level(&before[before.len() - 2000..]);
        setup.hear(8 * BLOCK);
        setup.engine.cut_track(0);
        (late, level(&setup.hear(bar / 2)))
    };
    let (plain, after) = loudness(transition::NOTHING);
    assert!(plain > 900.0 && after < 1.0, "{plain} {after}");
    let (swept, _) = loudness(transition::SWEEP);
    assert!(swept < plain / 4.0, "{swept} {plain}");
    let (_, rings) = loudness(transition::ECHO);
    assert!(rings > 100.0, "{rings}");
}

/// The bars, counted from 0, in which the note of a pattern one bar long starts.
fn bars_with_a_note(setup: &mut Setup, bars: usize) -> Vec<usize> {
    let bar = 96000;
    setup.engine.play(&setup.project, false);
    let starts = setup.starts(bars * bar);
    starts.iter().map(|at| at / bar).collect()
}

#[test]
fn a_note_plays_its_times_round_and_in_fills() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    // The second of every two.
    setup.project.tracks[0].patterns[0].notes[0].extra = 2;
    assert_eq!(bars_with_a_note(&mut setup, 4), [1, 3]);
    setup.project.tracks[0].patterns[0].notes[0].extra = when::FILL;
    assert_eq!(bars_with_a_note(&mut setup, 2), [0; 0]);
    setup.engine.stop();
    setup.engine.play(&setup.project, false);
    setup.engine.filling = true;
    assert_eq!(setup.starts(1000).len(), 1);
    setup.engine.stop();
    assert!(!setup.engine.filling);
}

#[test]
fn a_fill_plays_by_itself_before_a_change_of_scene() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.project.tracks[0].patterns[0].notes[0].extra = when::FILL;
    let pattern = &mut setup.project.tracks[0].patterns[0];
    pattern.steps = 32;
    pattern.notes[0].start = (16 * STEP) as u16;
    setup.project.scenes[1][0] = 1;
    setup.engine.play(&setup.project, false);
    setup.engine.queue_scene(&setup.project, 1);
    // The change is at the end of the second bar, where the note is.
    assert_eq!(setup.starts(3 * 96000).len(), 1);
}

#[test]
fn a_pattern_goes_backwards_or_both_ways() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    let steps_of_the_note = |setup: &mut Setup| {
        setup.engine.stop();
        setup.engine.play(&setup.project, false);
        let step = 96000 / 16;
        let starts = setup.starts(3 * 96000);
        starts.iter().map(|at| at / step).collect::<Vec<usize>>()
    };
    assert_eq!(steps_of_the_note(&mut setup), [0, 16, 32]);
    setup.project.tracks[0].patterns[0].direction = when::BACKWARDS;
    assert_eq!(steps_of_the_note(&mut setup), [15, 31, 47]);
    setup.project.tracks[0].patterns[0].direction = when::BOTH_WAYS;
    assert_eq!(steps_of_the_note(&mut setup), [0, 31, 32]);
}

/// What the sequencer plays of one note of this pad, four steps long, with this glitch.
fn glitched(pad: u8, glitch: Glitch, moments: usize) -> (Setup, Vec<f32>) {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + pad);
    let pattern = &mut setup.project.tracks[0].patterns[0];
    pattern.notes[0].length = 4 * STEP as u16;
    assert!(pattern.set_glitch(0, glitch));
    setup.engine.play(&setup.project, false);
    let out = setup.hear(moments);
    (setup, out)
}

/// A sixteenth at 120 BPM.
const SIXTEENTH: usize = 6000;

#[test]
fn a_glitched_note_is_struck_again_within_its_length() {
    let glitch = Glitch {
        repeats: 4,
        ..Glitch::NONE
    };
    let (_, out) = glitched(1, glitch, 8 * SIXTEENTH);
    let starts: Vec<usize> = (0..out.len())
        .filter(|n| out[*n] > 0.25 && (*n == 0 || out[n - 1] <= 0.25))
        .collect();
    assert_eq!(starts.len(), 4, "{starts:?}");
    for (n, start) in starts.into_iter().enumerate() {
        assert!(start.abs_diff(n * SIXTEENTH) < 100, "{n} at {start}");
    }
    // A long sound is cut off by its own repeats, so there is only ever one.
    let (setup, _) = glitched(0, glitch, 4 * SIXTEENTH - 100);
    assert_eq!(setup.sounding(), 1);
}

#[test]
fn a_glitched_note_starts_later_in_its_sound_or_plays_backwards() {
    // The ramp: 1000 moments going up to nearly half.
    let later = Glitch {
        start: 50,
        ..Glitch::NONE
    };
    let (_, out) = glitched(2, later, 1000);
    assert!(
        out[100] > 0.24 && out[600] == 0.0,
        "{} {}",
        out[100],
        out[600]
    );
    let backwards = Glitch {
        backwards: 1,
        ..Glitch::NONE
    };
    let (setup, out) = glitched(2, backwards, 2000);
    assert!(
        out[100] > out[700] && out[700] > 0.0,
        "{} {}",
        out[100],
        out[700]
    );
    assert!(out[1100..].iter().all(|x| *x == 0.0));
    assert_eq!(setup.sounding(), 0);
}

#[test]
fn a_note_that_is_cut_off_stops_a_quarter_of_the_way() {
    let cut = Glitch {
        repeats: crate::glitch::CUT,
        ..Glitch::NONE
    };
    // A sound that plays to its end otherwise.
    let (setup, out) = glitched(0, cut, 4 * SIXTEENTH);
    assert!(out[SIXTEENTH / 2] > 0.0);
    assert!(out[SIXTEENTH + 1000..].iter().all(|x| *x == 0.0));
    assert_eq!(setup.sounding(), 0);
}

#[test]
fn a_glitched_note_falls_in_pitch() {
    let drop = Glitch {
        drop: -12,
        ..Glitch::NONE
    };
    let (setup, _) = glitched(0, drop, 4 * SIXTEENTH - 1000);
    let voice = setup.engine.voices.iter().find(|voice| voice.sounds());
    let step = voice.map_or(0, |voice| voice.step);
    // Most of the way down to half the speed.
    assert!(step < (1 << 32) * 6 / 10, "{step}");
    assert!(step >= 1 << 31, "{step}");
}

/// The kit's long sound, hit, with this much of one source on one destination.
fn moved(source: usize, destination: usize, amount: i8) -> Setup {
    let mut setup = Setup::new();
    setup.project.tracks[0].modulation.amounts[source][destination] = amount;
    setup
}

#[test]
fn the_matrix_moves_volume_and_pan() {
    let mut setup = moved(matrix::VELOCITY, matrix::VOLUME, -50);
    setup.on(FIRST_PAD);
    let half = setup.hear(100)[99];
    assert!((half - 0.25).abs() < 0.01, "{half}");
    // All the way right: nothing is left on the left.
    let mut setup = moved(matrix::VELOCITY, matrix::PAN, 100);
    setup.on(FIRST_PAD);
    assert!(setup.hear(100)[99].abs() < 0.001);
}

#[test]
fn the_matrix_moves_pitch_and_the_start_of_a_sound() {
    // Two octaves up: the ramp of 1000 moments is over in a quarter of that.
    let mut setup = moved(matrix::VELOCITY, matrix::PITCH, 100);
    setup.on(FIRST_PAD + 2);
    let out = setup.hear(600);
    assert!(out[300..].iter().all(|x| *x == 0.0));
    assert!(out[200] > 0.3, "{}", out[200]);
    let mut setup = moved(matrix::VELOCITY, matrix::SHAPE, 50);
    setup.on(FIRST_PAD + 2);
    assert!(setup.hear(100)[99] > 0.25);
}

#[test]
fn a_lane_and_an_lfo_move_what_is_playing() {
    let mut setup = moved(matrix::LANE_A, matrix::VOLUME, -100);
    setup.note(0, 0, FIRST_PAD);
    setup.project.tracks[0].patterns[0].notes[0].length = 16 * STEP as u16;
    // Silent from the second half of the bar.
    let lane = &mut setup.project.tracks[0].patterns[0].lanes[0];
    lane[8..16].fill(100);
    setup.engine.play(&setup.project, false);
    let out = setup.hear(60_000);
    assert!(out[1000] > 0.4 && out[50_000] < 0.001, "{}", out[1000]);
    // A square wave of one bar, all up and then all down.
    let mut setup = moved(matrix::LFO_1, matrix::VOLUME, -100);
    setup.project.tracks[0].modulation.lfos[0].shape = 3;
    setup.project.tracks[0].slots[0].mode = LOOP;
    setup.on(FIRST_PAD);
    let out = setup.hear(60_000);
    assert!(out[1000] < 0.001 && out[50_000] > 0.7, "{}", out[50_000]);
}

#[test]
fn the_matrix_sends_a_track_to_the_reverb() {
    let mut setup = moved(matrix::VELOCITY, matrix::REVERB, 40);
    setup.on(FIRST_PAD);
    setup.hear(100);
    assert_eq!(setup.engine.sends_of(&setup.project, 0), [40, 0]);
}

/// The kit's long sound as two seconds of a tone, a round every 100 moments, with a click
/// at the start of its second beat, played in this mode at this tempo.
fn looped(mode: u8, tempo: u16) -> (Setup, Vec<f32>) {
    let mut setup = Setup::new();
    for (n, value) in setup.data.iter_mut().take(96_000).enumerate() {
        let turn = n as f32 / 100.0 * core::f32::consts::TAU;
        *value = (libm::sinf(turn) * 8000.0) as i16;
    }
    setup.data[24_000..24_100].fill(HIGH);
    setup.project.tracks[0].slots[0].mode = mode;
    setup.project.tempo = tempo;
    // Four beats, a bar.
    setup.project.tracks[0].slots[0].beats = 3;
    setup.on(FIRST_PAD);
    let out = setup.hear(200_000);
    (setup, out)
}

/// How often the sound goes from below to above nothing in a second from `from`.
fn rounds(out: &[f32], from: usize) -> usize {
    out[from..from + 48_000]
        .windows(2)
        .filter(|two| two[0] < 0.0 && two[1] >= 0.0)
        .count()
}

/// Where the click is heard.
fn taps(out: &[f32]) -> Vec<usize> {
    let loud = |at: &usize| out[*at] > 0.3;
    let mut at: Vec<usize> = (0..out.len()).filter(loud).collect();
    at.dedup_by(|next, first| *next - *first < 3000);
    at
}

#[test]
fn a_stretched_loop_keeps_its_pitch_and_follows_the_tempo() {
    // At the tempo it was made, it is as it was, and goes round after two seconds.
    let (_, out) = looped(STRETCH, 1200);
    assert!(rounds(&out, 30_000).abs_diff(480) <= 1);
    let heard = taps(&out);
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[1].abs_diff(120_000) < 100, "{heard:?}");
    // At half of it the click comes half as fast, and the tone stays where it is.
    let (_, out) = looped(STRETCH, 600);
    let tone = rounds(&out, 100_000);
    assert!(tone.abs_diff(480) < 8, "{tone}");
    let heard = taps(&out);
    assert!(heard[0].abs_diff(48_000) < 1300, "{heard:?}");
}

#[test]
fn a_repitched_loop_changes_its_pitch_with_the_tempo() {
    let (_, out) = looped(REPITCH, 600);
    assert!(rounds(&out, 100_000).abs_diff(240) <= 1);
    let heard = taps(&out);
    assert!(heard[0].abs_diff(48_000) < 100, "{heard:?}");
}

/// Turning the Playhead knob while playing moves the clock, also back (it crashed, 2026-12-29).
#[test]
fn the_playhead_can_be_moved_back_and_on() {
    let mut setup = Setup::new();
    setup.note(0, 0, FIRST_PAD + 1);
    setup.engine.play(&setup.project, false);
    // Past three rounds of the one bar pattern, at 120 beats a minute.
    setup.hear(96_000 * 3 + 1000);
    setup.engine.seek(&setup.project, 0);
    // Within a tick.
    assert_eq!(setup.starts(1000), [250]);
    setup.engine.seek(&setup.project, 5 * 384);
    setup.hear(100_000);
    setup.engine.seek(&setup.project, 384);
    assert_eq!(setup.starts(1000).len(), 1);
}

#[test]
fn a_resonator_rings_at_a_pad_and_stops_after_its_release() {
    let mut setup = Setup::new();
    setup.project.tracks[0].make_resonator();
    setup.project.tracks[0].slots[0].release = 50;
    let memory = vec![0.0; crate::rings::MEMORY].leak();
    setup.engine.set_rings_memory(memory);
    for key in [48, 55, 60, 64, 67] {
        setup.on(key);
    }
    // Four ring at once: the fifth took the oldest one's place.
    assert_eq!(setup.engine.voices_on(), 4);
    assert!(setup.hear(2400).iter().any(|value| value.abs() > 0.01));
    for key in [48, 55, 60, 64, 67] {
        setup.off(key);
    }
    setup.hear(9600);
    assert_eq!(setup.engine.voices_on(), 0);
}

/// A loop that starts later than its sound does crashed: the search for the first grain went
/// below the start of the loop.
#[test]
fn a_stretched_loop_may_start_later_than_its_sound() {
    for (start, from) in [(0, 40_000), (2_000, 2_100), (0, 100)] {
        let (mut setup, _) = looped(STRETCH, 1200);
        let slot = &mut setup.project.tracks[0].slots[0];
        (slot.start, slot.loop_from, slot.loop_to) = (start, from, 90_000);
        setup.on(FIRST_PAD);
        let out = setup.hear(200_000);
        // Also before the loop it is at its own pitch.
        let tone = rounds(&out, 1000);
        assert!(tone.abs_diff(480) < 8, "{start} {from}: {tone}");
    }
}

/// Play starts the clock of the LFOs again, but a sound that is held goes on where it was.
#[test]
fn a_held_sounds_envelope_goes_on_over_play() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[0].mode = LOOP;
    let modulation = &mut setup.project.tracks[0].modulation;
    (modulation.attack, modulation.decay) = (100, 0);
    modulation.amounts[matrix::ENVELOPE][matrix::VOLUME] = 100;
    setup.on(FIRST_PAD);
    let before = setup.hear(48_000)[47_999];
    setup.engine.play(&setup.project, false);
    let after = setup.hear(1000)[999];
    assert!((before - after).abs() < 0.001, "{before} {after}");
}

#[test]
fn a_take_starts_after_the_count_in() {
    let mut setup = Setup::new();
    let memory = vec![0; 2 * crate::resample::MOST_FRAMES].leak();
    setup.engine.take.set_memory(memory);
    setup.engine.set_click(clicks(0, 1, 0));
    setup.engine.take.arm(crate::resample::MIX, 1);
    setup.engine.play(&setup.project, false);
    setup.engine.count_in();
    setup.hear(4 * BEAT_MOMENTS - 100);
    assert_eq!(setup.engine.take.state(), crate::resample::State::Armed);
    setup.hear(4 * BEAT_MOMENTS + 200);
    assert_eq!(setup.engine.take.finished(), Some(4 * BEAT_MOMENTS));
}

#[test]
fn a_kill_silences_its_track_only_while_a_fill_is_on() {
    for (place, filling, silent) in [
        (0, false, false),
        (0, true, true),
        (1, true, false),
        (TRACKS, true, true),
    ] {
        let mut setup = Setup::new();
        setup.project.sends.fill[place] = crate::fill::KILL;
        setup.engine.filling = filling;
        // The fill has faded in before the short sound starts.
        setup.hear(1000);
        setup.on(FIRST_PAD + 1);
        let heard = setup.hear(100);
        assert_eq!(loudest(&heard) < 0.000_1, silent, "{place} {filling}");
    }
}
