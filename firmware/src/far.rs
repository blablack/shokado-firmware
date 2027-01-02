//! The way to the second chip and back, for the sends that it runs (#79): SAI2, which takes
//! its clocks from the sound's SAI1. Both of its rings are as long as the sound's, so that a
//! moment of the sound has its place in them.

use shokado_proto::wire::{self, CHANNELS, MARK, MARK_CHANNEL, SENT_MARK};

use crate::mmio::*;
use crate::sound;

const SAI2: u32 = 0x4001_5C00;
const SENDS: u32 = SAI2 + 0x04;
const RECEIVES: u32 = SAI2 + 0x24;
const SAI2_CLOCK: u32 = 1 << 23;
const ON: u32 = 1 << 16;
const TAKES_DMA: u32 = 1 << 17;
/// 32 bits, another port makes the clocks.
const SENDER: u32 = 0xE0 | 0b10 | 0b10 << 10;
/// Takes each bit on the other clock edge: on the same one all came back a bit late.
const RECEIVER: u32 = 0xE0 | 0b11 | 0b10 << 10 | 1 << 9;
/// As the sound's own: 256 bits, high for the first half, eight samples of 32 bits.
const FRAME: u32 = 0x0002_7FFF;
const SLOTS: u32 = 0xFFFF_0780;

const DMA2: u32 = 0x4002_0400;
const DMA_CLEAR: u32 = DMA2 + 0x08;
const DMAMUX: u32 = 0x4002_0800;
const ROUND: u32 = 0x0003_5500;
const FROM_MEMORY: u32 = 1 << 6;
const WORDS: usize = sound::RING * CHANNELS;
/// What arrived is read this many moments behind, past the port's own queue.
const BEHIND: usize = 16;

/// The two rings are at the start of the second core's memory, which the streams can reach,
/// which isn't cached, and where nothing else of ours is (second_screen.rs has the rest).
const SENT: u32 = 0x3000_0000;
const GOT: u32 = SENT + (WORDS * 4) as u32;
pub const END: u32 = GOT + (WORDS * 4) as u32;
/// The three memories there, one bit each.
const SRAM_CLOCKS: u32 = 0b111 << 29;
const RCC_AHB2ENR: u32 = RCC + 0xDC;

/// Where a moment of the sound's ring is in ours.
#[derive(Clone, Copy)]
pub struct Far {
    sent_ahead: usize,
    got_ahead: usize,
}

impl Far {
    /// None while the sound doesn't run.
    pub fn start() -> Option<Self> {
        sound::playing_at()?;
        modify(RCC_AHB2ENR, 0, SRAM_CLOCKS);
        read(RCC_AHB2ENR);
        silence();
        (0..WORDS as u32).for_each(|n| write(GOT + n * 4, 0));
        start_port();
        let playing = sound::playing_at()?;
        let ahead = |number| (moment_of(number) + sound::RING - playing) % sound::RING;
        Some(Self {
            sent_ahead: ahead(3),
            got_ahead: ahead(2),
        })
    }

    /// Send what goes with this moment of the sound's ring, and get what arrived when it
    /// was last played. None unless the second chip runs the sends.
    pub fn moment(&self, at: usize, send: [f32; 4]) -> Option<[f32; 4]> {
        let out = (at + self.sent_ahead) % sound::RING * CHANNELS;
        let back = (at + self.got_ahead + sound::RING - BEHIND) % sound::RING * CHANNELS;
        for (channel, number) in send.into_iter().enumerate() {
            write(SENT + ((out + channel) * 4) as u32, number.to_bits());
        }
        // For the second chip to find where all of this lands.
        write(SENT + ((out + MARK_CHANNEL) * 4) as u32, SENT_MARK);
        let got = |channel: usize| read(GOT + ((back + channel) * 4) as u32);
        (got(MARK_CHANNEL) == MARK)
            .then(|| core::array::from_fn(|channel| wire::number(got(channel))))
    }
}

pub fn running() -> bool {
    read(RCC_APB2ENR) & SAI2_CLOCK != 0
}

/// Send nothing from here on: a ring that isn't filled would go round and round.
pub fn silence() {
    (0..WORDS as u32).for_each(|n| write(SENT + n * 4, 0));
}

/// Stop the streams, before another build takes over the memory. The sound's clocks must
/// still run.
pub fn halt(time: &mut crate::clock::Millis) {
    if !running() {
        return;
    }
    for half in [SENDS, RECEIVES] {
        modify(half, ON | TAKES_DMA, 0);
        time.wait_for(half, ON, 0);
    }
    for number in [2, 3] {
        let at = DMA2 + 0x10 + number * 0x18;
        modify(at, 1, 0);
        time.wait_for(at, 1, 0);
    }
    modify(RCC_APB2ENR, SAI2_CLOCK, 0);
}

/// Which moment of its ring a stream is at.
fn moment_of(number: u32) -> usize {
    let left = read(DMA2 + 0x14 + number * 0x18).min(WORDS as u32);
    (WORDS - left as usize) / CHANNELS % sound::RING
}

fn start_port() {
    // GPIO D and G
    modify(RCC_AHB4ENR, 0, 1 << 3 | 1 << 6);
    read(RCC_AHB4ENR);
    pin(GPIOD, 11, 0);
    // Pulled down, so that nothing arrives while nothing is sent.
    pin(GPIOG, 10, 0b10);
    // Clocked by PLL1, fast enough to follow another port's bits.
    modify(RCC_D2CCIP1R, 0b111 << 6, 0);
    modify(RCC_APB2ENR, 0, SAI2_CLOCK);
    read(RCC_APB2ENR);
    for (half, mode) in [(SENDS, SENDER), (RECEIVES, RECEIVER)] {
        write(half, mode);
        write(half + 0x04, 1 << 3 | 1);
        write(half + 0x08, FRAME);
        write(half + 0x0C, SLOTS);
    }
    stream(2, 16, RECEIVES, 90, GOT, ROUND);
    stream(3, 22, SENDS, 89, SENT, ROUND | FROM_MEMORY);
    for half in [RECEIVES, SENDS] {
        modify(half, 0, TAKES_DMA);
    }
    for half in [RECEIVES, SENDS] {
        modify(half, 0, ON);
    }
}

fn stream(number: u32, flags: u32, half: u32, request: u32, memory: u32, how: u32) {
    let at = DMA2 + 0x10 + number * 0x18;
    write(DMAMUX + (8 + number) * 4, request);
    write(DMA_CLEAR, 0x3D << flags);
    write(at + 0x04, WORDS as u32);
    write(at + 0x08, half + 0x1C);
    write(at + 0x0C, memory);
    write(at, how);
    modify(at, 0, 1);
}

fn pin(port: u32, pin: u32, pull: u32) {
    let two = pin * 2;
    modify(port + 0x04, 1 << pin, 0);
    modify(port + 0x08, 0b11 << two, 0);
    modify(port + 0x0C, 0b11 << two, pull << two);
    let high = (pin - 8) * 4;
    modify(port + 0x24, 0xF << high, 10 << high);
    modify(port, 0b11 << two, 0b10 << two);
}
