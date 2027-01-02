//! Reading a project file. Fields we don't know are skipped, so a later Shokado can add
//! some. `shokado` and `version` come first, and a track's `type` before its `sound`.

use crate::moves::{self, Move, Moves};
use core::fmt::Write;

use super::{Error, OUTPUTS, PRIORITIES, RETURNS};
use crate::effects;
use crate::glitch::{Glitch, GLITCHES};
use crate::instrument;
use crate::json::Json;
use crate::modulation::{Lfo, Modulation, LANES, POINTS, SOURCES};
use crate::preset::{self, pair, setting};
use crate::project::*;
use crate::ui::Text;

const DAMAGED: Error = "the project file looks damaged";
const NOT_OURS: Error = "not a project, or from a newer Shokado";

/// A whole number that fits.
fn int<T: TryFrom<i64>>(json: &mut Json) -> Result<T, Error> {
    let number = json.number()?;
    T::try_from(number as i64).map_err(|_| DAMAGED)
}

/// A number counted from 1, up to `most`, as counted from 0.
fn index(json: &mut Json, most: usize) -> Result<usize, Error> {
    let number: usize = int(json)?;
    let index = number.checked_sub(1).filter(|index| *index < most);
    index.ok_or(DAMAGED)
}

/// Where in the list this word is. 0, the first of them, for one that we don't know.
fn word(json: &mut Json, known: &[&str]) -> Result<u8, Error> {
    let mut bytes = [0; 16];
    let word = json.string(&mut bytes)?;
    let found = known.iter().position(|known| *known == word);
    Ok(found.unwrap_or(0) as u8)
}

/// The values of a list, into `to`. Any more than it takes are damage.
fn list<T: TryFrom<i64>>(json: &mut Json, to: &mut [T]) -> Result<(), Error> {
    let mut places = to.iter_mut();
    json.array(|json| {
        *places.next().ok_or(DAMAGED)? = int(json)?;
        Ok(())
    })
}

/// Replaces everything in `project`. After an error it holds part of the file.
pub fn read(project: &mut Project, text: &str) -> Result<(), Error> {
    project.clear();
    let (mut ours, mut version) = (false, 0);
    Json::new(text).object(|json, name| {
        match name {
            "shokado" => {
                let mut bytes = [0; 16];
                ours = json.string(&mut bytes)? == "project";
            }
            "version" => version = int::<u32>(json)?,
            _ if !ours || version != 1 => return Err(NOT_OURS),
            "tempo" => project.tempo = (json.number()? * 10.0 + 0.5) as u16,
            "swing" => project.swing = int(json)?,
            "key" => json.object(|json, name| {
                match name {
                    "root" => project.root = index_from_0(json, 12)? as u8,
                    "scale" => project.scale = int(json)?,
                    _ => json.skip()?,
                }
                Ok(())
            })?,
            "tracks" => json.array(|json| track(project, json))?,
            "track_names" => names(&mut project.track_names, json)?,
            "scene_names" => names(&mut project.scene_names, json)?,
            "scenes" => json.array(|json| scene(project, json))?,
            "mixes" => json.array(|json| mix(project, json))?,
            "song" => json.array(|json| part(project, json))?,
            "loop" => {
                let [from, to] = pair(json)?;
                project.song_from = (from as u8).saturating_sub(1);
                project.song_to = to as u8;
            }
            "inserts" => json.array(|json| insert(&mut project.inserts, json))?,
            "returns" => returns(&mut project.sends, json)?,
            _ => json.skip()?,
        }
        Ok(())
    })?;
    if !ours || version != 1 {
        return Err(NOT_OURS);
    }
    Ok(())
}

fn index_from_0(json: &mut Json, below: usize) -> Result<usize, Error> {
    let number: usize = int(json)?;
    (number < below).then_some(number).ok_or(DAMAGED)
}

/// The name that the project in a recovery file was open under, which may be none.
pub fn kept_name(text: &str) -> Text {
    let mut name = Text::EMPTY;
    // A file without it, or a damaged one, has none.
    let _ = Json::new(text).object(|json, field| {
        if field != "kept_name" {
            return json.skip();
        }
        let mut bytes = [0; SAMPLE_PATH];
        let _ = name.write_str(json.string(&mut bytes)?);
        Ok(())
    });
    name
}

