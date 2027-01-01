//! A streamed sample must sound exactly like one that is loaded whole.

use super::*;
use crate::engine::{SampleInfo, Source, EMPTY_BANK};
use crate::project::*;

const FRAMES: u32 = 150_000;
/// The file's blocks on our pretend card, in pieces that are far apart.
const PIECES: [(u32, u32); 3] = [(1000, 37), (5000, 8), (9000, 4000)];

struct Setup {
    project: Box<Project>,
    whole: Vec<i16>,
    stored: Box<[Stored; SAMPLES]>,
    card: Vec<u8>,
    info: SampleInfo,
}

/// A file of noise, so that any moment out of place shows.
fn setup(channels: u8, format: Sample, mode: u8, loop_points: (u32, u32), tune: i16) -> Setup {
    let mut random = 1u32;
    let data_at = 44;
    let size = format.bytes() * usize::from(channels);
    let mut file = vec![0u8; data_at + FRAMES as usize * size];
    for byte in &mut file[data_at..] {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (random >> 24) as u8;
    }
    let wav = Wav {
        rate: RATE,
        channels: u16::from(channels),
        sample: format,
        data: data_at,
        frames: FRAMES as usize,
    };
    let mut whole = vec![0; FRAMES as usize * usize::from(channels)];
    sample::copy(&wav, &file, 0, &mut whole);
    let mut stored = Box::new([Stored::EMPTY; SAMPLES]);
    let to = &mut stored[3];
    (to.data, to.format, to.pieces) = (data_at as u32, format, PIECES.len() as u32);
    let mut card = vec![0; 14_000 * BLOCK];
    let mut at = 0;
    for (run, (block, count)) in to.runs.iter_mut().zip(PIECES) {
        *run = Run { block, count };
        let len = (count as usize * BLOCK).min(file.len().saturating_sub(at));
        card[block as usize * BLOCK..][..len].copy_from_slice(&file[at..at + len]);
        at += len;
    }
    assert_eq!(at, file.len(), "the pretend card is too small");

    let mut project = crate::project::boxed();
    let slot = &mut project.tracks[0].slots[0];
    (slot.sample, slot.mode, slot.tune) = (1, mode, tune);
    let info = SampleInfo {
        start: 0,
        frames: FRAMES,
        channels,
        loop_start: loop_points.0,
        loop_end: loop_points.1,
        rate: RATE,
        file_rate: RATE,
        head: HEAD,
        stored: 3,
        waves: 0,
    };
    Setup {
        project,
        whole,
        stored,
        card,
        info,
    }
}

/// Plays one held note both ways for `moments`, reading a piece every `every` moments.
/// Returns both, and the engine of the streamed one.
fn play(setup: &Setup, moments: usize, every: usize) -> (Vec<i32>, Vec<i32>, Box<Engine>) {
    let Setup {
        project,
        whole,
        stored,
        card,
        info,
    } = setup;
    let channels = usize::from(info.channels);
    let head: Vec<i16> = whole[..HEAD as usize * channels].to_vec();
    let mut loaded = EMPTY_BANK;
    loaded[0] = SampleInfo { head: 0, ..*info };
    let mut bank = EMPTY_BANK;
    bank[0] = *info;
    let mut feeder = Feeder::new();
    let mut rings = vec![0i16; VOICES * RING];
    let (mut one, mut other) = (Box::new(Engine::new()), Box::new(Engine::new()));
    let whole_source = Source {
        project,
        bank: &loaded,
        data: whole,
        streamed: Streamed::NONE,
    };
    one.note_on(&whole_source, 0, FIRST_PAD, 127);
    other.note_on(
        &Source {
            project,
            bank: &bank,
            data: &head,
            streamed: Streamed::NONE,
        },
        0,
        FIRST_PAD,
        127,
    );
    let (mut expected, mut got) = (Vec::new(), Vec::new());
    for moment in 0..moments {
        if moment % every == 0 {
            if let Some(request) = feeder.want(&other, project, &bank, stored, None) {
                let bytes = read(card, &request);
                feeder.arrived(&request, &bytes, &mut rings);
            }
        }
        expected.extend(one.next(&whole_source));
        got.extend(other.next(&Source {
            project,
            bank: &bank,
            data: &head,
            streamed: feeder.streamed(&rings),
        }));
    }
    (expected, got, other)
}

/// The request's blocks of the pretend card.
fn read(card: &[u8], request: &Request) -> Vec<u8> {
    let bytes: Vec<u8> = request.parts[..request.count]
        .iter()
        .flat_map(|run| {
            let at = run.block as usize * BLOCK;
            card[at..at + run.count as usize * BLOCK].iter().copied()
        })
        .collect();
    assert!(bytes.len() <= PIECE_MAX);
    bytes
}

