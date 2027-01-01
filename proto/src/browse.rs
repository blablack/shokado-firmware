//! The card's folders as the browser shows them: the presets, all of them in `/Presets`, or
//! the single samples, which are anywhere else (#55). A preset is a preset file
//! (docs/shokado/formats.md), or a folder with one of the folder's own name in it.

use core::cmp::Ordering;

use crate::exfat::{Disk, Entry as File, Error, Folder, Name, Volume, NOT_FOUND};
use crate::project::{SamplePath, DRUMS, GRANULAR, SAMPLER, SAMPLE_PATH, WAVETABLE};
use crate::ui::{first_shown, Entry, Listing, PresetAsk, Ui, BESIDE, ENTRIES, SHOWN};
use crate::{kit, preset};

/// Where all presets are. The browser never leaves it, and nothing reads or writes a preset
/// anywhere else (#104).
pub const FOLDER: &str = "/Presets";
const ENDING: &str = ".json";
/// Folders at the top of the card that hold no samples of the user's (#104).
const NOT_SAMPLES: [&str; 3] = ["Presets", "Projects", "Shokado"];

/// One thing in the open folder.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    /// A folder's name, or a preset's without the ending of its file.
    pub name: SamplePath,
    pub kind: Entry,
    /// A preset whose file is in a folder of the same name.
    in_folder: bool,
}

/// The open folder as it was last read, with the folders next to it. Too big for a stack.
/// All zeros is an empty one.
pub struct Shelf {
    pub entries: [Item; ENTRIES],
    pub count: usize,
    pub beside: [SamplePath; BESIDE],
    pub beside_count: usize,
    /// Which of those beside is the open one.
    pub here: usize,
    /// There is more in the folder than is kept.
    pub more: bool,
    /// The folder that we came up out of, to be highlighted.
    from: SamplePath,
    /// Where the browser is going, while that is put together.
    next: SamplePath,
    name: Name,
    within: Name,
}

/// A folder that is being read into a [`Shelf`], a part at a time.
#[derive(Debug, Clone, Copy)]
struct Reading {
    /// Where we are: in the parent for the folders next to it, then in the folder.
    at: Folder,
    beside: bool,
}

/// Where in the card's folders the browser is.
#[derive(Debug, Clone, Copy)]
pub struct Browser {
    /// Like "/Presets/Mine".
    folder: SamplePath,
    /// The highlighted entry.
    pub at: usize,
    opened: bool,
    /// What isn't read yet of the open folder.
    reading: Option<Reading>,
    /// It goes through the samples, not the presets.
    samples: bool,
    /// Where it was among the others.
    other: (SamplePath, usize, bool),
}

impl Browser {
    pub const NEW: Self = Self {
        folder: SamplePath::EMPTY,
        at: 0,
        opened: false,
        reading: None,
        samples: false,
        other: (SamplePath::EMPTY, 0, false),
    };

    /// Go through the samples or through the presets, from where it last was there.
    pub fn turn_to(&mut self, samples: bool) {
        if self.samples != samples {
            (self.samples, self.reading) = (samples, None);
            let was = (self.folder, self.at, self.opened);
            (self.folder, self.at, self.opened) = self.other;
            self.other = was;
        }
    }

    pub fn samples(&self) -> bool {
        self.samples
    }

