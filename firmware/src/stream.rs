//! Keeps the rings of the streamed samples full, and loads their heads. What to read is
//! worked out in `proto/src/stream.rs`. A read is started and then looked at each turn of
//! the main loop, so that sound goes on being filled meanwhile. Only reads.

use shokado_proto::card::BLOCK;
use shokado_proto::engine::{Bank, Engine};
use shokado_proto::exfat::{Entry, Run, Volume};
use shokado_proto::project::{Project, SAMPLES};
use shokado_proto::sample::{self, Markers};
use shokado_proto::stream::{head_of, Feeder, Request, Stored, Streamed, HEAD, PIECE_MAX, RING};
use shokado_proto::wav::{self, Wav};

use crate::card::{Card, Reading};
use crate::clock::Millis;
use crate::files::{self, CardDisk, FILE};
use crate::timing::{self, Part};

/// Where pieces arrive from the card: one is read while the one before is put into its ring.
/// The card writes here by itself, so these 64 KB aren't cached, see memory_protection.rs.
/// The first of the memory used here.
pub const START: u32 = ARRIVING;
const ARRIVING: u32 = 0xC4A0_0000;
const BUFFER: u32 = 0x8000;
/// Where the streamed files are on the card.
const FILES: u32 = 0xC4A1_0000;
/// The rings of the voices.
const RINGS: u32 = 0xC4B0_0000;
const RINGS_LEN: usize = shokado_proto::engine::VOICES * RING;
pub const END: u32 = 0xC4E0_0000;
const _: () = assert!(PIECE_MAX <= BUFFER as usize);
const _: () = assert!(ARRIVING + 2 * BUFFER <= FILES);
const _: () = assert!(FILES as usize + size_of::<[Stored; SAMPLES]>() <= RINGS as usize);
const _: () = assert!(RINGS as usize + RINGS_LEN * 2 <= END as usize);

/// Enough of a file to hold everything before its samples.
const START_BLOCKS: u32 = 128;
/// After trouble, leave the card alone for this long.
const RETRY_MS: u32 = 1_000;

struct Job {
    request: Request,
    /// Where it arrives.
    buffer: u32,
    /// The part being read, and the blocks read before it.
    part: usize,
    done: u32,
    reading: Reading,
    /// Moments that are in the ring, once all parts are read.
    copied: usize,
}

pub struct Stream {
    feeder: Feeder,
    files: &'static mut [Stored; SAMPLES],
    rings: &'static mut [i16],
    card: Option<Card>,
    /// The piece that is being read, and the one before it, on its way into its ring.
    reading: Option<Job>,
    copying: Option<Job>,
    trouble_at: Option<u32>,
}

impl Stream {
    /// The big memory must run, and there must be only one of these.
    pub fn new() -> Self {
        // Safe: the memory runs, only this uses these parts of it, and the caller has
        // dropped the one before. Zeros are a good number and a good byte, and each
        // Stored is written before anything reads it.
        let (files, rings) = unsafe {
            core::ptr::write_bytes(RINGS as *mut i16, 0, RINGS_LEN);
            let files = FILES as *mut Stored;
            for n in 0..SAMPLES {
                files.add(n).write(Stored::EMPTY);
            }
            (
                &mut *(FILES as *mut [Stored; SAMPLES]),
                core::slice::from_raw_parts_mut(RINGS as *mut i16, RINGS_LEN),
            )
        };
        Self {
            feeder: Feeder::new(),
            files,
            rings,
            card: None,
            reading: None,
            copying: None,
            trouble_at: None,
        }
    }

