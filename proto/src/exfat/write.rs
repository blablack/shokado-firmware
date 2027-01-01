//! Writing files. A mistake here can damage the whole card, so it does little: it saves a
//! file, making its folders as needed, and deletes a project. Nothing else is ever changed.
//!
//! The order keeps what was there if the power goes: first the card is marked as being
//! changed, then the new data goes into free space, then the folder is made to point at it,
//! and only then is the old space given back. At worst some space is lost until a computer
//! checks the card. A card with that mark on it is not written to.

use super::*;

/// Our own names are at most this long, so that their records fit in one block, which is
/// written in one go.
/// As many as a set of records that fits in one block can hold.
pub const SAVE_NAME_MAX: usize = 208;

/// The only folder that anything is deleted from (#110, the user, 2026-12-30).
pub const PROJECTS_FOLDER: &str = "Projects";

const END: u32 = 0xFFFF_FFFF;
const DIRTY: u8 = 0b10;
const RECORD: usize = 32;
/// In a record's type: it is used.
const IN_USE: u8 = 0x80;
/// Records of one file: the file, its stream and up to 17 for the name.
const SET_MAX: usize = 19;
/// Type of a record that isn't used, but isn't the end of the folder either.
const UNUSED: u8 = 0x05;
/// 2026-01-01, as we have no clock.
const DATE: u32 = (2026 - 1980) << 25 | 1 << 21 | 1 << 16;
const FOLDER: u16 = 0x10;
const ARCHIVE: u16 = 0x20;
const CONTIGUOUS: u8 = 2;

const FULL: Error = "the card is full";
const SPLIT_FILE: Error = "that file can't be replaced safely: use another name";
const SPLIT_DELETE: Error = "that file can't be deleted safely: do it on a computer";
const NOT_THERE: Error = "there is no such project";
const MARKED: Error = "the card wasn't removed cleanly: check it on a computer first";
const SPLIT_FOLDER: Error = "that folder can't get longer safely: copy it on a computer";

pub trait DiskWrite: Disk {
    fn write(&mut self, block: u32, data: &Block) -> Result<(), Error>;

    /// Write blocks that follow each other on the card. `data` is whole blocks. A disk that
    /// can do it in one go does: what is on the card afterwards is the same.
    fn write_many(&mut self, block: u32, data: &[u8]) -> Result<(), Error> {
        write_one_by_one(self, block, data)
    }
}

/// [`DiskWrite::write_many`] for a disk, or for data, that only goes a block at a time.
pub fn write_one_by_one(
    disk: &mut (impl DiskWrite + ?Sized),
    block: u32,
    data: &[u8],
) -> Result<(), Error> {
    let (blocks, rest) = data.as_chunks::<BLOCK>();
    if !rest.is_empty() {
        return Err("only whole blocks can be written");
    }
    (block..)
        .zip(blocks)
        .try_for_each(|(at, data)| disk.write(at, data))
}

/// Where a record of a folder is.
#[derive(Debug, Clone, Copy, Default)]
struct At {
    block: u32,
    offset: usize,
}

/// The records of one file or folder.
#[derive(Clone, Copy)]
struct Set {
    at: [At; SET_MAX],
    len: usize,
}

impl Set {
    /// The checksum is in the first record, what it is about in the second. A computer may
    /// put them in two blocks. Those can't be changed in one go, and if the power goes in
    /// between, a repair deletes the whole file or folder. So we never change such a set.
    fn split(&self) -> bool {
        self.at[0].block != self.at[1].block
    }
}

#[derive(Clone, Copy)]
struct Found {
    set: Set,
    entry: Entry,
}

/// A file or folder that is about to get its records.
struct NewEntry<'a> {
    name: &'a str,
    attributes: u16,
    /// Its first cluster, 0 for none.
    first: u32,
    length: u64,
}

/// A folder that we may add to.
struct Target {
    first: u32,
    contiguous: bool,
    clusters: u32,
    /// Its own records, which the top folder doesn't have.
    set: Option<Set>,
}

/// The card's list of used clusters, a bit for each.
struct Bitmap {
    first: u32,
}

