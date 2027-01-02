use super::*;

/// A tempo at which a quarter note is exactly 24000 moments.
const TEMPO: u16 = 1200;

fn insert(kind: u8, settings: [u8; 4]) -> Insert {
    Insert {
        settings,
        ..chosen(kind)
    }
}

/// What comes out for this much sound, in pieces as the engine makes it.
fn run(insert: Insert, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut state = State::NONE;
    let mut line = vec![0x55; LINE_VALUES];
    let mut out = input.to_vec();
    for block in out.chunks_mut(32) {
        state.run(insert, TEMPO, block, Some(&mut line));
    }
    out
}

fn click(length: usize) -> Vec<[f32; 2]> {
    let mut input = vec![[0.0; 2]; length];
    input[0] = [0.5, 0.0];
    input
}

/// The loudest of a tone of this many cycles a second, once the effect has settled.
fn loudness_at(insert: Insert, hz: f32) -> f32 {
    let input: Vec<_> = (0..9600)
        .map(|n| [libm::sinf(core::f32::consts::TAU * hz * n as f32 / RATE as f32) * 0.5; 2])
        .collect();
    run(insert, &input)[4800..]
        .iter()
        .fold(0.0, |loudest, moment| loudest.max(moment[0].abs()))
}

#[test]
fn an_effect_that_is_off_or_not_built_changes_nothing() {
    let input = click(100);
    let off = Insert {
        on: false,
        ..chosen(DRIVE)
    };
    assert_eq!(run(off, &input), input);
    assert_eq!(run(chosen(REVERB), &input), input);
    assert_eq!(run(Insert::EMPTY, &input), input);
}

#[test]
fn each_type_of_filter_lets_its_own_part_through() {
    let [low, high, band] = [0, 1, 2].map(|kind| insert(FILTER, [kind, 50, 0, 100]));
    // The cutoff is at about 630 cycles a second.
    assert!(loudness_at(low, 50.0) > 0.45 && loudness_at(low, 8000.0) < 0.02);
    assert!(loudness_at(high, 50.0) < 0.02 && loudness_at(high, 8000.0) > 0.45);
    assert!(loudness_at(band, 50.0) < 0.1 && loudness_at(band, 8000.0) < 0.1);
    // Without any mix, the sound stays as it is.
    assert!(loudness_at(insert(FILTER, [0, 0, 0, 0]), 8000.0) > 0.4);
}

#[test]
fn drive_pushes_quiet_sounds_up() {
    let quiet = loudness_at(insert(DRIVE, [0, 100, 70, 100]), 200.0);
    let pushed = loudness_at(insert(DRIVE, [100, 100, 70, 100]), 200.0);
    assert!(pushed > 2.0 * quiet && pushed < 1.0, "{quiet} {pushed}");
}

#[test]
fn a_delay_repeats_after_its_note_value() {
    // A quarter note, half of it fed back, as bright as it gets.
    let out = run(insert(DELAY, [8, 50, 100, 100]), &click(60_000));
    assert_eq!(out[0], [0.5, 0.0]);
    assert!(out[1..24_000].iter().all(|moment| *moment == [0.0, 0.0]));
    let first = out[24_000][0];
    assert!(first > 0.4, "{first}");
    assert!(out[47_990..48_010].iter().any(|moment| moment[0] > 0.1));
    assert!(out.iter().all(|moment| moment[1] == 0.0));
}

#[test]
fn ping_pong_goes_from_side_to_side() {
    let mut settings = insert(DELAY, [8, 80, 100, 100]);
    settings.ping_pong = true;
    let out = run(settings, &click(60_000));
    let near = |at: usize, side: usize| {
        out[at - 10..at + 10]
            .iter()
            .any(|moment| moment[side].abs() > 0.05)
    };
    assert!(near(24_000, 0) && !near(24_000, 1));
    assert!(near(48_000, 1) && !near(48_000, 0));
}

#[test]
fn the_delay_times_grow_from_notes_to_two_seconds() {
    assert_eq!(delay_time(0), Time::Note("1/32"));
    assert_eq!(delay_time(10), Time::Note("1/2"));
    assert_eq!(delay_time(11), Time::Ms(10));
    assert_eq!(delay_time(100), Time::Ms(2000));
    // A half note at 40 beats a minute is longer than the memory.
    assert_eq!(delay_moments(10, 400), (LINE - 2) as f32);
}

