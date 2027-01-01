//! Against real card images: mkfs.exfat makes them and fsck.exfat has to agree with what we
//! did. Both come from the package exfatprogs.

use super::*;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone)]
struct Ram {
    data: Vec<u8>,
    /// Writes that still work, to play the power going.
    left: usize,
    writes: usize,
}

impl Disk for Ram {
    fn read(&mut self, block: u32) -> Result<&Block, Error> {
        let at = block as usize * BLOCK;
        let data = self.data.get(at..at + BLOCK).ok_or("no such block")?;
        Ok(data.try_into().unwrap())
    }
}

impl DiskWrite for Ram {
    fn write(&mut self, block: u32, data: &Block) -> Result<(), Error> {
        if self.left == 0 {
            return Err("power gone");
        }
        (self.left, self.writes) = (self.left - 1, self.writes + 1);
        let at = block as usize * BLOCK;
        self.data[at..at + BLOCK].copy_from_slice(data);
        Ok(())
    }
}

/// Tests run side by side, so each thread has its own.
fn path(name: &str) -> PathBuf {
    let thread = format!("{:?}", std::thread::current().id());
    let thread = thread.replace(|letter: char| !letter.is_ascii_digit(), "");
    std::env::temp_dir().join(format!(
        "shokado-{}-{thread}-{name}.img",
        std::process::id()
    ))
}

fn card(name: &str, megabytes: usize, cluster: &str) -> Ram {
    let path = path(name);
    let file = std::fs::File::create(&path).unwrap();
    file.set_len((megabytes << 20) as u64).unwrap();
    let made = Command::new("mkfs.exfat")
        .args(["-c", cluster])
        .arg(&path)
        .output()
        .expect("mkfs.exfat is needed, from the package exfatprogs");
    assert!(made.status.success());
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    Ram {
        data,
        left: usize::MAX,
        writes: 0,
    }
}

fn fsck(card: &Ram, name: &str) {
    check_bitmap(&mut card.clone(), true);
    let path = path(name);
    std::fs::write(&path, &card.data).unwrap();
    let run = Command::new("fsck.exfat")
        .arg("-n")
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        run.status.success(),
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

/// fsck.exfat doesn't look at which clusters are marked as used, so we do: every cluster
/// that something is in must be marked, and only one thing may be in it. With `exact`,
/// nothing else may be marked either.
fn check_bitmap(card: &mut Ram, exact: bool) {
    let volume = Volume::mount(card).unwrap();
    let mut used = vec![false; volume.clusters as usize + 2];
    let mut mark = |card: &mut Ram, mut chain: Chain| {
        while let Some(cluster) = volume.step(card, &mut chain).unwrap() {
            assert!(!used[cluster as usize], "two things in cluster {cluster}");
            used[cluster as usize] = true;
        }
    };
    // The top folder, and the two lists that only the card itself knows about.
    mark(card, volume.root().chain);
    let mut root = volume.root();
    while let Some(record) = volume.record(card, &mut root).unwrap() {
        if record[0] == 0x81 || record[0] == 0x82 {
            let clusters = volume.clusters_of(le64(&record, 24)).unwrap();
            mark(
                card,
                volume.folder(le32(&record, 20), false, clusters).chain,
            );
        }
    }
    let mut folders = vec![volume.root()];
    let mut name = Name::new();
    while let Some(mut folder) = folders.pop() {
        while let Some(entry) = volume.next(card, &mut folder, &mut name).unwrap() {
            let clusters = volume.clusters_of(entry.size).unwrap();
            mark(
                card,
                volume.folder(entry.first, entry.contiguous, clusters).chain,
            );
            if entry.folder {
                folders.push(volume.open(&entry).unwrap());
            }
        }
    }
    let bitmap = volume.bitmap(card).unwrap();
    for cluster in 2..volume.clusters + 2 {
        let marked = used_bit(&volume, card, &bitmap, cluster);
        let wanted = used[cluster as usize];
        assert!(
            marked || !wanted,
            "cluster {cluster} is in use but not marked"
        );
        assert!(
            wanted || !marked || !exact,
            "cluster {cluster} was not given back"
        );
    }
}

fn used_bit(volume: &Volume, card: &mut Ram, bitmap: &Bitmap, cluster: u32) -> bool {
    let (block, at, bit) = volume.bit(card, bitmap, cluster).unwrap();
    card.read(block).unwrap()[at] & bit != 0
}

fn read_file(card: &mut Ram, path: &str) -> Option<Vec<u8>> {
    let volume = Volume::mount(card).unwrap();
    let entry = volume.find(card, path).ok()??;
    let mut pieces = volume.pieces(&entry).unwrap();
    let mut out = Vec::new();
    while let Some((block, count)) = volume.piece(card, &mut pieces, 256).unwrap() {
        for n in block..block + count {
            out.extend_from_slice(card.read(n).unwrap());
        }
    }
    out.truncate(entry.size as usize);
    Some(out)
}

fn save(card: &mut Ram, folder: &str, name: &str, data: &[u8]) -> Result<(), Error> {
    Volume::mount(card)?.save(card, folder, name, data)
}

fn content(n: usize, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 + n * 7) as u8).collect()
}

#[test]
fn a_new_file_in_new_folders() {
    let mut disk = card("new", 16, "4K");
    let data = content(1, 10_000);
    save(&mut disk, "/Shokado/Songs", "First one.shk", &data).unwrap();
    assert_eq!(
        read_file(&mut disk, "/shokado/songs/first one.shk"),
        Some(data)
    );
    fsck(&disk, "new");
    save(&mut disk, "/", "empty", &[]).unwrap();
    assert_eq!(read_file(&mut disk, "/empty"), Some(vec![]));
    fsck(&disk, "new2");
}

