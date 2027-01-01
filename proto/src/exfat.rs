//! An exFAT card: folders, and where the pieces of a file are. Only [`write`] writes, and
//! only for [`Volume::save`].

use crate::card::{filesystem, first_partition, Block, Filesystem, BLOCK};
use core::cell::Cell;

mod index;
mod write;
pub use index::Index;
pub use write::{write_one_by_one, DiskWrite, SAVE_NAME_MAX};

pub type Error = &'static str;
const DAMAGED: Error = "the card's filesystem looks damaged";

/// Whatever can read blocks: the card, or a test.
/// The block is only lent out, as copies of it would fill our small stack.
pub trait Disk {
    fn read(&mut self, block: u32) -> Result<&Block, Error>;
}

/// How far after the last file found the next one is looked for, before the search starts
/// over. Far enough for files asked for in order, one left out now and then, and cheap for
/// those that aren't: a preset needn't list its samples as the folder has them (#156).
const LOOK_ON: usize = 2;

#[derive(Debug, Clone)]
pub struct Volume {
    /// These four count blocks from the start of the card.
    start: u32,
    fat: u32,
    heap: u32,
    end: u32,
    /// Clusters are numbered from 2 to `clusters + 1`.
    clusters: u32,
    blocks_per_cluster: u32,
    root: u32,
    /// Where the last file was found: its folder's first cluster, and the place after it.
    /// Samples are mostly asked for in the order they are in, so the search goes on from
    /// there instead of going through a long folder again for each (#156).
    last: Cell<Option<(u32, Folder)>>,
}

/// A file or a folder.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub folder: bool,
    pub size: u64,
    first: u32,
    /// In one piece, so there is no chain to follow.
    contiguous: bool,
}

/// Blocks of a file that are next to each other on the card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Run {
    pub block: u32,
    pub count: u32,
}

/// The card's block that holds block `at` of a file, and how many of the file's blocks
/// follow each other from there. None behind the end of the file.
pub fn find_run(runs: &[Run], mut at: u32) -> Option<Run> {
    for run in runs {
        if at < run.count {
            return Some(Run {
                block: run.block + at,
                count: run.count - at,
            });
        }
        at -= run.count;
    }
    None
}

/// A letter of a name as we show it: control characters would break our text lines.
fn shown(unit: Result<char, core::char::DecodeUtf16Error>) -> char {
    let letter = unit.unwrap_or('?');
    if letter.is_control() {
        '?'
    } else {
        letter
    }
}

/// Whether a name of the card is `wanted`, where capitals don't count in plain letters.
fn is_called(units: &[u16], wanted: &str) -> bool {
    let name = char::decode_utf16(units.iter().copied()).map(shown);
    let lower = |letter: char| letter.to_ascii_lowercase();
    name.map(lower).eq(wanted.chars().map(lower))
}

/// What [`Volume::find`] says when a part of the path isn't there.
pub const NOT_FOUND: &str = "there is no such file or folder";

/// UTF-16 names have up to 255 units, which is at most this much UTF-8.
pub const NAME_MAX: usize = 765;

pub struct Name {
    bytes: [u8; NAME_MAX],
    len: usize,
}

