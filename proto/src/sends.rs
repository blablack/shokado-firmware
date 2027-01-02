//! The shared reverb and delay: what the tracks send there, and what comes back.

use crate::beeps::RATE;
use crate::controls::{checksum, Message, MESSAGE_LEN};
use crate::effects::{self, part};
use crate::project::{Insert, Project, TAPE_DELAY, TRACKS};
use crate::reverb;
use crate::tape_delay;

/// The tone of the send's delay, which has no knob of its own.
const DELAY_TONE: u8 = 70;
/// With nothing sent, and this long as quiet as this, the reverb or the delay goes to sleep.
/// Each by itself, so that one that isn't used doesn't run for the other's sake (#152).
/// The inserts of a track go to sleep by the same measure (#151).
pub(crate) const QUIET_FOR: u32 = 3 * RATE;
pub(crate) const QUIET: f32 = 0.000_1;

/// All that the two sends need to know of a project. It fits a message between the chips,
/// for the second one to run them (#79).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// As [`crate::project::Sends::returns`].
    pub returns: [u8; 6],
    pub tempo: u16,
    pub ping_pong: bool,
    pub cloud: bool,
    pub shimmer: u8,
    pub freeze: bool,
    /// As [`crate::project::Sends::delay_type`], and the tape's settings.
    pub delay_type: u8,
    pub flutter: u8,
    pub delay_tone: u8,
    /// Whether any track sends to the reverb, and to the delay: they stay awake.
    pub sending: [bool; 2],
}

/// The kind of our message with these, next to stock's 2 and 7.
const KIND: u16 = 0x5A03;
const CHECKSUM_AT: usize = MESSAGE_LEN - 4;

impl Settings {
    pub fn of(project: &Project) -> Self {
        let sends = &project.sends;
        Self {
            returns: sends.returns,
            tempo: project.tempo,
            ping_pong: sends.ping_pong,
            cloud: sends.cloud,
            shimmer: sends.shimmer,
            freeze: sends.freeze,
            delay_type: sends.delay_type,
            flutter: sends.flutter,
            delay_tone: sends.delay_tone,
            sending: [sends.reverb != [0; TRACKS], sends.delay != [0; TRACKS]],
        }
    }

    pub fn message(&self) -> Message {
        let mut message = [0; MESSAGE_LEN];
        message[..2].copy_from_slice(&KIND.to_le_bytes());
        message[8..14].copy_from_slice(&self.returns);
        message[14..16].copy_from_slice(&self.tempo.to_le_bytes());
        let flags = [
            self.ping_pong,
            self.cloud,
            self.freeze,
            self.sending[0],
            self.sending[1],
        ];
        message[16] = flags
            .iter()
            .rev()
            .fold(0, |all, on| all << 1 | u8::from(*on));
        message[17] = self.shimmer;
        message[18..21].copy_from_slice(&[self.delay_type, self.flutter, self.delay_tone]);
        let sum = checksum(&message[..CHECKSUM_AT]);
        message[CHECKSUM_AT..].copy_from_slice(&sum.to_le_bytes());
        message
    }

    /// None for another kind of message, or a damaged one.
    pub fn from_message(message: &Message) -> Option<Self> {
        let sum = checksum(&message[..CHECKSUM_AT]).to_le_bytes();
        if message[..2] != KIND.to_le_bytes() || message[CHECKSUM_AT..] != sum {
            return None;
        }
        let flag = |bit: u8| message[16] >> bit & 1 != 0;
        Some(Self {
            returns: core::array::from_fn(|n| message[8 + n]),
            tempo: u16::from_le_bytes([message[14], message[15]]),
            ping_pong: flag(0),
            cloud: flag(1),
            freeze: flag(2),
            shimmer: message[17],
            delay_type: message[18],
            flutter: message[19],
            delay_tone: message[20],
            sending: [flag(3), flag(4)],
        })
    }
}

/// The two sends of a piece of sound of `N` moments.
#[derive(Debug, Clone, Copy)]
pub struct Returns<const N: usize> {
    reverb_in: [[f32; 2]; N],
    delay_in: [[f32; 2]; N],
    reverb: reverb::State,
    delay: effects::State,
    tape: tape_delay::State,
    /// The type that the line belongs to.
    delay_type: u8,
    /// What [`DELAY_TONE`] comes to, or 0 as long as nobody has worked it out.
    delay_open: f32,
    reverb_runs: Runs,
    delay_runs: Runs,
}

/// Whether the reverb or the delay runs.
#[derive(Debug, Clone, Copy)]
struct Runs {
    /// Something was sent, and may still ring.
    awake: bool,
    quiet: u32,
}

impl Runs {
    const NOT: Self = Self {
        awake: false,
        quiet: 0,
    };

    fn fed(&mut self) {
        (self.awake, self.quiet) = (true, 0);
    }