#[test]
fn replacing_shorter_and_longer() {
    let mut disk = card("replace", 16, "4K");
    let other = content(9, 5000);
    for (n, len) in [9000, 100, 0, 40_000, 4096, 4097].into_iter().enumerate() {
        let data = content(n, len);
        save(&mut disk, "/Shokado", "project", &data).unwrap();
        // Something else in between, so the file has to go around it.
        save(&mut disk, "/Shokado", &format!("other {n}"), &other).unwrap();
        assert_eq!(read_file(&mut disk, "/Shokado/project"), Some(data));
        fsck(&disk, "replace");
    }
    for n in 0..6 {
        let name = format!("/Shokado/other {n}");
        assert_eq!(read_file(&mut disk, &name), Some(other.clone()));
    }
}

#[test]
fn folders_grow() {
    let mut disk = card("grow", 16, "4K");
    let name = |n| format!("a rather long name of a project {n:03}");
    for folder in ["/", "/in here"] {
        for n in 0..120 {
            save(&mut disk, folder, &name(n), &content(n, 100)).unwrap();
        }
        fsck(&disk, "grow");
        for n in 0..120 {
            let path = format!("{folder}/{}", name(n));
            assert_eq!(read_file(&mut disk, &path), Some(content(n, 100)), "{n}");
        }
    }
}

#[test]
fn files_that_others_made() {
    // Like a computer makes them: in one piece, without a chain.
    let mut disk = card("others", 16, "4K");
    save(&mut disk, "/Shokado", "x", &content(1, 12_000)).unwrap();
    let volume = Volume::mount(&mut disk).unwrap();
    let entry = volume.find(&mut disk, "/Shokado/x").unwrap().unwrap();
    // Turn ours into such a file: the chain goes, the flag comes.
    let folder = volume.find(&mut disk, "/Shokado").unwrap().unwrap();
    let target = Target {
        first: folder.first,
        contiguous: folder.contiguous,
        clusters: 1,
        set: None,
    };
    let found = volume.look(&mut disk, &target, "x").unwrap().unwrap();
    volume
        .point(&mut disk, &found.set, entry.first, entry.size, true)
        .unwrap();
    for n in 0..3 {
        volume.set_table(&mut disk, entry.first + n, 0).unwrap();
    }
    fsck(&disk, "others");
    save(&mut disk, "/Shokado", "x", &content(2, 100)).unwrap();
    assert_eq!(read_file(&mut disk, "/Shokado/x"), Some(content(2, 100)));
    fsck(&disk, "others2");
}

#[test]
fn a_full_card_is_left_alone() {
    let mut disk = card("full", 8, "4K");
    let before = disk.data.clone();
    assert_eq!(
        save(&mut disk, "/a", "big", &content(0, 8 << 20)),
        Err(FULL)
    );
    assert!(disk.data == before);
}

#[test]
fn a_marked_card_is_left_alone() {
    let mut disk = card("dirty", 8, "4K");
    let volume = Volume::mount(&mut disk).unwrap();
    volume.mark(&mut disk, DIRTY).unwrap();
    let before = disk.data.clone();
    assert!(save(&mut disk, "/", "x", b"y").is_err());
    assert!(disk.data == before);
}

#[test]
fn bad_names() {
    let mut disk = card("names", 8, "4K");
    let long = "x".repeat(SAVE_NAME_MAX + 1);
    for name in ["", "a/b", "a:b", "ä", "end.", " start", long.as_str()] {
        assert!(save(&mut disk, "/", name, b"y").is_err(), "{name:?}");
    }
    assert_eq!(disk.writes, 0);
    save(&mut disk, "/", &long[..SAVE_NAME_MAX], b"y").unwrap();
    fsck(&disk, "names");
}

/// Stop after every single write: the file is either the old or the new one.
#[test]
fn power_going_keeps_the_old_or_the_new_file() {
    let mut start = card("power", 8, "4K");
    let (old, new) = (content(1, 9000), content(2, 13_000));
    save(&mut start, "/Shokado", "project", &old).unwrap();
    // Enough others that the next new file makes the folder grow.
    for n in 0..30 {
        save(&mut start, "/Shokado", &format!("{n}"), &content(n, 10)).unwrap();
    }
    for (name, was) in [("project", Some(&old)), ("new one that is long", None)] {
        for writes in 0.. {
            let mut disk = start.clone();
            disk.left = writes;
            let done = save(&mut disk, "/Shokado", name, &new).is_ok();
            let now = read_file(&mut disk, &format!("/Shokado/{name}"));
            assert!(
                now.as_ref() == was || now.as_ref() == Some(&new),
                "{name}, {writes} writes"
            );
            assert_eq!(read_file(&mut disk, "/Shokado/7"), Some(content(7, 10)));
            // Space may be lost, but nothing may be in space that counts as free.
            check_bitmap(&mut disk, false);
            if done {
                assert!(writes > 5);
                break;
            }
        }
    }
}