impl Volume {
    /// Write `data` as the file `name` in `folder`, like "/Shokado". A file of that name is
    /// replaced.
    pub fn save(
        &self,
        disk: &mut impl DiskWrite,
        folder: &str,
        name: &str,
        data: &[u8],
    ) -> Result<(), Error> {
        check_name(name)?;
        folder
            .split('/')
            .filter(|part| !part.is_empty())
            .try_for_each(check_name)?;

        let boot = disk.read(self.start)?;
        if boot[106] & DIRTY != 0 {
            return Err(MARKED);
        }
        let bitmap = self.bitmap(disk)?;

        // Is there room? Count the new folders too, and a cluster for a folder to grow.
        let each = self.blocks_per_cluster as usize * BLOCK;
        let count = u32::try_from(data.len().div_ceil(each)).map_err(|_| FULL)?;
        let depth = folder.split('/').filter(|part| !part.is_empty()).count() as u32;
        let wanted = count.checked_add(2 * depth + 1).ok_or(FULL)?;
        if !self.has_free(disk, &bitmap, wanted)? {
            return Err(FULL);
        }

        self.mark(disk, DIRTY)?;
        let mut target = Target {
            first: self.root,
            contiguous: false,
            clusters: self.chain_length(disk, self.root)?,
            set: None,
        };
        for part in folder.split('/').filter(|part| !part.is_empty()) {
            target = self.enter(disk, &bitmap, &mut target, part)?;
        }

        let old = self.look(disk, &target, name)?;
        if old.is_some_and(|found| found.entry.folder) {
            self.mark(disk, 0)?;
            return Err("there is a folder of that name");
        }
        match old {
            Some(old) if old.set.split() => {
                self.mark(disk, 0)?;
                return Err(SPLIT_FILE);
            }
            Some(_) => {}
            None => self.can_take(disk, &target, name)?,
        }
        let first = if count > 0 {
            self.allocate(disk, &bitmap, count)?
        } else {
            0
        };
        self.fill(disk, first, data)?;
        let length = data.len() as u64;
        match old {
            Some(old) => {
                self.point(disk, &old.set, first, length, false)?;
                self.release(disk, &bitmap, &old.entry)?;
            }
            None => {
                let file = NewEntry {
                    name,
                    attributes: ARCHIVE,
                    first,
                    length,
                };
                self.add(disk, &bitmap, &mut target, &file)?;
            }
        }
        self.mark(disk, 0)
    }

    /// Delete the file `name` of the projects folder. If the power goes, the file is still
    /// there or it isn't, and at worst its space is lost until a computer checks the card.
    pub fn delete_project(&self, disk: &mut impl DiskWrite, name: &str) -> Result<(), Error> {
        check_name(name)?;
        if disk.read(self.start)?[106] & DIRTY != 0 {
            return Err(MARKED);
        }
        let bitmap = self.bitmap(disk)?;
        let top = Target {
            first: self.root,
            contiguous: false,
            clusters: self.chain_length(disk, self.root)?,
            set: None,
        };
        let projects = self.look(disk, &top, PROJECTS_FOLDER)?.ok_or(NOT_THERE)?;
        if !projects.entry.folder {
            return Err(NOT_THERE);
        }
        let folder = Target {
            first: projects.entry.first,
            contiguous: projects.entry.contiguous,
            clusters: self.clusters_of(projects.entry.size)?,
            set: Some(projects.set),
        };
        let found = self.look(disk, &folder, name)?.ok_or(NOT_THERE)?;
        if found.entry.folder {
            return Err("that is a folder");
        }
        if found.set.split() {
            return Err(SPLIT_DELETE);
        }
        self.mark(disk, DIRTY)?;
        // All of its records are in one block: gone in one write.
        self.change(disk, found.set.at[0].block, |data| {
            for at in &found.set.at[..found.set.len] {
                data[at.offset] &= !IN_USE;
            }
        })?;
        self.release(disk, &bitmap, &found.entry)?;
        self.mark(disk, 0)
    }

    /// Only ever inside the filesystem.
    fn put(&self, disk: &mut impl DiskWrite, block: u32, data: &Block) -> Result<(), Error> {
        if block < self.start || block >= self.end {
            return Err(DAMAGED);
        }
        disk.write(block, data)
    }

