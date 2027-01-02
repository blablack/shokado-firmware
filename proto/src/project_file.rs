//! A project as a JSON file (docs/shokado/formats.md): written here, read in [`read`].
//! Tracks, patterns, scenes and slots count from 1 in it, as on the screens.
//!
//! A track's sound is written like a preset's, but `start`, `end` and `loop` count moments
//! of the sample as Shokado plays it, which are the file's frames up to 48 kHz. So a
//! project keeps them although its samples are missing.

use core::fmt::{self, Write};

use crate::effects;
use crate::engine::SampleInfo;
use crate::instrument;
use crate::modulation::{Lane, Modulation, POINTS};
use crate::moves::{self, Move};
use crate::preset::{self, decimals, escaped};
use crate::project::*;

mod read;
pub use read::{kept_name, read};

pub type Error = &'static str;

/// Room that is enough to write any project.
pub const TEXT_MAX: usize = 0x2F_0000;

/// The file that unsaved work is kept in before the bento turns off. It isn't in the
/// project's folder, so it isn't in the list of projects. Empty, it keeps nothing.
pub const RECOVERY: &str = "recovery.json";

const PRIORITIES: [&str; 3] = ["normal", "high", "low"];
/// In the order of their numbers: `MAIN`, `OUT_2`, `OUT_3`, `OUT_1`.
const OUTPUTS: [&str; 4] = ["main", "out2", "out3", "out1"];
const RETURNS: [&str; 6] = ["level", "size", "tone", "echo", "time", "feedback"];

/// Items of a list, with commas between them.
#[derive(Default)]
struct Commas(bool);

impl Commas {
    fn next(&mut self, to: &mut impl Write) -> fmt::Result {
        if core::mem::replace(&mut self.0, true) {
            to.write_char(',')?;
        }
        to.write_char('\n')
    }
}

fn numbers<T: fmt::Display>(values: &[T], to: &mut impl Write) -> fmt::Result {
    to.write_char('[')?;
    for (n, value) in values.iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        write!(to, "{comma}{value}")?;
    }
    to.write_char(']')
}

fn gain(percent: u8, to: &mut impl Write) -> fmt::Result {
    let db = if percent == 0 {
        -96.0
    } else {
        20.0 * libm::log10f(f32::from(percent) / 100.0)
    };
    to.write_str("\"gain_db\": ")?;
    decimals(db, 1000, to)
}

/// Writes all of the project that isn't as it starts out.
pub fn write(project: &Project, to: &mut impl Write) -> fmt::Result {
    write_kept(project, None, to)
}

/// The same for the recovery file, which also remembers the name the project was open
/// under.
pub fn write_kept(project: &Project, name: Option<&str>, to: &mut impl Write) -> fmt::Result {
    to.write_str("{\n\"shokado\": \"project\",\n\"version\": 1,\n")?;
    if let Some(name) = name {
        to.write_str("\"kept_name\": \"")?;
        escaped(name, to)?;
        to.write_str("\",\n")?;
    }
    let (whole, tenth) = (project.tempo / 10, project.tempo % 10);
    writeln!(to, "\"tempo\": {whole}.{tenth},")?;
    writeln!(to, "\"swing\": {},", project.swing)?;
    let (root, scale) = (project.root, project.scale);
    writeln!(to, "\"key\": {{\"root\": {root}, \"scale\": {scale}}},")?;
    to.write_str("\"tracks\": [")?;
    let mut between = Commas::default();
    for (number, track) in project.tracks.iter().enumerate() {
        between.next(to)?;
        write_track(project, number, track, to)?;
    }
    to.write_str("\n],\n")?;
    write_names("track_names", &project.track_names, to)?;
    write_names("scene_names", &project.scene_names, to)?;
    write_scenes(project, to)?;
    write_song(project, to)?;
    write_effects(project, to)?;
    to.write_str("\n}\n")
}