/// Tiny clusters: the list of used clusters and the folders are spread over many of them.
#[test]
fn many_small_clusters() {
    let mut disk = card("small", 16, "512");
    // Past the clusters whose bits are in the list's first cluster.
    let big = content(3, 3 << 20);
    save(&mut disk, "/a", "big", &big).unwrap();
    for n in 0..20 {
        let name = format!("a rather long name of a project {n}");
        save(&mut disk, "/a/b", &name, &content(n, 1500)).unwrap();
    }
    fsck(&disk, "small");
    save(&mut disk, "/a", "big", &content(4, 100)).unwrap();
    fsck(&disk, "small2");
    assert_eq!(read_file(&mut disk, "/a/big"), Some(content(4, 100)));
    let name = "/a/b/a rather long name of a project 13";
    assert_eq!(read_file(&mut disk, name), Some(content(13, 1500)));
}

/// What a computer's repair does to a card.
fn repair(card: &Ram, name: &str) -> Ram {
    let path = path(name);
    std::fs::write(&path, &card.data).unwrap();
    let run = Command::new("fsck.exfat")
        .arg("-y")
        .arg(&path)
        .output()
        .unwrap();
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        matches!(run.status.code(), Some(0 | 1)),
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    Ram {
        data,
        left: usize::MAX,
        writes: 0,
    }
}

/// Stop a save after every single write, then let a computer repair the card. Every time,
/// the file must be the old or the new one, and the others as they were.
fn cut_everywhere(start: &Ram, folder: &str, name: &str, others: &[String]) {
    let path = format!("{folder}/{name}");
    let was = read_file(&mut start.clone(), &path);
    let kept: Vec<_> = others
        .iter()
        .map(|other| read_file(&mut start.clone(), other))
        .collect();
    assert!(kept.iter().all(Option::is_some));
    let new = content(2, 13_000);
    for writes in 0.. {
        let mut disk = start.clone();
        disk.left = writes;
        let done = save(&mut disk, folder, name, &new).is_ok();
        check_bitmap(&mut disk, false);
        let mut repaired = repair(&disk, "cut");
        for (card, when) in [(&mut disk, "as it is"), (&mut repaired, "repaired")] {
            let now = read_file(card, &path);
            assert!(
                now == was || now.as_ref() == Some(&new),
                "{path}: {writes} writes, {when}: {:?} bytes",
                now.map(|data| data.len())
            );
            for (other, kept) in others.iter().zip(&kept) {
                assert!(
                    read_file(card, other) == *kept,
                    "{other}: {writes} writes, {when}"
                );
            }
        }
        check_bitmap(&mut repaired, false);
        if done {
            fsck(&disk, "cut-done");
            break;
        }
    }
}

/// A folder's own records.
fn inside(volume: &Volume, disk: &mut Ram, folder: &str) -> Target {
    match volume.find(disk, folder).unwrap() {
        None => Target {
            first: volume.root,
            contiguous: false,
            clusters: volume.chain_length(disk, volume.root).unwrap(),
            set: None,
        },
        Some(entry) => Target {
            first: entry.first,
            contiguous: entry.contiguous,
            clusters: volume.clusters_of(entry.size).unwrap(),
            set: None,
        },
    }
}

/// Move the records of a file or folder so that they start with the last record of a
/// block and go on in the next one. Computers do that; we never do.
fn straddle(disk: &mut Ram, folder: &str, name: &str) {
    let volume = Volume::mount(disk).unwrap();
    let target = inside(&volume, disk, folder);
    let found = volume.look(disk, &target, name).unwrap().unwrap();
    let records: Vec<Vec<u8>> = found.set.at[..found.set.len]
        .iter()
        .map(|at| disk.read(at.block).unwrap()[at.offset..at.offset + RECORD].to_vec())
        .collect();
    let mut places = Vec::new();
    volume
        .scan(disk, &target, |at, record| {
            places.push((at, record[0]));
            true
        })
        .unwrap();
    let free = |from: usize| {
        places[from..from + records.len()]
            .iter()
            .all(|place| place.1 & 0x80 == 0)
    };
    let to = (15..places.len() - records.len())
        .step_by(16)
        .find(|from| free(*from))
        .expect("room to move to");
    let put = |disk: &mut Ram, at: At, data: &[u8]| {
        let start = at.block as usize * BLOCK + at.offset;
        disk.data[start..start + data.len()].copy_from_slice(data);
    };
    for at in &found.set.at[..found.set.len] {
        put(disk, *at, &[UNUSED]);
    }
    for (at, kind) in &places[..to] {
        if *kind == 0 {
            put(disk, *at, &[UNUSED]);
        }
    }
    for (record, (at, _)) in records.iter().zip(&places[to..]) {
        put(disk, *at, record);
    }
    fsck(disk, "straddle");
}

/// A card with a few files to lose.
fn lived_in(name: &str, files: usize) -> (Ram, Vec<String>) {
    let mut disk = card(name, 8, "4K");
    let mut others = Vec::new();
    for n in 0..files {
        save(&mut disk, "/Shokado", &format!("{n}"), &content(n, 100)).unwrap();
        others.push(format!("/Shokado/{n}"));
    }
    save(&mut disk, "/Kits/A", "kick", &content(8, 5000)).unwrap();
    others.push("/Kits/A/kick".into());
    (disk, others)
}

#[test]
fn cut_while_replacing_and_adding() {
    let (mut disk, others) = lived_in("cut-plain", 3);
    save(&mut disk, "/Shokado", "project", &content(1, 9000)).unwrap();
    cut_everywhere(&disk, "/Shokado", "project", &others);
    cut_everywhere(&disk, "/Shokado", "a new one with a long name", &others);
    cut_everywhere(&disk, "/New/Deeper", "project", &others);
}

/// How many clusters a folder has.
fn clusters(disk: &Ram, folder: &str) -> u32 {
    let mut disk = disk.clone();
    let volume = Volume::mount(&mut disk).unwrap();
    inside(&volume, &mut disk, folder).clusters
}

