//! The sampler, the granular and the wavetable instrument on the device: made out of a sound
//! that is there, or by Random out of the card's wavetables. A part of groove.rs.

use core::fmt::Write;

use shokado_proto::exfat::{Run, Volume};
use shokado_proto::instrument::{self, Hold};
use shokado_proto::tables::Tables;
use shokado_proto::wavetable::{self, Dice};
use shokado_proto::{card::BLOCK, slices, wav};

use super::*;

/// The wavetables on the card and the sounds before the last ones, behind a track's own
/// sounds.
const TABLES: u32 = 0xC493_4000;
const _: () = assert!(OWN_SLOTS as usize + size_of::<[Slot; SOUNDS]>() <= TABLES as usize);
const _: () = assert!(TABLES as usize + size_of::<Tables>() <= stream::START as usize);
/// The first byte behind them, in whole eights.
pub const TABLES_END: u32 = (TABLES + size_of::<Tables>() as u32).next_multiple_of(8);
/// Enough of a file to hold everything before its samples.
const START_BLOCKS: usize = 16;
/// A wavetable in more pieces on the card than this isn't loaded.
const PIECES: usize = 16;
/// How many wavetables Random tries before it gives up.
const TRIES: u32 = 4;

/// What Random knows. Only the groovebox uses that memory, and there is only one.
fn tables() -> &'static mut Tables {
    // Safe: written whole by `forget_tables` when the session began, and nothing keeps it.
    unsafe { &mut *(TABLES as *mut Tables) }
}

/// Only for [`Session::start`].
pub(super) fn forget_tables() {
    // Safe: the memory runs, and only this uses that part. All zeros is an empty one.
    unsafe { core::ptr::write_bytes(TABLES as *mut u32, 0, size_of::<Tables>().div_ceil(4)) };
}

/// How many files a folder can give this kind of instrument.
pub(super) fn most_files(kind: u8) -> usize {
    match kind {
        SAMPLER => 1,
        kind => most_sounds(kind),
    }
}

/// Read a file as a wavetable to the start of `out`. Says how many waves it has.
#[inline(never)]
pub(super) fn load_waves(
    time: &mut Millis,
    card: &Card,
    volume: &Volume,
    path: &str,
    out: &mut [i16],
) -> Result<u16, &'static str> {
    let mut runs = [Run::default(); PIECES];
    let mut disk = CardDisk::new(card, time);
    let entry = volume
        .find(&mut disk, path)?
        .filter(|entry| !entry.folder)
        .ok_or("there is no such file")?;
    let pieces = volume.runs(&mut disk, &entry, &mut runs)?;
    let runs = &runs[..pieces.ok_or("the file is in too many pieces")?];
    let size = usize::try_from(entry.size).map_err(|_| "the file is over 64 MB")?;
    let mut bytes = |from: usize, len: usize| {
        let first = from / BLOCK;
        let end = from.checked_add(len).filter(|end| *end <= size);
        let count = end.ok_or("the file is cut short")?.div_ceil(BLOCK) - first;
        if (count * BLOCK) as u64 > files::FILE_MAX {
            return Err("the file is over 64 MB");
        }
        // Safe: only one file is loaded at a time, and this much of it fits there.
        unsafe { files::read_blocks(card, time, runs, first as u32, count as u32, files::FILE)? };
        Ok(stream::memory(files::FILE + (from % BLOCK) as u32, len))
    };
    let start = bytes(0, size.min(START_BLOCKS * BLOCK))?;
    let said = wavetable::said(start);
    let (wav, _) = wav::parse_start(start, size)?;
    wavetable::load(&wav, said, out, bytes)
}

