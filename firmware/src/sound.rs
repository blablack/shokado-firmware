//! The sound: a PCM3168A with eight outputs on SAI1, set up like in stock's disk mode.
//! 48 kHz, eight samples of 32 bits for each moment. DMA2 plays our buffer round and
//! round, and we always fill the half that isn't playing.
//!
//! The chip's six settings go over the wires it shares with the battery charger. The user
//! allowed exactly that on 2026-12-22. See i2c.rs.

use core::ptr::addr_of_mut;

use shokado_proto::beeps::{Frame, OUTPUTS, RATE};

use crate::clock::Millis;
use crate::i2c::Chip;
use crate::mmio::*;

const SAI1: u32 = 0x4001_5800;
const CR1: u32 = SAI1 + 0x04;
const CR2: u32 = SAI1 + 0x08;
const FRAME: u32 = SAI1 + 0x0C;
const SLOTS: u32 = SAI1 + 0x10;
const DATA: u32 = SAI1 + 0x20;
const SAI1_CLOCK: u32 = 1 << 22;
const ON: u32 = 1 << 16;
const TAKES_DMA: u32 = 1 << 17;

const DMA2: u32 = 0x4002_0400;
const DMA_FLAGS: u32 = DMA2;
const DMA_CLEAR: u32 = DMA2 + 0x08;
const STREAM: u32 = DMA2 + 0x28; // number 1
const STREAM_COUNT: u32 = DMA2 + 0x2C;
const STREAM_TO: u32 = DMA2 + 0x30;
const STREAM_FROM: u32 = DMA2 + 0x34;
const STREAM_FIFO: u32 = DMA2 + 0x3C;
const DMA_REQUEST: u32 = 0x4002_0824;
const DMA2_CLOCK: u32 = 1 << 1;
const STREAM_FLAGS: u32 = 0xFC0;
const FIRST_HALF_PLAYED: u32 = 1 << 10;
const SECOND_HALF_PLAYED: u32 = 1 << 11;

const SYST_CVR: u32 = 0xE000_E018;

const PLL2_ON: u32 = 1 << 26;
const PLL2_READY: u32 = 1 << 27;

/// Register and value, as stock sends them but for the last one: normal operation at up to
/// 48 kHz, eight samples in one go, every output on. The last one puts the six inputs to
/// sleep, which we don't use (#77, allowed by the user on 2026-12-28). Stock has 0 there.
const SETTINGS: [[u8; 2]; 6] = [
    [0x40, 0xC1],
    [0x41, 0x07],
    [0x42, 0x00],
    [0x50, 0x01],
    [0x51, 0x07],
    [0x52, 0x70],
];

/// Every output in power save, which takes as long to fade out as 2048 moments. It stays that
/// way through restarts, until [`SETTINGS`] are sent again (#77).
const OUTPUTS_ASLEEP: [u8; 2] = [0x42, 0xF0];
const FADE_OUT_MS: u32 = 50;

/// 5.3 ms.
const HALF: usize = 256;
/// Core clocks at full speed that a half plays for.
const HALF_CLOCKS: u32 = (HALF as u64 * 479_000_000 / RATE as u64) as u32;
const WORDS: u32 = (2 * HALF * OUTPUTS) as u32;

static mut BUFFER: [Frame; 2 * HALF] = [[0; OUTPUTS]; 2 * HALF];

pub struct Sound {
    /// How often we were too slow, so an old piece played again.
    pub late: u32,
    /// The longest it took to fill a half, in core clocks.
    slowest: u32,
    /// Core clocks spent filling, and the longest fill, since the monitor asked.
    busy: u32,
    worst: u32,
}

impl Sound {
    /// Takes 0.1 s. Starts silent.
    pub fn start(time: &mut Millis) -> Result<Self, &'static str> {
        halt(time);
        clock(time)?;
        // GPIO B, E and I
        modify(RCC_AHB4ENR, 0, 1 << 1 | 1 << 4 | 1 << 8);
        read(RCC_AHB4ENR);
        // Clock for the chip, start of a moment, bit clock, samples.
        for (port, pin) in [(GPIOE, 2), (GPIOE, 4), (GPIOE, 5), (GPIOB, 2)] {
            sound_pin(port, pin);
        }
        start_port();
        start_transfer();

