//! The card's filesystem: listing a folder, playing a WAV, and what the groovebox loads
//! and saves.

use core::fmt::Write;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};

use shokado_proto::beeps::Frame;
use shokado_proto::card::{Block, BLOCK};
use shokado_proto::crc32_more;
use shokado_proto::exfat::{
    find_run, write_one_by_one, Disk, DiskWrite, Entry, Folder, Index, Name, Run, Volume,
};
use shokado_proto::wav::{self, Player};

use crate::card::Card;
use crate::clock::Millis;
use crate::{sdram, watchdog, Output};

/// Where a file goes in the big memory: behind the picture.
pub const FILE: u32 = 0xC020_0000;
pub const FILE_MAX: u64 = 64 << 20;

/// The folders that loading has read (#188), between the wavetables that Random knows and
/// what arrives from the card while it plays.
const INDEX: u32 = crate::groove::TABLES_END;
const _: () = assert!(INDEX as usize + size_of::<Index>() <= crate::stream::START as usize);
/// The card may have changed since the index was made.
static STALE: AtomicBool = AtomicBool::new(true);

/// Only loading uses it, one sample at a time.
pub fn index() -> &'static mut Index {
    // Safe: only this uses that memory, and each use is over before the next.
    let index = unsafe { &mut *(INDEX as *mut Index) };
    if STALE.load(Ordering::Relaxed) {
        STALE.store(false, Ordering::Relaxed);
        index.forget();
    }
    index
}

/// The last two blocks of the card, as the same ones are asked for again and again. Not on
/// the stack, which is small.
struct Kept {
    numbers: [Option<u32>; 2],
    blocks: [Aligned; 2],
    oldest: usize,
}

#[repr(align(4))]
struct Aligned(Block);

static mut KEPT: Kept = Kept {
    numbers: [None; 2],
    blocks: [Aligned([0; BLOCK]), Aligned([0; BLOCK])],
    oldest: 0,
};

/// The card as the filesystem wants it.
pub struct CardDisk<'a> {
    card: &'a Card,
    time: &'a mut Millis,
    kept: &'static mut Kept,
}

impl<'a> CardDisk<'a> {
    /// Only one may exist at a time: no interrupts, one thread, and each is soon dropped.
    pub fn new(card: &'a Card, time: &'a mut Millis) -> Self {
        let kept = unsafe { &mut *addr_of_mut!(KEPT) };
        Self { card, time, kept }
    }

    pub fn now(&mut self) -> u32 {
        self.time.now()
    }

    /// For a card that was just started, which may be another one, or before many blocks
    /// are written.
    fn forget(&mut self) {
        self.kept.numbers = [None; 2];
    }
}

impl Disk for CardDisk<'_> {
    fn read(&mut self, block: u32) -> Result<&Block, &'static str> {
        // Some things read the same blocks very often.
        watchdog::feed();
        self.time.now();
        let kept = &mut *self.kept;
        let at = match kept.numbers.iter().position(|n| *n == Some(block)) {
            Some(at) => at,
            None => {
                let at = kept.oldest;
                kept.oldest ^= 1;
                kept.numbers[at] = None;
                let to = &raw mut kept.blocks[at].0;
                // Safe: only this reads and writes it, and nothing holds it now.
                unsafe { self.card.read(self.time, block, 1, to as u32)? };
                cortex_m::asm::dsb();
                kept.numbers[at] = Some(block);
                at
            }
        };
        // The compiler doesn't know that the card port wrote this.
        Ok(core::hint::black_box(&kept.blocks[at].0))
    }
}

impl DiskWrite for CardDisk<'_> {
    fn write(&mut self, block: u32, data: &Block) -> Result<(), &'static str> {
        // Whatever happens, what we kept of it may be old now.
        for number in &mut self.kept.numbers {
            if *number == Some(block) {
                *number = None;
            }
        }
        watchdog::feed();
        self.card.write_block(self.time, block, data)
    }

    fn write_many(&mut self, block: u32, data: &[u8]) -> Result<(), &'static str> {
        // One block, or memory that the card can't read by itself: copied, one at a time.
        if data.len() <= BLOCK || !Card::reads_from(data) {
            return write_one_by_one(self, block, data);
        }
        self.forget();
        watchdog::feed();
        self.card.write_blocks(self.time, block, data)
    }
}

/// Read `count` blocks of a file, from its block `from`, into the memory at `to`.
///
/// # Safety
/// As for [`Card::read`].
pub unsafe fn read_blocks(
    card: &Card,
    time: &mut Millis,
    runs: &[Run],
    from: u32,
    count: u32,
    to: u32,
) -> Result<(), &'static str> {
    let mut done = 0;
    while done < count {
        let run = find_run(runs, from + done).ok_or("a file is shorter than its size says")?;
        let now = run.count.min(count - done);
        card.read(time, run.block, now, to + done * BLOCK as u32)?;
        done += now;
        watchdog::feed();
    }
    Ok(())
}

/// The card, ready to look up files.
pub fn open_card(time: &mut Millis) -> Result<(Card, Volume), &'static str> {
    let card = Card::start(time)?;
    let volume = mount(&card, time)?;
    Ok((card, volume))
}

/// What is on a card that runs already.
#[inline(never)] // asked for in many places: one copy, for the room it takes
pub fn mount(card: &Card, time: &mut Millis) -> Result<Volume, &'static str> {
    let mut disk = CardDisk::new(card, time);
    disk.forget();
    STALE.store(true, Ordering::Relaxed);
    Volume::mount(&mut disk)
}

fn failed(output: &mut Output, what: &str, why: &str) {
    if !output.dumping() {
        let _ = write!(output, "# {what} failed: {why}\r\n");
    }
}