    /// After a piece of `moments`, in which `heard` came back. False if it just went to sleep.
    fn goes_on(&mut self, sending: bool, heard: f32, moments: u32) -> bool {
        self.quiet = if sending || heard > QUIET {
            0
        } else {
            self.quiet + moments
        };
        if self.quiet > QUIET_FOR {
            *self = Self::NOT;
        }
        self.awake
    }
}

impl<const N: usize> Returns<N> {
    pub const NONE: Self = Self {
        reverb_in: [[0.0; 2]; N],
        delay_in: [[0.0; 2]; N],
        reverb: reverb::State::NONE,
        delay: effects::State::NONE,
        tape: tape_delay::State::NONE,
        delay_type: 0,
        delay_open: 0.0,
        reverb_runs: Runs::NOT,
        delay_runs: Runs::NOT,
    };

    /// Does this track send anything?
    pub fn sends(project: &Project, track: usize) -> bool {
        (project.sends.reverb[track], project.sends.delay[track]) != (0, 0)
    }

    /// Take a track's share of its sound: these percents for the reverb and the delay.
    pub fn take(&mut self, track: usize, percents: [u8; 2], sound: &[[f32; 2]; N]) {
        if track >= TRACKS || percents == [0; 2] {
            return;
        }
        if percents[0] > 0 {
            self.reverb_runs.fed();
        }
        if percents[1] > 0 {
            self.delay_runs.fed();
        }
        let shares = percents.map(part);
        for ((reverb, delay), moment) in
            self.reverb_in.iter_mut().zip(&mut self.delay_in).zip(sound)
        {
            for side in 0..2 {
                reverb[side] += moment[side] * shares[0];
                delay[side] += moment[side] * shares[1];
            }
        }
    }

    /// Throw some of a track into the delay, whatever it sends there: a scene's echo tail
    /// (#52).
    pub fn throw(&mut self, share: f32, sound: &[[f32; 2]; N]) {
        self.delay_runs.fed();
        for (delay, moment) in self.delay_in.iter_mut().zip(sound) {
            delay[0] += moment[0] * share;
            delay[1] += moment[1] * share;
        }
    }

    /// Add what comes back to `block`, and forget what was taken for this piece. Returns the
    /// loudest moment of what came back from the reverb and from the delay, left and right.
    pub fn give(
        &mut self,
        settings: &Settings,
        block: &mut [[f32; 2]; N],
        line: Option<&mut [i16]>,
        room: Option<&mut [f32]>,
    ) -> [[f32; 2]; 2] {
        let back = self.run(settings, line, room);
        add(settings, &back, block)
    }

    /// What comes back for what was taken for this piece: reverb left and right, then delay
    /// left and right, before the reverb's level. All zeros for one that sleeps.
    pub fn run(
        &mut self,
        settings: &Settings,
        line: Option<&mut [i16]>,
        room: Option<&mut [f32]>,
    ) -> [[f32; 4]; N] {
        let [_, size, tone, ..] = settings.returns;
        let moments = N as u32;
        let mut back = [[0.0; 4]; N];
        if let Some(room) = room.filter(|_| self.reverb_runs.awake) {
            let cloud = settings.cloud.then_some(reverb::Cloud {
                shimmer: settings.shimmer,
                freeze: settings.freeze,
            });
            self.reverb
                .run([size, tone], cloud, &mut self.reverb_in, room);
            let mut heard = 0.0f32;
            for (out, wet) in back.iter_mut().zip(&self.reverb_in) {
                (out[0], out[1]) = (wet[0], wet[1]);
                heard = heard.max(wet[0].abs()).max(wet[1].abs());
            }
            if !self
                .reverb_runs
                .goes_on(settings.sending[0], heard, moments)
            {
                self.reverb = reverb::State::NONE;
            }
            self.reverb_in = [[0.0; 2]; N];
        }
        if let Some(line) = line.filter(|_| self.delay_runs.awake) {
            self.run_delay(settings, line);
            let mut heard = 0.0f32;
            for (out, wet) in back.iter_mut().zip(&self.delay_in) {
                (out[2], out[3]) = (wet[0], wet[1]);
                heard = heard.max(wet[0].abs()).max(wet[1].abs());
            }
            if !self.delay_runs.goes_on(settings.sending[1], heard, moments) {
                self.forget_delay();
            }
            self.delay_in = [[0.0; 2]; N];
        }
        back
    }

    /// Nothing of what is in the line is heard again.
    fn forget_delay(&mut self) {
        self.delay = effects::State::NONE;
        self.tape = tape_delay::State::NONE;
    }

