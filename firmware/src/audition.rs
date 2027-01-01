//! The preset browser's work on a track (docs/shokado/ux.md, "Presets"): while nothing else
//! plays, the pads play the highlighted preset, and "Save here" keeps the track's sounds as a
//! preset. A part of groove.rs.

use core::fmt::Write;

use shokado_proto::ui::{PresetAsk, Text as Label, Trial};
use shokado_proto::{exfat, preset};

use super::*;

/// The highlight has to rest this long before its preset is loaded.
const REST_MS: u32 = 300;
/// A preview is loaded in slices, with the controls and the screens served in between (#107).
/// No sample is begun once a slice has taken this long, and one takes about 40 ms.
const SLICE_MS: u32 = 20;
/// A slice makes the sound stop for a moment, so it waits while something sounds, but no
/// longer than this: what is held on another track may go on forever.
const QUIET_MS: u32 = 2_000;
/// Taking a trial off blocks for a while, so the sound has to be silent for this long first,
/// or what is left in its buffer plays round and round (#143).
const SILENT_MS: u32 = 20;
/// A preset on a track: which one, and on which track.
type Wanted = (usize, SamplePath);

/// What a track was before a preset was tried on it. Its sounds are at [`OWN_SLOTS`].
#[derive(Clone, Copy)]
struct Own {
    track: usize,
    kind: u8,
    voicing: u8,
    glide: u16,
    settings: [u16; OWN],
    preset: SamplePath,
    /// All of the preset is on the track, so that loading it has nothing left to do.
    complete: bool,
    /// A single sample is tried, not a preset (#55).
    sample: bool,
}

/// How far loading what is wanted has come.
#[derive(Default, Clone)]
enum Step {
    /// Not begun: the highlight may still move on.
    #[default]
    Rest,
    /// The preset's file is read, and these are its sounds.
    Sounds(Sounds),
    /// Everything is there, or it failed.
    Over,
}

#[derive(Clone)]
struct Sounds {
    volume: Volume,
    /// How long the preset's text is, at [`TEXT`].
    len: usize,
    /// The notes that the pads of a multisample play. Nothing else of it is loaded.
    keys: Option<(u8, u8)>,
    /// How many of its sounds have been looked at.
    done: usize,
    missing: usize,
    left_out: bool,
    since: u32,
}

#[derive(Default)]
pub(super) struct Audition {
    /// What the browser highlights for the pads to play.
    wanted: Option<Wanted>,
    /// When the highlight came there, and when the last slice was loaded.
    since: u32,
    sliced: u32,
    step: Step,
    own: Option<Own>,
    /// Samples that only a trial used are still in memory.
    left_over: bool,
    /// The highlight moved on, and the trial's sounds are fading out before it goes.
    fading: bool,
    /// Since when nothing sounds, while it waits for that.
    silent_since: Option<u32>,
}

impl Audition {
    /// A track has other sounds than the project's for the moment.
    pub(super) fn holds_a_track(&self) -> bool {
        self.own.is_some()
    }
}

impl Session {
    /// What the pads should play now, if it isn't what they do.
    fn wanted(&self) -> Option<Wanted> {
        // Not until the browser was read for what the screens go through now.
        let samples = self.screens.picks_samples();
        if self.engine.playing() || samples != self.browser.samples() {
            return None;
        }
        let (track, _) = self.screens.audition()?;
        // Safe: only the preset browser uses that memory, and there is only one session.
        let shelf = unsafe { &*(SHELF as *const Shelf) };
        Some((track, self.browser.preset(shelf)?))
    }

    /// Whether the highlight is on what the pads were given.
    fn still_wanted(&self, wanted: Option<&Wanted>) -> bool {
        match (wanted, &self.trying.wanted) {
            (Some(new), Some(old)) => new.0 == old.0 && new.1.as_str() == old.1.as_str(),
            (None, None) => true,
            _ => false,
        }
    }

    /// Call often. True when the highlight has moved on and `audition` may take the trial
    /// off, which is slow: the sound must have nothing left to play. What sounds is faded
    /// out first (#143).
    pub fn audition_moves(&mut self, now: u32) -> bool {
        let moved = !self.still_wanted(self.wanted().as_ref());
        let slow = self.trying.own.is_some() || self.trying.left_over;
        (self.trying.fading, self.trying.silent_since) = match (moved, slow) {
            (true, true) => (true, self.trying.silent_since),
            _ => (false, None),
        };
        if !moved {
            return false;
        }
        // Nothing to take off, or the sequencer plays: then there is no silence to wait for,
        // and what plays goes on.
        if !slow || self.engine.playing() {
            self.audition(now);
            return false;
        }
        if self.engine.voices_on() > 0 {
            self.engine.silence();
            self.trying.silent_since = None;
            return false;
        }
        let since = *self.trying.silent_since.get_or_insert(now);
        now.wrapping_sub(since) >= SILENT_MS
    }