    /// The folder that it doesn't leave. The samples start at the card's root.
    fn top(&self) -> &'static str {
        if self.samples {
            ""
        } else {
            FOLDER
        }
    }

    /// Do what moves about ask for, and read all of what is then open.
    pub fn walk(
        &mut self,
        ask: PresetAsk,
        volume: &Volume,
        disk: &mut impl Disk,
        shelf: &mut Shelf,
    ) -> Result<(), Error> {
        self.start_walk(ask, volume, disk, shelf)?;
        self.go_on(volume, disk, shelf, |_| false)?;
        Ok(())
    }

    /// The folder isn't all read yet: `go_on` reads on.
    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Give up what is being read.
    pub fn stop_reading(&mut self) {
        self.reading = None;
    }

    /// Do what moves about ask for, and begin to read what is then open. It can be asked
    /// for again before that is done.
    pub fn start_walk(
        &mut self,
        ask: PresetAsk,
        volume: &Volume,
        disk: &mut impl Disk,
        shelf: &mut Shelf,
    ) -> Result<(), Error> {
        shelf.from.set(&[]);
        match ask {
            PresetAsk::Show if !self.opened => {
                let top = self.top();
                self.folder.set(&[top]);
                self.opened = true;
            }
            PresetAsk::Show => {}
            PresetAsk::Up if self.folder.as_str().eq_ignore_ascii_case(self.top()) => return Ok(()),
            PresetAsk::Up => {
                let (parent, name) = split(self.folder.as_str());
                shelf.from.set(&[name]);
                shelf.next.set(&[parent]);
                self.folder = shelf.next;
                self.at = 0;
            }
            PresetAsk::Into(n) => {
                let entry = shelf.entries[..shelf.count].get(n);
                let Some(entry) = entry.filter(|entry| entry.kind == Entry::Folder) else {
                    return Ok(());
                };
                let parts = [self.folder.as_str(), "/", entry.name.as_str()];
                if !shelf.next.set(&parts) {
                    return Err("that path is too long");
                }
                self.folder = shelf.next;
                self.at = 0;
            }
            PresetAsk::Beside(n) => {
                let (parent, name) = split(self.folder.as_str());
                let next = shelf.beside[..shelf.beside_count].get(n);
                let Some(next) = next.filter(|next| !name.is_empty() && next.as_str() != name)
                else {
                    return Ok(());
                };
                if !shelf.next.set(&[parent, "/", next.as_str()]) {
                    return Err("that path is too long");
                }
                self.folder = shelf.next;
                self.at = 0;
            }
            _ => return Ok(()),
        }
        // The folders next to the new one are the same, so they aren't read again.
        let keep = matches!(ask, PresetAsk::Beside(_));
        self.reading = None;
        let mut begun = shelf.begin(volume, disk, self.folder.as_str(), self.samples, keep);
        if matches!(begun, Err(NOT_FOUND)) {
            // Another card, or the folder is gone.
            let top = self.top();
            self.folder.set(&[top]);
            self.at = 0;
            begun = shelf.begin(volume, disk, self.top(), self.samples, false);
        }
        match begun {
            Ok(reading) => {
                self.reading = Some(reading);
                Ok(())
            }
            // No presets on this card yet. Saving one makes the folder.
            Err(NOT_FOUND) => {
                self.at = 0;
                Ok(())
            }
            Err(why) => Err(why),
        }
    }

    /// Read on until `enough` says to stop, which it is asked after each thing in the
    /// folder. True when all of it is read.
    pub fn go_on<D: Disk>(
        &mut self,
        volume: &Volume,
        disk: &mut D,
        shelf: &mut Shelf,
        enough: impl FnMut(&mut D) -> bool,
    ) -> Result<bool, Error> {
        let Some(mut reading) = self.reading.take() else {
            return Ok(true);
        };
        let path = self.folder;
        if !shelf.step(
            volume,
            disk,
            path.as_str(),
            self.samples,
            &mut reading,
            enough,
        )? {
            self.reading = Some(reading);
            return Ok(false);
        }
        let from = &shelf.from;
        if !from.as_str().is_empty() {
            let came = |entry: &Item| entry.name.as_str() == from.as_str();
            self.at = shelf.entries[..shelf.count]
                .iter()
                .position(came)
                .unwrap_or(0);
        }
        self.at = self.at.min(shelf.count.saturating_sub(1));
        Ok(true)
    }

    /// The open folder, like "/Presets/Mine".
    pub fn folder(&self) -> &str {
        self.folder.as_str()
    }

    /// The file of the highlighted entry, if that is a preset or a sample.
    pub fn preset(&self, shelf: &Shelf) -> Option<SamplePath> {
        if self.reading() {
            return None;
        }
        let entry = shelf.entries[..shelf.count].get(self.at)?;
        if entry.kind == Entry::Folder {
            return None;
        }
        let (folder, name) = (self.folder.as_str(), entry.name.as_str());
        if entry.kind == Entry::Sample {
            join(&[folder, "/", name])
        } else if entry.in_folder {
            join(&[folder, "/", name, "/", name, ENDING])
        } else {
            join(&[folder, "/", name, ENDING])
        }
    }

    /// Are all the folders next to the open one known?
    fn siblings_known(&self) -> bool {
        !matches!(self.reading, Some(Reading { beside: true, .. }))
    }

    /// Give the screens what was read. `tries`: the pads play the highlighted entry.
    pub fn show(&self, shelf: &Shelf, tries: bool, ui: &mut Ui) {
        let path = self.folder.as_str().trim_start_matches('/');
        // Filled where they are: `from_fn` builds a second copy, which the stack has no
        // room for.
        let mut beside = [""; BESIDE];
        for (to, from) in beside.iter_mut().zip(&shelf.beside) {
            *to = from.as_str();
        }
        let path = if path.is_empty() { "Card" } else { path };
        // Nothing of a folder is shown until it is read and sorted: what was there stays.
        if self.reading() {
            let beside = &beside[..shelf.beside_count];
            let known = self.siblings_known().then_some((beside, shelf.here));
            ui.set_reading(path, known);
            return;
        }
        let mut entries = [("", Entry::Folder); SHOWN];
        let count = shelf.count;
        let first = first_shown(self.at, count);
        for (to, from) in entries.iter_mut().zip(&shelf.entries[first..count]) {
            *to = (from.name.as_str(), from.kind);
        }
        ui.set_presets(&Listing {
            path,
            beside: &beside[..shelf.beside_count],
            here: shelf.here,
            entries: &entries[..(count - first).min(SHOWN)],
            first,
            count,
            at: self.at,
            tries,
        });
    }
}