    /// [`Volume::put`] for whole blocks that follow each other: all of them inside.
    fn put_many(&self, disk: &mut impl DiskWrite, block: u32, data: &[u8]) -> Result<(), Error> {
        let count = u32::try_from(data.len() / BLOCK).map_err(|_| DAMAGED)?;
        let end = block.checked_add(count);
        if block < self.start || end.is_none_or(|end| end > self.end) {
            return Err(DAMAGED);
        }
        disk.write_many(block, data)
    }

    fn change(
        &self,
        disk: &mut impl DiskWrite,
        block: u32,
        change: impl FnOnce(&mut Block),
    ) -> Result<(), Error> {
        let mut data = *disk.read(block)?;
        change(&mut data);
        self.put(disk, block, &data)
    }

    /// Set or clear the mark that the card is being changed.
    fn mark(&self, disk: &mut impl DiskWrite, dirty: u8) -> Result<(), Error> {
        self.change(disk, self.start, |boot| {
            boot[106] = boot[106] & !DIRTY | dirty;
            boot[112] = 0xFF; // how full the card is: we don't say
        })
    }

    fn table(&self, disk: &mut impl Disk, cluster: u32) -> Result<u32, Error> {
        self.block_of(cluster)?;
        let block = disk.read(self.fat + cluster / (BLOCK as u32 / 4))?;
        Ok(le32(block, (cluster as usize % (BLOCK / 4)) * 4))
    }

    fn set_table(&self, disk: &mut impl DiskWrite, cluster: u32, value: u32) -> Result<(), Error> {
        self.block_of(cluster)?;
        let at = (cluster as usize % (BLOCK / 4)) * 4;
        self.change(disk, self.fat + cluster / (BLOCK as u32 / 4), |block| {
            block[at..at + 4].copy_from_slice(&value.to_le_bytes());
        })
    }

    /// The cluster after this one.
    fn follow(&self, disk: &mut impl Disk, cluster: u32, contiguous: bool) -> Result<u32, Error> {
        if contiguous {
            Ok(cluster + 1)
        } else {
            self.table(disk, cluster)
        }
    }

    fn nth(
        &self,
        disk: &mut impl Disk,
        first: u32,
        contiguous: bool,
        n: u32,
    ) -> Result<u32, Error> {
        let mut cluster = first;
        for _ in 0..n {
            cluster = self.follow(disk, cluster, contiguous)?;
        }
        self.block_of(cluster)?;
        Ok(cluster)
    }

    fn chain_length(&self, disk: &mut impl Disk, first: u32) -> Result<u32, Error> {
        let mut cluster = first;
        for n in 1..=self.clusters {
            cluster = self.table(disk, cluster)?;
            if cluster == END {
                return Ok(n);
            }
        }
        Err(DAMAGED) // goes in a circle
    }

    fn bitmap(&self, disk: &mut impl Disk) -> Result<Bitmap, Error> {
        let mut folder = self.root();
        while let Some(record) = self.record(disk, &mut folder)? {
            if record[0] == 0 {
                break;
            }
            if record[0] == 0x81 && record[1] & 1 == 0 {
                let first = le32(&record, 20);
                self.block_of(first)?;
                if le64(&record, 24) * 8 < u64::from(self.clusters) {
                    break;
                }
                return Ok(Bitmap { first });
            }
        }
        Err(DAMAGED)
    }

    /// How many blocks of the card are free: those of the clusters that aren't in use.
    pub fn free_blocks(&self, disk: &mut impl Disk) -> Result<u32, Error> {
        const EACH: u32 = BLOCK as u32 * 8;
        let bitmap = self.bitmap(disk)?;
        let mut free = 0;
        for first in (0..self.clusters).step_by(EACH as usize) {
            let (block, ..) = self.bit(disk, &bitmap, first + 2)?;
            let data = disk.read(block)?;
            // The last block may have bits for clusters that aren't there.
            let there = (self.clusters - first).min(EACH);
            for n in 0..there {
                free += u32::from(!data[(n / 8) as usize] >> (n % 8) & 1);
            }
        }
        Ok(free * self.blocks_per_cluster)
    }