/// A folder being listed, one line at a time.
pub struct Listing {
    card: Card,
    volume: Volume,
    folder: Folder,
    count: u32,
}

impl Listing {
    pub fn start(output: &mut Output, time: &mut Millis, path: &str) -> Option<Self> {
        let open = |time: &mut Millis| {
            let card = Card::start(time)?;
            let mut disk = CardDisk::new(&card, time);
            disk.forget();
            let volume = Volume::mount(&mut disk)?;
            let folder = match volume.find(&mut disk, path)? {
                None => volume.root(),
                Some(entry) => volume.open(&entry)?,
            };
            Ok((card, volume, folder))
        };
        match open(time) {
            Ok((card, volume, folder)) => Some(Self {
                card,
                volume,
                folder,
                count: 0,
            }),
            Err(why) => {
                failed(output, "files", why);
                None
            }
        }
    }

    /// Writes the next line. False at the end.
    pub fn next(&mut self, output: &mut Output, time: &mut Millis) -> bool {
        let mut disk = CardDisk::new(&self.card, time);
        let mut name = Name::new();
        match self.volume.next(&mut disk, &mut self.folder, &mut name) {
            Ok(Some(entry)) => {
                self.count += 1;
                let _ = if entry.folder {
                    write!(output, "# folder {}/\r\n", name.as_str())
                } else {
                    write!(output, "# file {} {}\r\n", entry.size, name.as_str())
                };
                true
            }
            Ok(None) => {
                let _ = write!(output, "# files done: {}\r\n", self.count);
                false
            }
            Err(why) => {
                failed(output, "files", why);
                false
            }
        }
    }
}

/// The checksum of a whole file, which takes a while for a big one.
fn checksum(time: &mut Millis, file: &[u8]) -> u32 {
    let mut crc = !0;
    for part in file.chunks(4096) {
        crc = crc32_more(crc, part);
        time.now();
        watchdog::feed();
    }
    !crc
}

/// A file for the PC: all of it, and its checksum.
pub fn fetch(time: &mut Millis, path: &str) -> Result<(&'static [u8], u32), &'static str> {
    let (file, _) = load(time, path)?;
    Ok((file, checksum(time, file)))
}

/// A WAV in the big memory, playing once on the headphones.
pub struct Playing {
    file: &'static [u8],
    player: Player,
    /// Moments of silence still to come first.
    before: u32,
    /// Moments of silence since the end.
    after: u32,
}

impl Playing {
    /// USB waits meanwhile. Nothing may be playing from the big memory.
    pub fn load(output: &mut Output, time: &mut Millis, percent: u32, path: &str) -> Option<Self> {
        match load(time, path) {
            Ok((file, ms)) => {
                let crc = checksum(time, file);
                let wav = match wav::parse(file) {
                    Ok(wav) => wav,
                    Err(why) => {
                        failed(output, "play", why);
                        return None;
                    }
                };
                if !output.dumping() {
                    let _ = write!(
                        output,
                        "# play loaded {} bytes in {ms} ms, checksum {:08x}, {} Hz, {} channels, {:?}\r\n",
                        file.len(),
                        crc,
                        wav.rate,
                        wav.channels,
                        wav.sample,
                    );
                }
                Some(Self {
                    file,
                    player: Player::new(wav, percent),
                    before: 0,
                    after: 0,
                })
            }
            Err(why) => {
                failed(output, "play", why);
                None
            }
        }
    }

    /// The audio chip was just started, and swallows the first moments.
    pub fn wait_first(&mut self) {
        self.before = 4800; // 0.1 s
    }

    pub fn next(&mut self) -> Frame {
        if self.before > 0 {
            self.before -= 1;
            return Frame::default();
        }
        if self.player.done() {
            self.after += 1;
        }
        let [left, right] = self.player.next(self.file);
        let mut frame = Frame::default();
        (frame[0], frame[1]) = (left, right);
        frame
    }

    /// The end has been heard: the buffer holds about 10 ms more than what we wrote.
    pub fn finished(&self) -> bool {
        self.after > 1024
    }
}

/// The whole file, and how long it took.
fn load(time: &mut Millis, path: &str) -> Result<(&'static [u8], u32), &'static str> {
    sdram::start(time)?;
    let (card, volume) = open_card(time)?;
    let start = time.now();
    let mut disk = CardDisk::new(&card, time);
    let file = volume
        .find(&mut disk, path)?
        .filter(|entry| !entry.folder)
        .ok_or("that is not a file")?;
    let data = read_file(time, &card, &volume, &file)?;
    let ms = time.now().wrapping_sub(start);
    Ok((data, ms))
}

/// A file into the big memory at [`FILE`], which the next one overwrites.
pub fn read_file(
    time: &mut Millis,
    card: &Card,
    volume: &Volume,
    file: &Entry,
) -> Result<&'static [u8], &'static str> {
    if file.size > FILE_MAX {
        return Err("the file is over 64 MB");
    }
    let mut pieces = volume.pieces(file)?;
    let mut to = FILE;
    loop {
        let mut disk = CardDisk::new(card, time);
        let Some((block, count)) = volume.piece(&mut disk, &mut pieces, 2048)? else {
            break;
        };
        // Safe: the memory runs, and only the picture and this use it. The size is limited,
        // and the pieces add up to no more than the size.
        unsafe { card.read(time, block, count, to)? };
        to += count * 512;
        watchdog::feed();
    }
    cortex_m::asm::dsb();
    // The compiler doesn't know that the card port wrote this.
    let from = core::hint::black_box(FILE as *const u8);
    // Safe: only the next file is written here, and the callers are done with the last.
    Ok(unsafe { core::slice::from_raw_parts(from, file.size as usize) })
}