impl Shelf {
    /// Begin to read the folder at `path`, and the folders next to it.
    fn begin(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        path: &str,
        samples: bool,
        keep_beside: bool,
    ) -> Result<Reading, Error> {
        (self.count, self.more) = (0, false);
        let (parent, open) = split(path);
        if keep_beside {
            self.open_is(open);
            let at = volume.folder_at(disk, path)?.ok_or(NOT_FOUND)?;
            return Ok(Reading { at, beside: false });
        }
        (self.beside_count, self.here) = (0, 0);
        let mut at = volume.folder_at(disk, path)?.ok_or(NOT_FOUND)?;
        let beside = !is_top(path, samples);
        if beside {
            at = volume.folder_at(disk, parent)?.ok_or(NOT_FOUND)?;
        } else {
            let open = if samples { "Card" } else { open };
            self.beside[0].set(&[open]);
            self.beside_count = 1;
        }
        Ok(Reading { at, beside })
    }

    /// Read on: its presets, or its samples. True when all of it is read.
    fn step<D: Disk>(
        &mut self,
        volume: &Volume,
        disk: &mut D,
        path: &str,
        samples: bool,
        reading: &mut Reading,
        mut enough: impl FnMut(&mut D) -> bool,
    ) -> Result<bool, Error> {
        let (parent, open) = split(path);
        while reading.beside {
            let Some(file) = volume.next(disk, &mut reading.at, &mut self.name)? else {
                self.sort_beside(open);
                reading.at = volume.folder_at(disk, path)?.ok_or(NOT_FOUND)?;
                reading.beside = false;
                break;
            };
            self.add_beside(volume, disk, &file, parent, samples)?;
            if enough(disk) {
                return Ok(false);
            }
        }
        while let Some(file) = volume.next(disk, &mut reading.at, &mut self.name)? {
            if !self.add_entry(volume, disk, &file, path, samples)? {
                break;
            }
            if enough(disk) {
                return Ok(false);
            }
        }
        crate::sort::by(&mut self.entries[..self.count], |left, right| {
            before(left, right) == Ordering::Less
        });
        Ok(true)
    }

    /// What was just found in the folder, if it belongs to the list. False when that is
    /// full.
    fn add_entry(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        file: &File,
        path: &str,
        samples: bool,
    ) -> Result<bool, Error> {
        let name = self.name.as_str();
        if hidden(name) || (samples && path.is_empty() && kept_apart(name)) {
            return Ok(true);
        }
        let found = if samples {
            let kind = match (file.folder, kit::is_sound(name)) {
                (true, _) => Some(Entry::Folder),
                (false, true) => Some(Entry::Sample),
                (false, false) => None,
            };
            kind.and_then(|kind| join(&[name]).map(|name| (name, kind, false)))
        } else if file.folder {
            match kind_inside(volume, disk, file, name, &mut self.within)? {
                Some(kind) => join(&[name]).map(|name| (name, kind, true)),
                None => join(&[name]).map(|name| (name, Entry::Folder, false)),
            }
        } else {
            match stem(name) {
                Some(stem) => kind_of(volume, disk, file)?
                    .and_then(|kind| join(&[stem]).map(|name| (name, kind, false))),
                None => None,
            }
        };
        let Some((name, kind, in_folder)) = found else {
            return Ok(true);
        };
        let Some(entry) = self.entries.get_mut(self.count) else {
            self.more = true;
            return Ok(false);
        };
        *entry = Item {
            name,
            kind,
            in_folder,
        };
        self.count += 1;
        Ok(true)
    }

