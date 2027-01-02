//! The sends on the second chip (#79). The sound goes there and back in slots of eight
//! channels a moment, as the bits of the numbers, and the settings go over the link.

use crate::sends::{Returns, Settings};

/// Moments that the second chip runs at once.
pub const PIECE: usize = 8;
/// And the moments worked out in one go, so that its other work doesn't wait long.
pub const STEP: usize = 2;
/// Channels of one moment, on both ways.
pub const CHANNELS: usize = 8;
/// In channel [`MARK_CHANNEL`] of every moment on the way there. What arrives comes a channel
/// or none later than it was sent, and that isn't the same every time (measured as one on
/// 2026-12-31, and none on 2027-01-02), so the second chip looks where this landed.
pub const SENT_MARK: u32 = 0x5346_7FC3;
/// In the channel after what comes back, while the second chip runs the sends. No number of
/// sound has these bits. It changes with what the sends can do, so that a second chip from
/// before isn't listened to, and the main chip runs them itself.
pub const MARK: u32 = 0x5346_7FC2;
/// Where [`MARK`] is.
pub const MARK_CHANNEL: usize = 4;

/// The piece that starts at word `start` of the ring of `words` words that the sound arrives
/// in, each channel taken from where it landed. None without the main chip's mark.
pub fn arrived(
    read: impl Fn(usize) -> u32,
    start: usize,
    words: usize,
) -> Option<[[f32; 4]; PIECE]> {
    // The second moment, so that nothing of the piece before is needed to find it.
    let landed = (0..CHANNELS).find(|at| read((start + CHANNELS + at) % words) == SENT_MARK)?;
    // From four channels early to three late.
    let early = CHANNELS / 2;
    let moved = (landed + CHANNELS + early - MARK_CHANNEL) % CHANNELS;
    let from = start + words + moved - early;
    Some(core::array::from_fn(|moment| {
        core::array::from_fn(|channel| number(read((from + moment * CHANNELS + channel) % words)))
    }))
}

/// What the second chip does with a piece.
#[derive(Debug, Clone, Copy)]
pub struct Far {
    returns: Returns<STEP>,
    settings: Option<Settings>,
}

impl Far {
    pub const NONE: Self = Self {
        returns: Returns::NONE,
        settings: None,
    };

    pub fn set(&mut self, settings: Settings) {
        self.settings = Some(settings);
    }

    /// What comes back for a step. None until the settings have come.
    pub fn run(
        &mut self,
        sent: &[[f32; 4]; STEP],
        line: &mut [i16],
        room: &mut [f32],
    ) -> Option<[[f32; 4]; STEP]> {
        let settings = self.settings?;
        self.returns.receive(sent);
        Some(self.returns.run(&settings, Some(line), Some(room)))
    }
}

/// The main chip's end of the way, for blocks of `N` moments: what goes with the block that
/// is heard now, and what has come back meanwhile for the next one.
#[derive(Debug, Clone, Copy)]
pub struct Wire<const N: usize> {
    sent: [[f32; 4]; N],
    back: [[f32; 4]; N],
    came: bool,
    /// The last block was mixed with what came back.
    pub used: bool,
}

impl<const N: usize> Wire<N> {
    pub const NONE: Self = Self {
        sent: [[0.0; 4]; N],
        back: [[0.0; 4]; N],
        came: false,
        used: false,
    };

    /// One moment of the block: keep what came back, and give what goes.
    pub fn pass(&mut self, at: usize, back: Option<[f32; 4]>) -> [f32; 4] {
        let at = at.min(N - 1);
        if let Some(back) = back {
            (self.back[at], self.came) = (back, true);
        }
        self.sent[at]
    }

    /// At the start of a block: what came back during the last one, if anything did. A
    /// block that isn't passed along, as when a take is made without sound, has nothing.
    pub fn take(&mut self) -> Option<[[f32; 4]; N]> {
        self.used = core::mem::take(&mut self.came);
        if !self.used {
            self.sent = [[0.0; 4]; N];
        }
        let back = core::mem::replace(&mut self.back, [[0.0; 4]; N]);
        self.used.then_some(back)
    }

    /// The block's sends.
    pub fn send(&mut self, sent: [[f32; 4]; N]) {
        self.sent = sent;
    }
}

/// What the second chip keeps over a restart about its sends, so that they can't keep it
/// from doing its other work: after two restarts in them it leaves them alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Record {
    /// Restarts in the sends without a good run since.
    pub strikes: u32,
    /// Where they are now: [`IDLE`], [`CLEARING`], [`RUNNING`] or [`HEALTHY`].
    pub step: u32,
    /// Where they were at the last restart.
    pub died_at: u32,
    /// The last fault: the processor's word for it, and where it was.
    pub fault: u32,
    pub at: u32,
}