fn write_track(
    project: &Project,
    number: usize,
    track: &Track,
    to: &mut impl Write,
) -> fmt::Result {
    let kind = preset::KINDS.iter().find(|known| known.0 == track.kind);
    let &(_, kind, list) = kind.unwrap_or(&preset::KINDS[0]);
    write!(to, "{{\"track\": {}, \"type\": \"{kind}\", ", number + 1)?;
    gain(track.volume, to)?;
    write!(
        to,
        ", \"pan\": {}, \"mute\": {}",
        track.pan,
        track.mute != 0
    )?;
    if track.fault != 0 {
        write!(to, ", \"fault\": {}", track.fault)?;
    }
    if project.solo >> number & 1 != 0 {
        to.write_str(", \"solo\": true")?;
    }
    let priority = PRIORITIES
        .get(usize::from(track.priority))
        .unwrap_or(&PRIORITIES[0]);
    let output = OUTPUTS
        .get(usize::from(track.output))
        .unwrap_or(&OUTPUTS[0]);
    write!(
        to,
        ", \"priority\": \"{priority}\", \"output\": \"{output}\""
    )?;
    let (reverb, delay) = (project.sends.reverb[number], project.sends.delay[number]);
    write!(
        to,
        ", \"sends\": {{\"reverb\": {reverb}, \"delay\": {delay}}}"
    )?;
    if !track.preset.as_str().is_empty() {
        to.write_str(", \"preset\": \"")?;
        escaped(track.preset.as_str(), to)?;
        to.write_char('"')?;
    }
    write_play(&track.play, to)?;
    write_sound(project, track, list, to)?;
    write_modulation(&track.modulation, to)?;
    to.write_str(",\n\"patterns\": [")?;
    let mut between = Commas::default();
    for (n, pattern) in track.patterns.iter().enumerate() {
        let still = pattern.lanes.iter().all(|lane| flat(pattern, lane));
        if pattern.steps == 16 && pattern.count == 0 && pattern.direction == 0 && still {
            continue;
        }
        between.next(to)?;
        let moved = project.moves.of(moves::place(number, n));
        write_pattern(n, pattern, moved, to)?;
    }
    to.write_str("]}")
}

fn write_play(play: &Play, to: &mut impl Write) -> fmt::Result {
    if *play == Play::OFF {
        return Ok(());
    }
    let (chords, arp, hold) = (play.chords, play.arp, play.hold);
    write!(
        to,
        ",\n\"play\": {{\"chords\": {chords}, \"arp\": {arp}, \"hold\": {hold}"
    )?;
    let values = [
        ("chord", play.chord),
        ("inversion", play.inversion),
        ("mode", play.mode),
        ("rate", play.rate),
        ("strum", play.strum),
        ("octaves", play.octaves),
        ("gate", play.gate),
    ];
    for (name, value) in values {
        write!(to, ", \"{name}\": {value}")?;
    }
    to.write_char('}')
}

/// The track's sounds as a preset has them, and each with its slot.
fn write_sound(project: &Project, track: &Track, list: &str, to: &mut impl Write) -> fmt::Result {
    let voicing = match track.voicing {
        MONO => "mono",
        LEGATO => "legato",
        _ => "poly",
    };
    write!(
        to,
        ",\n\"sound\": {{\"voicing\": \"{voicing}\", \"glide_ms\": {}",
        track.glide
    )?;
    let names = instrument::names(track.kind);
    if !names.is_empty() {
        to.write_str(", \"settings\": {")?;
        for (n, name) in names.iter().enumerate() {
            let between = if n == 0 { "" } else { ", " };
            write!(to, "{between}\"{name}\": {}", track.own[n])?;
        }
        to.write_char('}')?;
    }
    write!(to, ", \"{list}\": [")?;
    // Moments are written as they are, see above.
    let moments = SampleInfo {
        rate: 1,
        file_rate: 1,
        ..SampleInfo::default()
    };
    let mut between = Commas::default();
    for (n, slot) in track.slots.iter().enumerate() {
        if *slot == Slot::EMPTY {
            continue;
        }
        between.next(to)?;
        write!(to, "{{\"slot\": {}, ", n + 1)?;
        if track.kind == DRUMS {
            write!(to, "\"pad\": {}, ", n % PADS + 1)?;
        }
        let path = usize::from(slot.sample)
            .checked_sub(1)
            .and_then(|sample| project.samples.get(sample));
        let path = path.map_or("", SamplePath::as_str);
        preset::part(slot, path, &moments, to)?;
        to.write_char('}')?;
    }
    to.write_str("]}")
}