    /// Puts the track's own sounds back, and notes what the highlight is on now.
    pub fn audition(&mut self, now: u32) {
        let wanted = self.wanted();
        if !self.still_wanted(wanted.as_ref()) {
            self.untry();
            (self.trying.wanted, self.trying.since) = (wanted, now);
        }
    }

    /// Whether it is time to load the next slice of a preview.
    pub fn preview_waits(&self, now: u32) -> bool {
        let trying = &self.trying;
        let begins = match trying.step {
            Step::Rest => now.wrapping_sub(trying.since) >= REST_MS,
            Step::Sounds(_) => true,
            Step::Over => false,
        };
        let quiet = self.engine.voices_on() == 0;
        trying.wanted.is_some()
            && !trying.fading
            && begins
            // Without the second core a picture is drawn in many turns.
            && self.display.between_pictures()
            && (quiet || now.wrapping_sub(trying.sliced.max(trying.since)) >= QUIET_MS)
    }

    /// Put a track's own sounds back, if a preset was on trial there.
    pub(super) fn untry(&mut self) {
        (self.trying.wanted, self.trying.step) = (None, Step::Rest);
        (self.trying.fading, self.trying.silent_since) = (false, None);
        self.screens.set_trial(Trial::None);
        if let Some(own) = self.trying.own.take() {
            self.rest_screen();
            self.engine.cut_track(own.track);
            // For a single sample the chosen sound stays the one it was.
            if !own.sample {
                self.screens.new_sounds(own.track);
            }
            let track = &mut self.project.tracks[own.track];
            // Safe: written when the trial began, and only that uses this memory.
            let slots = unsafe { &*(OWN_SLOTS as *const [Slot; SOUNDS]) };
            track.slots.copy_from_slice(slots);
            (track.kind, track.voicing, track.glide) = (own.kind, own.voicing, own.glide);
            (track.own, track.preset) = (own.settings, own.preset);
            self.screens.apply_mutes(self.project);
            self.trying.left_over = true;
        }
        // Forgetting samples moves others, which must not be sounding. While the sequencer
        // plays they stay until another time.
        if self.trying.left_over && !self.engine.playing() {
            self.rest_screen();
            self.engine.cut();
            self.state.used = kit::tidy(self.project, self.bank, self.pool);
            self.trying.left_over = false;
        }
    }

    /// Keep a track's sounds aside and leave it empty, without forgetting their samples.
    pub(super) fn set_aside(&mut self, track: usize, kind: u8) {
        self.rest_screen();
        self.engine.cut_track(track);
        let sample = self.screens.picks_samples();
        if !sample {
            self.screens.new_sounds(track);
        }
        let to = &mut self.project.tracks[track];
        // Safe: only this and `untry` use that memory, one after the other.
        let slots = unsafe { &mut *(OWN_SLOTS as *mut [Slot; SOUNDS]) };
        slots.copy_from_slice(&to.slots);
        self.trying.own = Some(Own {
            track,
            kind: to.kind,
            voicing: to.voicing,
            glide: to.glide,
            settings: to.own,
            preset: to.preset,
            complete: false,
            sample,
        });
        to.slots.fill(Slot::EMPTY);
        to.preset = SamplePath::EMPTY;
        (to.kind, to.voicing, to.glide) = (kind, POLY, 0);
        to.own = instrument::usual(kind);
        // What is being tried is heard, whatever is muted or soloed (#142).
        to.mute = 0;
    }

    /// Load the next slice of the highlighted preset, for the pads to play.
    pub fn load_preview(&mut self, time: &mut Millis, say: &mut impl Write) {
        let card = match self.stream.lend(time) {
            Ok(card) => card,
            Err(why) => return self.preview_failed(why, say),
        };
        let done = match self.trying.step.clone() {
            Step::Rest if self.browser.samples() => self.try_sample(time, &card, say),
            Step::Rest => self.begin_preview(time, &card),
            Step::Sounds(sounds) => self.load_sounds(time, &card, sounds, say),
            Step::Over => Ok(()),
        };
        match done {
            Ok(()) => self.stream.take_back(card),
            // Another card may be in the slot, so it is started again.
            Err(why) => self.preview_failed(why, say),
        }
        self.trying.sliced = time.now();
    }

    fn preview_failed(&mut self, why: &str, say: &mut impl Write) {
        self.trying.step = Step::Over;
        self.screens.set_trial(Trial::None);
        self.screens.say(why);
        let _ = write!(say, "# groove preview failed: {why}\r\n");
    }