    /// Turn what is in `delay_in` into its echoes, with the type that is chosen.
    fn run_delay(&mut self, settings: &Settings, line: &mut [i16]) {
        let [_, _, _, echo, time, feedback] = settings.returns;
        if self.delay_type != settings.delay_type {
            self.delay_type = settings.delay_type;
            self.forget_delay();
        }
        if settings.delay_type == TAPE_DELAY {
            let knobs = tape_delay::Knobs {
                moments: effects::delay_moments(time, settings.tempo),
                feedback: part(feedback),
                tone: part(settings.delay_tone),
                flutter: part(settings.flutter),
                level: part(echo),
                ping_pong: settings.ping_pong,
            };
            self.tape.run(knobs, &mut self.delay_in, line);
            return;
        }
        let insert = Insert {
            kind: effects::DELAY,
            on: true,
            settings: [time, feedback, DELAY_TONE, echo],
            ping_pong: settings.ping_pong,
            key: 0,
        };
        if self.delay_open == 0.0 {
            self.delay_open = effects::one_pole(DELAY_TONE);
        }
        let (open, tempo) = (self.delay_open, settings.tempo);
        self.delay
            .send_delay(insert, open, tempo, &mut self.delay_in, line);
    }

    /// Instead of [`Returns::run`], for what another chip runs: what was taken for this
    /// piece, reverb left and right, then delay left and right. Nothing stays behind here.
    pub fn hand_over(&mut self) -> [[f32; 4]; N] {
        let out = core::array::from_fn(|n| {
            let (reverb, delay) = (self.reverb_in[n], self.delay_in[n]);
            [reverb[0], reverb[1], delay[0], delay[1]]
        });
        *self = Self::NONE;
        out
    }

    /// The other side of [`Returns::hand_over`].
    pub fn receive(&mut self, sent: &[[f32; 4]; N]) {
        for (n, moment) in sent.iter().enumerate() {
            self.reverb_in[n] = [moment[0], moment[1]];
            self.delay_in[n] = [moment[2], moment[3]];
            if moment[..2] != [0.0; 2] {
                self.reverb_runs.fed();
            }
            if moment[2..] != [0.0; 2] {
                self.delay_runs.fed();
            }
        }
    }
}

/// Add what came back to `block`, the reverb at its level. Returns the loudest moment of the
/// reverb and of the delay, left and right.
pub fn add<const N: usize>(
    settings: &Settings,
    back: &[[f32; 4]; N],
    block: &mut [[f32; 2]; N],
) -> [[f32; 2]; 2] {
    let level = part(settings.returns[0]);
    let mut heard = [[0.0f32; 2]; 2];
    for (out, wet) in block.iter_mut().zip(back) {
        for side in 0..2 {
            let (reverb, delay) = (wet[side] * level, wet[2 + side]);
            heard[0][side] = heard[0][side].max(reverb.abs());
            heard[1][side] = heard[1][side].max(delay.abs());
            out[side] += reverb + delay;
        }
    }
    heard
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECE: usize = 32;

    #[test]
    fn only_what_is_sent_to_runs_and_its_tail_is_finished() {
        let mut project: std::boxed::Box<Project> =
            unsafe { std::boxed::Box::new_zeroed().assume_init() };
        project.clear();
        let mut line = std::vec![0i16; effects::MEMORY / effects::DELAY_LINES];
        let mut room = std::vec![0f32; reverb::MEMORY];
        let mut returns = Returns::<PIECE>::NONE;
        returns.take(0, [0, 50], &[[0.5; 2]; PIECE]);
        assert!(!returns.reverb_runs.awake && returns.delay_runs.awake);
        let mut blocks = 0;
        let mut loudest = 0.0f32;
        while returns.delay_runs.awake {
            let mut block = [[0.0; 2]; PIECE];
            let settings = Settings::of(&project);
            let back = returns.give(&settings, &mut block, Some(&mut line), Some(&mut room));
            assert!(!returns.reverb_runs.awake && back[0] == [0.0; 2]);
            loudest = loudest.max(back[1][0]).max(back[1][1]);
            blocks += 1;
            assert!(blocks < 60 * RATE / PIECE as u32, "never sleeps");
        }
        // It echoed, and stayed up a while after the last of it.
        assert!(loudest > 0.01 && blocks * PIECE as u32 > QUIET_FOR);
    }

    #[test]
    fn the_settings_go_to_the_other_chip_and_back() {
        let mut project: std::boxed::Box<Project> =
            unsafe { std::boxed::Box::new_zeroed().assume_init() };
        project.clear();
        (project.tempo, project.sends.ping_pong, project.sends.cloud) = (1337, true, true);
        (project.sends.shimmer, project.sends.delay[3]) = (40, 20);
        project.sends.returns = [1, 2, 3, 4, 5, 6];
        (project.sends.delay_type, project.sends.flutter) = (TAPE_DELAY, 30);
        project.sends.delay_tone = 60;
        let settings = Settings::of(&project);
        assert_eq!(settings.sending, [false, true]);
        let mut message = settings.message();
        assert_eq!(Settings::from_message(&message), Some(settings));
        message[9] ^= 1;
        assert_eq!(Settings::from_message(&message), None);
        assert_eq!(Settings::from_message(&[0; MESSAGE_LEN]), None);
    }
}
