//! What the bento has in its memory: the project, the samples and the engine.

use shokado_proto::effects;
use shokado_proto::resample;
use shokado_proto::reverb;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use shokado_proto::engine::{Bank, Engine, SampleInfo, EMPTY_BANK};
use shokado_proto::history::History;
use shokado_proto::project::*;
use shokado_proto::rings;
use shokado_proto::tables::Tables;
use shokado_proto::ui::{
    first_shown, Entry, Listing, PresetAsk, Studio, Trial, Ui, ENTRIES, SHOWN,
};
use shokado_proto::wavetable::{self, Dice};
use shokado_proto::{instrument, kit, project_file, sample, slices, wav};

use crate::library::{Library, Part, Preset, Source};

const PROJECTS: &str = "target/sim-projects";
const TAKES: &str = "target/sim-record";
/// Room for the undo history.
const UNDO_BYTES: usize = 4 << 20;

/// A sample as it is played: 16 bit, at its own rate up to 48 kHz.
#[derive(Clone)]
pub struct Sound {
    pub data: Vec<i16>,
    pub channels: u8,
    /// Both 0 is no loop.
    pub loop_start: u32,
    pub loop_end: u32,
    pub rate: u32,
    /// It is a wavetable with so many waves, 0 is a sample.
    pub waves: u16,
}

pub struct Machine {
    pub engine: Box<Engine>,
    pub project: Box<Project>,
    bank: Bank,
    data: Vec<i16>,
    /// Every sound that was ever loaded, by its path on the card.
    sounds: HashMap<String, Sound>,
    pub library: Library,
    /// The project that is open, and its text as last saved.
    current: Option<String>,
    saved: String,
    tried: Option<Tried>,
    /// A preset was tried, so samples that nothing uses may be left.
    untidy: bool,
    history: History,
    /// What Random picks from.
    tables: Box<Tables>,
    /// The engine's recording of what is played.
    take: &'static [i16],
}

/// A preset that is on a track to be listened to, and what was there.
struct Tried {
    track: usize,
    name: String,
    kind: u8,
    own: [u16; OWN],
    slots: [Slot; SOUNDS],
    preset: SamplePath,
    mute: u8,
}

/// Read a WAV as the bento does. Also returns the root note its file or name gives.
fn read_sound(path: &Path, table: &[f32; sample::TABLE]) -> io::Result<(Sound, Option<u8>)> {
    let file = std::fs::read(path)?;
    let wave = wav::parse(&file).map_err(io::Error::other)?;
    let markers = sample::markers(&file);
    let channels = wave.channels as u8;
    let loaded = sample::as_loaded(&wave);
    let rate = sample::kept_rate(&wave);
    let mut data = vec![0; sample::frames(&loaded) * usize::from(channels)];
    sample::convert(&loaded, &file, table, 0, &mut data);
    let kept = |frame: u32| (u64::from(frame) * u64::from(rate) / u64::from(wave.rate)) as u32;
    let (loop_start, loop_end) = markers
        .repeat
        .map_or((0, 0), |(start, end)| (kept(start), kept(end)));
    let name = path.to_string_lossy();
    let root = markers.root.or_else(|| sample::note_in_name(&name));
    let sound = Sound {
        data,
        channels,
        loop_start,
        loop_end,
        rate,
        waves: 0,
    };
    Ok((sound, root))
}