/// Add files until one more of this name would make the folder longer.
fn fill_up(disk: &mut Ram, folder: &str, name: &str, others: &mut Vec<String>) {
    let before = clusters(disk, folder);
    for n in 100.. {
        let mut after = disk.clone();
        save(&mut after, folder, name, b"x").unwrap();
        if clusters(&after, folder) > before {
            return;
        }
        let file = format!("{n}");
        save(disk, folder, &file, &content(n, 100)).unwrap();
        others.push(format!("{}/{file}", folder.trim_end_matches('/')));
    }
}

/// Saving one more file into the folder makes it longer.
fn assert_will_grow(disk: &Ram, folder: &str, name: &str) {
    let mut after = disk.clone();
    save(&mut after, folder, name, b"x").unwrap();
    assert_eq!(clusters(&after, folder), clusters(disk, folder) + 1);
}

#[test]
fn cut_while_a_folder_grows() {
    // A block holds 5 files of 3 records, so 40 files fill the 8 blocks of a cluster.
    let (disk, others) = lived_in("cut-grow", 40);
    assert_will_grow(&disk, "/Shokado", "one more with a long name");
    cut_everywhere(&disk, "/Shokado", "one more with a long name", &others);
}

#[test]
fn cut_while_the_top_folder_grows() {
    let (mut disk, mut others) = lived_in("cut-root", 0);
    let name = "one more with a long name";
    fill_up(&mut disk, "/", name, &mut others);
    assert_will_grow(&disk, "/", name);
    cut_everywhere(&disk, "/", name, &others);
}

#[test]
fn a_file_over_two_blocks_is_not_replaced() {
    let (mut disk, _) = lived_in("split-file", 3);
    save(&mut disk, "/Shokado", "project", &content(1, 9000)).unwrap();
    straddle(&mut disk, "/Shokado", "project");
    let mut after = disk.clone();
    assert_eq!(
        save(&mut after, "/Shokado", "project", b"new"),
        Err(SPLIT_FILE)
    );
    assert_eq!(after.writes, disk.writes + 2); // marked, and unmarked
    assert_eq!(
        read_file(&mut after, "/Shokado/project"),
        Some(content(1, 9000))
    );
    fsck(&after, "split-file");
    save(&mut after, "/Shokado", "another name", b"new").unwrap();
    fsck(&after, "split-file2");
}

#[test]
fn a_folder_over_two_blocks_does_not_grow() {
    let (mut disk, others) = lived_in("split-folder", 40);
    straddle(&mut disk, "/", "Shokado");
    let mut after = disk.clone();
    let name = "one more with a long name";
    assert_eq!(
        save(&mut after, "/Shokado", name, b"new"),
        Err(SPLIT_FOLDER)
    );
    assert_eq!(
        save(&mut after, "/Shokado/A new folder", "x", b"new"),
        Err(SPLIT_FOLDER)
    );
    assert_eq!(after.writes, disk.writes + 4);
    fsck(&after, "split-folder");
    // What fits without growing is still saved, and survives the power going.
    cut_everywhere(&disk, "/Shokado", "7", &others[..3]);
}

/// Computers store a folder in one piece, without a chain, when they can.
#[test]
fn cut_while_a_folder_in_one_piece_grows() {
    let (mut disk, others) = lived_in("cut-piece", 40);
    let volume = Volume::mount(&mut disk).unwrap();
    let top = inside(&volume, &mut disk, "/");
    let found = volume.look(&mut disk, &top, "Shokado").unwrap().unwrap();
    let (first, size) = (found.entry.first, found.entry.size);
    volume
        .point(&mut disk, &found.set, first, size, true)
        .unwrap();
    volume.set_table(&mut disk, first, 0).unwrap();
    fsck(&disk, "piece");
    let name = "one more with a long name";
    assert_will_grow(&disk, "/Shokado", name);
    cut_everywhere(&disk, "/Shokado", name, &others[37..]);
}

/// Other software may hang records of its own on a file. It is still the same file.
#[test]
fn a_file_with_extra_records_is_replaced_not_doubled() {
    let (mut disk, _) = lived_in("extra", 0);
    save(&mut disk, "/Shokado", "project", b"old").unwrap();
    let volume = Volume::mount(&mut disk).unwrap();
    let folder = inside(&volume, &mut disk, "/Shokado");
    let found = volume.look(&mut disk, &folder, "project").unwrap().unwrap();
    let start = found.set.at[0].block as usize * BLOCK + found.set.at[0].offset;
    let records = &mut disk.data[start..start + 4 * RECORD];
    records[3 * RECORD] = 0xE0; // a vendor's extension
    records[1] += 1;
    let sum = set_sum(records);
    records[2..4].copy_from_slice(&sum.to_le_bytes());

    save(&mut disk, "/Shokado", "project", b"new").unwrap();
    assert_eq!(
        read_file(&mut disk, "/Shokado/project"),
        Some(b"new".to_vec())
    );
    let mut listed = volume
        .open(&volume.find(&mut disk, "/Shokado").unwrap().unwrap())
        .unwrap();
    let mut name = Name::new();
    assert!(volume
        .next(&mut disk, &mut listed, &mut name)
        .unwrap()
        .is_some());
    assert!(volume
        .next(&mut disk, &mut listed, &mut name)
        .unwrap()
        .is_none());
}

