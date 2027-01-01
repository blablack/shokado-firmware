//! Keys played over MIDI (#58). They play the chosen track, and record like the pads.

use super::*;
use crate::midi::Message;
use crate::midi_clock::{self, Follower};
use crate::modulation::{DESTINATION_NAMES, SHAPE, VOLUME};
use crate::moves::{self, Express, Move};

/// Movements are recorded no closer than this many ticks.
const APART: u32 = 6;

/// What a clock from outside has said so far.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sync {
    follower: Follower,
    /// Start or Continue came: the next clock starts the sequencer.
    armed: bool,
    /// Clocks since the sequencer started with one.
    clocks: Option<u32>,
}

impl Sync {
    pub(super) const NONE: Self = Self {
        follower: Follower::NEW,
        armed: false,
        clocks: None,
    };
}

/// Keys held at once. One more lets the oldest go.
const HELD: usize = 16;

/// The keys that are down, or sounding on under the sustain pedal.
#[derive(Debug, Clone, Copy)]
pub(super) struct Keys {
    held: [Pad; HELD],
    /// Let go while the pedal was down: a bit for each of `held`.
    waiting: u16,
    pedal: bool,
    /// Where the next key goes if all are taken.
    oldest: u8,
    /// The channel of each, what was last recorded of it, and where in its pattern.
    channel: [u8; HELD],
    kept: [Express; HELD],
    at: [u16; HELD],
}

impl Keys {
    pub(super) const NONE: Self = Self {
        held: [Pad::UP; HELD],
        waiting: 0,
        pedal: false,
        oldest: 0,
        channel: [0; HELD],
        kept: [Express::STILL; HELD],
        at: [0; HELD],
    };

    fn place_of(&self, key: u8) -> Option<usize> {
        let is = |held: &Pad| held.sounding.is_some_and(|(_, sounding)| sounding == key);
        self.held.iter().position(is)
    }
}

impl Ui {
    /// Is a clock from outside coming in?
    pub fn follows_clock(&self, now: u32) -> bool {
        self.sync.follower.follows(now)
    }

    /// `now` is in milliseconds.
    pub fn midi(&mut self, message: Message, now: u32, studio: &mut Studio) {
        // A clock that runs all the time mustn't count as somebody playing.
        if message != Message::Clock {
            self.hands.touched();
            self.splash_until = 0;
        }
        match message {
            Message::Clock => self.clock(now, studio),
            Message::Start => {
                if studio.engine.playing() {
                    studio.engine.stop();
                }
                (self.playhead, self.sync.armed) = (0, true);
            }
            Message::Continue => self.sync.armed = true,
            Message::Stop => {
                (self.sync.armed, self.sync.clocks) = (false, None);
                if studio.engine.playing() {
                    studio.engine.stop();
                }
            }
            Message::NoteOn {
                channel,
                key,
                velocity,
            } => self.key_down((channel, key), velocity, studio),
            Message::Bend { .. } | Message::Pressure { .. } | Message::Control { .. } => {
                if self.mpe.hear(message, self.extras.mpe) {
                    self.express_held(studio);
                }
            }
            Message::NoteOff { channel, key } => {
                self.mpe.let_go(channel, self.extras.mpe);
                let Some(place) = self.keys.place_of(key) else {
                    return;
                };
                if self.keys.pedal {
                    self.keys.waiting |= 1 << place;
                } else {
                    self.key_up(place, studio);
                }
            }
            Message::Sustain(down) => {
                self.keys.pedal = down;
                for place in 0..HELD {
                    if !down && self.keys.waiting >> place & 1 != 0 {
                        self.key_up(place, studio);
                    }
                }
            }
        }
    }

    fn clock(&mut self, now: u32, studio: &mut Studio) {
        if let Some(tempo) = self.sync.follower.clock(now) {
            let tempo = tempo.clamp(400, 2400);
            // Not for every tenth that the measuring wobbles.
            if studio.project.tempo.abs_diff(tempo) > 1 {
                studio.project.tempo = tempo;
            }
        }
        if core::mem::take(&mut self.sync.armed) {
            // No count-in: whoever sends the clock is already playing.
            self.start_playing(false, studio);
            self.sync.clocks = Some(0);
            return;
        }
        let playing = studio.engine.playing() && studio.engine.counting() == 0;
        let Some(clocks) = self.sync.clocks.as_mut().filter(|_| playing) else {
            return;
        };
        *clocks += 1;
        // Where the song itself started, as the clock did.
        let ticks = studio.engine.ticks().saturating_sub(self.playhead * BAR);
        studio.engine.set_nudge(midi_clock::nudge(*clocks, ticks));
    }

    #[cfg(test)]
    pub(super) fn keys_down(&self) -> usize {
        self.keys.held.iter().filter(|held| held.down).count()
    }

    fn key_down(&mut self, (channel, key): (u8, u8), velocity: u8, studio: &mut Studio) {
        if let Some(place) = self.keys.place_of(key) {
            self.key_up(place, studio);
        }
        let free = self.keys.held.iter().position(|held| !held.down);
        let place = free.unwrap_or_else(|| {
            let place = usize::from(self.keys.oldest) % HELD;
            self.keys.oldest = self.keys.oldest.wrapping_add(1);
            self.key_up(place, studio);
            place
        });
        // A kit's sounds are keys from 36 up, as most controllers' pads send them.
        let express = self.mpe.express(channel, self.extras.mpe);
        studio.engine.set_touch(channel + 1, express);
        self.keys.held[place] = self.sound(self.track, key, velocity, studio);
        studio.engine.set_touch(0, Express::STILL);
        self.keys.channel[place] = channel;
        self.record_start(place, express, studio);
    }

