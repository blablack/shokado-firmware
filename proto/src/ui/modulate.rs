//! The modulation matrix in the screens (#59): its knobs, drawing a lane with a finger, and
//! recording a knob's moves into one.

use super::knobs::{longer, turned, Setting};
use super::*;
use crate::instrument;
use crate::modulation::*;

/// Where the lanes are drawn on the LFO tab: the first one, and how far the next is below.
pub(super) const LANE: Rect = Rect::new(120, 254, 1152, 86);
pub(super) const LANE_APART: i32 = 94;
/// How long after its last turn a knob still writes where it is into its lane.
const HELD_MS: u32 = 700;
/// Of a lane, for each step of a knob that is being recorded.
const LANE_STEP: i32 = 2;

/// A knob whose moves go into a lane.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moving {
    track: usize,
    pattern: usize,
    lane: usize,
    value: i8,
    /// The point written last.
    point: usize,
    until: u32,
}

/// The point of a lane that a pattern is at.
fn point(engine: &Engine, project: &Project, track: usize) -> (usize, usize) {
    let number = engine.pattern(track);
    let ticks = project.tracks[track].patterns[number].ticks().max(1);
    let at = engine.position(project, track) % ticks;
    (number, (at / STEP) as usize % POINTS)
}

impl Ui {
    /// What a knob moves, if the matrix can move it too: the track and the destination.
    fn destination(&self, setting: Setting, project: &Project) -> Option<(usize, usize)> {
        let here = |to| Some((self.track, to));
        let kind = project.tracks[self.track].kind;
        match setting {
            Setting::Cutoff => here(CUTOFF),
            Setting::Resonance => here(RESONANCE),
            Setting::SoundPan => here(PAN),
            Setting::Gain => here(VOLUME),
            Setting::Pitch | Setting::Fine => here(PITCH),
            Setting::Start if kind != GRANULAR && kind != WAVETABLE && !is_synth(kind) => {
                here(SHAPE)
            }
            Setting::TrackPan(n) => Some((n.into(), PAN)),
            Setting::TrackVolume(n) => Some((n.into(), VOLUME)),
            Setting::TrackSend(n) => Some((n.into(), REVERB)),
            Setting::TrackDelay(n) => Some((n.into(), DELAY)),
            Setting::Own(n) => {
                let n = usize::from(n);
                let wave = kind == WAVETABLE
                    && (n == instrument::FIRST_WAVE || n == instrument::SECOND_WAVE);
                let grains = kind == GRANULAR && n == instrument::POSITION;
                let struck = kind == RINGS && n == instrument::POSITION_OF_STRIKE;
                (wave || grains || struck).then_some((self.track, SHAPE))
            }
            _ => None,
        }
    }

    /// While recording, a turned knob writes into a lane and leaves its setting alone. False
    /// if this one is turned as usual.
    pub(super) fn record_move(
        &mut self,
        setting: Setting,
        steps: i32,
        studio: &mut Studio,
    ) -> bool {
        if !self.recording || !studio.engine.playing() || studio.engine.counting() > 0 {
            return false;
        }
        let Some((track, to)) = self.destination(setting, studio.project) else {
            return false;
        };
        let (pattern, at) = point(studio.engine, studio.project, track);
        let Some(lane) = lane_for(&mut studio.project.tracks[track], pattern, to) else {
            self.say("Both lanes are in use: see Inst, Mod");
            return false;
        };
        let lanes = &mut studio.project.tracks[track].patterns[pattern].lanes;
        let held = self
            .moving
            .filter(|held| (held.track, held.pattern, held.lane) == (track, pattern, lane));
        let value = held.map_or(lanes[lane][at], |held| held.value);
        let most = i32::from(LANE_MOST);
        let value = turned(value.into(), steps, LANE_STEP, -most, most) as i8;
        lanes[lane][at] = value;
        if held.is_none() {
            let name = DESTINATION_NAMES[to];
            let message = text(format_args!("{name} into {}", SOURCE_NAMES[LANE_A + lane]));
            self.say(message.as_str());
        }
        self.moving = Some(Moving {
            track,
            pattern,
            lane,
            value,
            point: at,
            until: self.now + HELD_MS,
        });
        true
    }