    /// One thing in `parent`: it is kept if it is a folder, and not a preset.
    fn add_beside(
        &mut self,
        volume: &Volume,
        disk: &mut impl Disk,
        file: &File,
        parent: &str,
        samples: bool,
    ) -> Result<(), Error> {
        let name = self.name.as_str();
        let apart = samples && parent.is_empty() && kept_apart(name);
        if !file.folder || hidden(name) || apart {
            return Ok(());
        }
        if !samples && kind_inside(volume, disk, file, name, &mut self.within)?.is_some() {
            return Ok(());
        }
        let Some(place) = self.beside.get_mut(self.beside_count) else {
            return Ok(());
        };
        if place.set(&[name]) {
            self.beside_count += 1;
        }
        Ok(())
    }

    fn sort_beside(&mut self, open: &str) {
        crate::sort::by(&mut self.beside[..self.beside_count], |left, right| {
            kit::order(left.as_str(), right.as_str()) == Ordering::Less
        });
        self.open_is(open);
    }

    /// Which of the folders next to each other is the open one.
    fn open_is(&mut self, open: &str) {
        let here = self.beside[..self.beside_count]
            .iter()
            .position(|name| name.as_str().eq_ignore_ascii_case(open));
        self.here = here.unwrap_or(0);
    }
}

fn is_top(path: &str, samples: bool) -> bool {
    path.eq_ignore_ascii_case(if samples { "" } else { FOLDER })
}

fn kept_apart(name: &str) -> bool {
    NOT_SAMPLES
        .iter()
        .any(|apart| name.eq_ignore_ascii_case(apart))
}

/// Whether a preset may be read or written there.
pub fn holds(path: &str) -> bool {
    path.split_at_checked(FOLDER.len())
        .is_some_and(|(folder, rest)| is_top(folder, false) && rest.starts_with('/'))
}

/// Folders first, then by name as people count.
fn before(left: &Item, right: &Item) -> Ordering {
    let preset = |item: &Item| item.kind != Entry::Folder;
    preset(left)
        .cmp(&preset(right))
        .then_with(|| kit::order(left.name.as_str(), right.name.as_str()))
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case("System Volume Information")
}

/// The name of a preset file without its ending.
fn stem(name: &str) -> Option<&str> {
    let at = name.len().checked_sub(ENDING.len())?;
    let ending = name.get(at..)?;
    ending.eq_ignore_ascii_case(ENDING).then(|| &name[..at])
}

/// The folder of a path and the name in it. The top folder has neither.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", ""))
}

fn join(parts: &[&str]) -> Option<SamplePath> {
    let mut bytes = [0; SAMPLE_PATH];
    let mut len = 0;
    for part in parts {
        bytes
            .get_mut(len..len + part.len())?
            .copy_from_slice(part.as_bytes());
        len += part.len();
    }
    SamplePath::new(core::str::from_utf8(&bytes[..len]).ok()?)
}

/// What a preset file makes, from its start. None for other files.
fn kind_of(volume: &Volume, disk: &mut impl Disk, file: &File) -> Result<Option<Entry>, Error> {
    let mut pieces = volume.pieces(file)?;
    let Some((block, _)) = volume.piece(disk, &mut pieces, 1)? else {
        return Ok(None);
    };
    let start = disk.read(block)?;
    let len = start.len().min(file.size as usize);
    Ok(preset::sniff(&start[..len]).map(|kind| match kind {
        DRUMS => Entry::Kit,
        SAMPLER => Entry::Sampler,
        GRANULAR => Entry::Granular,
        WAVETABLE => Entry::Wavetable,
        _ => Entry::Multisample,
    }))
}

/// The kind of the preset that a folder is, if it has a preset file of its own name.
fn kind_inside(
    volume: &Volume,
    disk: &mut impl Disk,
    folder: &File,
    name: &str,
    found: &mut Name,
) -> Result<Option<Entry>, Error> {
    let mut inside = volume.open(folder)?;
    while let Some(file) = volume.next(disk, &mut inside, found)? {
        let own = stem(found.as_str()).is_some_and(|stem| stem.eq_ignore_ascii_case(name));
        if own && !file.folder {
            return kind_of(volume, disk, &file);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_only_in_their_folder() {
        for path in ["/Presets/Kit.json", "/presets/Mine/Soft/Soft.json"] {
            assert!(holds(path), "{path}");
        }
        for path in [
            "/Patches/Kit.json",
            "/Presets",
            "/Presets.json",
            "/Presets 2/Kit.json",
            "/Kits/Presets/Kit.json",
            "",
            "/Prés",
        ] {
            assert!(!holds(path), "{path}");
        }
    }
}