#[test]
fn a_table_in_the_wrong_place_is_not_mounted() {
    let good = card("table", 8, "4K");
    let heap = le32(&good.data[..BLOCK], 88);
    for fat in [0, 1, 23, heap - 1, heap, heap + 100, u32::MAX] {
        let mut disk = good.clone();
        disk.data[80..84].copy_from_slice(&fat.to_le_bytes());
        assert_eq!(Volume::mount(&mut disk).err(), Some(DAMAGED), "{fat}");
    }
}

/// Whatever is on a card, saving ends, with an error or not, without a crash and without
/// writing outside the filesystem.
#[test]
fn damaged_cards() {
    let (mut good, _) = lived_in("damaged", 42);
    good.data.resize(good.data.len() + 64 * BLOCK, 0x55);
    let volume = Volume::mount(&mut good).unwrap();
    let mut places: Vec<(usize, usize)> = vec![
        (64, 56), // the sizes and places in the boot block
        (volume.fat as usize * BLOCK, 16 * BLOCK),
        (volume.heap as usize * BLOCK, 24 * BLOCK),
    ];
    for folder in ["/", "/Shokado", "/Kits/A"] {
        let cluster = inside(&volume, &mut good, folder).first;
        let start = volume.block_of(cluster).unwrap() as usize * BLOCK;
        places.push((start, volume.blocks_per_cluster as usize * BLOCK));
    }
    let mut seed = 0x1234_5678_9abc_def0_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let outside = volume.end as usize * BLOCK;
    for round in 0..4000 {
        let mut disk = good.clone();
        disk.left = 5000;
        for _ in 0..1 + random(4) {
            let (start, len) = places[random(places.len())];
            // Mostly near the start, where the used records are.
            let at = start + random(len).min(random(len));
            let value = [0, 1, 2, 0x80, 0x85, 0xC0, 0xC1, 0xFF, random(256) as u8][random(9)];
            let many = [1, 2, 4][random(3)];
            disk.data[at..at + many].fill(value);
        }
        let name = ["project", "7", "a new one with a long name"][random(3)];
        let folder = ["/Shokado", "/", "/New", "/Kits/A"][random(4)];
        let _ = save(&mut disk, folder, name, &content(round, 5000));
        assert!(
            disk.data[outside..] == good.data[outside..],
            "round {round}"
        );
        assert!(disk.left > 0, "round {round}: endless writing");
    }
}

/// The preset browser's walk through folders, on a real filesystem.
#[test]
fn presets_are_browsed() {
    use crate::browse::{Browser, Shelf};
    use crate::ui::{Entry, PresetAsk};

    let mut disk = card("browse", 8, "4K");
    let kit = br#"{"shokado": "drumkit", "version": 1, "pads": []}"#;
    let keys = br#"{"shokado": "multisample", "version": 1, "zones": []}"#;
    for (folder, name, content) in [
        ("/Presets/Kits/Kit 10", "Kit 10.json", &kit[..]),
        ("/Presets/Kits/Kit 2", "Kit 2.json", kit),
        ("/Presets/Kits/Kit 2", "kick.wav", b"sound"),
        ("/Presets/Kits/Old", "notes.json", b"{}"),
        ("/Presets/Keys/Piano", "Piano.json", keys),
        ("/Presets/Kits", "Loose.JSON", keys),
        ("/Presets/Kits", "other.txt", b"text"),
    ] {
        save(&mut disk, folder, name, content).unwrap();
    }
    let volume = Volume::mount(&mut disk).unwrap();
    // Safe: all zeros is an empty one.
    let mut shelf: Box<Shelf> = unsafe { Box::new_zeroed().assume_init() };
    let mut browser = Browser::NEW;
    let mut walk = |browser: &mut Browser, shelf: &mut Shelf, ask| {
        browser.walk(ask, &volume, &mut disk, shelf).unwrap();
        let entries = shelf.entries[..shelf.count].iter();
        let entries: Vec<_> = entries
            .map(|entry| (entry.name.as_str().to_string(), entry.kind))
            .collect();
        let beside = shelf.beside[..shelf.beside_count].iter();
        let beside: Vec<_> = beside.map(|name| name.as_str().to_string()).collect();
        (entries, beside, shelf.here)
    };
    let named = |name: &str, kind| (name.to_string(), kind);

    // It opens in /Presets.
    let (entries, beside, _) = walk(&mut browser, &mut shelf, PresetAsk::Show);
    let folder = |name| named(name, Entry::Folder);
    assert_eq!(entries, [folder("Keys"), folder("Kits")]);
    assert_eq!(beside, ["Presets"]);
    assert!(browser.preset(&shelf).is_none(), "a folder is not a preset");

    // Into the kits: folders first, then presets as people count.
    browser.at = 1;
    let (entries, beside, here) = walk(&mut browser, &mut shelf, PresetAsk::Into(1));
    let wanted = [
        folder("Old"),
        named("Kit 2", Entry::Kit),
        named("Kit 10", Entry::Kit),
        named("Loose", Entry::Multisample),
    ];
    assert_eq!(entries, wanted);
    assert_eq!((beside, here), (vec!["Keys".into(), "Kits".into()], 1));
    for (at, path) in [
        (1, "/Presets/Kits/Kit 2/Kit 2.json"),
        (3, "/Presets/Kits/Loose.json"),
    ] {
        browser.at = at;
        assert_eq!(browser.preset(&shelf).unwrap().as_str(), path);
    }
    // A preset isn't gone into.
    walk(&mut browser, &mut shelf, PresetAsk::Into(1));
    assert_eq!(shelf.count, 4);

    // The folder next to this one, and out again, onto where we came from.
    let (entries, ..) = walk(&mut browser, &mut shelf, PresetAsk::Beside(0));
    assert_eq!(entries, [named("Piano", Entry::Multisample)]);
    walk(&mut browser, &mut shelf, PresetAsk::Up);
    assert_eq!(shelf.entries[browser.at].name.as_str(), "Keys");

    // It doesn't leave its folder.
    let (entries, beside, _) = walk(&mut browser, &mut shelf, PresetAsk::Up);
    assert_eq!(entries, [folder("Keys"), folder("Kits")]);
    assert_eq!(beside, ["Presets"]);
    assert_eq!(browser.folder(), "/Presets");

    // Read one thing at a time, it comes to the same, and until then nothing is chosen.
    browser.at = 1;
    browser
        .start_walk(PresetAsk::Into(1), &volume, &mut disk, &mut shelf)
        .unwrap();
    let mut parts = 1;
    while !browser
        .go_on(&volume, &mut disk, &mut shelf, |_| true)
        .unwrap()
    {
        assert!(browser.reading() && browser.preset(&shelf).is_none());
        parts += 1;
    }
    assert!(parts > 4, "{parts}");
    let names: Vec<_> = shelf.entries[..shelf.count]
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["Old", "Kit 2", "Kit 10", "Loose"]);
    assert_eq!((shelf.beside_count, shelf.here), (2, 1));

    // To a folder next to it: those are known, and are not read again.
    browser
        .start_walk(PresetAsk::Beside(0), &volume, &mut disk, &mut shelf)
        .unwrap();
    assert_eq!((shelf.beside_count, shelf.here), (2, 0));
    // Again before it is read: the knob has turned on.
    browser
        .start_walk(PresetAsk::Beside(1), &volume, &mut disk, &mut shelf)
        .unwrap();
    assert_eq!((shelf.beside_count, shelf.here), (2, 1));
}