impl Session {
    /// Make sure that a sample of the list is loaded the way its track needs it. Returns the
    /// root note that the file names, if it was loaded now and it does.
    pub(super) fn ensure(
        &mut self,
        time: &mut Millis,
        (card, volume): (&Card, &Volume),
        track: usize,
        number: usize,
    ) -> Result<Option<u8>, &'static str> {
        let hold = Hold::of(self.project.tracks[track].kind);
        let info = self.bank[number];
        if info.channels > 0 {
            if hold.fits(&info) {
                return Ok(None);
            }
            let other = |other: &Track| {
                let slots = other.slots.iter();
                let mut used = slots.filter(|slot| usize::from(slot.sample) == number + 1);
                used.next().is_some()
            };
            let others = self.project.tracks.iter().enumerate();
            let shared = others
                .filter(|(n, _)| *n != track)
                .any(|(_, track)| other(track));
            if shared && (info.waves > 0) != (hold == Hold::Waves) {
                return Err("another track plays that file in another way");
            }
            // It is loaded once more, and the one before leaves a gap until the next tidying.
            self.engine.cut();
        }
        let path = self.project.samples[number];
        self.load_sample(time, card, volume, (path.as_str(), number), hold)
    }

    /// Another kind of instrument on the chosen track, out of its chosen sound or by chance.
    pub(super) fn make(
        &mut self,
        kind: u8,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        if kind == WAVETABLE {
            return self.random_waves(time, say);
        }
        let start = time.now();
        let track = self.screens.track();
        let slot = self.project.tracks[track].slots[self.screens.chosen_sound()];
        if slot.sample == 0 {
            return Err("There is no sample here");
        }
        self.screens.say("Loading...");
        self.draw_all();
        self.engine.cut();
        let to = &mut self.project.tracks[track];
        to.slots.fill(Slot::EMPTY);
        to.preset = SamplePath::EMPTY;
        (to.kind, to.voicing, to.glide) = (kind, POLY, 0);
        to.own = instrument::usual(kind);
        to.slots[0] = whole(kind, slot.sample, slot.root);
        self.state.used = kit::tidy(self.project, self.bank, self.pool);
        self.screens.new_sounds(track);
        let number = usize::from(self.project.tracks[track].slots[0].sample) - 1;
        let (card, volume) = files::open_card(time)?;
        self.ensure(time, (&card, &volume), track, number)?;
        self.cut_slices(track);
        self.loaded(track, time.now().wrapping_sub(start), say);
        self.screens.say(if kind == SAMPLER {
            "Cut into slices"
        } else {
            "Playing it as grains"
        });
        Ok(())
    }

    /// A new sampler track's sample gets its slices.
    pub(super) fn cut_slices(&mut self, track: usize) {
        let track = &mut self.project.tracks[track];
        let number = usize::from(track.slots[0].sample).checked_sub(1);
        if let Some(number) = number.filter(|_| track.kind == SAMPLER) {
            slices::cut(track, &self.bank[number], self.pool);
        }
    }

    /// A whole new wavetable sound on the chosen track.
    fn random_waves(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let track = self.screens.track();
        let tables = tables();
        if !tables.looked {
            let start = time.now();
            self.screens.say("Looking for wavetables...");
            self.draw_all();
            let (card, volume) = files::open_card(time)?;
            tables.look(&volume, &mut CardDisk::new(&card, time))?;
            let ms = time.now().wrapping_sub(start);
            let count = tables.count();
            let _ = write!(say, "# groove {count} wavetables, found in {ms} ms\r\n");
        }
        // When it is pressed is as good as chance.
        let mut dice = Dice::new(cortex_m::peripheral::DWT::cycle_count() ^ time.now());
        let mut result = Err("There are no wavetables on the card");
        for _ in 0..TRIES {
            let Some(files) = tables.pick(&mut dice) else {
                break;
            };
            let (own, slots) = wavetable::random(&mut dice);
            tables.remember(self.project, track);
            result = self.put_waves(time, track, &(own, slots, files), say);
            if result.is_ok() {
                self.screens.say("A new sound");
                break;
            }
            // What was there comes back, and other files may work.
            if let Some(before) = tables.step_back(track) {
                let before = (before.own, before.slots, before.files);
                let _ = self.put_waves(time, track, &before, say);
            }
        }
        result
    }

    /// The wavetable sound before the last random one.
    pub(super) fn step_back(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let track = self.screens.track();
        let before = tables().step_back(track);
        let before = before.ok_or("There is no sound before this one")?;
        let before = (before.own, before.slots, before.files);
        self.put_waves(time, track, &before, say)?;
        self.screens.say("The sound before");
        Ok(())
    }

    fn put_waves(
        &mut self,
        time: &mut Millis,
        track: usize,
        (own, slots, files): &([u16; OWN], [Slot; 2], [SamplePath; 2]),
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let start = time.now();
        let was = &self.project.tracks[track];
        // How the notes are played is not part of the sound, once it is a wavetable track.
        let played = (was.kind == WAVETABLE).then_some((was.voicing, was.glide));
        self.empty_track(track, WAVETABLE);
        let to = &mut self.project.tracks[track];
        to.own = *own;
        (to.voicing, to.glide) = played.unwrap_or((POLY, 0));
        let (card, volume) = files::open_card(time)?;
        for (n, (slot, file)) in slots.iter().zip(files).enumerate() {
            if file.as_str().is_empty() {
                continue;
            }
            let number = self.project.sample(file.as_str());
            let number = number.ok_or("too many samples")?;
            if let Err(why) = self.ensure(time, (&card, &volume), track, number) {
                let _ = write!(say, "# groove {}: {why}\r\n", file.as_str());
                return Err(why);
            }
            let sample = number as u16 + 1;
            self.project.tracks[track].slots[n] = Slot { sample, ..*slot };
        }
        self.loaded(track, time.now().wrapping_sub(start), say);
        Ok(())
    }
}

/// The first sound of a new sampler, granular or wavetable track.
pub(super) fn whole(kind: u8, sample: u16, root: u8) -> Slot {
    Slot {
        sample,
        root,
        mode: if kind == SAMPLER { ONE_SHOT } else { GATE },
        attack: if kind == GRANULAR { 20 } else { 0 },
        release: if kind == SAMPLER { 20 } else { 300 },
        ..Slot::EMPTY
    }
}