fn track(project: &mut Project, json: &mut Json) -> Result<(), Error> {
    let mut number = None;
    json.object(|json, name| {
        if name == "track" {
            number = Some(index(json, TRACKS)?);
            return Ok(());
        }
        // Every other field needs to know which track it is of.
        let number = number.ok_or(DAMAGED)?;
        let track = &mut project.tracks[number];
        match name {
            "type" => {
                let mut bytes = [0; 16];
                let word = json.string(&mut bytes)?;
                let kind = preset::KINDS.iter().find(|kind| kind.1 == word);
                track.kind = kind.ok_or(DAMAGED)?.0;
                track.own = instrument::usual(track.kind);
            }
            "gain_db" => track.volume = preset::volume(json.number()?),
            "pan" => track.pan = int(json)?,
            "mute" => track.mute = u8::from(json.boolean()?),
            "fault" => track.fault = int::<u8>(json)?.min(100),
            "solo" => project.solo |= u8::from(json.boolean()?) << number,
            "priority" => track.priority = word(json, &PRIORITIES)?,
            "output" => track.output = word(json, &OUTPUTS)?,
            "sends" => json.object(|json, name| {
                match name {
                    "reverb" => project.sends.reverb[number] = int(json)?,
                    "delay" => project.sends.delay[number] = int(json)?,
                    _ => json.skip()?,
                }
                Ok(())
            })?,
            "preset" => {
                let mut bytes = [0; SAMPLE_PATH];
                let path = json.string(&mut bytes)?;
                track.preset = SamplePath::new(path).ok_or(DAMAGED)?;
            }
            "play" => play(&mut track.play, json)?,
            "sound" => sound(project, number, json)?,
            "modulation" => modulation(&mut track.modulation, json)?,
            "patterns" => {
                let moves = &mut project.moves;
                json.array(|json| pattern(track, (moves, number), json))?;
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn play(play: &mut Play, json: &mut Json) -> Result<(), Error> {
    json.object(|json, name| {
        match name {
            "chords" => play.chords = json.boolean()?,
            "arp" => play.arp = json.boolean()?,
            "hold" => play.hold = json.boolean()?,
            "chord" => play.chord = int(json)?,
            "inversion" => play.inversion = int(json)?,
            "mode" => play.mode = int(json)?,
            "rate" => play.rate = int(json)?,
            "strum" => play.strum = int(json)?,
            "octaves" => play.octaves = int(json)?,
            "gate" => play.gate = int(json)?,
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn sound(project: &mut Project, number: usize, json: &mut Json) -> Result<(), Error> {
    json.object(|json, name| {
        let track = &mut project.tracks[number];
        match name {
            "voicing" => track.voicing = word(json, &["poly", "mono", "legato"])?,
            "glide_ms" => track.glide = int(json)?,
            "settings" => {
                let names = instrument::names(track.kind);
                json.object(|json, name| {
                    match names.iter().position(|known| *known == name) {
                        Some(which) => track.own[which] = int(json)?,
                        None => json.skip()?,
                    }
                    Ok(())
                })?;
            }
            "pads" | "zones" | "slices" | "sounds" | "oscillators" => {
                json.array(|json| slot(project, number, json))?;
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn slot(project: &mut Project, track: usize, json: &mut Json) -> Result<(), Error> {
    let mut place = None;
    json.object(|json, name| {
        if name == "slot" {
            place = Some(index(json, SOUNDS)?);
            return Ok(());
        }
        if name == "sample" {
            let mut bytes = [0; SAMPLE_PATH];
            let path = json.string(&mut bytes)?;
            if !path.is_empty() {
                let sample = project.sample(path).ok_or(DAMAGED)?;
                let place = place.ok_or(DAMAGED)?;
                project.tracks[track].slots[place].sample = sample as u16 + 1;
            }
            return Ok(());
        }
        let slot = &mut project.tracks[track].slots[place.ok_or(DAMAGED)?];
        match name {
            "start" => slot.start = int(json)?,
            "end" => slot.end = int(json)?,
            "loop" => {
                let [from, to] = pair(json)?;
                (slot.loop_from, slot.loop_to) = (from as u32, to as u32);
            }
            _ => setting(json, name, slot)?,
        }
        Ok(())
    })
}

fn modulation(of: &mut Modulation, json: &mut Json) -> Result<(), Error> {
    json.object(|json, name| {
        match name {
            "attack" => of.attack = int(json)?,
            "decay" => of.decay = int(json)?,
            "pressure" => of.pressure = int(json)?,
            "slide" => of.slide = int(json)?,
            "lfos" => {
                let mut lfos = of.lfos.iter_mut();
                json.array(|json| {
                    let mut values = [0u8; 3];
                    list(json, &mut values)?;
                    let [shape, rate, restart] = values;
                    *lfos.next().ok_or(DAMAGED)? = Lfo {
                        shape,
                        rate,
                        restart,
                    };
                    Ok(())
                })?;
            }
            "amounts" => json.array(|json| {
                let mut source = None;
                json.object(|json, name| {
                    match name {
                        "source" => source = Some(index(json, SOURCES)?),
                        "to" => {
                            let row = &mut of.amounts[source.ok_or(DAMAGED)?];
                            list(json, row)?;
                            row.iter_mut()
                                .for_each(|amount| *amount = (*amount).clamp(-100, 100));
                        }
                        _ => json.skip()?,
                    }
                    Ok(())
                })
            })?,
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn pattern(
    track: &mut Track,
    (moves, of_track): (&mut Moves, usize),
    json: &mut Json,
) -> Result<(), Error> {
    let mut number = None;
    json.object(|json, name| {
        if name == "pattern" {
            number = Some(index(json, PATTERNS)?);
            return Ok(());
        }
        let pattern = &mut track.patterns[number.ok_or(DAMAGED)?];
        match name {
            "steps" => pattern.steps = int(json)?,
            "direction" => pattern.direction = int(json)?,
            "lanes" => json.array(|json| lane(pattern, json))?,
            "glitches" => json.array(|json| glitch(pattern, json))?,
            "notes" => json.array(|json| note(pattern, json))?,
            "moves" => {
                let place = moves::place(of_track, number.ok_or(DAMAGED)?);
                json.array(|json| movement(moves, place, json))?;
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn lane(pattern: &mut Pattern, json: &mut Json) -> Result<(), Error> {
    let mut lane = None;
    json.object(|json, name| {
        match name {
            "lane" => lane = Some(index(json, LANES)?),
            key @ ("points" | "values") => {
                let steps = usize::from(pattern.steps).clamp(1, POINTS);
                let values = &mut pattern.lanes[lane.ok_or(DAMAGED)?];
                list(json, values)?;
                // Files from before had 128 values, spread over the pattern.
                if key == "values" {
                    let mut old = [0; 128];
                    old.copy_from_slice(&values[..128]);
                    values.fill(0);
                    for (n, value) in values[..steps].iter_mut().enumerate() {
                        *value = old[n * 128 / steps];
                    }
                }
                values
                    .iter_mut()
                    .for_each(|value| *value = (*value).clamp(-100, 100));
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn glitch(pattern: &mut Pattern, json: &mut Json) -> Result<(), Error> {
    let mut number = None;
    let mut glitch = Glitch::NONE;
    json.object(|json, name| {
        match name {
            "number" => number = Some(index(json, GLITCHES)?),
            "repeats" => glitch.repeats = int(json)?,
            "spacing" => glitch.spacing = int(json)?,
            "level" => glitch.level = int(json)?,
            "into" => glitch.start = int(json)?,
            "back" => glitch.backwards = int(json)?,
            "drop" => glitch.drop = int(json)?,
            _ => json.skip()?,
        }
        Ok(())
    })?;
    pattern.glitches[number.ok_or(DAMAGED)?] = glitch.fitted();
    Ok(())
}

/// `[start, key, what, value]`
fn movement(moves: &mut Moves, place: u8, json: &mut Json) -> Result<(), Error> {
    let mut values = [0i16; 4];
    list(json, &mut values)?;
    let [start, key, what, value] = values;
    let start = u16::try_from(start).map_err(|_| DAMAGED)?;
    let key = u8::try_from(key).map_err(|_| DAMAGED)?;
    let what = u8::try_from(what).map_err(|_| DAMAGED)?;
    moves.write(Move::new(place, start, key, what, value));
    Ok(())
}

/// `[start, length, key, velocity, chance, when, glitch]`, the last two of which may be
/// left out.
fn note(pattern: &mut Pattern, json: &mut Json) -> Result<(), Error> {
    let mut values = [0u16; 7];
    let mut count = 0;
    json.array(|json| {
        *values.get_mut(count).ok_or(DAMAGED)? = int(json)?;
        count += 1;
        Ok(())
    })?;
    if count < 5 {
        return Err(DAMAGED);
    }
    let [start, length, key, velocity, chance, when, glitch] = values;
    let byte = |value: u16| u8::try_from(value).map_err(|_| DAMAGED);
    let mut note = Note {
        start,
        length,
        key: byte(key)?,
        velocity: byte(velocity)?,
        chance: byte(chance)?,
        extra: 0,
    };
    note.set_when(byte(when)?);
    note.set_glitch_number(byte(glitch)? & 0x0F);
    if !pattern.add(note) {
        return Err(DAMAGED);
    }
    Ok(())
}

fn scene(project: &mut Project, json: &mut Json) -> Result<(), Error> {
    let mut number = None;
    json.object(|json, name| {
        match name {
            "scene" => {
                let scene = index(json, SCENES)?;
                number = Some(scene);
                project.scene_count = project.scene_count.max(scene as u8 + 1);
            }
            "patterns" => {
                let patterns = &mut project.scenes[number.ok_or(DAMAGED)?];
                let mut places = patterns.iter_mut();
                json.array(|json| {
                    *places.next().ok_or(DAMAGED)? = index(json, PATTERNS)? as u8;
                    Ok(())
                })?;
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn names(to: &mut [SamplePath], json: &mut Json) -> Result<(), Error> {
    let mut number = 0;
    json.array(|json| {
        let mut bytes = [0; SAMPLE_PATH];
        let name = json.string(&mut bytes)?;
        *to.get_mut(number).ok_or(DAMAGED)? = SamplePath::new(name).ok_or(DAMAGED)?;
        number += 1;
        Ok(())
    })
}

fn mix(project: &mut Project, json: &mut Json) -> Result<(), Error> {
    let mut number = None;
    json.object(|json, name| {
        if name == "scene" {
            number = Some(index(json, SCENES)?);
            return Ok(());
        }
        let mix = &mut project.mixes[number.ok_or(DAMAGED)?];
        match name {
            "saved" => mix.saved = int(json)?,
            "muted" => mix.muted = int(json)?,
            "keeps" => mix.keeps = int(json)?,
            "when" => mix.comes_in = int(json)?,
            "with" => mix.transition = int(json)?,
            "over" => mix.length = int(json)?,
            "fill" => mix.fill = int(json)?,
            "volume" => list(json, &mut mix.volume)?,
            "pan" => list(json, &mut mix.pan)?,
            "reverb" => {
                mix.sound.kept = 1;
                list(json, &mut mix.sound.reverb)?;
            }
            "delay" => list(json, &mut mix.sound.delay)?,
            "eq" => list(json, mix.sound.eq.as_flattened_mut())?,
            "inserts" => json.array(|json| insert(&mut mix.sound.inserts, json))?,
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn part(project: &mut Project, json: &mut Json) -> Result<(), Error> {
    let number = usize::from(project.song_len);
    let part = project.song.get_mut(number).ok_or(DAMAGED)?;
    project.song_len += 1;
    json.object(|json, name| {
        match name {
            "scene" => {
                let scene: u16 = int(json)?;
                part.scene = u8::try_from(scene.saturating_sub(1)).map_err(|_| DAMAGED)?;
            }
            "repeats" => part.repeats = int(json)?,
            _ => json.skip()?,
        }
        Ok(())
    })
}

/// An insert of a track, or of the master, which is track 9.
fn insert(inserts: &mut [[Insert; 2]; TRACKS + 1], json: &mut Json) -> Result<(), Error> {
    let mut place = None;
    json.object(|json, name| {
        match name {
            "track" => place = Some(index(json, TRACKS + 1)?),
            "insert" => {
                let chain = &mut inserts[place.ok_or(DAMAGED)?];
                let mut slot = None;
                json.object(|json, name| {
                    if name == "slot" {
                        slot = Some(index(json, 2)?);
                        return Ok(());
                    }
                    let insert = &mut chain[slot.ok_or(DAMAGED)?];
                    match name {
                        "effect" => insert.kind = word(json, &effects::NAMES)?,
                        "on" => insert.on = json.boolean()?,
                        "settings" => list(json, &mut insert.settings)?,
                        "ping_pong" => insert.ping_pong = json.boolean()?,
                        "sidechain" => insert.key = int(json)?,
                        _ => json.skip()?,
                    }
                    Ok(())
                })?;
            }
            _ => json.skip()?,
        }
        Ok(())
    })
}

fn returns(sends: &mut Sends, json: &mut Json) -> Result<(), Error> {
    json.object(|json, name| {
        if let Some(at) = RETURNS.iter().position(|known| *known == name) {
            sends.returns[at] = int(json)?;
        } else if name == "ping_pong" {
            sends.ping_pong = json.boolean()?;
        } else if name == "eq" {
            list(json, sends.eq.as_flattened_mut())?;
        } else if name == "fill" {
            list(json, &mut sends.fill)?;
        } else if name == "delay_type" {
            sends.delay_type = word(json, &DELAY_TYPES)?;
        } else if name == "flutter" {
            sends.flutter = int(json)?;
        } else if name == "delay_tone" {
            sends.delay_tone = int(json)?;
        } else if name == "cloud" {
            sends.cloud = json.boolean()?;
        } else if name == "shimmer" {
            sends.shimmer = int(json)?;
        } else if name == "loud" {
            sends.loud = json.boolean()?;
        } else {
            json.skip()?;
        }
        Ok(())
    })
}