/// A card without presets has nothing to browse, and that is no error.
#[test]
fn a_card_without_presets_shows_an_empty_folder() {
    use crate::browse::{Browser, Shelf, FOLDER};
    use crate::ui::PresetAsk;

    let mut disk = card("no-presets", 8, "4K");
    save(&mut disk, "/Kits", "kick.wav", b"sound").unwrap();
    let volume = Volume::mount(&mut disk).unwrap();
    for (path, there) in [
        ("", true),
        ("/kits", true),
        ("/Projects", false),
        ("/Kits/kick.wav", false),
    ] {
        assert_eq!(
            volume.folder_at(&mut disk, path).unwrap().is_some(),
            there,
            "{path}"
        );
    }
    // Safe: all zeros is an empty one.
    let mut shelf: Box<Shelf> = unsafe { Box::new_zeroed().assume_init() };
    let mut browser = Browser::NEW;
    for ask in [PresetAsk::Show, PresetAsk::Up, PresetAsk::Into(0)] {
        browser.walk(ask, &volume, &mut disk, &mut shelf).unwrap();
        assert_eq!((shelf.count, browser.folder()), (0, FOLDER));
    }
}

fn delete(card: &mut Ram, name: &str) -> Result<(), Error> {
    Volume::mount(card)?.delete_project(card, name)
}

#[test]
fn a_project_is_deleted_and_nothing_else() {
    let mut disk = card("delete", 16, "4K");
    let kept = content(1, 9000);
    save(&mut disk, "/Projects", "Kept.shk", &kept).unwrap();
    save(
        &mut disk,
        "/Projects",
        "A rather long name of a project.shk",
        &content(2, 20_000),
    )
    .unwrap();
    save(&mut disk, "/Projects", "Empty.shk", &[]).unwrap();
    save(&mut disk, "/Shokado", "Kept.shk", &kept).unwrap();
    for name in ["a rather long name of a project.SHK", "Empty.shk"] {
        delete(&mut disk, name).unwrap();
        assert_eq!(read_file(&mut disk, &format!("/Projects/{name}")), None);
        fsck(&disk, "delete");
        assert_eq!(delete(&mut disk, name), Err(NOT_THERE));
    }
    assert_eq!(
        read_file(&mut disk, "/Projects/Kept.shk"),
        Some(kept.clone())
    );
    assert_eq!(read_file(&mut disk, "/Shokado/Kept.shk"), Some(kept));
    // Its room is used again.
    let new = content(3, 20_000);
    save(&mut disk, "/Projects", "New.shk", &new).unwrap();
    assert_eq!(read_file(&mut disk, "/Projects/New.shk"), Some(new));
    fsck(&disk, "delete2");
}

#[test]
fn only_a_project_can_be_deleted() {
    let mut disk = card("delete-not", 16, "4K");
    assert_eq!(
        delete(&mut disk, "Kit.shk"),
        Err(NOT_THERE),
        "no folder yet"
    );
    save(&mut disk, "/", "Kit.shk", &content(1, 100)).unwrap();
    save(&mut disk, "/Projects/Kit.shk", "inside", &content(2, 100)).unwrap();
    let before = disk.data.clone();
    assert!(delete(&mut disk, "Kit.shk").is_err(), "a folder");
    assert!(delete(&mut disk, "../Kit.shk").is_err(), "not a name");
    assert_eq!(delete(&mut disk, "inside"), Err(NOT_THERE));
    assert_eq!(disk.data, before);
}

