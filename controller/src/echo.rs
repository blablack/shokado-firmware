//! The sends, which this chip runs for the main one (#79). Their sound comes from the main
//! chip and goes back there.
//!
//! The main chip makes the clocks, so nothing happens while its sound doesn't run. One stream
//! writes what arrives into a ring of a few pieces, another sends a second ring round. Each
//! piece that has arrived is run, and what comes back goes out two pieces later.

use core::ptr::addr_of_mut;

use shokado_proto::effects;
use shokado_proto::reverb;
use shokado_proto::sends::Settings;
use shokado_proto::wire::{
    self, Far, Record, CHANNELS, CLEARING, HEALTHY, MARK, MARK_CHANNEL, PIECE, RUNNING, STEP,
};

use crate::chip::{modify, read, write, Pin};
use crate::record;

const AHB1ENR: u32 = 0x5802_44D8;
const AHB2ENR: u32 = 0x5802_44DC;
const APB2ENR: u32 = 0x5802_44F0;
const DMA2_CLOCK: u32 = 1 << 1;
const SRAM1_CLOCK: u32 = 1 << 29;
const SAI1_CLOCK: u32 = 1 << 22;

const SAI1: u32 = 0x4001_5800;
/// The two halves of the port: where the registers of each start.
const RECEIVES: u32 = SAI1 + 0x04;
const SENDS: u32 = SAI1 + 0x24;
const ON: u32 = 1 << 16;
const TAKES_DMA: u32 = 1 << 17;
/// 32 bits, and the other side makes the clocks.
const RECEIVER: u32 = 0xE0 | 0b11;
/// The same, in step with the receiving half.
const SENDER: u32 = 0xE0 | 0b10 | 0b01 << 10;
/// 256 bits, high for the first half.
const FRAME: u32 = 0x0002_7FFF;
/// Eight samples of 32 bits.
const SLOTS: u32 = 0xFFFF_0780;
/// A moment started too early or too late: the port has to start over.
const OUT_OF_STEP: u32 = 1 << 5 | 1 << 6;

/// Far longer than a moment.
const OFF_TRIES: u32 = 100_000;

const DMA2: u32 = 0x4002_0400;
const DMAMUX: u32 = 0x4002_0800;
/// Round and round, 32 bits at a time, and before anything else.
const ROUND: u32 = 0x0003_5500;
const FROM_MEMORY: u32 = 1 << 6;
/// In the memory next to the other peripherals, which streams can reach and which isn't
/// cached (protection.rs): what arrives, and what goes out.
const ARRIVES: u32 = 0x3000_0000;
const LEAVES: u32 = 0x3000_0400;
/// The moments of a piece are 0.17 ms.
const PIECES: u32 = 4;
const PIECE_WORDS: u32 = (PIECE * CHANNELS) as u32;
const WORDS: u32 = PIECES * PIECE_WORDS;
/// The delay's line and the reverb's room, in the big memory, which only we use.
const BIG_MEMORY: u32 = 0x2400_0000;
const LINE: usize = effects::MEMORY / effects::DELAY_LINES;
const ROOM_AT: u32 = BIG_MEMORY + (LINE * 2) as u32;
const _: () = assert!(LINE * 2 + reverb::MEMORY * 4 <= 512 * 1024);

/// The big memory is cleared this much at a time, so that the link doesn't wait.
const CLEARED_AT_ONCE: u32 = 2048;
const BIG_BYTES: u32 = (LINE * 2 + reverb::MEMORY * 4) as u32;
/// Pieces that make a good run: 5 s.
const GOOD_RUN: u32 = 30_000;

static mut FAR: Far = Far::NONE;

pub struct Echo {
    far: &'static mut Far,
    line: &'static mut [i16],
    room: &'static mut [f32],
    /// The next piece to run.
    next: u32,
    record: Record,
    /// The sends haven't made the chip restart twice, so they may run.
    allowed: bool,
    /// How much of the big memory is cleared, once the main chip has asked for the sends.
    cleared: Option<u32>,
    pieces: u32,
    /// The piece that is being worked out, a step at a time.
    work: Option<Work>,
}

#[derive(Clone, Copy)]
struct Work {
    piece: u32,
    sent: [[f32; 4]; PIECE],
    back: [[f32; 4]; PIECE],
    /// Moments worked out so far.
    done: usize,
    /// There is something to send back.
    runs: bool,
}

impl Echo {
    /// Only once: it takes the big memory. Nothing of the sends happens before the main
    /// chip asks for them.
    pub fn start() -> Self {
        modify(AHB1ENR, 0, DMA2_CLOCK);
        modify(AHB2ENR, 0, SRAM1_CLOCK);
        modify(APB2ENR, 0, SAI1_CLOCK);
        read(APB2ENR);
        // What we send, frame and bit clock, what we get. PE3 to PE6.
        for number in [3, 4, 5, 6] {
            Pin(4, number).function(6);
        }
        // Safe: nothing else uses this memory or this static, and this is only called once.
        let (far, line, room) = unsafe {
            (
                &mut *addr_of_mut!(FAR),
                core::slice::from_raw_parts_mut(BIG_MEMORY as *mut i16, LINE),
                core::slice::from_raw_parts_mut(ROOM_AT as *mut f32, reverb::MEMORY),
            )
        };
        let mut record = record::load();
        let allowed = record.start();
        record::save(&record);
        run();
        Self {
            far,
            line,
            room,
            next: 0,
            record,
            allowed,
            cleared: None,
            pieces: 0,
            work: None,
        }
    }

    /// What the main chip is to be told about the sends.
    pub fn report(&self) -> Option<[u8; 10]> {
        self.record.report()
    }