#[test]
fn switching_the_effect_starts_it_afresh() {
    let mut state = State::NONE;
    let mut line = vec![0; LINE_VALUES];
    let mut block = [[0.5; 2]; 32];
    state.run(
        insert(DELAY, [11, 90, 100, 100]),
        TEMPO,
        &mut block,
        Some(&mut line),
    );
    state.run(Insert::EMPTY, TEMPO, &mut block, Some(&mut line));
    let mut silence = vec![[0.0; 2]; 960];
    state.run(
        insert(DELAY, [11, 90, 100, 100]),
        TEMPO,
        &mut silence,
        Some(&mut line),
    );
    assert!(silence.iter().all(|moment| *moment == [0.0, 0.0]));
}

#[test]
fn every_effect_but_the_reverb_is_offered() {
    let mut offered = OFFERED.to_vec();
    offered.push(REVERB);
    offered.sort_unstable();
    assert_eq!(offered, (0..NAMES.len() as u8).collect::<Vec<_>>());
}

#[test]
fn the_other_unit_is_about_as_long() {
    // A quarter note is 500 ms here.
    let ms = other_unit(8, TEMPO);
    assert!(matches!(delay_time(ms), Time::Ms(470..=530)), "{ms}");
    assert_eq!(other_unit(ms, TEMPO), 8);
}

#[test]
fn a_compressor_turns_down_only_what_is_loud() {
    // From -30 dB on, 20:1, which is made up for with 14 dB of gain.
    let squeezed = insert(COMPRESSOR, [50, 100, 20, 55]);
    let loud = loudness_at(squeezed, 1000.0);
    assert!(loud > 0.15 && loud < 0.3, "{loud}");
    let quiet = vec![[0.01, -0.01]; 4800];
    let louder = run(squeezed, &quiet)[4799][0];
    assert!((louder - 0.0516).abs() < 0.001, "{louder}");
    // At 1:1 nothing is taken off, so nothing is made up for.
    let out = run(insert(COMPRESSOR, [50, 0, 0, 55]), &quiet);
    assert!((out[4799][0] - 0.01).abs() < 0.000_1, "{:?}", out[4799]);
}

#[test]
fn a_compressor_lets_go_again() {
    let mut input = vec![[0.9; 2]; 9600];
    input.resize(48_000, [0.01; 2]);
    let out = run(insert(COMPRESSOR, [50, 100, 20, 55]), &input);
    assert!(out[9700][0] < 0.01, "{:?}", out[9700]);
    assert!(out[47_999][0] > 0.05, "{:?}", out[47_999]);
}

#[test]
fn a_slow_attack_lets_the_start_through() {
    let input = vec![[0.9; 2]; 480];
    let fast = run(insert(COMPRESSOR, [50, 100, 40, 0]), &input)[479][0];
    let slow = run(insert(COMPRESSOR, [50, 100, 40, 100]), &input)[479][0];
    assert!(slow > 3.0 * fast, "{slow} {fast}");
}

#[test]
fn a_keyed_compressor_follows_its_key_and_adds_nothing() {
    let squeezed = insert(COMPRESSOR, [50, 100, 20, 0]);
    let mut state = State::NONE;
    let mut quiet = [[0.01; 2]; 32];
    state.run_keyed(squeezed, &mut quiet, &[0.0; 4]);
    assert_eq!(quiet, [[0.01; 2]; 32]);
    let mut ducked = [[0.01; 2]; 32];
    for _ in 0..100 {
        ducked = [[0.01; 2]; 32];
        state.run_keyed(squeezed, &mut ducked, &[0.9; 4]);
    }
    assert!(ducked[31][0] < 0.001, "{}", ducked[31][0]);
}

#[test]
fn a_crusher_leaves_few_values_and_holds_them() {
    let input: Vec<_> = (0..4800).map(|n| [n as f32 / 4800.0; 2]).collect();
    let coarse = run(insert(CRUSHER, [0, 100, 100, 100]), &input);
    // Two steps up to full scale, the tone's low pass aside.
    assert!((coarse[2300][0] - 0.5).abs() < 0.001, "{:?}", coarse[2300]);
    let slow = run(insert(CRUSHER, [100, 0, 100, 100]), &input);
    let changes = |sound: &[[f32; 2]]| {
        let steps = sound.windows(2).filter(|two| two[1][0] - two[0][0] > 0.01);
        steps.count()
    };
    // 500 a second in a tenth of a second.
    let jumps = changes(&slow);
    assert!((45..=55).contains(&jumps), "{jumps}");
    // With both all the way up, next to nothing changes.
    let fine = run(insert(CRUSHER, [100, 100, 100, 100]), &input);
    assert!((fine[4000][0] - input[4000][0]).abs() < 0.001);
}