#[test]
fn power_going_while_deleting_keeps_the_others() {
    let mut start = card("delete-cut", 16, "4K");
    let gone = content(1, 30_000);
    let kept = content(2, 9000);
    save(&mut start, "/Projects", "Gone.shk", &gone).unwrap();
    save(&mut start, "/Projects", "Kept.shk", &kept).unwrap();
    for cut in 0.. {
        let mut disk = start.clone();
        disk.left = cut;
        let done = delete(&mut disk, "Gone.shk").is_ok();
        disk.left = usize::MAX;
        let there = read_file(&mut disk, "/Projects/Gone.shk");
        assert!(there.is_none() || there == Some(gone.clone()), "cut {cut}");
        assert_eq!(
            read_file(&mut disk, "/Projects/Kept.shk"),
            Some(kept.clone())
        );
        // At worst space is lost, and a computer can put the card right.
        check_bitmap(&mut repair(&disk, "delete-cut"), false);
        if done {
            fsck(&disk, "delete-cut");
            return;
        }
    }
}

/// A card that counts what is read from it.
struct Counted<'a>(&'a Ram, usize, u32);

impl Disk for Counted<'_> {
    fn read(&mut self, block: u32) -> Result<&Block, Error> {
        // As the card's reader does, which keeps the last block.
        self.1 += usize::from(block != self.2);
        self.2 = block;
        let at = block as usize * BLOCK;
        let data = self.0.data.get(at..at + BLOCK).ok_or("no such block")?;
        Ok(data.try_into().unwrap())
    }
}

#[test]
fn files_of_a_long_folder_are_found_from_the_last_one_on() {
    let mut card = card("long", 16, "4K");
    let names: Vec<String> = (0..200).map(|n| format!("Sample {n:03}.wav")).collect();
    for name in &names {
        save(&mut card, "/Kits", name, b"x").unwrap();
    }
    let volume = Volume::mount(&mut card).unwrap();
    let find = |disk: &mut Counted, name: &str| {
        let found = volume.find(disk, &format!("/Kits/{name}"));
        found.map(|entry| entry.map(|entry| entry.size))
    };
    let mut disk = Counted(&card, 0, u32::MAX);
    for name in &names {
        assert_eq!(find(&mut disk, name), Ok(Some(1)));
    }
    let in_order = disk.1;
    assert!(in_order < 5 * names.len(), "{in_order} blocks read");
    // One left out now and then costs next to nothing.
    let mut disk = Counted(&card, 0, u32::MAX);
    for name in names.iter().step_by(2) {
        assert_eq!(find(&mut disk, name), Ok(Some(1)));
    }
    assert!(disk.1 < 5 * names.len(), "{} blocks read", disk.1);
    // Backwards is no worse than without knowing where the last one was.
    let mut plain = Counted(&card, 0, u32::MAX);
    for name in names.iter().rev() {
        let volume = Volume::mount(&mut card.clone()).unwrap();
        volume.find(&mut plain, &format!("/Kits/{name}")).unwrap();
    }
    let mut disk = Counted(&card, 0, u32::MAX);
    for name in names.iter().rev() {
        assert_eq!(find(&mut disk, name), Ok(Some(1)));
    }
    assert!(
        disk.1 < plain.1 * 6 / 5,
        "{} blocks, {} before",
        disk.1,
        plain.1
    );
    // Any other order, and what isn't there, is found or missed all the same.
    for name in names.iter().rev().step_by(7) {
        assert_eq!(find(&mut disk, name), Ok(Some(1)));
    }
    assert_eq!(find(&mut disk, "no.wav"), Err(NOT_FOUND));
    assert_eq!(find(&mut disk, &names[100]), Ok(Some(1)));
}

/// A disk that writes a run in one go, and notes what it was asked for.
struct Runs {
    disk: Ram,
    /// The first block and how many, of every write.
    asked: Vec<(u32, usize)>,
}

impl Disk for Runs {
    fn read(&mut self, block: u32) -> Result<&Block, Error> {
        self.disk.read(block)
    }
}

impl DiskWrite for Runs {
    fn write(&mut self, block: u32, data: &Block) -> Result<(), Error> {
        self.asked.push((block, 1));
        self.disk.write(block, data)
    }

    fn write_many(&mut self, block: u32, data: &[u8]) -> Result<(), Error> {
        assert!(!data.is_empty() && data.len().is_multiple_of(BLOCK));
        self.asked.push((block, data.len() / BLOCK));
        let at = block as usize * BLOCK;
        self.disk.data[at..at + data.len()].copy_from_slice(data);
        Ok(())
    }
}

/// Every block asked for, in order.
fn blocks_of(asked: &[(u32, usize)]) -> Vec<u32> {
    asked
        .iter()
        .flat_map(|&(block, count)| (block..).take(count))
        .collect()
}

/// A disk that notes the order of single writes.
struct Singles(Runs);

impl Disk for Singles {
    fn read(&mut self, block: u32) -> Result<&Block, Error> {
        self.0.read(block)
    }
}

impl DiskWrite for Singles {
    fn write(&mut self, block: u32, data: &Block) -> Result<(), Error> {
        self.0.write(block, data)
    }
}