    pub fn streamed(&self) -> Streamed<'_> {
        self.feeder.streamed(self.rings)
    }

    /// A place for a file that no sample of the bank uses.
    pub fn free(&mut self, bank: &Bank) -> Option<(u16, &mut Stored)> {
        // One look through the bank: it is long, and in slow memory.
        let mut used = [0u32; SAMPLES / 32];
        for info in bank.iter().filter(|info| info.head > 0) {
            let n = usize::from(info.stored);
            used[n / 32] |= 1 << (n % 32);
        }
        let n = (0..SAMPLES).find(|n| used[n / 32] >> (n % 32) & 1 == 0)?;
        Some((n as u16, &mut self.files[n]))
    }

    /// Go on reading. Call often.
    pub fn feed(
        &mut self,
        time: &mut Millis,
        engine: &Engine,
        project: &Project,
        bank: &Bank,
    ) -> Result<(), &'static str> {
        if let Err(why) = self.step(time, engine, project, bank) {
            (self.card, self.reading, self.copying) = (None, None, None);
            self.trouble_at = Some(time.now());
            return Err(why);
        }
        Ok(())
    }

    fn step(
        &mut self,
        time: &mut Millis,
        engine: &Engine,
        project: &Project,
        bank: &Bank,
    ) -> Result<(), &'static str> {
        if let Some(job) = self.reading.take() {
            self.go_on(time, job)?;
        } else {
            self.start_next(time, engine, project, bank)?;
        }
        self.copy();
        Ok(())
    }

    /// Start reading what is needed next, if anything is.
    fn start_next(
        &mut self,
        time: &mut Millis,
        engine: &Engine,
        project: &Project,
        bank: &Bank,
    ) -> Result<(), &'static str> {
        if let Some(at) = self.trouble_at {
            if time.now().wrapping_sub(at) < RETRY_MS {
                return Ok(());
            }
        }
        let copying = self.copying.as_ref();
        if copying.is_some_and(|job| job.request.holds_back()) {
            return Ok(());
        }
        let busy = copying.map(|job| job.request.voice());
        let buffer = match copying {
            Some(job) if job.buffer == ARRIVING => ARRIVING + BUFFER,
            _ => ARRIVING,
        };
        let Some(request) = self.feeder.want(engine, project, bank, self.files, busy) else {
            return Ok(());
        };
        // Takes a while, so the sound may stutter once. Normally it was started already.
        self.start_card(time)?;
        self.trouble_at = None;
        let reading = self.begin(time, request.parts[0], buffer)?;
        self.reading = Some(Job {
            request,
            buffer,
            part: 0,
            done: 0,
            reading,
            copied: 0,
        });
        Ok(())
    }

    /// Look at the read that runs, and do what comes after it. A piece that is all there
    /// waits until the one before it is in its ring.
    fn go_on(&mut self, time: &mut Millis, mut job: Job) -> Result<(), &'static str> {
        if job.part < job.request.count {
            let card = self.card.as_ref().ok_or("the card was let go")?;
            let before = timing::now();
            let Some(result) = card.poll_read(time, &job.reading) else {
                self.reading = Some(job);
                return Ok(());
            };
            timing::took(Part::CardEnd, before);
            result?;
            job.done += job.request.parts[job.part].count;
            job.part += 1;
            if job.part < job.request.count {
                let to = job.buffer + job.done * BLOCK as u32;
                job.reading = self.begin(time, job.request.parts[job.part], to)?;
            }
        }
        if job.part == job.request.count && self.copying.is_none() {
            self.copying = Some(job);
        } else {
            self.reading = Some(job);
        }
        Ok(())
    }

    /// Put the next slice of what was read into its ring. One at a time, so that sound is
    /// filled in between.
    fn copy(&mut self) {
        let Some(mut job) = self.copying.take() else {
            return;
        };
        cortex_m::asm::dsb();
        // The compiler doesn't know that the card port wrote this.
        let from = core::hint::black_box(job.buffer as *const u8);
        // Safe: nothing is being read into this buffer now.
        let bytes = unsafe { core::slice::from_raw_parts(from, job.done as usize * BLOCK) };
        let before = timing::now();
        let more = self
            .feeder
            .arrived_slice(&job.request, bytes, self.rings, job.copied);
        timing::took(Part::Copy, before);
        if let Some(copied) = more {
            job.copied = copied;
            self.copying = Some(job);
        }
    }

    fn begin(&self, time: &mut Millis, run: Run, to: u32) -> Result<Reading, &'static str> {
        let card = self.card.as_ref().ok_or("the card was let go")?;
        let before = timing::now();
        // Safe: only this uses that memory, one read at a time, a request's parts fit, and
        // the piece in the other buffer isn't touched.
        let reading = unsafe { card.begin_read(time, run.block, run.count, to) };
        timing::took(Part::CardStart, before);
        reading
    }

    /// A piece that was read is on its way into its ring.
    pub fn copying(&self) -> bool {
        self.copying.is_some()
    }

    /// A read is under way: `feed` has more to do.
    pub fn busy(&self) -> bool {
        self.reading.is_some() || self.copying.is_some()
    }

    /// Have the card ready, so that the first read doesn't have to wait for it.
    pub fn start_card(&mut self, time: &mut Millis) -> Result<(), &'static str> {
        if self.card.is_none() {
            self.card = Some(Card::start(time)?);
        }
        Ok(())
    }

    /// The card, for reading something else in between, once the read that runs is over. Give
    /// it back with [`Stream::take_back`]: starting it takes a while.
    pub fn lend(&mut self, time: &mut Millis) -> Result<Card, &'static str> {
        self.finish_read(time);
        match self.card.take() {
            Some(card) => Ok(card),
            None => Card::start(time),
        }
    }

    pub fn take_back(&mut self, card: Card) {
        self.card = Some(card);
    }

    /// Finish the read that runs and let go of the card, for someone else to use it.
    pub fn pause(&mut self, time: &mut Millis) {
        self.finish_read(time);
        self.card = None;
    }

    fn finish_read(&mut self, time: &mut Millis) {
        // What isn't in its ring yet is read again later.
        self.copying = None;
        if let (Some(job), Some(card)) = (self.reading.take(), &self.card) {
            let reading = job.part < job.request.count;
            while reading && card.poll_read(time, &job.reading).is_none() {
                crate::watchdog::feed();
            }
        }
    }
}