fn same(expected: &[i32], got: &[i32]) {
    let wrong = expected
        .iter()
        .zip(got)
        .position(|(want, heard)| want != heard);
    assert_eq!(wrong, None, "differs from value {wrong:?} on");
}

#[test]
fn once_through() {
    for (channels, format) in [(1, Sample::Int16), (2, Sample::Int16), (2, Sample::Int24)] {
        let setup = setup(channels, format, ONE_SHOT, (0, 0), 0);
        let (expected, got, engine) = play(&setup, FRAMES as usize + 1000, 512);
        same(&expected, &got);
        assert_eq!(engine.gaps(), 0);
        assert!(expected[2 * (FRAMES as usize - 100)..]
            .iter()
            .take(100)
            .any(|value| *value != 0));
    }
}

#[test]
fn two_octaves_up() {
    let setup = setup(2, Sample::Int16, ONE_SHOT, (0, 0), 2400);
    let (expected, got, engine) = play(&setup, FRAMES as usize / 4 + 1000, 512);
    same(&expected, &got);
    assert_eq!(engine.gaps(), 0);
}

#[test]
fn loops() {
    // Past the head, across its end, inside it, and as long as the whole file.
    for points in [(40_000, 140_000), (20_000, 60_000), (100, 5000), (0, 0)] {
        let setup = setup(2, Sample::Int16, LOOP, points, 700);
        let (expected, got, engine) = play(&setup, 250_000, 512);
        assert_eq!(engine.gaps(), 0, "{points:?}");
        let (from, to) = match points {
            (0, 0) => (0, FRAMES),
            points => points,
        };
        // Just behind the seam the streamed loop blends in the loop's end, and the loaded
        // one what is before the loop's start. Anywhere else they are the same.
        let step = f64::from(2.0f32.powf(7.0 / 12.0));
        for (moment, (want, heard)) in expected.chunks(2).zip(got.chunks(2)).enumerate() {
            // Behind the head, the blend of the loop's seam is made when reading, and
            // rounded to 16 bits there.
            let rounded = from > HEAD
                && want
                    .iter()
                    .zip(heard)
                    .all(|(one, other)| one.abs_diff(*other) <= 1 << 16);
            if want != heard && !rounded {
                let at = (moment as f64 * step) as u32;
                let behind_seam = in_file(at, true, from, to) - from;
                assert!(
                    at >= to && behind_seam <= 1,
                    "{points:?}: moment {moment}, {behind_seam} behind the seam"
                );
            }
        }
    }
}

/// The blend of a late loop is made when reading, and rounded to 16 bits there.
fn nearly_same(expected: &[i32], got: &[i32]) {
    assert_eq!(expected.len(), got.len());
    for (at, (&one, &other)) in expected.iter().zip(got).enumerate() {
        assert!(
            one.abs_diff(other) <= 1 << 16,
            "moment {}: {one} {other}",
            at / 2
        );
    }
}

#[test]
fn loops_behind_the_head_are_crossfaded() {
    // Short, longer than a ring, one that ends with the file, and stereo 24 bit.
    for (channels, format, points, percent) in [
        (1, Sample::Int16, (60_000, 70_000), 50),
        (2, Sample::Int16, (50_000, 130_000), 60),
        (1, Sample::Int16, (100_000, FRAMES), 100),
        (2, Sample::Int24, (60_000, 100_000), 30),
    ] {
        let mut setup = setup(channels, format, LOOP, points, 0);
        let (plain, _, _) = play(&setup, 300_000, 512);
        setup.project.tracks[0].slots[0].loop_fade = percent;
        let (expected, got, _) = play(&setup, 300_000, 512);
        assert!(expected != plain, "the fade does nothing: {points:?}");
        nearly_same(&expected, &got);
        // A card that can't keep up leaves gaps, between the two reads of a blend too.
        let (_, _, engine) = play(&setup, 300_000, 30_000);
        assert!(engine.gaps() > 0);
    }
}

#[test]
fn a_card_that_is_too_slow_leaves_gaps_and_catches_up() {
    let mut setup = setup(2, Sample::Int16, ONE_SHOT, (0, 0), 0);
    // Not so loud that the limiter hears a difference.
    setup.project.tracks[0].slots[0].volume = 50;
    let (expected, got, engine) = play(&setup, FRAMES as usize, 20_000);
    // The head is right, then there are gaps.
    same(&expected[..2 * HEAD as usize], &got[..2 * HEAD as usize]);
    assert!(engine.gaps() > 0);
    // What is heard is either right or silent, never something else.
    for (want, heard) in expected.chunks(2).zip(got.chunks(2)).skip(HEAD as usize) {
        assert!(heard == [0, 0] || heard == want);
    }
}