    /// The movements of a note that was taken off the chosen pattern go with it.
    pub(super) fn drop_stray_moves(&mut self, studio: &mut Studio) {
        if self.page != Page::Seq || self.lane_row > 0 {
            return;
        }
        let number = studio.engine.pattern(self.track);
        let pattern = &studio.project.tracks[self.track].patterns[number];
        let place = moves::place(self.track, number);
        studio.project.moves.prune(place, pattern);
    }

    fn clear_moves(&mut self, studio: &mut Studio) {
        let place = moves::place(self.track, studio.engine.pattern(self.track));
        studio.project.moves.remove(|one| one.place == place);
        self.say("Cleared the bends and pressure");
    }

    /// The settings of what a controller does.
    pub(super) fn tap_touch(&mut self, tap: Tap, studio: &mut Studio) {
        if tap == Tap::ClearMoves {
            self.clear_moves(studio);
            return;
        }
        if tap == Tap::ClearNotes {
            self.clear_notes(studio);
            return;
        }
        let project = &mut *studio.project;
        let Tap::Touch(slide) = tap else {
            return;
        };
        let of = &mut project.tracks[self.track].modulation;
        let to = if slide {
            &mut of.slide
        } else {
            &mut of.pressure
        };
        // Nothing, then every destination but the pitch, which the bend has.
        *to = match *to {
            0 => VOLUME as u8 + 1,
            n if usize::from(n) <= SHAPE => n + 1,
            _ => 0,
        };
        let name = match usize::from(*to).checked_sub(1) {
            Some(n) => DESTINATION_NAMES[n],
            None => "nothing",
        };
        let what = if slide { "Slide" } else { "Pressure" };
        self.say(text(format_args!("{what} changes {name}")).as_str());
    }

    /// Bend and press the keys that are held as their channels say now.
    fn express_held(&mut self, studio: &mut Studio) {
        for place in 0..HELD {
            if !self.keys.held[place].down {
                continue;
            }
            let channel = self.keys.channel[place];
            let express = self.mpe.express(channel, self.extras.mpe);
            studio.engine.express(channel + 1, express);
            self.record_movement(place, express, studio);
        }
    }

    /// How a recorded note starts out.
    fn record_start(&mut self, place: usize, express: Express, studio: &mut Studio) {
        let pad = &self.keys.held[place];
        let (Some((track, key)), Some((pattern, start, _))) = (pad.sounding, pad.recorded) else {
            return;
        };
        let at = moves::place(track.into(), pattern);
        let step = u32::from(start)..u32::from(start) + STEP;
        let old = |one: &Move| one.place == at && one.key == key;
        let moves = &mut studio.project.moves;
        moves.remove(|one| old(one) && step.contains(&one.start.into()));
        for what in [moves::BEND, moves::PRESSURE, moves::SLIDE] {
            let value = express.value(what);
            if value != Express::STILL.value(what) {
                moves.write(Move::new(at, start, key, what, value));
            }
        }
        (self.keys.kept[place], self.keys.at[place]) = (express, start);
    }

    /// Write what changed of a held note into the pattern that it was recorded into.
    fn record_movement(&mut self, place: usize, express: Express, studio: &mut Studio) {
        let pad = &self.keys.held[place];
        let (Some((track, key)), Some((pattern, ..))) = (pad.sounding, pad.recorded) else {
            return;
        };
        let track = usize::from(track);
        if !self.recording || !studio.engine.playing() || studio.engine.pattern(track) != pattern {
            return;
        }
        let tick = studio.engine.position(studio.project, track);
        let tick = (tick - tick % APART) as u16;
        let last = self.keys.at[place];
        let place_of = moves::place(track, pattern);
        for what in [moves::BEND, moves::PRESSURE, moves::SLIDE] {
            let value = express.value(what);
            let kept = self.keys.kept[place].value(what);
            // Not every last step of a finger's wobble, or the list would soon be full.
            let least = if what == moves::BEND { 13 } else { 3 };
            let back = value == Express::STILL.value(what) && value != kept;
            if value.abs_diff(kept) < least && !back {
                continue;
            }
            // What was there since the last one is from an earlier take.
            let passed = |start: u16| {
                if tick >= last {
                    start > last && start <= tick
                } else {
                    start > last || start <= tick
                }
            };
            studio.project.moves.remove(|one| {
                one.place == place_of && one.key == key && one.what == what && passed(one.start)
            });
            let new = Move::new(place_of, tick, key, what, value);
            if !studio.project.moves.write(new) {
                self.say("No room for more movements");
                return;
            }
            self.keys.kept[place].set(what, value);
        }
        self.keys.at[place] = tick;
    }

    fn key_up(&mut self, place: usize, studio: &mut Studio) {
        self.keys.waiting &= !(1 << place);
        let held = core::mem::replace(&mut self.keys.held[place], Pad::UP);
        if held.down {
            self.silence(held, studio);
        }
    }
}