pub const IDLE: u32 = 0;
pub const CLEARING: u32 = 1;
pub const RUNNING: u32 = 2;
pub const HEALTHY: u32 = 3;
const STRIKES: u32 = 2;

impl Record {
    /// At a start. False: leave the sends alone.
    pub fn start(&mut self) -> bool {
        if self.step == CLEARING || self.step == RUNNING {
            self.strikes += 1;
            self.died_at = self.step;
        }
        self.step = IDLE;
        self.strikes < STRIKES
    }

    /// What to tell the main chip: the strikes, the step, then the fault and its place.
    pub fn report(&self) -> Option<[u8; 10]> {
        (self.strikes > 0).then(|| {
            let mut report = [0; 10];
            report[0] = self.strikes.min(255) as u8;
            report[1] = self.died_at as u8;
            report[2..6].copy_from_slice(&self.fault.to_le_bytes());
            report[6..].copy_from_slice(&self.at.to_le_bytes());
            report
        })
    }
}

/// A number that arrived, unless it can't be sound.
pub fn number(word: u32) -> f32 {
    let number = f32::from_bits(word);
    if number > -64.0 && number < 64.0 {
        number
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_found_wherever_it_landed() {
        const WORDS: usize = 4 * PIECE * CHANNELS;
        for moved in [-2i32, -1, 0, 1, 2, 3] {
            let mut ring = [0u32; WORDS];
            for word in 0..WORDS {
                let (moment, channel) = (word / CHANNELS, word % CHANNELS);
                let sent = match channel {
                    0..4 => (moment as f32 / 1000.0 + channel as f32 / 10.0).to_bits(),
                    MARK_CHANNEL => SENT_MARK,
                    _ => 0,
                };
                ring[(word as i32 + moved).rem_euclid(WORDS as i32) as usize] = sent;
            }
            let start = PIECE * CHANNELS;
            let piece = arrived(|at| ring[at], start, WORDS).unwrap();
            for (n, moment) in piece.iter().enumerate() {
                let sent = core::array::from_fn(|channel| {
                    (PIECE + n) as f32 / 1000.0 + channel as f32 / 10.0
                });
                assert_eq!(*moment, sent, "moved {moved}");
            }
        }
        assert_eq!(arrived(|_| 0, 0, WORDS), None, "no mark");
    }
    use crate::project::Project;
    use crate::{effects, reverb};

    #[test]
    fn the_far_chip_gives_what_this_one_would() {
        let mut project: std::boxed::Box<Project> =
            unsafe { std::boxed::Box::new_zeroed().assume_init() };
        project.clear();
        project.sends.reverb[0] = 100;
        project.sends.delay[0] = 100;
        let settings = Settings::of(&project);
        let memory = || {
            (
                std::vec![0i16; effects::MEMORY / effects::DELAY_LINES],
                std::vec![0f32; reverb::MEMORY],
            )
        };
        let (mut line, mut room) = memory();
        let (mut far_line, mut far_room) = memory();
        let (mut near, mut here) = (Returns::<STEP>::NONE, Returns::<STEP>::NONE);
        let mut far = Far::NONE;
        assert!(far
            .run(&[[0.0; 4]; STEP], &mut far_line, &mut far_room)
            .is_none());
        far.set(settings);
        let mut loudest = 0.0f32;
        for step in 0..32_000 {
            let sound = [[if step < 400 { 0.5 } else { 0.0 }; 2]; STEP];
            near.take(0, [100, 100], &sound);
            here.take(0, [100, 100], &sound);
            let sent = here.hand_over();
            let back = far.run(&sent, &mut far_line, &mut far_room).unwrap();
            assert_eq!(back, near.run(&settings, Some(&mut line), Some(&mut room)));
            loudest = back
                .iter()
                .flatten()
                .fold(loudest, |so_far, x| so_far.max(x.abs()));
        }
        assert!(loudest > 0.1);
    }

    #[test]
    fn two_restarts_in_the_sends_end_them() {
        let mut record = Record::default();
        assert!(record.start() && record.report().is_none());
        record.step = CLEARING;
        assert!(record.start());
        (record.step, record.fault, record.at) = (RUNNING, 0x200, 0x9000_1234);
        assert!(!record.start());
        assert_eq!(
            record.report(),
            Some([2, 2, 0, 2, 0, 0, 0x34, 0x12, 0, 0x90])
        );
        assert!(!record.start());
        record.step = HEALTHY;
        record.strikes = 0;
        assert!(record.start());
    }

    #[test]
    fn only_numbers_of_sound_are_taken() {
        assert_eq!(number(0.5f32.to_bits()), 0.5);
        assert_eq!(number(MARK), 0.0);
        assert_eq!(number(0xFFFF_FFFF), 0.0);
    }
}