/// A track's matrix and what its LFOs and envelope are set to.
fn write_modulation(of: &Modulation, to: &mut impl Write) -> fmt::Result {
    if *of == Modulation::NONE {
        return Ok(());
    }
    write!(
        to,
        ",\n\"modulation\": {{\"attack\": {}, \"decay\": {}, \"lfos\": [",
        of.attack, of.decay
    )?;
    for (n, lfo) in of.lfos.iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        write!(to, "{comma}[{},{},{}]", lfo.shape, lfo.rate, lfo.restart)?;
    }
    // A row for each source that goes somewhere: the source, then to each destination.
    let (pressure, slide) = (of.pressure, of.slide);
    write!(
        to,
        "], \"pressure\": {pressure}, \"slide\": {slide}, \"amounts\": ["
    )?;
    let mut between = Commas::default();
    for (source, row) in of.amounts.iter().enumerate() {
        if row.iter().all(|amount| *amount == 0) {
            continue;
        }
        between.next(to)?;
        write!(to, "{{\"source\": {}, \"to\": ", source + 1)?;
        numbers(row, to)?;
        to.write_char('}')?;
    }
    to.write_str("]}")
}

/// A pattern and its notes. A note is `[start, length, key, velocity, chance]`, then when
/// it plays and which of the pattern's glitches it has, where it has any.
fn write_pattern(
    number: usize,
    pattern: &Pattern,
    moved: &[Move],
    to: &mut impl Write,
) -> fmt::Result {
    let (number, steps, direction) = (number + 1, pattern.steps, pattern.direction);
    write!(
        to,
        "{{\"pattern\": {number}, \"steps\": {steps}, \"direction\": {direction}"
    )?;
    write_lanes(pattern, to)?;
    write_glitches(pattern, to)?;
    write_moves(moved, to)?;
    to.write_str(", \"notes\": [")?;
    for (n, note) in pattern.notes().iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        write!(
            to,
            "{comma}\n[{},{},{},{},{}",
            note.start, note.length, note.key, note.velocity, note.chance
        )?;
        let (when, glitch) = (note.when(), note.glitch_number());
        if glitch != 0 {
            write!(to, ",{when},{glitch}")?;
        } else if when != 0 {
            write!(to, ",{when}")?;
        }
        to.write_char(']')?;
    }
    to.write_str("]}")
}

/// How notes were bent and pressed, each as `[start, key, what, value]`.
fn write_moves(moved: &[Move], to: &mut impl Write) -> fmt::Result {
    if moved.is_empty() {
        return Ok(());
    }
    to.write_str(", \"moves\": [")?;
    for (n, one) in moved.iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        let Move {
            start,
            key,
            what,
            value,
            ..
        } = one;
        write!(to, "{comma}\n[{start},{key},{what},{value}]")?;
    }
    to.write_char(']')
}

/// Nothing is drawn in as much of the lane as the pattern plays.
fn flat(pattern: &Pattern, lane: &Lane) -> bool {
    let steps = usize::from(pattern.steps).clamp(1, POINTS);
    lane[..steps].iter().all(|&value| value == 0)
}