#[test]
fn writing_runs_makes_the_same_card_in_the_same_order() {
    for cluster in ["512", "4K"] {
        let mut start = card("runs", 16, cluster);
        // Holes of one cluster and longer ones, so that a file goes around things.
        for n in 0..12 {
            let len = if n % 3 == 0 { 100 } else { 20_000 };
            save(&mut start, "/Shokado", &format!("{n}"), &content(n, len)).unwrap();
        }
        for n in [0, 1, 3, 6, 7, 9] {
            save(&mut start, "/Shokado", &format!("{n}"), &[]).unwrap();
        }
        let new = || Runs {
            disk: start.clone(),
            asked: Vec::new(),
        };
        let (mut runs, mut singles) = (new(), Singles(new()));
        let volume = Volume::mount(&mut start.clone()).unwrap();
        for (n, len) in [1, 511, 512, 513, 4096, 70_000, 0, 150_001]
            .into_iter()
            .enumerate()
        {
            let (name, data) = (format!("new {}", n % 3), content(n, len));
            volume.save(&mut runs, "/Shokado", &name, &data).unwrap();
            volume.save(&mut singles, "/Shokado", &name, &data).unwrap();
            assert!(runs.disk.data == singles.0.disk.data, "{cluster}, {len}");
            let path = format!("/Shokado/{name}");
            assert_eq!(read_file(&mut runs.disk, &path), Some(data));
            fsck(&runs.disk, "runs");
        }
        assert_eq!(blocks_of(&runs.asked), blocks_of(&singles.0.asked));
        let longest = runs.asked.iter().map(|&(_, count)| count).max().unwrap();
        assert!(longest > volume.blocks_per_cluster as usize, "{longest}");
    }
}

#[test]
fn a_run_stays_inside_the_filesystem() {
    let mut disk = card("inside", 8, "4K");
    let volume = Volume::mount(&mut disk).unwrap();
    let two = [0; 2 * BLOCK];
    for block in [volume.end - 1, volume.end, u32::MAX] {
        assert!(volume.put_many(&mut disk, block, &two).is_err(), "{block}");
    }
    let later = Volume {
        start: 8,
        ..volume.clone()
    };
    assert!(later.put_many(&mut disk, 7, &two).is_err());
    assert_eq!(disk.writes, 0);
    assert!(write_one_by_one(&mut disk, 100, &two[..600]).is_err());
    assert_eq!(disk.writes, 0);
    volume.put_many(&mut disk, volume.end - 2, &two).unwrap();
}

/// Looking a byte at a time finds what looking at each cluster does, also when the list of
/// clusters is longer than a cluster, and at the end of it.
#[test]
fn free_clusters_are_found() {
    for (megabytes, cluster) in [(16, "512"), (16, "4K"), (33, "32K")] {
        let mut disk = card("free", megabytes, cluster);
        let volume = Volume::mount(&mut disk).unwrap();
        let bitmap = volume.bitmap(&mut disk).unwrap();
        let end = volume.clusters + 2;
        // Long runs in use, with holes of all sizes, and the last one free or not.
        for last in [false, true] {
            for n in 2..end {
                let used = !(n * n % 977 == 5 || (300..330).contains(&n) || n % 4099 < 2);
                let used = if n + 1 == end { last } else { used };
                volume.set_used(&mut disk, &bitmap, n, used).unwrap();
            }
            let wanted: Vec<u32> = (2..end)
                .filter(|n| !used_bit(&volume, &mut disk, &bitmap, *n))
                .collect();
            let (mut found, mut from) = (Vec::new(), 2);
            while let Some(free) = volume.next_free(&mut disk, &bitmap, from).unwrap() {
                found.push(free);
                from = free + 1;
            }
            assert_eq!(found, wanted, "{cluster}");
            let count = wanted.len() as u32;
            let blocks = count * volume.blocks_per_cluster;
            assert_eq!(volume.free_blocks(&mut disk), Ok(blocks), "{cluster}");
            assert_eq!(volume.has_free(&mut disk, &bitmap, count), Ok(true));
            assert_eq!(volume.has_free(&mut disk, &bitmap, count + 1), Ok(false));
        }
    }
}

/// A card with a folder of samples, their names, and an order that a preset might list them
/// in, which isn't the folder's.
fn jumbled(name: &str, files: usize) -> (Ram, Vec<String>) {
    let mut card = card(name, 16, "4K");
    let names: Vec<String> = (0..files)
        .map(|n| format!("Northern Trumpet {n:03} long name.wav"))
        .collect();
    for name in &names {
        save(&mut card, "/Samples", name, b"x").unwrap();
    }
    let order = (0..files).map(|n| names[n * 97 % files].clone()).collect();
    (card, order)
}

#[test]
fn an_index_reads_a_folder_once_and_finds_as_without_it() {
    let (mut card, order) = jumbled("index", 222);
    let volume = Volume::mount(&mut card).unwrap();
    let mut index: Box<Index> = unsafe { Box::new_zeroed().assume_init() };
    index.forget();
    let mut plain = Counted(&card, 0, u32::MAX);
    for name in &order {
        let path = format!("/Samples/{name}");
        volume.find(&mut plain, &path).unwrap();
    }
    let mut disk = Counted(&card, 0, u32::MAX);
    for name in &order {
        let path = format!("/samples/{}", name.to_uppercase());
        let found = index.find(&volume, &mut disk, &path).unwrap().unwrap();
        let there = volume.find(&mut card.clone(), &format!("/Samples/{name}"));
        assert_eq!(found.first, there.unwrap().unwrap().first);
    }
    std::println!("{} blocks read without an index, {} with", plain.1, disk.1);
    assert!(disk.1 * 10 < plain.1, "{} against {}", disk.1, plain.1);
    // What isn't there is said to be missing, as is a missing folder.
    for path in ["/Samples/Kick.wav", "/Nowhere/Kick.wav"] {
        let indexed = index
            .find(&volume, &mut disk, path)
            .map(|found| found.is_some());
        let without = volume.find(&mut disk, path).map(|found| found.is_some());
        assert_eq!(indexed, without, "{path}");
    }
}
