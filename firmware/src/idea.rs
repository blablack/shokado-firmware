//! A random idea (#88): the presets on the card are looked through, four are loaded, and
//! `proto/src/idea.rs` makes up the music. A part of groove.rs.

use core::fmt::Write;

use shokado_proto::exfat::Entry;
use shokado_proto::idea::{self, Picks, Record, MOST_BYTES, PARTS};
use shokado_proto::wavetable::Dice;
use shokado_proto::{browse, preset};

use super::*;

/// The idea as it is and the one before, which only mean something once
/// [`Ui::from_idea`](shokado_proto::ui::Ui::from_idea) says so. Too big for the stack.
struct Ideas {
    now: Record,
    before: Record,
    back: bool,
}

/// Behind the tables of engines.rs.
const IDEAS: u32 = 0xC498_0000;
const _: () = assert!(size_of::<Ideas>() <= 0x1_0000);

/// Safe to call for one user at a time: only this file uses that memory.
fn ideas() -> &'static mut Ideas {
    // Safe: the memory runs, and a record is read only after it was written.
    unsafe { &mut *(IDEAS as *mut Ideas) }
}

impl Session {
    /// A new project with a few tracks made up. `keep`: the parts of the idea before that
    /// stay, as bits.
    pub(super) fn random_idea(
        &mut self,
        keep: u8,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.screens.say("Making something up...");
        self.draw_all();
        // When it is pressed is as good as chance.
        let mut dice = Dice::new(cortex_m::peripheral::DWT::cycle_count() ^ time.now());
        // All of them are looked at before the old project goes.
        let picks = choose(time, &mut dice)?;
        let again = self.screens.from_idea();
        let keep = if again { keep } else { 0 };
        let ideas = ideas();
        if again {
            ideas.before = ideas.now;
        }
        ideas.back = again;
        let next = &mut ideas.now;
        if keep == 0 {
            next.seed = dice.roll(0, u32::MAX - 1);
        }
        let mut write = [false; PARTS];
        for (part, write) in write.iter_mut().enumerate() {
            if keep & 1 << part != 0 {
                continue;
            }
            next.parts[part] = dice.roll(0, u32::MAX - 1);
            next.paths[part] = SamplePath::EMPTY;
            if picks.found(part) {
                next.paths[part] = picks.chosen[part];
                *write = true;
            }
        }
        self.build_idea(write, keep == 0, time, say)
    }

    /// The idea before the last one, and the last one again when asked once more.
    pub(super) fn last_idea(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let ideas = ideas();
        if !self.screens.from_idea() || !ideas.back {
            return Err("there is no idea to go back to");
        }
        self.screens.say("Going back...");
        self.draw_all();
        core::mem::swap(&mut ideas.now, &mut ideas.before);
        // Of another tempo and key it is all of it, else only what differs.
        let fresh = ideas.now.seed != ideas.before.seed;
        let mut write = [false; PARTS];
        for (part, write) in write.iter_mut().enumerate() {
            let differs = ideas.now.parts[part] != ideas.before.parts[part];
            *write = (fresh || differs) && !ideas.now.paths[part].as_str().is_empty();
        }
        self.build_idea(write, fresh, time, say)
    }

    /// Load the presets of these parts and write their music.
    fn build_idea(
        &mut self,
        mut write: [bool; PARTS],
        fresh: bool,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        if fresh {
            self.forget_sounds();
            self.project.clear();
        }
        let ideas = ideas();
        for (part, write) in write.iter_mut().enumerate() {
            if !*write {
                continue;
            }
            let path = &ideas.now.paths[part];
            if let Err(why) = self.load_preset(time, part, path.as_str(), say) {
                let _ = write!(say, "# groove {}: {why}\r\n", path.as_str());
                *write = false;
            }
        }
        self.rest_screen();
        idea::compose(self.project, &ideas.now, write, fresh);
        self.opened("");
        self.screens.idea_made(ideas.back);
        // It is in no file, so it counts as unsaved work.
        (self.changes.idea, self.changes.changed) = (true, true);
        // Said now: the first full look at the project takes a while.
        self.changes.untouched = true;
        self.screens.say("A new idea: press Play");
        let _ = write!(say, "# groove ok: an idea\r\n");
        Ok(())
    }
}

/// Look through the folders of presets, and choose one for each part.
#[inline(never)]
fn choose(time: &mut Millis, dice: &mut Dice) -> Result<Picks, &'static str> {
    let (card, volume) = files::open_card(time)?;
    let mut picks = Picks::NONE;
    // Folders that are still to be looked into. Too big for the stack, so they are where
    // the names of a folder's files go when one is loaded, which isn't happening now.
    // Safe: the memory runs, and only one user of that part at a time.
    let Scratch {
        found: waiting,
        name,
        ..
    } = unsafe {
        core::ptr::write_bytes(SCRATCH as *mut u8, 0, size_of::<Scratch>());
        &mut *(SCRATCH as *mut Scratch)
    };
    waiting[0] = SamplePath::new(browse::FOLDER).ok_or("no folder")?;
    let mut count = 1;
    while count > 0 {
        count -= 1;
        let path = waiting[count];
        let mut disk = CardDisk::new(&card, time);
        let Some(mut folder) = volume.folder_at(&mut disk, path.as_str())? else {
            continue;
        };
        loop {
            let mut disk = CardDisk::new(&card, time);
            let Some(entry) = volume.next(&mut disk, &mut folder, name)? else {
                break;
            };
            // Not into a short text: paths can be long.
            let mut inner = SamplePath::EMPTY;
            if !inner.set(&[path.as_str(), "/", name.as_str()]) {
                continue;
            }
            if entry.folder {
                if let Some(free) = waiting.get_mut(count) {
                    (*free, count) = (inner, count + 1);
                }
            } else if let Some(kind) = kind_of(time, &card, &volume, &entry, name.as_str())? {
                picks.offer(dice, inner, kind);
            }
            watchdog::feed();
        }
    }
    if (0..PARTS).any(|part| picks.found(part)) {
        Ok(picks)
    } else {
        Err("There are no presets to make an idea with")
    }
}

/// The kind of track that a file makes, if it is a preset that loads quickly.
fn kind_of(
    time: &mut Millis,
    card: &Card,
    volume: &Volume,
    entry: &Entry,
    name: &str,
) -> Result<Option<u8>, &'static str> {
    let ends = name.len().checked_sub(5).and_then(|at| name.get(at..));
    let preset = ends.is_some_and(|ending| ending.eq_ignore_ascii_case(".json"));
    // Macs leave files of their own next to the real ones.
    if !preset || name.starts_with('.') || entry.size == 0 || entry.size > MOST_BYTES {
        return Ok(None);
    }
    let file = files::read_file(time, card, volume, entry)?;
    Ok(preset::sniff(file))
}