#[test]
fn short_and_fast_files_are_loaded_whole() {
    let wav = |rate, frames| Wav {
        rate,
        channels: 1,
        sample: Sample::Int16,
        data: 44,
        frames,
    };
    assert_eq!(head_of(&wav(48_000, 1_000_000)), Some(HEAD));
    assert_eq!(head_of(&wav(44_100, 1_000_000)), Some(HEAD));
    assert_eq!(head_of(&wav(96_000, 1_000_000)), None);
    assert_eq!(head_of(&wav(48_000, HEAD as usize)), None);
}

/// Two long notes, with the next piece read while the one before is put into its ring, as
/// the bento does it (#148).
#[test]
fn reading_ahead_gives_the_same_sound() {
    for (points, percent) in [((0, 0), 0), ((60_000, 100_000), 30)] {
        let mode = if percent > 0 { LOOP } else { ONE_SHOT };
        let mut setup = setup(2, Sample::Int16, mode, points, 0);
        setup.project.tracks[0].slots[0].loop_fade = percent;
        setup.project.tracks[0].slots[0].volume = 50;
        setup.project.tracks[0].slots[1] = setup.project.tracks[0].slots[0];
        let Setup {
            project,
            whole,
            stored,
            card,
            info,
        } = &setup;
        let mut loaded = EMPTY_BANK;
        loaded[0] = SampleInfo { head: 0, ..*info };
        let mut bank = EMPTY_BANK;
        bank[0] = *info;
        let head = &whole[..HEAD as usize * 2];
        let at_once = |data| Source {
            project,
            bank: &loaded,
            data,
            streamed: Streamed::NONE,
        };
        let mut feeder = Feeder::new();
        let mut rings = vec![0i16; VOICES * RING];
        let (mut one, mut other) = (Box::new(Engine::new()), Box::new(Engine::new()));
        let start = Source {
            bank: &bank,
            ..at_once(head)
        };
        for pad in [FIRST_PAD, FIRST_PAD + 1] {
            one.note_on(&at_once(whole), 0, pad, 127);
            other.note_on(&start, 0, pad, 127);
        }
        let mut arriving: Option<Request> = None;
        let mut ahead = 0;
        let (mut expected, mut got) = (Vec::new(), Vec::new());
        for moment in 0..200_000 {
            if moment % 512 == 0 {
                let next = if arriving.is_some_and(|request| request.holds_back()) {
                    None
                } else {
                    let busy = arriving.map(|request| request.voice());
                    feeder.want(&other, project, &bank, stored, busy)
                };
                if let Some(request) = arriving {
                    assert!(next.is_none_or(|next| next.voice() != request.voice()));
                    ahead += usize::from(next.is_some());
                    feeder.arrived(&request, &read(card, &request), &mut rings);
                }
                arriving = next;
            }
            expected.extend(one.next(&at_once(whole)));
            got.extend(other.next(&Source {
                streamed: feeder.streamed(&rings),
                bank: &bank,
                ..at_once(head)
            }));
        }
        assert!(ahead > 2, "nothing was read ahead");
        assert_eq!(other.gaps(), 0);
        if percent > 0 {
            nearly_same(&expected, &got);
        } else {
            same(&expected, &got);
        }
    }
}

#[test]
fn a_voice_goes_when_the_card_stays_behind() {
    let setup = setup(2, Sample::Int16, ONE_SHOT, (0, 0), 0);
    let channels = usize::from(setup.info.channels);
    let head: Vec<i16> = setup.whole[..HEAD as usize * channels].to_vec();
    let mut bank = EMPTY_BANK;
    bank[0] = setup.info;
    // Nothing is ever read for it.
    let source = Source {
        project: &setup.project,
        bank: &bank,
        data: &head,
        streamed: Streamed::NONE,
    };
    let mut engine = Box::new(Engine::new());
    engine.note_on(&source, 0, FIRST_PAD, 127);
    // The head first, which has no holes. A fill is 256 moments.
    let fill = |engine: &mut Engine| {
        for _ in 0..256 {
            engine.next(&source);
        }
        engine.keep_up(0);
    };
    for _ in 0..HEAD / 256 {
        fill(&mut engine);
    }
    assert_eq!((engine.gaps(), engine.dropped()), (0, 0));
    for _ in 0..100 {
        fill(&mut engine);
    }
    assert!(engine.gaps() > 0);
    assert_eq!(engine.dropped(), 0, "not for a hiccup");
    for _ in 0..200 {
        fill(&mut engine);
    }
    assert_eq!(engine.dropped(), 1);
    let holes = engine.gaps();
    for _ in 0..10 {
        fill(&mut engine);
    }
    assert_eq!(engine.gaps(), holes, "it is gone");
}