    /// As the pattern goes on, a knob that was just turned keeps writing where it is.
    pub(super) fn follow_moves(&mut self, studio: &mut Studio) {
        let Some(mut moving) = self.moving else {
            return;
        };
        let (pattern, at) = point(studio.engine, studio.project, moving.track);
        let over = self.now >= moving.until || pattern != moving.pattern;
        if over || !self.recording || !studio.engine.playing() {
            self.moving = None;
            return;
        }
        let chosen = &mut studio.project.tracks[moving.track].patterns[pattern];
        let steps = usize::from(chosen.steps).clamp(1, POINTS);
        let lane = &mut chosen.lanes[moving.lane];
        while moving.point != at % steps {
            moving.point = (moving.point + 1) % steps;
            lane[moving.point] = moving.value;
        }
        self.moving = Some(moving);
    }

    /// A finger on a lane of the LFO tab, or moving over it.
    pub(super) fn draw_on_lane(&mut self, (x, y): (i32, i32), studio: &mut Studio) {
        if self.page == Page::Seq {
            self.draw_on_seq((x, y), studio);
            return;
        }
        let Some((lane, before)) = self.pencil else {
            return;
        };
        let rect = Rect::new(
            LANE.x,
            LANE.y + lane as i32 * LANE_APART,
            LANE.wide,
            LANE.high,
        );
        let number = studio.engine.pattern(self.track);
        let steps = studio.project.tracks[self.track].patterns[number].steps;
        let steps = i32::from(steps).clamp(1, POINTS as i32);
        let at = ((x - rect.x).clamp(0, rect.wide - 1) * steps / rect.wide) as usize;
        let middle = rect.y + rect.high / 2;
        // Near enough to the middle is the middle.
        let value = (middle - y) * i32::from(LANE_MOST) / (rect.high / 2 - 6);
        let value = if value.abs() < 8 { 0 } else { value };
        let value = value.clamp(-100, 100) as i8;
        let lanes = &mut studio.project.tracks[self.track].patterns[number].lanes;
        // All the points since the last place, so that a quick finger leaves no gaps.
        let from = before.map_or(at, usize::from);
        lanes[lane][from.min(at)..=from.max(at)].fill(value);
        self.pencil = Some((lane, Some(at as u16)));
    }

    /// Empty the chosen pattern's lane. Once no pattern of the track draws in it, its row
    /// of the matrix is emptied too, so that a knob can be recorded into it again.
    fn clear_lane(&mut self, lane: usize, studio: &mut Studio) {
        let number = studio.engine.pattern(self.track);
        let track = &mut studio.project.tracks[self.track];
        track.patterns[number].lanes[lane] = [0; POINTS];
        let drawn = |pattern: &Pattern| pattern.lanes[lane] != [0; POINTS];
        if !track.patterns.iter().any(drawn) {
            track.modulation.amounts[LANE_A + lane] = [0; DESTINATIONS];
        }
        self.moving = None;
    }

    pub(super) fn tap_lanes(&mut self, tap: Tap) {
        match tap {
            Tap::LaneRow(row) => self.choose_lane(row.into()),
            _ => self.lane_row = u8::from(self.lane_row == 0),
        }
    }

    pub(super) fn tap_matrix(&mut self, tap: Tap, at: (i32, i32), studio: &mut Studio) {
        match tap {
            Tap::Source(row) => self.mod_row = row,
            Tap::Lane(lane) => {
                self.keep_lane(lane.into(), studio);
                self.pencil = Some((lane.into(), None));
                self.draw_on_lane(at, studio);
            }
            Tap::ClearLane(lane) => self.clear_lane(lane.into(), studio),
            _ => {}
        }
    }