        // Stock also pulls this low first, to reset the chip, but before it starts USB. With
        // USB running that killed the connection: it seems to reset the USB chip as well.
        // The chip has had a fresh start with the power, and we send every setting anyway.
        let two = 14 * 2;
        modify(GPIOI + 0x04, 1 << 14, 0);
        modify(GPIOI + 0x08, 0b11 << two, 0);
        modify(GPIOI + 0x0C, 0b11 << two, 0);
        write(GPIOI + 0x18, 1 << 14);
        modify(GPIOI, 0b11 << two, 0b01 << two);
        // It needs its clocks for a while before it listens.
        time.pause(100);
        if let Err(why) = send(time, &SETTINGS) {
            halt(time);
            return Err(why);
        }
        let mut sound = Self {
            late: 0,
            slowest: 0,
            busy: 0,
            worst: 0,
        };
        sound.catch_up();
        Ok(sound)
    }

    /// A half has been played and waits to be filled.
    pub fn due(&self) -> bool {
        read(DMA_FLAGS) & (FIRST_HALF_PLAYED | SECOND_HALF_PLAYED) != 0
    }

    /// Call at least every 5 ms. `next` gets the place in the ring of each moment.
    /// If a half was filled, how long that took, in percent of
    /// the time it plays.
    pub fn update(&mut self, mut next: impl FnMut(usize) -> Frame) -> Option<u32> {
        let played = read(DMA_FLAGS) & (FIRST_HALF_PLAYED | SECOND_HALF_PLAYED);
        if played == 0 {
            return None;
        }
        write(DMA_CLEAR, played);
        let half = if played == FIRST_HALF_PLAYED {
            0
        } else if played == SECOND_HALF_PLAYED {
            HALF
        } else {
            self.late += 1;
            // Counts down to the end of the buffer.
            if read(STREAM_COUNT) > WORDS / 2 {
                HALF
            } else {
                0
            }
        };
        let before = read(SYST_CVR); // counts down
        for n in half..half + HALF {
            put(n, next(n));
        }
        let took = before.wrapping_sub(read(SYST_CVR)) & 0x00FF_FFFF;
        self.slowest = self.slowest.max(took);
        self.busy = self.busy.saturating_add(took);
        self.worst = self.worst.max(took);
        Some(took / (HALF_CLOCKS / 100))
    }

    /// In microseconds at full speed. A half plays for 5333.
    pub fn slowest_us(&self) -> u32 {
        self.slowest / 479
    }

    /// How much of the last `ms` milliseconds was spent filling, and the longest fill, in
    /// percent of the time a half plays. Both start over.
    pub fn take_load(&mut self, ms: u32) -> (u16, u16) {
        let busy = percent_of(self.busy, ms);
        let worst = (self.worst / (HALF_CLOCKS / 100)) as u16;
        (self.busy, self.worst) = (0, 0);
        (busy, worst)
    }

    pub fn forget_counts(&mut self) {
        (self.late, self.slowest) = (0, 0);
    }

    /// After something slow, which isn't worth counting.
    pub fn catch_up(&mut self) {
        silence();
        write(DMA_CLEAR, STREAM_FLAGS);
    }
}

/// The outputs, and the moments that the chip plays round and round.
pub const CHANNELS: usize = OUTPUTS;
pub const RING: usize = 2 * HALF;

/// Where in the ring the chip is, if the sound runs.
pub fn playing_at() -> Option<usize> {
    let left = read(STREAM_COUNT).min(WORDS);
    running().then(|| (WORDS - left) as usize / OUTPUTS % RING)
}

/// A moment of the ring, as the chip gets it. Read by the USB audio's interrupt while the
/// main loop may be filling another part of the ring.
pub fn moment(n: usize) -> Frame {
    unsafe {
        addr_of_mut!(BUFFER)
            .cast::<Frame>()
            .add(n % RING)
            .read_volatile()
    }
}

/// Put the chip to sleep and stop. It needs its clocks for that, so nothing happens if the
/// sound isn't running. If the chip doesn't answer, it stays awake, which only costs power.
pub fn stop(time: &mut Millis) {
    if running() {
        silence();
        let _ = send(time, &[OUTPUTS_ASLEEP]);
        time.pause(FADE_OUT_MS);
    }
    halt(time);
}

fn running() -> bool {
    read(RCC_APB2ENR) & SAI1_CLOCK != 0 && read(CR1) & ON != 0
}

/// Stop reading the buffer, before another build takes over the memory. Otherwise it
/// would play whatever comes there.
pub fn halt(time: &mut Millis) {
    crate::far::halt(time);
    if read(RCC_AHB1ENR) & DMA2_CLOCK == 0 || read(RCC_APB2ENR) & SAI1_CLOCK == 0 {
        return;
    }
    silence();
    time.pause(2);
    modify(CR1, ON | TAKES_DMA, 0);
    time.wait_for(CR1, ON, 0);
    modify(STREAM, 1, 0);
    time.wait_for(STREAM, 1, 0);
}

