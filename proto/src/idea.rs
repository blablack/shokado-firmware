//! A random idea (#88): a few tracks with presets from the card and patterns made up for
//! them, ready to play. The program around this finds the presets and loads them, this
//! chooses among them and writes the music.

use crate::chords::{ALL, SCALES};
use crate::project::{Note, Project, SamplePath, DRUMS, FIRST_PAD, KEYS, PADS, STEP};
use crate::wavetable::Dice;

/// Drums, bass, chords and a lead, on tracks 1 to 4.
pub const PARTS: usize = 4;
/// Presets with a bigger file than this have many zones, and would take too long to load.
pub const MOST_BYTES: u64 = 24 * 1024;

/// Words in a preset's path that say which part it is made for.
const WORDS: [&[&str]; PARTS] = [
    &["kit", "drum", "perc"],
    &["bass", "808"],
    &["pad", "chord", "string", "piano", "organ", "keys"],
    &["lead", "pluck", "synth", "bell", "mallet", "guitar"],
];
/// The chords of four bars, as steps of the scale.
const PROGRESSIONS: [[usize; 4]; 6] = [
    [0, 0, 3, 4],
    [0, 5, 3, 4],
    [0, 3, 0, 4],
    [0, 5, 2, 6],
    [0, 3, 5, 4],
    [0, 0, 5, 6],
];
/// The lowest root that each part but the drums plays, as a key.
const BASS: u8 = 36;
const CHORDS: u8 = 60;
const LEAD: u8 = 72;

fn contains(path: &str, word: &str) -> bool {
    let (path, word) = (path.as_bytes(), word.as_bytes());
    path.windows(word.len())
        .any(|part| part.eq_ignore_ascii_case(word))
}

/// All that an idea is made of. With the same presets on the card, it gives the same idea
/// again, so this is kept to go back to (#88).
#[derive(Debug, Clone, Copy)]
pub struct Record {
    /// Of the tempo, the key and the chords.
    pub seed: u32,
    /// Of each part's own notes.
    pub parts: [u32; PARTS],
    /// The preset of each part. Empty: the part has none.
    pub paths: [SamplePath; PARTS],
}

/// The preset chosen for each part, among those offered so far.
#[derive(Debug, Clone, Copy)]
pub struct Picks {
    pub chosen: [SamplePath; PARTS],
    /// How well the chosen one suits its part, 0 is none chosen, and how many suit as well.
    score: [u8; PARTS],
    seen: [u32; PARTS],
}

impl Picks {
    pub const NONE: Self = Self {
        chosen: [SamplePath::EMPTY; PARTS],
        score: [0; PARTS],
        seen: [0; PARTS],
    };

    /// Look at a preset of this kind of track. Each part gets one of those that suit it
    /// best, all with the same chance.
    pub fn offer(&mut self, dice: &mut Dice, path: SamplePath, kind: u8) {
        for (part, words) in WORDS.iter().enumerate() {
            if kind != if part == 0 { DRUMS } else { KEYS } {
                continue;
            }
            let says = |words: &[&str]| words.iter().any(|word| contains(path.as_str(), word));
            let score = if says(words) {
                3
            } else if part > 0 && WORDS[1..].iter().any(|others| says(others)) {
                1
            } else {
                2
            };
            if score > self.score[part] {
                (self.score[part], self.seen[part]) = (score, 0);
            }
            if score == self.score[part] {
                self.seen[part] += 1;
                if dice.roll(1, self.seen[part]) == 1 {
                    self.chosen[part] = path;
                }
            }
        }
    }

    pub fn found(&self, part: usize) -> bool {
        self.score[part] > 0
    }
}

/// `hits` spread as evenly as they go over `steps`, and turned by `turn`.
fn euclid(step: u32, hits: u32, steps: u32, turn: u32) -> bool {
    (step + turn) % steps * hits % steps < hits
}

/// The key this many steps of the scale above `from`, which is a root.
fn degree(scale: u8, from: u8, steps: usize) -> u8 {
    let notes = SCALES[usize::from(scale) % SCALES.len()].1;
    let of = notes.count_ones() as usize;
    let within = (0..12u8)
        .filter(|note| notes >> note & 1 != 0)
        .nth(steps % of)
        .unwrap_or(0);
    from + within + 12 * (steps / of) as u8
}

fn put(project: &mut Project, track: usize, step: u32, steps: u32, key: u8, velocity: u32) {
    let pattern = &mut project.tracks[track].patterns[0];
    // A full pattern takes no more, which these never come near.
    pattern.add(Note {
        start: (step * STEP) as u16,
        length: (steps * STEP) as u16,
        key,
        velocity: velocity.clamp(1, 127) as u8,
        chance: 100,
        extra: 0,
    });
}

/// The pad whose sample's name has one of these words, or `else_nth` of those with a sound.
fn pad(project: &Project, words: &[&str], else_nth: usize) -> Option<u8> {
    let slots = &project.tracks[0].slots;
    let filled = || (0..PADS).filter(|&pad| slots[pad].sample != 0);
    let named = filled().find(|&pad| {
        let sample = usize::from(slots[pad].sample) - 1;
        let path = project.samples.get(sample).map_or("", SamplePath::as_str);
        let name = path.rsplit('/').next().unwrap_or(path);
        words.iter().any(|word| contains(name, word))
    });
    let found = named.or_else(|| filled().nth(else_nth % filled().count().max(1)));
    found.map(|pad| FIRST_PAD + pad as u8)
}