    /// The block and place in it of a cluster's bit.
    fn bit(
        &self,
        disk: &mut impl Disk,
        bitmap: &Bitmap,
        cluster: u32,
    ) -> Result<(u32, usize, u8), Error> {
        let n = cluster - 2;
        let byte = n / 8;
        let each = self.blocks_per_cluster * BLOCK as u32;
        let of = self.nth(disk, bitmap.first, false, byte / each)?;
        let block = self.block_of(of)? + byte % each / BLOCK as u32;
        Ok((block, byte as usize % BLOCK, 1 << (n % 8)))
    }

    /// The first free cluster from this one on. Looks at a byte of the list at a time, as a
    /// big card has hundreds of thousands of clusters in use.
    fn next_free(
        &self,
        disk: &mut impl Disk,
        bitmap: &Bitmap,
        from: u32,
    ) -> Result<Option<u32>, Error> {
        const EACH: u32 = BLOCK as u32 * 8;
        let mut n = from - 2;
        while n < self.clusters {
            let (block, ..) = self.bit(disk, bitmap, n + 2)?;
            let data = disk.read(block)?;
            let stop = (n / EACH + 1) * EACH;
            while n < stop {
                let free = !data[(n / 8) as usize % BLOCK] >> (n % 8);
                if free != 0 {
                    // The last byte may have bits for clusters that aren't there.
                    let found = n + free.trailing_zeros();
                    return Ok((found < self.clusters).then_some(found + 2));
                }
                n = (n / 8 + 1) * 8;
            }
        }
        Ok(None)
    }

    fn set_used(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        cluster: u32,
        used: bool,
    ) -> Result<(), Error> {
        let (block, at, bit) = self.bit(disk, bitmap, cluster)?;
        self.change(disk, block, |data| {
            data[at] = if used {
                data[at] | bit
            } else {
                data[at] & !bit
            };
        })
    }

    fn has_free(&self, disk: &mut impl Disk, bitmap: &Bitmap, wanted: u32) -> Result<bool, Error> {
        let mut from = 2;
        for _ in 0..wanted {
            match self.next_free(disk, bitmap, from)? {
                Some(cluster) => from = cluster + 1,
                None => return Ok(false),
            }
        }
        Ok(true)
    }

    /// A chain of `count` free clusters. Returns the first.
    fn allocate(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        count: u32,
    ) -> Result<u32, Error> {
        let (mut first, mut last) = (0, 1);
        for done in 0..count {
            let cluster = self.next_free(disk, bitmap, last + 1)?.ok_or(FULL)?;
            self.set_used(disk, bitmap, cluster, true)?;
            self.set_table(disk, cluster, END)?;
            if done == 0 {
                first = cluster;
            } else {
                self.set_table(disk, last, cluster)?;
            }
            last = cluster;
        }
        Ok(first)
    }

    /// Give back the clusters of a file that nothing points at any more.
    fn release(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        entry: &Entry,
    ) -> Result<(), Error> {
        let mut cluster = entry.first;
        for n in 0..self.clusters_of(entry.size)? {
            self.block_of(cluster)?;
            let next = if n + 1 < self.clusters_of(entry.size)? {
                self.follow(disk, cluster, entry.contiguous)?
            } else {
                END
            };
            self.set_table(disk, cluster, 0)?;
            self.set_used(disk, bitmap, cluster, false)?;
            cluster = next;
        }
        Ok(())
    }

    /// Write `data` into the chain that starts at `first`. Clusters that follow each other
    /// on the card are written together.
    fn fill(&self, disk: &mut impl DiskWrite, first: u32, data: &[u8]) -> Result<(), Error> {
        let mut cluster = first;
        let each = self.blocks_per_cluster as usize * BLOCK;
        let mut rest = data;
        while !rest.is_empty() {
            let start = self.block_of(cluster)?;
            let mut len = each.min(rest.len());
            while len < rest.len() {
                let next = self.table(disk, cluster)?;
                let follows = cluster.checked_add(1) == Some(next);
                cluster = next;
                if !follows {
                    break;
                }
                len += each.min(rest.len() - len);
            }
            let (run, after) = rest.split_at(len);
            self.write_run(disk, start, run)?;
            rest = after;
        }
        Ok(())
    }