#[test]
fn a_chorus_adds_a_late_copy_to_each_side() {
    // Without any sway: 12 ms later.
    let out = run(insert(CHORUS, [50, 0, 100, 100]), &click(2000));
    let loudest = (0..2000)
        .max_by(|one, other| out[*one][0].total_cmp(&out[*other][0]))
        .unwrap();
    assert!((570..580).contains(&loudest), "{loudest}");
    assert!(out.iter().all(|moment| moment[1] == 0.0));
    // With all of it, it never gets louder than what went in, and never clicks.
    let tone: Vec<_> = (0..96_000)
        .map(|n| [libm::sinf(core::f32::consts::TAU * 200.0 * n as f32 / RATE as f32) * 0.5; 2])
        .collect();
    let out = run(insert(CHORUS, [100, 100, 100, 50]), &tone);
    assert!(out.iter().all(|moment| moment[0].abs() < 0.51));
    let step = out[1000..]
        .windows(2)
        .map(|two| (two[1][0] - two[0][0]).abs());
    assert!(step.fold(0.0, f32::max) < 0.02);
}

#[test]
fn an_effect_is_refused_when_it_might_not_fit() {
    let mut inserts = [[chosen(NONE); 2]; CHAINS];
    let places = (0..CHAINS).flat_map(|chain| [(chain, 0), (chain, 1)]);
    let mut taken = 0;
    for at in places {
        if fits(&inserts, at, chosen(TAPE)) {
            inserts[at.0][at.1] = chosen(TAPE);
            taken += 1;
        }
    }
    assert_eq!(taken, 7);
    // What is cheap still goes in, and what is off costs nothing.
    assert!(fits(&inserts, (8, 1), chosen(DRIVE)));
    let mut off = chosen(TAPE);
    off.on = false;
    assert!(fits(&inserts, (8, 1), off));
    // Too many already: they may be swapped for cheaper ones, not for dearer ones.
    inserts = [[chosen(TAPE); 2]; CHAINS];
    assert!(fits(&inserts, (0, 0), chosen(DRUM)));
    inserts[0][0] = chosen(FILTER);
    let mut steep = chosen(FILTER);
    steep.settings[0] = 3;
    assert!(!fits(&inserts, (0, 0), steep));
}

#[test]
fn a_compressor_says_what_it_takes_off_and_what_it_hears() {
    let settings = [50, 100, 0, 0];
    let mut state = State::NONE;
    let mut block = [[0.9f32; 2]; 256];
    for _ in 0..20 {
        block = [[0.9; 2]; 256];
        state.run(insert(COMPRESSOR, settings), 1200, &mut block, None);
    }
    let now = state.now();
    // 0.9 is -0.9 dB, and the threshold -30 dB.
    assert!(now.less > 20.0 && now.less < 30.0, "{}", now.less);
    assert!((now.heard - 0.9).abs() < 0.001, "{}", now.heard);
    // Off, it says nothing.
    state.run(chosen(NONE), 1200, &mut block, None);
    assert_eq!((state.now().less, state.now().heard), (0.0, 0.0));
}

#[test]
fn both_echoes_at_once_are_the_same_as_one_at_a_time() {
    let line: Vec<i16> = (0..LINE_VALUES)
        .map(|n| (n % 30_011) as i16 - 15_000)
        .collect();
    let mut state = State::NONE;
    for at in [0, 1, 100, LINE - 1] {
        for filled in [0, 1, 2, 50, LINE - 1, LINE] {
            (state.at, state.filled) = (at, filled);
            for length in [
                0.0,
                0.5,
                1.0,
                1.5,
                49.25,
                100.0,
                101.75,
                (LINE - 2) as f32 + 0.5,
            ] {
                let one = [0, 1].map(|side| state.echo(&line, length, side));
                assert_eq!(state.echoes(&line, length), one, "{at} {filled} {length}");
            }
        }
    }
}