fn drums(project: &mut Project, dice: &mut Dice) {
    let kick = pad(project, &["kick", "bd"], 0);
    let snare = pad(project, &["snare", "clap", "sd", "rim"], 1);
    let hat = pad(project, &["hat", "hh", "shaker", "ride"], 2);
    let other = pad(project, &["perc", "tom", "conga", "cow", "clave"], 3);
    let (kicks, hats, others) = (dice.roll(3, 5), dice.roll(6, 12), dice.roll(2, 4));
    let turn = dice.roll(0, 15);
    for step in 0..16 {
        if let Some(key) = kick.filter(|_| euclid(step, kicks, 16, 0)) {
            put(project, 0, step, 1, key, 115);
        }
        if let Some(key) = snare.filter(|_| step % 8 == 4) {
            put(project, 0, step, 1, key, 105);
        }
        if let Some(key) = hat.filter(|_| euclid(step, hats, 16, 0)) {
            let soft = dice.roll(50, 75);
            put(
                project,
                0,
                step,
                1,
                key,
                if step % 4 == 0 { 90 } else { soft },
            );
        }
        if let Some(key) = other.filter(|_| euclid(step, others, 16, turn)) {
            put(project, 0, step, 1, key, dice.roll(60, 90));
        }
    }
}

/// Four bars, a chord in each: the bass under them in a rhythm of its own. `song` chooses
/// the chords and `dice` the bass, so that either part can be written again by itself.
fn bass_and_chords(project: &mut Project, song: &mut Dice, dice: &mut Dice, found: [bool; 2]) {
    let bars = PROGRESSIONS[song.roll(0, PROGRESSIONS.len() as u32 - 1) as usize];
    let (root, scale) = (project.root, project.scale);
    let (hits, turn) = (dice.roll(3, 7), dice.roll(0, 3) * 4);
    let fifth = dice.roll(3, 6);
    for (bar, &chord) in bars.iter().enumerate() {
        let start = bar as u32 * 16;
        for step in (0..16).filter(|&step| found[0] && euclid(step, hits, 16, turn)) {
            // Mostly the chord's root, now and then its fifth.
            let above = if dice.roll(1, fifth) == 1 { 4 } else { 0 };
            let key = degree(scale, BASS + root, chord + above);
            put(project, 1, start + step, dice.roll(1, 2), key, 100);
        }
        for above in [0, 2, 4] {
            if found[1] {
                let key = degree(
                    scale,
                    CHORDS + root - 12 * u8::from(chord > 3),
                    chord + above,
                );
                put(project, 2, start, 15, key, 80);
            }
        }
    }
}

/// A melody of another length than the rest, so that they drift against each other.
fn lead(project: &mut Project, dice: &mut Dice) {
    let steps = [16, 24, 32, 48][dice.roll(0, 3) as usize];
    let hits = dice.roll(steps / 8, steps * 3 / 8);
    let turn = dice.roll(0, steps - 1);
    let (root, scale) = (project.root, project.scale);
    let mut at = dice.roll(0, 6) as usize;
    for step in (0..steps).filter(|&step| euclid(step, hits, steps, turn)) {
        // Mostly to a neighbour, within an octave and a bit.
        at = (at + dice.roll(0, 4) as usize).saturating_sub(2).min(9);
        let key = degree(scale, LEAD + root, at);
        put(project, 3, step, dice.roll(1, 2), key, dice.roll(70, 110));
        let pattern = &mut project.tracks[3].patterns[0];
        if dice.roll(1, 4) == 1 {
            let last = usize::from(pattern.count) - 1;
            pattern.notes[last].chance = 60;
        }
    }
    project.tracks[3].patterns[0].steps = steps as u16;
}

/// Write the music for these parts, which have their sounds: patterns, levels and sends,
/// in place of what their tracks had. `fresh`: the tempo and the key too, as the project
/// has nothing else in it.
pub fn compose(project: &mut Project, record: &Record, write: [bool; PARTS], fresh: bool) {
    // The chords have dice of their own: they stay the same when tempo and key do.
    let mut song = Dice::new(record.seed);
    if fresh {
        project.tempo = song.roll(78, 132) as u16 * 10;
        project.swing = if song.roll(1, 3) == 1 {
            song.roll(54, 62) as u8
        } else {
            50
        };
        project.root = song.roll(0, 11) as u8;
        // Only the first five, which its melodies were made for. Not "All", in which
        // anything goes.
        project.scale = song.roll(0, u32::from(ALL) - 1) as u8;
    }
    let mut song = Dice::new(!record.seed);
    let levels = [100, 85, 55, 60];
    let reverb = [0, 0, 30, 35];
    let delay = [0, 0, 0, 25];
    for part in (0..PARTS).filter(|&part| write[part]) {
        let track = &mut project.tracks[part];
        track.volume = levels[part];
        track.clear_patterns();
        project.sends.reverb[part] = reverb[part];
        project.sends.delay[part] = delay[part];
    }
    let [drum_dice, bass_dice, _, lead_dice] = record.parts.map(Dice::new);
    let (mut drum_dice, mut bass_dice, mut lead_dice) = (drum_dice, bass_dice, lead_dice);
    if write[0] {
        drums(project, &mut drum_dice);
    }
    bass_and_chords(project, &mut song, &mut bass_dice, [write[1], write[2]]);
    for part in [1, 2] {
        if write[part] {
            project.tracks[part].patterns[0].steps = 64;
        }
    }
    if write[3] {
        lead(project, &mut lead_dice);
    }
}

#[cfg(test)]
mod tests;