    /// Write `data` from the block `start` on, with zeros behind it up to a whole block.
    fn write_run(&self, disk: &mut impl DiskWrite, start: u32, data: &[u8]) -> Result<(), Error> {
        let (whole, tail) = data.as_chunks::<BLOCK>();
        if !whole.is_empty() {
            self.put_many(disk, start, whole.as_flattened())?;
        }
        if !tail.is_empty() {
            let mut last = [0; BLOCK];
            last[..tail.len()].copy_from_slice(tail);
            self.put(disk, start + whole.len() as u32, &last)?;
        }
        Ok(())
    }

    /// Call `look` for each record of a folder, until it says stop.
    fn scan(
        &self,
        disk: &mut impl Disk,
        folder: &Target,
        mut look: impl FnMut(At, &[u8]) -> bool,
    ) -> Result<(), Error> {
        let mut cluster = folder.first;
        for n in 0..folder.clusters {
            if n > 0 {
                cluster = self.follow(disk, cluster, folder.contiguous)?;
            }
            let start = self.block_of(cluster)?;
            for block in start..start + self.blocks_per_cluster {
                let data = disk.read(block)?;
                for (i, record) in data.as_chunks::<RECORD>().0.iter().enumerate() {
                    let at = At {
                        block,
                        offset: i * RECORD,
                    };
                    if !look(at, record) {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// The file or folder of this name in a folder, and where its records are.
    fn look(
        &self,
        disk: &mut impl Disk,
        folder: &Target,
        name: &str,
    ) -> Result<Option<Found>, Error> {
        let empty = Set {
            at: [At::default(); SET_MAX],
            len: 0,
        };
        let mut found = None;
        // The set being read, what it should look like, and how much of the name matched.
        let (mut set, mut records, mut matched) = (empty, 0, 0);
        let (mut folder_bit, mut size, mut first, mut contiguous) = (false, 0, 0, false);
        self.scan(disk, folder, |at, record| {
            match record[0] {
                0 => return false,
                0x85 => {
                    (set, records, matched) = (empty, usize::from(record[1]) + 1, 0);
                    folder_bit = u16::from(record[4]) & FOLDER != 0;
                }
                0xC0 if set.len == 1 => {
                    if usize::from(record[3]) != name.len() {
                        records = 0; // our names are ASCII: a unit for each byte
                    }
                    contiguous = record[1] & CONTIGUOUS != 0;
                    (first, size) = (le32(record, 20), le64(record, 24));
                }
                0xC1 if set.len >= 2 => {
                    for unit in record[2..].as_chunks::<2>().0 {
                        let want = name.as_bytes().get(matched);
                        let same =
                            want.is_some_and(|w| unit[1] == 0 && unit[0].eq_ignore_ascii_case(w));
                        matched += usize::from(same);
                    }
                }
                // Records that other software hangs on a file are part of it.
                0xE0 | 0xE1 if set.len >= 2 => {}
                _ => records = 0,
            }
            if set.len < records.min(SET_MAX) {
                set.at[set.len] = at;
                set.len += 1;
                if set.len == records && matched == name.len() {
                    found = Some(Found {
                        set,
                        entry: Entry {
                            folder: folder_bit,
                            size,
                            first,
                            contiguous,
                        },
                    });
                    return false;
                }
            }
            true
        })?;
        Ok(found)
    }

    /// Go into a folder, making it first if it isn't there.
    fn enter(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        parent: &mut Target,
        name: &str,
    ) -> Result<Target, Error> {
        if let Some(found) = self.look(disk, parent, name)? {
            if !found.entry.folder {
                self.mark(disk, 0)?;
                return Err("a file is where a folder should be");
            }
            return Ok(Target {
                first: found.entry.first,
                contiguous: found.entry.contiguous,
                clusters: self.clusters_of(found.entry.size)?,
                set: Some(found.set),
            });
        }
        self.can_take(disk, parent, name)?;
        let first = self.allocate(disk, bitmap, 1)?;
        self.clear(disk, first)?;
        let size = u64::from(self.blocks_per_cluster) * BLOCK as u64;
        let folder = NewEntry {
            name,
            attributes: FOLDER,
            first,
            length: size,
        };
        let set = self.add(disk, bitmap, parent, &folder)?;
        Ok(Target {
            first,
            contiguous: false,
            clusters: 1,
            set: Some(set),
        })
    }

    /// Before anything is done for a new file or folder: can this folder take it?
    fn can_take(
        &self,
        disk: &mut impl DiskWrite,
        folder: &Target,
        name: &str,
    ) -> Result<(), Error> {
        if folder.set.is_some_and(|set| set.split())
            && self.room(disk, folder, records_for(name))?.is_none()
        {
            self.mark(disk, 0)?;
            return Err(SPLIT_FOLDER);
        }
        Ok(())
    }

    fn clear(&self, disk: &mut impl DiskWrite, cluster: u32) -> Result<(), Error> {
        let start = self.block_of(cluster)?;
        (start..start + self.blocks_per_cluster)
            .try_for_each(|block| self.put(disk, block, &[0; BLOCK]))
    }

    /// Make a folder one cluster longer.
    fn grow(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        folder: &mut Target,
    ) -> Result<(), Error> {
        let new = self.allocate(disk, bitmap, 1)?;
        self.clear(disk, new)?;
        // A folder in one piece has no chain yet.
        if folder.contiguous {
            for n in 0..folder.clusters {
                let after = if n + 1 < folder.clusters {
                    folder.first + n + 1
                } else {
                    END
                };
                self.set_table(disk, folder.first + n, after)?;
            }
        }
        let last = self.nth(disk, folder.first, folder.contiguous, folder.clusters - 1)?;
        self.set_table(disk, last, new)?;
        folder.clusters += 1;
        folder.contiguous = false;
        if let Some(set) = &folder.set {
            let size =
                u64::from(folder.clusters) * u64::from(self.blocks_per_cluster) * BLOCK as u64;
            self.point(disk, set, folder.first, size, false)?;
        }
        Ok(())
    }

    /// Room for `count` records next to each other in one block.
    fn room(
        &self,
        disk: &mut impl Disk,
        folder: &Target,
        count: usize,
    ) -> Result<Option<At>, Error> {
        let (mut start, mut run, mut found) = (At::default(), 0, None);
        self.scan(disk, folder, |at, record| {
            if at.offset == 0 || record[0] & 0x80 != 0 {
                run = 0;
            }
            if record[0] & 0x80 == 0 {
                if run == 0 {
                    start = at;
                }
                run += 1;
                if run == count {
                    found = Some(start);
                    return false;
                }
            }
            true
        })?;
        Ok(found)
    }

    /// Everything after the first end mark is ignored, so the marks before `at` must go.
    fn no_ends_before(
        &self,
        disk: &mut impl DiskWrite,
        folder: &Target,
        at: At,
    ) -> Result<(), Error> {
        loop {
            let mut ended = None;
            self.scan(disk, folder, |here, record| {
                let before = here.block != at.block || here.offset < at.offset;
                if before && record[0] == 0 {
                    ended = Some(here);
                }
                before && ended.is_none()
            })?;
            let Some(end) = ended else {
                return Ok(());
            };
            // All of that block in one go.
            self.change(disk, end.block, |data| {
                let limit = if end.block == at.block {
                    at.offset
                } else {
                    BLOCK
                };
                for offset in (end.offset..limit).step_by(RECORD) {
                    if data[offset] == 0 {
                        data[offset] = UNUSED;
                    }
                }
            })?;
        }
    }

    fn add(
        &self,
        disk: &mut impl DiskWrite,
        bitmap: &Bitmap,
        folder: &mut Target,
        new: &NewEntry,
    ) -> Result<Set, Error> {
        let &NewEntry {
            name,
            attributes,
            first,
            length,
        } = new;
        let count = records_for(name);
        let at = match self.room(disk, folder, count)? {
            Some(at) => at,
            None => {
                self.grow(disk, bitmap, folder)?;
                self.room(disk, folder, count)?.ok_or(DAMAGED)?
            }
        };
        let mut records = [0; (2 + SAVE_NAME_MAX.div_ceil(15)) * RECORD];
        let records = &mut records[..count * RECORD];
        records[0] = 0x85;
        records[1] = count as u8 - 1;
        records[4..6].copy_from_slice(&attributes.to_le_bytes());
        for date in [8, 12, 16] {
            records[date..date + 4].copy_from_slice(&DATE.to_le_bytes());
        }
        let stream = &mut records[RECORD..2 * RECORD];
        stream[0] = 0xC0;
        stream[1] = 1; // may have clusters, which the table lists
        stream[3] = name.len() as u8;
        let hash = name
            .bytes()
            .flat_map(|byte| [byte.to_ascii_uppercase(), 0])
            .fold(0, sum16);
        stream[4..6].copy_from_slice(&hash.to_le_bytes());
        stream[8..16].copy_from_slice(&length.to_le_bytes());
        stream[20..24].copy_from_slice(&first.to_le_bytes());
        stream[24..32].copy_from_slice(&length.to_le_bytes());
        for (part, letters) in records[2 * RECORD..]
            .as_chunks_mut::<RECORD>()
            .0
            .iter_mut()
            .zip(name.as_bytes().chunks(15))
        {
            part[0] = 0xC1;
            for (n, letter) in letters.iter().enumerate() {
                part[2 + n * 2] = *letter;
            }
        }
        let sum = set_sum(records);
        records[2..4].copy_from_slice(&sum.to_le_bytes());

        self.no_ends_before(disk, folder, at)?;
        self.change(disk, at.block, |data| {
            data[at.offset..at.offset + records.len()].copy_from_slice(records);
        })?;
        let mut set = Set {
            at: [At::default(); SET_MAX],
            len: count,
        };
        for (n, place) in set.at.iter_mut().enumerate().take(count) {
            *place = At {
                block: at.block,
                offset: at.offset + n * RECORD,
            };
        }
        Ok(set)
    }

    /// Make a file or folder that is already there point at other clusters. They have a
    /// chain in the table.
    fn point(
        &self,
        disk: &mut impl DiskWrite,
        set: &Set,
        first: u32,
        length: u64,
        contiguous: bool,
    ) -> Result<(), Error> {
        let mut records = [0; SET_MAX * RECORD];
        let records = &mut records[..set.len * RECORD];
        for (record, at) in records.as_chunks_mut::<RECORD>().0.iter_mut().zip(set.at) {
            record.copy_from_slice(&disk.read(at.block)?[at.offset..at.offset + RECORD]);
        }
        let stream = &mut records[RECORD..2 * RECORD];
        stream[1] = 1 | if contiguous { CONTIGUOUS } else { 0 };
        stream[8..16].copy_from_slice(&length.to_le_bytes());
        stream[20..24].copy_from_slice(&first.to_le_bytes());
        stream[24..32].copy_from_slice(&length.to_le_bytes());
        let sum = set_sum(records);
        records[2..4].copy_from_slice(&sum.to_le_bytes());
        // Records that share a block are written together.
        let mut n = 0;
        while n < set.len {
            let block = set.at[n].block;
            let mut to = n;
            while to < set.len && set.at[to].block == block {
                to += 1;
            }
            self.change(disk, block, |data| {
                for i in n..to {
                    let at = set.at[i].offset;
                    data[at..at + RECORD].copy_from_slice(&records[i * RECORD..(i + 1) * RECORD]);
                }
            })?;
            n = to;
        }
        Ok(())
    }
}

/// How many records a file of this name takes.
fn records_for(name: &str) -> usize {
    2 + name.len().div_ceil(15)
}

fn check_name(name: &str) -> Result<(), Error> {
    let good = !name.is_empty()
        && name.len() <= SAVE_NAME_MAX
        && name
            .bytes()
            .all(|byte| (b' '..=b'~').contains(&byte) && !b"\"*/:<>?\\|".contains(&byte))
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ');
    good.then_some(())
        .ok_or("that name doesn't work: letters, numbers and spaces do")
}

fn sum16(sum: u16, byte: u8) -> u16 {
    sum.rotate_right(1).wrapping_add(u16::from(byte))
}

/// The checksum of a set of records, which is in its own third and fourth byte.
fn set_sum(records: &[u8]) -> u16 {
    records
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 2 | 3))
        .fold(0, |sum, (_, byte)| sum16(sum, *byte))
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