impl Machine {
    pub fn new() -> Self {
        // Safe: a project is plain numbers, for which zero is fine.
        let mut project: Box<Project> = unsafe { Box::new_zeroed().assume_init() };
        project.clear();
        let mut engine = Box::new(Engine::new());
        engine.set_loudness(20);
        engine.set_reverb_memory(Box::leak(vec![0.0; reverb::MEMORY].into_boxed_slice()));
        engine.set_delay_memory(Box::leak(
            vec![0; effects::MEMORY + shokado_proto::fill::MEMORY].into_boxed_slice(),
        ));
        engine.set_rings_memory(Box::leak(vec![0.0; rings::MEMORY].into_boxed_slice()));
        let take = vec![0; 2 * resample::MOST_FRAMES].into_boxed_slice();
        let take: &'static mut [i16] = Box::leak(take);
        // Safe: the engine writes it, and this only reads it once the engine is done.
        let kept = unsafe { core::slice::from_raw_parts(take.as_ptr(), take.len()) };
        engine.take.set_memory(take);
        let shadow = Box::leak(vec![0; size_of::<Project>()].into_boxed_slice());
        let log = Box::leak(vec![0; UNDO_BYTES].into_boxed_slice());
        let history = History::new(shadow, log, &project);
        Self {
            take: kept,
            history,
            engine,
            project,
            bank: EMPTY_BANK,
            data: Vec::new(),
            sounds: HashMap::new(),
            library: Library::default(),
            current: None,
            saved: String::new(),
            tried: None,
            untidy: false,
            // Safe: numbers, arrays of them and a false.
            tables: unsafe { Box::new_zeroed().assume_init() },
        }
    }

    /// A wavetable for Random to pick.
    pub fn add_table(&mut self, path: &str, table: Sound) {
        self.tables.add(path);
        self.sounds.insert(path.to_string(), table);
    }