    /// Read the preset's file, and empty the track for its sounds.
    fn begin_preview(&mut self, time: &mut Millis, card: &Card) -> Result<(), &'static str> {
        let Some((track, path)) = self.trying.wanted else {
            return Ok(());
        };
        self.screens.set_trial(Trial::Loading);
        let since = time.now();
        let volume = files::mount(card, time)?;
        let (text, made) = read_preset(time, card, &volume, path.as_str())?;
        self.set_aside(track, made.kind);
        self.put_on(track, &made, path);
        let keys = (made.kind == KEYS).then(|| self.screens.pad_keys(self.project, track));
        self.trying.step = Step::Sounds(Sounds {
            volume,
            len: text.len(),
            keys,
            done: 0,
            missing: 0,
            left_out: false,
            since,
        });
        Ok(())
    }

    /// The highlighted sample on the track, for the pads to play. All in one go, as it is
    /// only one file.
    fn try_sample(
        &mut self,
        time: &mut Millis,
        card: &Card,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let Some((track, path)) = self.trying.wanted else {
            return Ok(());
        };
        self.screens.set_trial(Trial::Loading);
        let since = time.now();
        let volume = files::mount(card, time)?;
        let was = &self.project.tracks[track];
        let (kind, voicing, glide, own) = (was.kind, was.voicing, was.glide, was.own);
        self.set_aside(track, kind);
        let to = &mut self.project.tracks[track];
        (to.voicing, to.glide, to.own) = (voicing, glide, own);
        // The other pads of a kit stay, and the settings of a sampler's or a granular's
        // sound. A multisample is only the new sample, so that every key plays it.
        if kind != KEYS {
            // Safe: `set_aside` just put them there, and only this and `untry` use it.
            let slots = unsafe { &*(OWN_SLOTS as *const [Slot; SOUNDS]) };
            to.slots.copy_from_slice(slots);
        }
        self.put_single(time, (card, &volume), track, path.as_str(), false)?;
        self.trying.step = Step::Over;
        self.screens.set_trial(Trial::Ready);
        self.loaded(track, time.now().wrapping_sub(since), say);
        Ok(())
    }

    /// The preset's next sounds, until the slice is over. The second core may go on drawing:
    /// nothing that is there changes.
    fn load_sounds(
        &mut self,
        time: &mut Millis,
        card: &Card,
        mut sounds: Sounds,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let Some((track, path)) = self.trying.wanted else {
            return Ok(());
        };
        let start = time.now();
        // Safe: `begin_preview` put it there. Whatever else uses that memory puts the track's
        // own sounds back first, which ends the preview.
        let text = unsafe { core::slice::from_raw_parts(TEXT as *const u8, sounds.len) };
        let text = core::str::from_utf8(text).map_err(|_| "the preset looks damaged")?;
        let folder = folder_of(path.as_str());
        let mut place = 0;
        let mut enough = false;
        let read = preset::read(text, |part| {
            place += 1;
            if place <= sounds.done {
                return Ok(());
            }
            if time.now().wrapping_sub(start) >= SLICE_MS {
                enough = true;
                return Err("enough for now");
            }
            sounds.done = place;
            if sounds
                .keys
                .is_some_and(|(low, high)| part.slot.high < low || part.slot.low > high)
            {
                sounds.left_out = true;
                return Ok(());
            }
            if let Err(why) = self.add_part(time, card, &sounds.volume, track, folder, &part) {
                if sounds.missing < TOLD {
                    let _ = write!(say, "# groove {}: {why}\r\n", part.sample);
                }
                sounds.missing += 1;
            }
            watchdog::feed();
            Ok(())
        });
        if enough {
            self.trying.step = Step::Sounds(sounds);
            return Ok(());
        }
        read?;
        self.trying.step = Step::Over;
        if let Some(own) = &mut self.trying.own {
            own.complete = !sounds.left_out;
        }
        self.screens.set_trial(Trial::Ready);
        self.told_missing(sounds.missing, say);
        self.loaded(track, time.now().wrapping_sub(sounds.since), say);
        Ok(())
    }

    /// "Load" for a preset that is on trial and whole: it only has to stay. False if it has
    /// to be loaded, which then starts from the track's own sounds.
    pub(super) fn keep_trial(&mut self, path: &str) -> bool {
        let track = self.screens.track();
        let trial = self.trying.wanted.filter(|wanted| {
            wanted.0 == track
                && wanted.1.as_str() == path
                && self.trying.own.is_some_and(|own| own.complete)
        });
        if trial.is_none() {
            self.untry();
            return false;
        }
        (self.trying.own, self.trying.wanted) = (None, None);
        self.trying.step = Step::Rest;
        self.rest_screen();
        self.screens.apply_mutes(self.project);
        self.engine.cut();
        self.state.used = kit::tidy(self.project, self.bank, self.pool);
        true
    }

    /// "Save here": the track's sounds as a preset file in the open folder. For a name that
    /// is taken the screens ask first, then this is called again with the answer.
    pub(super) fn save_preset(
        &mut self,
        time: &mut Millis,
        ask: PresetAsk,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        self.untry();
        let track = self.screens.track();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        let folder = SamplePath::new(self.browser.folder()).ok_or("that path is too long")?;
        let folder = folder.as_str();

        let mut name = Label::EMPTY;
        let mut typed = Label::EMPTY;
        let _ = typed.write_str(self.screens.typed_name());
        let _ = name.write_str(typed.as_str());
        let mut there = place_of(&volume, &mut disk, folder, name.as_str())?;
        if there != Place::Free {
            match ask {
                PresetAsk::Replace => {}
                PresetAsk::KeepBoth => {
                    let mut number = 2;
                    while there != Place::Free {
                        name = Label::EMPTY;
                        let _ = write!(name, "{} {number}", typed.as_str());
                        there = place_of(&volume, &mut disk, folder, name.as_str())?;
                        number += 1;
                        if number > 100 {
                            return Err("too many presets of that name");
                        }
                    }
                }
                _ => {
                    self.screens.preset_taken(name.as_str());
                    return Ok(());
                }
            }
        }

        // A preset that is a folder of its own stays one.
        let mut bytes = [0; SAMPLE_PATH];
        let mut within = Text {
            bytes: &mut bytes,
            len: 0,
        };
        let fits = if there == Place::OwnFolder {
            write!(within, "{folder}/{}", name.as_str())
        } else {
            write!(within, "{folder}")
        };
        fits.map_err(|_| "that path is too long")?;
        let len = within.len;
        let within = core::str::from_utf8(&bytes[..len]).map_err(|_| "that name doesn't work")?;
        let mut file = [0; 64];
        let mut file_name = Text {
            bytes: &mut file,
            len: 0,
        };
        write!(file_name, "{}.json", name.as_str()).map_err(|_| "that name is too long")?;
        let len = file_name.len;
        let file = core::str::from_utf8(&file[..len]).map_err(|_| "that name doesn't work")?;

        // Safe: only loading and saving use this part of the memory, one at a time.
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
        let mut text = Text { bytes, len: 0 };
        let project = &*self.project;
        let sounds = &project.tracks[track];
        preset::write(sounds, &project.samples, self.bank, within, &mut text)?;
        let len = text.len;
        watchdog::feed();
        volume.save(&mut disk, within, file, &text.bytes[..len])?;
        // The track is that preset now.
        // Left empty if it is too long to keep.
        self.project.tracks[track].preset.set(&[within, "/", file]);
        let _ = write!(say, "# groove ok: saved {within}/{file}, {len} bytes\r\n");

        // Read the folder again, and highlight what was saved.
        // Safe: only the preset browser uses that memory, and there is only one session.
        let shelf = unsafe { &mut *(SHELF as *mut Shelf) };
        self.browser
            .walk(PresetAsk::Show, &volume, &mut disk, shelf)?;
        let saved = |item: &shokado_proto::browse::Item| item.name.as_str() == name.as_str();
        if let Some(at) = shelf.entries[..shelf.count].iter().position(saved) {
            self.browser.at = at;
        }
        self.browser.show(shelf, true, self.screens);
        let mut message = Label::EMPTY;
        let _ = write!(message, "Saved {}", name.as_str());
        self.screens.say(message.as_str());
        Ok(())
    }
}