impl Name {
    pub const fn new() -> Self {
        Self {
            bytes: [0; NAME_MAX],
            len: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("?")
    }

    fn set(&mut self, units: &[u16]) {
        self.len = 0;
        for letter in char::decode_utf16(units.iter().copied()) {
            let letter = shown(letter);
            self.len += letter.encode_utf8(&mut self.bytes[self.len..]).len();
        }
    }
}

impl Default for Name {
    fn default() -> Self {
        Self::new()
    }
}

/// How far we are in a file or folder, one cluster at a time.
#[derive(Debug, Clone, Copy)]
struct Chain {
    next: Option<u32>,
    contiguous: bool,
    /// Clusters still to come. Also ends a chain that goes in a circle.
    left: u32,
}

/// Where we are in a folder.
#[derive(Debug, Clone, Copy)]
pub struct Folder {
    chain: Chain,
    cluster: u32,
    /// Bytes into the cluster.
    at: u32,
}

/// The pieces of a file that haven't been read yet.
#[derive(Debug, Clone, Copy)]
pub struct Pieces {
    chain: Chain,
    blocks_left: u32,
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn le64(bytes: &[u8], at: usize) -> u64 {
    u64::from(le32(bytes, at)) | u64::from(le32(bytes, at + 4)) << 32
}

impl Volume {
    /// With or without a partition table.
    pub fn mount(disk: &mut impl Disk) -> Result<Self, Error> {
        let first = disk.read(0)?;
        let start = match filesystem(first) {
            Filesystem::Other => first_partition(first).unwrap_or(0),
            _ => 0,
        };
        let boot = disk.read(start)?;
        if filesystem(boot) != Filesystem::ExFat {
            return Err("the card isn't exFAT");
        }
        let (sector, cluster) = (u32::from(boot[108]), u32::from(boot[109]));
        if sector != 9 || cluster > 16 || boot[110] != 1 {
            return Err("this kind of exFAT doesn't work yet");
        }
        let blocks_per_cluster = 1 << cluster;
        let (fat, fat_len) = (le32(boot, 80), le32(boot, 84));
        let (heap, clusters) = (le32(boot, 88), le32(boot, 92));
        // The table comes after the two copies of the boot blocks and before the data.
        if fat < 24 || fat.checked_add(fat_len).is_none_or(|after| after > heap) {
            return Err(DAMAGED);
        }
        let heap = start.checked_add(heap).ok_or(DAMAGED)?;
        let end = clusters
            .checked_mul(blocks_per_cluster)
            .and_then(|len| heap.checked_add(len))
            .ok_or(DAMAGED)?;
        let volume = Self {
            start,
            fat: start.checked_add(fat).ok_or(DAMAGED)?,
            heap,
            end,
            clusters,
            blocks_per_cluster,
            root: le32(boot, 96),
            last: Cell::new(None),
        };
        // The table needs 4 bytes for each cluster.
        if u64::from(fat_len) * (BLOCK as u64 / 4) < u64::from(clusters) + 2 {
            return Err(DAMAGED);
        }
        volume.block_of(volume.root)?;
        Ok(volume)
    }

    fn block_of(&self, cluster: u32) -> Result<u32, Error> {
        let n = cluster.wrapping_sub(2);
        if n >= self.clusters {
            return Err(DAMAGED);
        }
        let block = self.heap + n * self.blocks_per_cluster;
        debug_assert!(block < self.end);
        Ok(block)
    }

    fn step(&self, disk: &mut impl Disk, chain: &mut Chain) -> Result<Option<u32>, Error> {
        let Some(cluster) = chain.next else {
            return Ok(None);
        };
        self.block_of(cluster)?;
        chain.left -= 1;
        chain.next = if chain.left == 0 {
            None
        } else if chain.contiguous {
            Some(cluster + 1)
        } else {
            let table = disk.read(self.fat + cluster / (BLOCK as u32 / 4))?;
            let next = le32(table, (cluster as usize % (BLOCK / 4)) * 4);
            (next != 0xFFFF_FFFF).then_some(next)
        };
        Ok(Some(cluster))
    }

    pub fn root(&self) -> Folder {
        // It has no size, only a chain.
        self.folder(self.root, false, self.clusters)
    }

    fn folder(&self, first: u32, contiguous: bool, clusters: u32) -> Folder {
        Folder {
            chain: Chain {
                next: (clusters > 0).then_some(first),
                contiguous,
                left: clusters,
            },
            cluster: 0,
            at: self.blocks_per_cluster * BLOCK as u32,
        }
    }

    pub fn open(&self, entry: &Entry) -> Result<Folder, Error> {
        if !entry.folder {
            return Err("that is not a folder");
        }
        Ok(self.folder(entry.first, entry.contiguous, self.clusters_of(entry.size)?))
    }

