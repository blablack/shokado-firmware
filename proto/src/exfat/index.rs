//! The folders that a load has read, so that each is read once and not once for each sample
//! (#188). It holds what a folder had when it was read: forget it once the card may have
//! changed.

use super::{shown, Disk, Entry, Error, Folder, Volume, NOT_FOUND};

/// Files and folders that it has room for, and folders that they may be in. What doesn't fit
/// is found as without it.
const ENTRIES: usize = 4096;
const FOLDERS: usize = 32;

#[derive(Debug, Clone, Copy)]
struct Listed {
    name: u64,
    entry: Entry,
    folder: u32,
}

/// Too big for the stack: it lives in memory of its own, and only needs
/// [`Index::forget`] before its first use.
pub struct Index {
    count: usize,
    folder_count: usize,
    /// The path of each folder that was read.
    folders: [u64; FOLDERS],
    listed: [Listed; ENTRIES],
}

/// FNV-1a over the letters, where capitals don't count in plain ones. Long enough that two
/// names of a card never share it.
fn hash(letters: impl Iterator<Item = char>) -> u64 {
    letters.fold(0xCBF2_9CE4_8422_2325, |hash, letter| {
        let letter = u64::from(letter.to_ascii_lowercase());
        (hash ^ letter).wrapping_mul(0x0100_0000_01B3)
    })
}

impl Index {
    pub fn forget(&mut self) {
        (self.count, self.folder_count) = (0, 0);
    }

    /// The same as [`Volume::find`].
    pub fn find(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        path: &str,
    ) -> Result<Option<Entry>, Error> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        if name.is_empty() {
            return volume.find(disk, path);
        }
        let Some(folder) = self.folder(volume, disk, parent)? else {
            return volume.find(disk, path);
        };
        let name = hash(name.chars());
        let found = self.listed[..self.count]
            .iter()
            .find(|listed| listed.folder == folder && listed.name == name);
        found.map(|listed| Some(listed.entry)).ok_or(NOT_FOUND)
    }

    /// The number of the folder at `path`, which is read the first time. None if it can't
    /// be kept.
    fn folder(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        path: &str,
    ) -> Result<Option<u32>, Error> {
        let parts = path.split('/').filter(|part| !part.is_empty());
        let called = hash(parts.flat_map(|part| part.chars().chain(['/'])));
        let read = &self.folders[..self.folder_count];
        if let Some(number) = read.iter().position(|&read| read == called) {
            return Ok(Some(number as u32));
        }
        if self.folder_count == FOLDERS {
            return Ok(None);
        }
        let open = match volume.find(disk, path)? {
            Some(entry) => volume.open(&entry)?,
            None => volume.root(),
        };
        let number = self.folder_count as u32;
        if !self.read(volume, disk, open, number) {
            return Ok(None);
        }
        self.folders[self.folder_count] = called;
        self.folder_count += 1;
        Ok(Some(number))
    }

    /// Keep all that is in `open`. False if it doesn't fit or can't be read to its end: the
    /// search without this then says what is wrong, if anything is.
    #[inline(never)] // its names are big: off the stack while samples are loaded
    fn read(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        mut open: Folder,
        folder: u32,
    ) -> bool {
        let before = self.count;
        let mut units = [0; 255];
        loop {
            match volume.entry(disk, &mut open, &mut units) {
                Ok(None) => return true,
                Ok(Some((entry, length))) if self.count < ENTRIES => {
                    let letters = char::decode_utf16(units[..length].iter().copied());
                    let name = hash(letters.map(shown));
                    self.listed[self.count] = Listed {
                        name,
                        entry,
                        folder,
                    };
                    self.count += 1;
                }
                _ => {
                    self.count = before;
                    return false;
                }
            }
        }
    }
}