    pub fn studio(&mut self) -> Studio<'_> {
        Studio {
            engine: &mut self.engine,
            project: &mut self.project,
            bank: &self.bank,
            data: &self.data,
        }
    }

    /// The next moment of sound, -1 to 1.
    pub fn next(&mut self) -> [f32; 2] {
        let source = shokado_proto::engine::Source {
            project: &self.project,
            bank: &self.bank,
            data: &self.data,
            streamed: shokado_proto::stream::Streamed::NONE,
        };
        // The engine leaves room for the bento's headphones. A PC needs it louder.
        let gain = 4.0 / 2_147_483_648.0;
        self.engine
            .next(&source)
            .map(|value| (value as f32 * gain).clamp(-1.0, 1.0))
    }

    /// Put a sound in the project and in memory. Returns its number plus one.
    pub fn add(&mut self, path: &str, sound: Sound) -> u16 {
        let number = self.project.sample(path).expect("too many samples");
        self.sounds.insert(path.to_string(), sound.clone());
        self.place(number, &sound);
        number as u16 + 1
    }

    fn place(&mut self, number: usize, sound: &Sound) {
        self.bank[number] = SampleInfo {
            start: self.data.len() as u32,
            frames: match sound.waves {
                0 => (sound.data.len() / usize::from(sound.channels)) as u32,
                waves => u32::from(waves) * wavetable::WAVE as u32,
            },
            channels: sound.channels,
            loop_start: sound.loop_start,
            loop_end: sound.loop_end,
            rate: sound.rate,
            file_rate: sound.rate,
            head: 0,
            stored: 0,
            waves: sound.waves,
        };
        self.data.extend(&sound.data);
    }

    /// Fill the memory with the project's samples. Returns how many aren't known.
    fn refill(&mut self) -> usize {
        self.engine.cut();
        self.bank = EMPTY_BANK;
        self.data.clear();
        let mut missing = 0;
        for number in 0..usize::from(self.project.sample_count) {
            match self.sounds.get(self.project.samples[number].as_str()) {
                Some(sound) => {
                    let sound = sound.clone();
                    self.place(number, &sound);
                }
                None => missing += 1,
            }
        }
        missing
    }

    /// Load a folder's sounds on a track, as the bento does.
    fn load_folder(&mut self, track: usize, folder: &Path, keys: bool) -> io::Result<()> {
        let files = sounds_in(folder)?;
        let mut table = [0.0; sample::TABLE];
        sample::make_table(&mut table);
        let kind = if keys { KEYS } else { DRUMS };
        self.project.tracks[track].kind = kind;
        self.project.tracks[track].slots = [Slot::EMPTY; SOUNDS];
        for (place, path) in files.iter().take(most_sounds(kind)).enumerate() {
            let (sound, root) = read_sound(path, &table)?;
            let looped = sound.loop_end > 0;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let number = self.add(&format!("/{track}/{name}"), sound);
            let slot = &mut self.project.tracks[track].slots[place];
            slot.sample = number;
            if keys {
                slot.root = root.unwrap_or(60);
                slot.mode = if looped { LOOP } else { GATE };
                slot.release = 100;
            }
        }
        if keys {
            kit::zones(&mut self.project.tracks[track].slots);
        }
        Ok(())
    }

    /// `Kits/A` on the first track and `Keys/Piano` on the third, where they are.
    pub fn load_card(&mut self, ui: &mut Ui, card: &Path) -> io::Result<()> {
        for (track, folder, keys, name) in [
            (0, "Kits/A", false, "Kit A"),
            (2, "Keys/Piano", true, "Piano"),
        ] {
            let folder = card.join(folder);
            if folder.is_dir() {
                self.load_folder(track, &folder, keys)?;
                ui.extras.track_names[track] = named(name);
                println!("loaded {} on track {}", folder.display(), track + 1);
            } else {
                println!("no {} here", folder.display());
            }
        }
        Ok(())
    }

    fn project_names() -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(PROJECTS)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()? == "shk")
                    .then(|| path.file_stem()?.to_str().map(str::to_string))?
            })
            .collect();
        names.sort_by(|left, right| kit::order(left, right));
        names
    }

    pub fn list_projects(&self, ui: &mut Ui) {
        let names = Self::project_names();
        ui.set_projects(names.iter().map(String::as_str));
    }

    /// The project as it would be saved.
    fn text(&mut self, ui: &Ui) -> io::Result<String> {
        let mut text = String::new();
        let written = ui.write_project(&mut self.project, &mut text);
        written.map_err(io::Error::other)?;
        Ok(text)
    }

    /// Tell the screens which project is open, and whether it has changed.
    pub fn report(&mut self, ui: &mut Ui) {
        // A preset that is only listened to doesn't count.
        if self.tried.is_some() {
            return;
        }
        let changed = self.text(ui).map_or(true, |text| text != self.saved);
        ui.set_project(self.current.as_deref().unwrap_or(""), changed);
    }

    /// Save a finished recording of what was played, as the bento does (#69).
    pub fn save_take(&mut self) -> Option<io::Result<String>> {
        let frames = self.engine.take.finished()?;
        let write = || {
            let folder = TAKES;
            std::fs::create_dir_all(folder)?;
            let names = std::fs::read_dir(folder)?.filter_map(Result::ok);
            let last = names
                .filter_map(|file| resample::number_of(&file.file_name().to_string_lossy()))
                .max();
            let path = format!("{folder}/Take {}.wav", last.unwrap_or(0) + 1);
            let mut file = resample::wav_header(frames).to_vec();
            let sound = self.take.iter().take(2 * frames);
            file.extend(sound.flat_map(|value| value.to_le_bytes()));
            std::fs::write(&path, file)?;
            Ok(format!("Saved as {path}"))
        };
        Some(write())
    }

    /// Save under the project's name, or with `copy` or no name yet, under a new one.
    /// Save, or ask for a name first where there is none yet, or for a copy.
    pub fn save(&mut self, ui: &mut Ui, copy: bool) -> io::Result<String> {
        if let Some(name) = self.current.clone().filter(|_| !copy) {
            return self.save_as(ui, name);
        }
        let names = Self::project_names();
        let suggestion = (1..)
            .map(|n| format!("Untitled {n}"))
            .find(|name| !names.contains(name))
            .unwrap_or_default();
        ui.ask_name(&suggestion);
        Ok(String::new())
    }

    /// Save under the typed name, unless another project has it and it wasn't confirmed.
    pub fn save_typed(&mut self, ui: &mut Ui, replace: bool) -> io::Result<String> {
        let name = ui.typed_name().to_string();
        let own = self.current.as_ref() == Some(&name);
        if !replace && !own && Self::project_names().contains(&name) {
            ui.project_taken();
            return Ok(String::new());
        }
        self.save_as(ui, name)
    }

    fn save_as(&mut self, ui: &mut Ui, name: String) -> io::Result<String> {
        self.stop_trying();
        let text = self.text(ui)?;
        std::fs::create_dir_all(PROJECTS)?;
        std::fs::write(format!("{PROJECTS}/{name}.shk"), &text)?;
        (self.current, self.saved) = (Some(name.clone()), text);
        self.list_projects(ui);
        Ok(format!("Saved {name}"))
    }

    pub fn open(&mut self, ui: &mut Ui, number: usize) -> String {
        self.stop_trying();
        let names = Self::project_names();
        let Some(name) = names.get(number) else {
            return "There is no such project".to_string();
        };
        let text = match std::fs::read_to_string(format!("{PROJECTS}/{name}.shk")) {
            Ok(text) => text,
            Err(why) => return format!("Not opened: {why}"),
        };
        self.engine.cut();
        if let Err(why) = project_file::read(&mut self.project, &text) {
            return format!("Not opened: {why}");
        }
        let missing = self.refill();
        self.forget_history();
        ui.opened(&mut self.studio());
        self.saved = self.text(ui).unwrap_or_default();
        self.current = Some(name.clone());
        if missing > 0 {
            format!("Opened {name}, {missing} samples missing")
        } else {
            format!("Opened {name}")
        }
    }

    /// Call often: makes the steps that can be undone.
    pub fn follow_history(&mut self, ui: &mut Ui) {
        // A preset that is only listened to is no edit.
        if self.tried.is_some() {
            return;
        }
        let studio = Studio {
            engine: &mut self.engine,
            project: &mut self.project,
            bank: &self.bank,
            data: &self.data,
        };
        ui.follow_history(&mut self.history, &studio);
    }

    /// Another project: nothing to undo.
    pub fn forget_history(&mut self) {
        self.history.reset(&self.project);
    }

    /// Undo or redo, and put the samples where the project now wants them.
    pub fn step_history(&mut self, ui: &mut Ui, redo: bool) {
        self.stop_trying();
        let mut studio = Studio {
            engine: &mut self.engine,
            project: &mut self.project,
            bank: &self.bank,
            data: &self.data,
        };
        let changed = ui.step_history(&mut self.history, &mut studio, redo);
        if changed.samples || changed.sounds {
            self.engine.cut();
        }
        if changed.samples {
            self.refill();
        }
    }

    /// Another kind of instrument on the chosen track, as the bento makes it.
    pub fn make(&mut self, ui: &mut Ui, kind: u8) -> String {
        self.stop_trying();
        let track = ui.track();
        if kind == WAVETABLE {
            let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let mut dice = Dice::new(clock.map_or(1, |time| time.subsec_nanos()));
            return self.random_waves(track, &mut dice);
        }
        let slot = self.project.tracks[track].slots[ui.chosen_sound()];
        let Some(number) = usize::from(slot.sample).checked_sub(1) else {
            return "There is no sample here".to_string();
        };
        self.engine.cut();
        let to = &mut self.project.tracks[track];
        to.slots = [Slot::EMPTY; SOUNDS];
        to.slots[0] = Slot {
            sample: slot.sample,
            root: slot.root,
            mode: if kind == SAMPLER { ONE_SHOT } else { GATE },
            release: if kind == SAMPLER { 20 } else { 300 },
            ..Slot::EMPTY
        };
        (to.kind, to.own) = (kind, instrument::usual(kind));
        to.preset = SamplePath::EMPTY;
        if kind == SAMPLER {
            slices::cut(to, &self.bank[number], &self.data);
        }
        self.untidy = true;
        self.tidy();
        ui.new_sounds(track);
        "Done".to_string()
    }

    /// Give a sampler track's sample its slices.
    pub fn cut_slices(&mut self, track: usize) {
        let track = &mut self.project.tracks[track];
        if let Some(number) = usize::from(track.slots[0].sample).checked_sub(1) {
            slices::cut(track, &self.bank[number], &self.data);
        }
    }

    pub fn random_waves(&mut self, track: usize, dice: &mut Dice) -> String {
        let Some(files) = self.tables.pick(dice) else {
            return "There are no wavetables here".to_string();
        };
        self.tables.remember(&self.project, track);
        let (own, slots) = wavetable::random(dice);
        self.put_waves(track, own, slots, files);
        "A new sound".to_string()
    }

    /// The wavetable sound before the last random one.
    pub fn step_back(&mut self, track: usize) -> String {
        let Some(before) = self.tables.step_back(track) else {
            return "There is no sound before this one".to_string();
        };
        self.put_waves(track, before.own, before.slots, before.files);
        "The sound before".to_string()
    }

    fn put_waves(
        &mut self,
        track: usize,
        own: [u16; OWN],
        slots: [Slot; 2],
        files: [SamplePath; 2],
    ) {
        self.engine.cut();
        let mut new = [Slot::EMPTY; SOUNDS];
        for (to, (slot, file)) in new.iter_mut().zip(slots.into_iter().zip(files)) {
            let known = self
                .project
                .samples
                .iter()
                .take(self.project.sample_count.into());
            let at = known
                .into_iter()
                .position(|path| path.as_str() == file.as_str());
            let there = at.filter(|n| self.bank[*n].channels > 0);
            let sample = match (there, self.sounds.get(file.as_str())) {
                (Some(number), _) => number as u16 + 1,
                (None, Some(sound)) => {
                    let sound = sound.clone();
                    self.add(file.as_str(), sound)
                }
                (None, None) => 0,
            };
            *to = Slot { sample, ..slot };
        }
        let on = &mut self.project.tracks[track];
        (on.kind, on.own, on.slots) = (WAVETABLE, own, new);
        on.preset = SamplePath::EMPTY;
        self.untidy = true;
        self.tidy();
    }

    /// An empty project.
    pub fn clear(&mut self, ui: &mut Ui) {
        self.stop_trying();
        self.engine.cut();
        self.project.clear();
        self.refill();
        self.forget_history();
        ui.opened(&mut self.studio());
        self.current = None;
        self.saved = self.text(ui).unwrap_or_default();
    }

    /// Put the track's own sounds back.
    fn stop_trying(&mut self) {
        if let Some(tried) = self.tried.take() {
            let track = &mut self.project.tracks[tried.track];
            (track.kind, track.slots) = (tried.kind, tried.slots);
            (track.own, track.preset) = (tried.own, tried.preset);
            track.mute = tried.mute;
        }
    }

    /// Forget the samples of presets that were only listened to. Silences everything.
    fn tidy(&mut self) {
        if self.untidy {
            self.engine.cut();
            let used = kit::tidy(&mut self.project, &mut self.bank, &mut self.data);
            self.data.truncate(used);
            self.untidy = false;
        }
    }

    /// The sounds of a preset, read from the folder if that is where they are.
    fn parts(preset: &Preset) -> io::Result<Vec<Part>> {
        let folder = match &preset.source {
            Source::Made(parts) => return Ok(parts.clone()),
            Source::Folder(folder) => folder,
        };
        let mut table = [0.0; sample::TABLE];
        sample::make_table(&mut table);
        let mut parts = Vec::new();
        let kind = preset.kind;
        for path in sounds_in(folder)?.iter().take(most_sounds(kind)) {
            let (sound, root) = read_sound(path, &table)?;
            let mut slot = Slot::EMPTY;
            if kind == KEYS {
                slot.root = root.unwrap_or(60);
                slot.mode = if sound.loop_end > 0 { LOOP } else { GATE };
                slot.release = 100;
            }
            parts.push((path.to_string_lossy().into_owned(), sound, slot));
        }
        Ok(parts)
    }

    /// Put a preset's sounds on a track, keeping what was there.
    fn try_preset(&mut self, track: usize, entry: usize) -> io::Result<()> {
        let Some((name, preset)) = self.library.preset(entry) else {
            return Ok(());
        };
        let name = name.to_string();
        let shown = name.clone();
        let parts = Self::parts(preset)?;
        let (kind, own) = (preset.kind, preset.own);
        let mut slots = [Slot::EMPTY; SOUNDS];
        for (to, (path, sound, slot)) in slots.iter_mut().zip(parts) {
            let number = self.project.sample(&path);
            let number = number.ok_or_else(|| io::Error::other("too many samples"))?;
            let sample = if self.bank[number].channels > 0 {
                number as u16 + 1
            } else {
                self.add(&path, sound)
            };
            *to = Slot { sample, ..slot };
        }
        if kind == KEYS && slots.iter().all(|slot| slot.low == 0 && slot.high == 127) {
            kit::zones(&mut slots);
        }
        let on = &mut self.project.tracks[track];
        self.tried = Some(Tried {
            track,
            name,
            kind: on.kind,
            own: on.own,
            slots: on.slots,
            preset: on.preset,
            mute: on.mute,
        });
        // What is being tried is heard, whatever is muted or soloed.
        on.mute = 0;
        // The simulator's presets aren't all files, so only their names go here.
        on.preset = SamplePath::new(&format!("{shown}.json")).unwrap_or(SamplePath::EMPTY);
        (on.kind, on.own, on.slots) = (kind, own, slots);
        self.untidy = true;
        Ok(())
    }

    /// Show the open folder, and put the highlighted preset on the track while nothing else
    /// plays.
    pub fn serve_presets(&mut self, ui: &mut Ui) {
        if ui.picks_samples() {
            return self.serve_samples(ui);
        }
        let shelf = self.library.shelf();
        let beside: Vec<&str> = shelf.beside.iter().map(String::as_str).collect();
        let entries: Vec<(&str, Entry)> = shelf
            .entries
            .iter()
            .map(|(name, entry)| (name.as_str(), *entry))
            .collect();
        let first = first_shown(self.library.at, entries.len());
        ui.set_presets(&Listing {
            path: &shelf.path,
            beside: &beside,
            here: shelf.here,
            entries: &entries[first..(first + SHOWN).min(entries.len())],
            first,
            count: entries.len(),
            at: self.library.at,
            tries: true,
        });
        let wanted = ui.audition().filter(|_| !self.engine.playing());
        let name = wanted.and_then(|(track, entry)| {
            let (name, _) = self.library.preset(entry)?;
            Some((track, name.to_string()))
        });
        let tried = self.tried.as_ref();
        if tried.map(|tried| (tried.track, tried.name.clone())) != name {
            self.stop_trying();
            if !self.engine.playing() {
                self.tidy();
            }
            if let Some((track, entry)) = wanted {
                if let Err(why) = self.try_preset(track, entry) {
                    ui.say(&format!("Not loaded: {why}"));
                }
            }
        }
        ui.set_trial(if self.tried.is_some() {
            Trial::Ready
        } else {
            Trial::None
        });
    }

    /// The simulator has no card to browse for single samples: it lists those it has read,
    /// and doesn't try them on the pads.
    fn sample_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.sounds.keys().cloned().collect();
        names.sort();
        names.truncate(ENTRIES);
        names
    }

    fn serve_samples(&mut self, ui: &mut Ui) {
        self.stop_trying();
        let names = self.sample_names();
        let entries: Vec<(&str, Entry)> = names
            .iter()
            .map(|name| (name.rsplit('/').next().unwrap_or(name), Entry::Sample))
            .collect();
        let first = first_shown(self.library.at, entries.len());
        ui.set_presets(&Listing {
            path: "Card",
            beside: &["Card"],
            here: 0,
            entries: &entries[first..(first + SHOWN).min(entries.len())],
            first,
            count: entries.len(),
            at: self.library.at,
            tries: false,
        });
    }

    fn load_single(&mut self, ui: &mut Ui, add: bool) -> Option<String> {
        let names = self.sample_names();
        let path = names.get(self.library.at)?;
        let (track, chosen) = (ui.track(), ui.sample_target());
        let number = self.project.sample(path)?;
        if self.bank[number].channels == 0 {
            let sound = self.sounds.get(path)?.clone();
            self.add(path, sound);
        }
        let root = sample::note_in_name(path).unwrap_or(60);
        let looped = self.bank[number].loop_end > 0;
        let to = &mut self.project.tracks[track];
        match kit::put_sample(to, chosen, number as u16 + 1, root, looped, add) {
            Ok(sound) => {
                if to.kind == SAMPLER {
                    slices::cut(to, &self.bank[number], &self.data);
                }
                ui.choose_sound(track, sound);
                self.untidy = true;
                Some("Loaded".into())
            }
            Err(why) => Some(format!("Not loaded: {why}")),
        }
    }

    /// Do what the preset browser asks for.
    pub fn preset(&mut self, ui: &mut Ui, ask: PresetAsk) -> Option<String> {
        let track = ui.track();
        match ask {
            PresetAsk::Highlight(entry) if ui.picks_samples() => self.library.at = entry,
            PresetAsk::Load if ui.picks_folder() => {
                return Some("A folder is only loaded on the bento".to_string());
            }
            PresetAsk::Load | PresetAsk::Replace | PresetAsk::KeepBoth if ui.picks_samples() => {
                return self.load_single(ui, ask == PresetAsk::KeepBoth);
            }
            _ if ui.picks_samples() => {}
            PresetAsk::Load => {
                if self.tried.is_none() {
                    let entry = self.library.at;
                    if let Err(why) = self.try_preset(track, entry) {
                        return Some(format!("Not loaded: {why}"));
                    }
                }
                let tried = self.tried.take()?;
                return Some(format!("Loaded {}", tried.name));
            }
            PresetAsk::Save | PresetAsk::Replace | PresetAsk::KeepBoth => {
                return self.save_preset(ui, ask);
            }
            _ => self.library.walk(ask),
        }
        None
    }

    /// Keep the track's sounds in the open folder.
    fn save_preset(&mut self, ui: &mut Ui, ask: PresetAsk) -> Option<String> {
        self.stop_trying();
        let number = ui.track();
        let track = &self.project.tracks[number];
        let (kind, own) = (track.kind, track.own);
        let parts: Vec<Part> = track
            .slots
            .iter()
            .filter_map(|slot| {
                let sample = usize::from(slot.sample).checked_sub(1)?;
                let path = self.project.samples[sample].as_str();
                let sound = self.sounds.get(path)?.clone();
                Some((path.to_string(), sound, *slot))
            })
            .collect();
        let mut name = ui.typed_name().to_string();
        if self.library.has(&name) {
            match ask {
                PresetAsk::Save => {
                    ui.preset_taken(&name);
                    return None;
                }
                PresetAsk::KeepBoth => {
                    name = (2..)
                        .map(|n| format!("{name} {n}"))
                        .find(|name| !self.library.has(name))?;
                }
                _ => {}
            }
        }
        let source = Source::Made(parts);
        let path = SamplePath::new(&format!("{name}.json"));
        self.project.tracks[number].preset = path.unwrap_or(SamplePath::EMPTY);
        self.library.put(name.clone(), Preset { kind, own, source });
        Some(format!("Saved {name}, until the window closes"))
    }
}

/// The WAVs of a folder, in the order people mean.
pub fn sounds_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    files.retain(|path| {
        path.file_name()
            .is_some_and(|name| kit::is_sound(&name.to_string_lossy()))
    });
    files.sort_by(|left, right| kit::order(&left.to_string_lossy(), &right.to_string_lossy()));
    Ok(files)
}

/// A text for a name on the screen.
pub fn named(name: &str) -> shokado_proto::ui::Text {
    let mut text = shokado_proto::ui::Text::EMPTY;
    let _ = std::fmt::Write::write_str(&mut text, name);
    text
}