    fn clusters_of(&self, size: u64) -> Result<u32, Error> {
        let each = u64::from(self.blocks_per_cluster) * BLOCK as u64;
        u32::try_from(size.div_ceil(each))
            .ok()
            .filter(|n| *n <= self.clusters)
            .ok_or(DAMAGED)
    }

    /// The next 32 bytes of a folder.
    fn record(&self, disk: &mut impl Disk, folder: &mut Folder) -> Result<Option<[u8; 32]>, Error> {
        if folder.at == self.blocks_per_cluster * BLOCK as u32 {
            let Some(cluster) = self.step(disk, &mut folder.chain)? else {
                return Ok(None);
            };
            (folder.cluster, folder.at) = (cluster, 0);
        }
        let block = disk.read(self.block_of(folder.cluster)? + folder.at / BLOCK as u32)?;
        let at = folder.at as usize % BLOCK;
        folder.at += 32;
        let mut record = [0; 32];
        record.copy_from_slice(&block[at..at + 32]);
        Ok(Some(record))
    }

    /// The next file or folder, and its name. None at the end.
    pub fn next(
        &self,
        disk: &mut impl Disk,
        folder: &mut Folder,
        name: &mut Name,
    ) -> Result<Option<Entry>, Error> {
        let mut units = [0; 255];
        let Some((entry, length)) = self.entry(disk, folder, &mut units)? else {
            return Ok(None);
        };
        name.set(&units[..length]);
        Ok(Some(entry))
    }

    /// The next entry, its name as the card has it, and the name's length.
    fn entry(
        &self,
        disk: &mut impl Disk,
        folder: &mut Folder,
        units: &mut [u16; 255],
    ) -> Result<Option<(Entry, usize)>, Error> {
        loop {
            let Some(file) = self.record(disk, folder)? else {
                return Ok(None);
            };
            match file[0] {
                0 => return Ok(None),
                0x85 => {}
                _ => continue, // deleted, or something of the card's own
            }
            let stream = self.record(disk, folder)?.ok_or(DAMAGED)?;
            let length = usize::from(stream[3]);
            let parts = length.div_ceil(15);
            if stream[0] != 0xC0 || length == 0 || usize::from(file[1]) <= parts {
                return Err(DAMAGED);
            }
            for part in 0..parts {
                let record = self.record(disk, folder)?.ok_or(DAMAGED)?;
                if record[0] != 0xC1 {
                    return Err(DAMAGED);
                }
                let from = part * 15;
                for (n, unit) in units[from..length.min(from + 15)].iter_mut().enumerate() {
                    *unit = u16::from_le_bytes([record[2 + n * 2], record[3 + n * 2]]);
                }
            }
            let entry = Entry {
                folder: file[4] & 0x10 != 0,
                size: le64(&stream, 24),
                first: le32(&stream, 20),
                contiguous: stream[1] & 2 != 0,
            };
            return Ok(Some((entry, length)));
        }
    }

    /// The folder or file at `path`, like "/Samples/Kick.wav". None means the top folder.
    /// Capitals only don't matter for A to Z.
    pub fn find(&self, disk: &mut impl Disk, path: &str) -> Result<Option<Entry>, Error> {
        let mut found: Option<Entry> = None;
        let mut parts = path.split('/').filter(|part| !part.is_empty()).peekable();
        while let Some(part) = parts.next() {
            // The folders on the way are short lists, and keep nothing.
            let file = parts.peek().is_none();
            let (first, folder) = match &found {
                None => (self.root, self.root()),
                Some(entry) => (entry.first, self.open(entry)?),
            };
            let on = self.last.get().filter(|(of, _)| file && *of == first);
            let mut hit = match on {
                Some((_, place)) => self.search(disk, place, part, LOOK_ON)?,
                None => None,
            };
            // Not right after the last one: then from the start, as without it.
            if hit.is_none() {
                hit = self.search(disk, folder, part, usize::MAX)?;
            }
            let (entry, after) = hit.ok_or(NOT_FOUND)?;
            if file {
                self.last.set(Some((first, after)));
            }
            found = Some(entry);
        }
        Ok(found)
    }