/// The start of a streamed file, in the memory where whole files go.
pub struct Head {
    pub file: &'static [u8],
    pub wav: Wav,
    pub markers: Markers,
    /// Moments of it that are to be kept.
    pub moments: u32,
}

/// Read only the start of a file and find out where the rest is, into `stored`. None if
/// this file is better loaded whole.
pub fn load_head(
    time: &mut Millis,
    card: &Card,
    volume: &Volume,
    entry: &Entry,
    stored: &mut Stored,
) -> Result<Option<Head>, &'static str> {
    let Ok(size) = usize::try_from(entry.size) else {
        return Ok(None);
    };
    // Too short to be streamed, whatever is in it: a moment is 2 bytes or more.
    if size <= HEAD as usize * 3 {
        return Ok(None);
    }
    let mut disk = CardDisk::new(card, time);
    let Some(pieces) = volume.runs(&mut disk, entry, &mut stored.runs)? else {
        return Ok(None);
    };
    let runs = &stored.runs[..pieces];
    let total = size.div_ceil(BLOCK) as u32;
    // Safe: only one file is loaded at a time, and it is far smaller than that memory.
    unsafe { files::read_blocks(card, time, runs, 0, total.min(START_BLOCKS), FILE)? };
    let start = memory(FILE, size.min(START_BLOCKS as usize * BLOCK));
    let Ok((wav, after)) = wav::parse_start(start, size) else {
        return Ok(None);
    };
    let Some(moments) = head_of(&wav) else {
        return Ok(None);
    };
    let bytes = wav.data + moments as usize * wav.sample.bytes() * usize::from(wav.channels);
    let blocks = (bytes.div_ceil(BLOCK) as u32).min(total);
    if blocks > START_BLOCKS {
        let to = FILE + START_BLOCKS * BLOCK as u32;
        // Safe: as above. The blocks before these are there already.
        unsafe { files::read_blocks(card, time, runs, START_BLOCKS, blocks - START_BLOCKS, to)? };
    }
    let file = memory(FILE, bytes.min(size));
    // A sampler's markers are usually behind the samples.
    let mut markers = sample::find_markers(file, 12);
    if markers.is_none() && after < size {
        let first = (after / BLOCK) as u32;
        let count = (total - first).min(START_BLOCKS);
        let to = FILE + blocks * BLOCK as u32;
        // Safe: as above.
        unsafe { files::read_blocks(card, time, runs, first, count, to)? };
        let tail = memory(
            to,
            (count as usize * BLOCK).min(size - first as usize * BLOCK),
        );
        markers = sample::find_markers(tail, after % BLOCK);
    }
    (stored.data, stored.format, stored.pieces) = (wav.data as u32, wav.sample, pieces as u32);
    Ok(Some(Head {
        file,
        wav,
        markers: markers.unwrap_or_default(),
        moments,
    }))
}

/// What was just read from the card.
pub fn memory(at: u32, len: usize) -> &'static [u8] {
    cortex_m::asm::dsb();
    // The compiler doesn't know that the card port wrote this.
    let from = core::hint::black_box(at as *const u8);
    // Safe: the callers are done with it before the next file is read.
    unsafe { core::slice::from_raw_parts(from, len) }
}