/// Those lanes that aren't flat.
fn write_lanes(pattern: &Pattern, to: &mut impl Write) -> fmt::Result {
    let steps = usize::from(pattern.steps).clamp(1, POINTS);
    if pattern.lanes.iter().all(|lane| flat(pattern, lane)) {
        return Ok(());
    }
    to.write_str(", \"lanes\": [")?;
    let mut between = Commas::default();
    for (lane, values) in pattern.lanes.iter().enumerate() {
        if flat(pattern, values) {
            continue;
        }
        between.next(to)?;
        write!(to, "{{\"lane\": {}, \"points\": ", lane + 1)?;
        numbers(&values[..steps], to)?;
        to.write_char('}')?;
    }
    to.write_char(']')
}

/// The glitches that the pattern's notes have, each once.
fn write_glitches(pattern: &Pattern, to: &mut impl Write) -> fmt::Result {
    let notes = pattern.notes();
    if notes.iter().all(|note| note.glitch_number() == 0) {
        return Ok(());
    }
    to.write_str(", \"glitches\": [")?;
    let mut between = Commas::default();
    for n in 1..=crate::glitch::GLITCHES as u8 {
        let mut used = notes.iter();
        let Some(note) = used.find(|note| note.glitch_number() == n) else {
            continue;
        };
        let glitch = pattern.glitch(note);
        between.next(to)?;
        write!(to, "{{\"number\": {n}, \"repeats\": {}", glitch.repeats)?;
        write!(to, ", \"spacing\": {}", glitch.spacing)?;
        write!(
            to,
            ", \"level\": {}, \"into\": {}",
            glitch.level, glitch.start
        )?;
        write!(
            to,
            ", \"back\": {}, \"drop\": {}}}",
            glitch.backwards, glitch.drop
        )?;
    }
    to.write_char(']')
}

/// The scenes' patterns, and apart from them their mixes.
fn write_scenes(project: &Project, to: &mut impl Write) -> fmt::Result {
    to.write_str("\"scenes\": [")?;
    let mut between = Commas::default();
    for (n, scene) in project.scenes.iter().enumerate() {
        if n < usize::from(project.scene_count) || *scene != [0; TRACKS] {
            between.next(to)?;
            write!(to, "{{\"scene\": {}, \"patterns\": ", n + 1)?;
            numbers(&scene.map(|pattern| u16::from(pattern) + 1), to)?;
            to.write_char('}')?;
        }
    }
    to.write_str("],\n\"mixes\": [")?;
    let mut between = Commas::default();
    for (n, mix) in project.mixes.iter().enumerate() {
        if *mix == SceneMix::EMPTY {
            continue;
        }
        between.next(to)?;
        write!(to, "{{\"scene\": {}", n + 1)?;
        let values = [
            ("saved", mix.saved),
            ("muted", mix.muted),
            ("keeps", mix.keeps),
            ("when", mix.comes_in),
            ("with", mix.transition),
            ("over", mix.length),
            ("fill", mix.fill),
        ];
        for (name, value) in values {
            write!(to, ", \"{name}\": {value}")?;
        }
        to.write_str(", \"volume\": ")?;
        numbers(&mix.volume, to)?;
        to.write_str(", \"pan\": ")?;
        numbers(&mix.pan, to)?;
        if mix.sound.kept != 0 {
            write_scene_sound(&mix.sound, to)?;
        }
        to.write_char('}')?;
    }
    to.write_str("],\n")
}

/// The song's parts, and the parts it repeats: the first, and the last, 0 being the end.
fn write_song(project: &Project, to: &mut impl Write) -> fmt::Result {
    to.write_str("\"song\": [")?;
    let mut between = Commas::default();
    for part in &project.song[..usize::from(project.song_len).min(SONG)] {
        between.next(to)?;
        let scene = u16::from(part.scene) + 1;
        write!(to, "{{\"scene\": {scene}, \"repeats\": {}}}", part.repeats)?;
    }
    let from = u16::from(project.song_from) + 1;
    writeln!(to, "],\n\"loop\": [{from}, {}],", project.song_to)
}