    /// The entry called `name` among the next `most` from this place in a folder on, and
    /// the place after it.
    fn search(
        &self,
        disk: &mut impl Disk,
        mut folder: Folder,
        wanted: &str,
        most: usize,
    ) -> Result<Option<(Entry, Folder)>, Error> {
        // Compared as the card has it: a [`Name`] would take much more of the stack.
        let mut units = [0; 255];
        for _ in 0..most {
            let Some((entry, length)) = self.entry(disk, &mut folder, &mut units)? else {
                break;
            };
            if is_called(&units[..length], wanted) {
                return Ok(Some((entry, folder)));
            }
        }
        Ok(None)
    }

    /// The folder at `path`, opened. None if there is no such folder.
    pub fn folder_at(&self, disk: &mut impl Disk, path: &str) -> Result<Option<Folder>, Error> {
        match self.find(disk, path) {
            Ok(Some(entry)) if entry.folder => self.open(&entry).map(Some),
            Ok(Some(_)) | Err(NOT_FOUND) => Ok(None),
            Ok(None) => Ok(Some(self.root())),
            Err(why) => Err(why),
        }
    }

    pub fn pieces(&self, file: &Entry) -> Result<Pieces, Error> {
        let clusters = self.clusters_of(file.size)?;
        Ok(Pieces {
            chain: Chain {
                next: (clusters > 0).then_some(file.first),
                contiguous: file.contiguous,
                left: clusters,
            },
            blocks_left: u32::try_from(file.size.div_ceil(BLOCK as u64)).map_err(|_| DAMAGED)?,
        })
    }

    /// The next run of blocks that are next to each other: first block and how many,
    /// at most `most`. None when the whole file is done.
    pub fn piece(
        &self,
        disk: &mut impl Disk,
        pieces: &mut Pieces,
        most: u32,
    ) -> Result<Option<(u32, u32)>, Error> {
        let mut run: Option<(u32, u32)> = None;
        while pieces.blocks_left > 0 && run.is_none_or(|(_, n)| n + self.blocks_per_cluster <= most)
        {
            let before = pieces.chain;
            let Some(cluster) = self.step(disk, &mut pieces.chain)? else {
                return Err(DAMAGED); // shorter than its size says
            };
            let block = self.block_of(cluster)?;
            let count = pieces.blocks_left.min(self.blocks_per_cluster);
            match &mut run {
                None => run = Some((block, count)),
                Some((first, n)) if *first + *n == block => *n += count,
                Some(_) => {
                    pieces.chain = before; // for next time
                    break;
                }
            }
            pieces.blocks_left -= count;
        }
        Ok(run)
    }

    /// Where all of a file is, so that any part of it can be read without following its
    /// chain again. Returns how many of `runs` were filled, or None if the file is in more
    /// pieces than that.
    pub fn runs(
        &self,
        disk: &mut impl Disk,
        file: &Entry,
        runs: &mut [Run],
    ) -> Result<Option<usize>, Error> {
        let mut pieces = self.pieces(file)?;
        let mut count = 0;
        while let Some((block, blocks)) = self.piece(disk, &mut pieces, u32::MAX)? {
            let Some(run) = runs.get_mut(count) else {
                return Ok(None);
            };
            *run = Run {
                block,
                count: blocks,
            };
            count += 1;
        }
        Ok(Some(count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_in_runs() {
        let runs = [(100, 8), (50, 4)].map(|(block, count)| Run { block, count });
        for (at, want) in [
            (0, Some((100, 8))),
            (7, Some((107, 1))),
            (8, Some((50, 4))),
            (11, Some((53, 1))),
            (12, None),
        ] {
            let want = want.map(|(block, count)| Run { block, count });
            assert_eq!(find_run(&runs, at), want, "{at}");
        }
    }
}