    pub(super) fn turn_matrix(&mut self, setting: Setting, steps: i32, project: &mut Project) {
        let of = &mut project.tracks[self.track].modulation;
        let step =
            |now: u8, by: i32, most: usize| turned(now.into(), steps, by, 0, most as i32) as u8;
        match setting {
            Setting::Amount(to) => {
                let amount = &mut of.amounts[usize::from(self.mod_row)][usize::from(to)];
                *amount = turned((*amount).into(), steps, 2, -100, 100) as i8;
            }
            Setting::LfoShape(n) => {
                let lfo = &mut of.lfos[usize::from(n)];
                lfo.shape = step(lfo.shape, 1, SHAPES.len() - 1);
            }
            Setting::LfoRate(n) => {
                let lfo = &mut of.lfos[usize::from(n)];
                lfo.rate = step(lfo.rate, 1, RATE_NAMES.len() - 1);
            }
            Setting::LfoRestart(n) => {
                let lfo = &mut of.lfos[usize::from(n)];
                lfo.restart = step(lfo.restart, 1, 1);
            }
            Setting::ModAttack => {
                of.attack = longer(of.attack, steps);
            }
            _ => of.decay = longer(of.decay, steps),
        }
    }

    pub(super) fn show_matrix(
        &self,
        setting: Setting,
        project: &Project,
    ) -> (&'static str, Text, u8) {
        let of = &project.tracks[self.track].modulation;
        match setting {
            Setting::Amount(to) => {
                let amount = of.amounts[usize::from(self.mod_row)][usize::from(to)];
                let words = text(format_args!("{amount:+}"));
                (
                    DESTINATION_NAMES[usize::from(to)],
                    words,
                    amount.unsigned_abs(),
                )
            }
            Setting::LfoShape(n) => {
                let shape = usize::from(of.lfos[usize::from(n)].shape).min(SHAPES.len() - 1);
                let words = text(format_args!("{}", SHAPES[shape]));
                let name = ["LFO 1", "LFO 2"][usize::from(n)];
                (name, words, (shape * 100 / (SHAPES.len() - 1)) as u8)
            }
            Setting::LfoRate(n) => {
                let rate = usize::from(of.lfos[usize::from(n)].rate).min(RATE_NAMES.len() - 1);
                let words = text(format_args!("{}", RATE_NAMES[rate]));
                ("Rate", words, (rate * 100 / (RATE_NAMES.len() - 1)) as u8)
            }
            Setting::LfoRestart(n) => {
                let restart = of.lfos[usize::from(n)].restart != 0;
                let words = text(format_args!("{}", if restart { "Note" } else { "Free" }));
                ("Starts", words, u8::from(restart) * 100)
            }
            Setting::ModAttack => {
                let words = text(format_args!("{} ms", of.attack));
                ("Attack", words, knobs::time_amount(of.attack))
            }
            _ => {
                let words = text(format_args!("{} ms", of.decay));
                ("Decay", words, knobs::time_amount(of.decay))
            }
        }
    }
}

/// The lane whose moves go to this destination: the one that goes there and nowhere else, or
/// one that nothing uses, which then does.
fn lane_for(track: &mut Track, pattern: usize, to: usize) -> Option<usize> {
    let mut only = [0; DESTINATIONS];
    only[to] = 100;
    let rows = &track.modulation.amounts[LANE_A..];
    if let Some(lane) = rows.iter().position(|row| *row == only) {
        return Some(lane);
    }
    let unused = |lane: &usize| {
        rows[*lane] == [0; DESTINATIONS] && track.patterns[pattern].lanes[*lane] == [0; POINTS]
    };
    let lane = (0..LANES).find(unused)?;
    track.modulation.amounts[LANE_A + lane] = only;
    Some(lane)
}