/// An insert of a track or of the master.
fn write_insert(slot: usize, insert: &Insert, to: &mut impl Write) -> fmt::Result {
    let name = effects::NAMES.get(usize::from(insert.kind));
    let name = name.unwrap_or(&effects::NAMES[0]);
    let (on, ping_pong) = (insert.on, insert.ping_pong);
    write!(
        to,
        "{{\"slot\": {}, \"effect\": \"{name}\", \"on\": {on}",
        slot + 1
    )?;
    to.write_str(", \"settings\": ")?;
    numbers(&insert.settings, to)?;
    write!(
        to,
        ", \"ping_pong\": {ping_pong}, \"sidechain\": {}}}",
        insert.key
    )
}

/// The typed names, if there are any.
fn write_names(key: &str, names: &[SamplePath], to: &mut impl Write) -> fmt::Result {
    if names.iter().all(|name| name.as_str().is_empty()) {
        return Ok(());
    }
    write!(to, "\"{key}\": [")?;
    let mut between = Commas::default();
    for name in names {
        between.next(to)?;
        to.write_char('"')?;
        escaped(name.as_str(), to)?;
        to.write_char('"')?;
    }
    to.write_str("],\n")
}

/// The effects that a scene brings back.
fn write_scene_sound(sound: &SceneSound, to: &mut impl Write) -> fmt::Result {
    to.write_str(", \"reverb\": ")?;
    numbers(&sound.reverb, to)?;
    to.write_str(", \"delay\": ")?;
    numbers(&sound.delay, to)?;
    to.write_str(", \"eq\": [")?;
    for (n, value) in sound.eq.as_flattened().iter().enumerate() {
        let between = if n == 0 { "" } else { ", " };
        write!(to, "{between}{value}")?;
    }
    to.write_str("], \"inserts\": [")?;
    write_inserts(&sound.inserts, to)?;
    to.write_char(']')
}

fn write_inserts(inserts: &[[Insert; 2]; TRACKS + 1], to: &mut impl Write) -> fmt::Result {
    let mut between = Commas::default();
    for (place, chain) in inserts.iter().enumerate() {
        for (slot, insert) in chain.iter().enumerate() {
            if insert.kind == 0 {
                continue;
            }
            between.next(to)?;
            // Track 9 is the master.
            write!(to, "{{\"track\": {}, \"insert\": ", place + 1)?;
            write_insert(slot, insert, to)?;
            to.write_char('}')?;
        }
    }
    Ok(())
}

/// The inserts, a list for each track and one for the master, and the sends' returns.
fn write_effects(project: &Project, to: &mut impl Write) -> fmt::Result {
    to.write_str("\"inserts\": [")?;
    write_inserts(&project.inserts, to)?;
    to.write_str("],\n\"returns\": {")?;
    for (name, value) in RETURNS.iter().zip(project.sends.returns) {
        write!(to, "\"{name}\": {value}, ")?;
    }
    let sends = &project.sends;
    if sends.cloud {
        write!(to, "\"cloud\": true, \"shimmer\": {}, ", sends.shimmer)?;
    }
    if sends.delay_type == TAPE_DELAY {
        let (flutter, tone) = (sends.flutter, sends.delay_tone);
        let name = DELAY_TYPES[usize::from(TAPE_DELAY)];
        write!(to, "\"delay_type\": \"{name}\", ")?;
        write!(to, "\"flutter\": {flutter}, \"delay_tone\": {tone}, ")?;
    }
    to.write_str("\"eq\": [")?;
    for (n, value) in sends.eq.as_flattened().iter().enumerate() {
        let between = if n == 0 { "" } else { ", " };
        write!(to, "{between}{value}")?;
    }
    to.write_str("], ")?;
    if sends.fill != [0; TRACKS + 1] {
        to.write_str("\"fill\": [")?;
        for (n, value) in sends.fill.iter().enumerate() {
            let between = if n == 0 { "" } else { ", " };
            write!(to, "{between}{value}")?;
        }
        to.write_str("], ")?;
    }
    write!(
        to,
        "\"ping_pong\": {}, \"loud\": {}}}",
        sends.ping_pong, sends.loud
    )
}

#[cfg(test)]
mod tests;