/// Whether a folder already has a preset of this name, and as what.
#[derive(PartialEq, Eq)]
enum Place {
    Free,
    /// As a file.
    File,
    /// As a folder with a preset file of its own name in it.
    OwnFolder,
}

fn place_of(
    volume: &Volume,
    disk: &mut CardDisk,
    folder: &str,
    name: &str,
) -> Result<Place, &'static str> {
    let mut bytes = [0; 2 * SAMPLE_PATH];
    let mut path = Text {
        bytes: &mut bytes,
        len: 0,
    };
    write!(path, "{folder}/{name}/{name}.json").map_err(|_| "that path is too long")?;
    let len = path.len;
    let own = core::str::from_utf8(&bytes[..len]).map_err(|_| "that name doesn't work")?;
    if there(volume, disk, own)? {
        return Ok(Place::OwnFolder);
    }
    let mut path = Text {
        bytes: &mut bytes,
        len: 0,
    };
    write!(path, "{folder}/{name}.json").map_err(|_| "that path is too long")?;
    let len = path.len;
    let file = core::str::from_utf8(&bytes[..len]).map_err(|_| "that name doesn't work")?;
    Ok(if there(volume, disk, file)? {
        Place::File
    } else {
        Place::Free
    })
}

fn there(volume: &Volume, disk: &mut CardDisk, path: &str) -> Result<bool, &'static str> {
    match volume.find(disk, path) {
        Ok(found) => Ok(found.is_some()),
        Err(exfat::NOT_FOUND) => Ok(false),
        Err(why) => Err(why),
    }
}