fn silence() {
    if crate::far::running() {
        crate::far::silence();
    }
    (0..2 * HALF).for_each(|n| put(n, [0; OUTPUTS]));
}

fn put(n: usize, frame: Frame) {
    // The DMA reads this meanwhile. No interrupts and one thread, so nothing else does.
    unsafe {
        addr_of_mut!(BUFFER)
            .cast::<Frame>()
            .add(n)
            .write_volatile(frame);
    }
}

/// PLL2, 12.288 MHz: crystal / 2 * 256 / 64. That is 256 times our 48 kHz.
fn clock(time: &mut Millis) -> Result<(), &'static str> {
    const _: () = assert!(6_144_000 / 2 * 256 / 64 == RATE * 256);
    modify(RCC_CR, PLL2_ON, 0);
    if !time.wait_for(RCC_CR, PLL2_READY, 0) {
        return Err("the sound clock doesn't stop");
    }
    modify(RCC_PLLCKSELR, 0x3F << 12, 2 << 12);
    write(RCC_PLL2DIVR, 0x030C_7EFF);
    modify(RCC_PLLCFGR, 0xF0, 0b01 << 6 | 1 << 19); // 2 to 4 MHz in, only output P
    modify(RCC_CR, 0, PLL2_ON);
    if !time.wait_for(RCC_CR, PLL2_READY, PLL2_READY) {
        return Err("the sound clock doesn't start");
    }
    modify(RCC_D2CCIP1R, 0b111, 1);
    Ok(())
}

fn start_port() {
    modify(RCC_APB2ENR, 0, SAI1_CLOCK);
    read(RCC_APB2ENR);
    modify(RCC_APB2RSTR, 0, SAI1_CLOCK);
    modify(RCC_APB2RSTR, SAI1_CLOCK, 0);
    read(RCC_APB2RSTR);
    write(CR1, 0x0010_20E0); // we make the clocks, 32 bits
    write(SAI1, 1 << 4); // the first half gives SAI2 its clocks, see far.rs
    write(CR2, 1);
    write(FRAME, 0x0002_7FFF); // 256 bits, high for the first half
    write(SLOTS, 0xFFFF_0780); // eight samples
}

fn start_transfer() {
    modify(RCC_AHB1ENR, 0, DMA2_CLOCK);
    read(RCC_AHB1ENR);
    modify(RCC_AHB1RSTR, 0, DMA2_CLOCK);
    modify(RCC_AHB1RSTR, DMA2_CLOCK, 0);
    read(RCC_AHB1RSTR);
    silence();
    write(DMA_REQUEST, 87); // when SAI1 A wants more
    write(STREAM_COUNT, WORDS);
    write(STREAM_TO, DATA);
    write(STREAM_FROM, addr_of_mut!(BUFFER) as u32);
    write(STREAM_FIFO, 0x20);
    write(DMA_CLEAR, STREAM_FLAGS);
    write(STREAM, 0x0003_5540); // round and round, from memory, 32 bits
    modify(STREAM, 0, 1);
    modify(CR1, 0, TAKES_DMA);
    modify(CR1, 0, ON);
}

fn sound_pin(port: u32, pin: u32) {
    let two = pin * 2;
    modify(port + 0x04, 1 << pin, 0);
    modify(port + 0x08, 0b11 << two, 0);
    modify(port + 0x0C, 0b11 << two, 0);
    modify(port + 0x20, 0xF << (pin * 4), 6 << (pin * 4));
    modify(port, 0b11 << two, 0b10 << two);
}

/// Short messages, and then we let go of the wires.
fn send(time: &mut Millis, settings: &[[u8; 2]]) -> Result<(), &'static str> {
    if !Chip::Audio.is_free(time) {
        return Err("the audio chip's wires are busy, so nothing was sent");
    }
    Chip::Audio.connect();
    let result = settings
        .iter()
        .try_for_each(|setting| Chip::Audio.send(time, setting));
    Chip::Audio.disconnect();
    result
}

/// Core clocks as percent of `ms` milliseconds at full speed.
fn percent_of(clocks: u32, ms: u32) -> u16 {
    let whole = u64::from(ms.max(1)) * 479_000;
    (u64::from(clocks) * 100 / whole).min(100) as u16
}