    pub fn set(&mut self, settings: Settings) {
        if !self.allowed {
            return;
        }
        self.far.set(settings);
        if self.cleared.is_none() {
            (self.record.fault, self.record.at) = (0, 0);
            self.step(CLEARING);
            self.cleared = Some(0);
        }
    }

    fn step(&mut self, step: u32) {
        self.record.step = step;
        record::save(&self.record);
    }

    /// The next part of the big memory. A whole number of 8 byte words, for its checking
    /// bits.
    fn clear(&mut self, from: u32) {
        let to = (from + CLEARED_AT_ONCE).min(BIG_BYTES.next_multiple_of(8));
        for at in (from..to).step_by(4) {
            write(BIG_MEMORY + at, 0);
        }
        self.cleared = Some(to);
        if to >= BIG_BYTES {
            cortex_m::asm::dsb();
            self.step(RUNNING);
        }
    }

    /// Call often. The main chip stops and starts its clocks, which can put us out of step.
    pub fn poll(&mut self) {
        if (read(RECEIVES + 0x14) | read(SENDS + 0x14)) & OUT_OF_STEP != 0 {
            run();
            (self.next, self.work) = (0, None);
        }
        if let Some(from) = self.cleared.filter(|from| *from < BIG_BYTES) {
            self.clear(from);
            return;
        }
        if let Some(work) = self.work {
            self.work = self.step_on(work);
            return;
        }
        // The stream counts down.
        let arriving = (WORDS - read(DMA2 + 0x14).min(WORDS)) / PIECE_WORDS % PIECES;
        // One thing at a time: the link and the lights can't wait long.
        if arriving != self.next {
            if self.cleared.is_some() {
                self.work = take(self.next);
            }
            self.next = (self.next + 1) % PIECES;
        }
    }

    /// The next moments of a piece. None once all of it is done and on its way.
    fn step_on(&mut self, mut work: Work) -> Option<Work> {
        let from = work.done;
        let mut sent = [[0.0; 4]; STEP];
        sent.copy_from_slice(&work.sent[from..from + STEP]);
        if let Some(back) = self.far.run(&sent, self.line, self.room) {
            work.back[from..from + STEP].copy_from_slice(&back);
            work.runs = true;
        }
        work.done += STEP;
        if work.done < PIECE {
            return Some(work);
        }
        give(&work);
        self.count();
        None
    }

    fn count(&mut self) {
        if self.pieces < GOOD_RUN {
            self.pieces += 1;
        } else if self.record.step != HEALTHY {
            self.record.strikes = 0;
            self.step(HEALTHY);
        }
    }
}

/// Where a channel of a moment of a piece is in a ring.
fn place(piece: u32, moment: usize, channel: usize) -> u32 {
    (piece * PIECE_WORDS + (moment * CHANNELS + channel) as u32) * 4
}

/// A piece that has arrived. None if the main chip's mark isn't in it: then nothing goes
/// back, and the main chip runs the sends itself.
fn take(piece: u32) -> Option<Work> {
    let arrives = |word: usize| read(ARRIVES + word as u32 * 4);
    let start = (piece * PIECE_WORDS) as usize;
    let sent = wire::arrived(arrives, start, WORDS as usize)?;
    Some(Work {
        piece,
        sent,
        back: [[0.0; 4]; PIECE],
        done: 0,
        runs: false,
    })
}

/// What came of a piece goes out two pieces after it arrived.
fn give(work: &Work) {
    let goes = (work.piece + 2) % PIECES;
    for (moment, four) in work.back.iter().enumerate() {
        for (channel, number) in four.iter().enumerate() {
            write(LEAVES + place(goes, moment, channel), number.to_bits());
        }
        let mark = if work.runs { MARK } else { 0 };
        write(LEAVES + place(goes, moment, MARK_CHANNEL), mark);
    }
}

/// From the start, both halves together.
fn run() {
    for place in 0..WORDS {
        write(LEAVES + place * 4, 0);
    }
    for half in [SENDS, RECEIVES] {
        modify(half, ON | TAKES_DMA, 0);
        // It ends with the moment it is in, which never comes if the clocks have stopped.
        for _ in 0..OFF_TRIES {
            if read(half) & ON == 0 {
                break;
            }
        }
    }
    for (half, mode) in [(RECEIVES, RECEIVER), (SENDS, SENDER)] {
        write(half, mode);
        write(half + 0x04, 1 << 3 | 1); // empty its queue, ask at a quarter
        write(half + 0x08, FRAME);
        write(half + 0x0C, SLOTS);
        write(half + 0x18, 0x7F); // forget what went wrong
    }
    stream(0, (RECEIVES, ARRIVES), 87, ROUND);
    stream(1, (SENDS, LEAVES), 88, ROUND | FROM_MEMORY);
    // The one that waits for the other's clock first.
    modify(SENDS, 0, TAKES_DMA);
    modify(SENDS, 0, ON);
    modify(RECEIVES, 0, TAKES_DMA);
    modify(RECEIVES, 0, ON);
}

/// One of DMA2's streams, between a half of the port and its buffer.
fn stream(number: u32, (half, memory): (u32, u32), request: u32, how: u32) {
    let at = DMA2 + 0x10 + number * 0x18;
    modify(at, 1, 0);
    while read(at) & 1 != 0 {}
    write(DMAMUX + (8 + number) * 4, request);
    write(DMA2 + 0x08, 0x3D << (number * 6)); // its flags
    write(at + 0x04, WORDS);
    write(at + 0x08, half + 0x1C);
    write(at + 0x0C, memory);
    write(at, how);
    modify(at, 0, 1);
}
