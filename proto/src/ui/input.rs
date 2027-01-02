//! What buttons, pads and taps do.

use super::buttons::{DOWN, LEFT, PLAY, REC, RIGHT, STOP, UP};
use super::pages::arrange;
use super::played;
use super::split;
use super::*;
use crate::project::Sends;
use crate::resample;
use crate::sidechain;
use crate::system::PadLevels;
use crate::ui::keyboard::For;
use crate::{effects, instrument, slices};

impl Ui {
    /// A button went down or up.
    pub fn button(&mut self, button: usize, down: bool, studio: &mut Studio) {
        self.splash_until = 0;
        self.used();
        self.hands.touched();
        let was = self.buttons_down;
        self.buttons_down = was & !(1 << button) | u16::from(down) << button;
        let both = 1 << STOP | 1 << PLAY;
        if self.buttons_down & both != both {
            self.stock_since = None;
        } else if self.stock_since.is_none() {
            self.stock_since = Some(self.now);
        }
        if !down {
            self.button_up(button);
        } else if let Some(page) = Page::of_button(button) {
            self.open_page(button, page, studio.project);
        } else {
            self.held_used = true;
            self.press(button, studio);
        }
    }

    fn open_page(&mut self, button: usize, page: Page, project: &Project) {
        (self.asking, self.menu_open) = (None, false);
        self.question = None;
        self.stop_naming();
        if self.selection.on {
            self.toggle_select();
        }
        (self.view, self.drawer_until) = (View::Project, 0);
        if self.page == page {
            self.next_tab(project);
        } else {
            (self.held, self.held_used) = (Some((button, self.page, 0)), false);
            self.page = page;
        }
    }

    fn button_up(&mut self, button: usize) {
        if button == REC && self.rec_held.take() == Some(false) {
            self.recording = !self.recording;
        }
        if let Some((_, before, held)) = self.held.filter(|held| held.0 == button) {
            if self.held_used || held >= HOLD_MS {
                self.page = before;
            }
            self.held = None;
        }
    }

    /// The buttons that don't open a page.
    fn press(&mut self, button: usize, studio: &mut Studio) {
        match button {
            LEFT | RIGHT if self.rec_held.is_some() => {
                self.rec_held = Some(true);
                let redo = button == RIGHT;
                self.request = Some(if redo { Request::Redo } else { Request::Undo });
            }
            UP | DOWN => self.up_down(button == UP, studio),
            LEFT | RIGHT => self.sideways(if button == LEFT { -1 } else { 1 }, studio),
            // With Rec held: keep what was just played.
            PLAY if self.rec_held.is_some() => {
                self.rec_held = Some(true);
                self.question = Some(Question::Keep);
            }
            // Acts when it is let go, as it may be half of undo or redo.
            REC => self.rec_held = Some(false),
            PLAY => self.start_playing(self.recording, studio),
            STOP => {
                if studio.engine.playing() {
                    studio.engine.stop();
                } else {
                    self.playhead = 0;
                    studio.engine.silence();
                }
            }
            _ => {}
        }
    }

    /// Start the sequencer from the playhead, unless it runs or a preset is being tried.
    pub(super) fn start_playing(&mut self, count_in: bool, studio: &mut Studio) {
        if studio.engine.playing() || self.browsing() {
            return;
        }
        studio.engine.set_click(self.extras.click);
        self.played.clear();
        studio.engine.play(studio.project, self.page == Page::Song);
        if count_in {
            studio.engine.count_in();
        }
        if self.playhead > 0 {
            studio.engine.seek(studio.project, self.playhead * BAR);
        }
    }

    /// The last `bars` bars of what a track played become a pattern of its own, which then
    /// takes over.
    pub(super) fn keep_played(&mut self, bars: u32, studio: &mut Studio) {
        let now = played::now(studio.engine);
        let Some(track) = self.played.track(now, bars, self.track) else {
            self.say("Nothing was played while it ran");
            return;
        };
        let playing = studio.engine.pattern(track);
        let patterns = &mut studio.project.tracks[track].patterns;
        let Some(number) = played::empty_after(patterns, playing) else {
            self.say("No empty pattern on that track");
            return;
        };
        let on_grid = self.extras.timing() == Timing::Grid;
        let what = (now, bars, track);
        self.played
            .keep(what, on_grid, studio.project.swing, &mut patterns[number]);
        studio.engine.queue(track, number);
        let message = text(format_args!(
            "Kept as pattern {} of track {}",
            number + 1,
            track + 1
        ));
        self.say(message.as_str());
    }

    pub(super) fn choose_track(&mut self, track: usize) {
        // Choosing a track where they are all shown puts all pads back on one.
        if self.page == Page::Tracks {
            self.split = split::Split::NONE;
        }
        (self.track, self.note) = (track, None);
        (self.press, self.last_tap) = (None, None);
    }

    /// The octave on the Tracks page, the scene on Launch, a list where there is one,
    /// elsewhere the track.
    fn up_down(&mut self, up: bool, studio: &mut Studio) {
        match self.page {
            Page::Inst if self.tab() == PRESETS_TAB => {
                self.highlight(if up { -1 } else { 1 });
            }
            Page::Proj if self.tab() == PROJECTS_TAB => {
                self.pick_project(if up { -1 } else { 1 });
            }
            Page::Proj if self.tab() == SETUP_TAB && self.view == View::Project => {
                self.setup_row = u8::from(!up);
            }
            Page::Tracks => {
                let moved = self.move_half(up, studio.project);
                if !moved && pads(studio.project.tracks[self.track].kind) == 0 {
                    self.shift_octave(if up { 1 } else { -1 });
                }
            }
            Page::Seq => {
                let number = studio.engine.pattern(self.track);
                self.step_rows(up, studio.project, number);
            }
            // A row of the tiles.
            Page::Scene => self.move_scene(if up { -8 } else { 8 }, studio.project),
            _ => {
                let step = if up { TRACKS - 1 } else { 1 };
                self.choose_track((self.track + step) % TRACKS);
            }
        }
    }

    fn move_scene(&mut self, by: isize, project: &Project) {
        let last = usize::from(project.scene_count).max(1) - 1;
        self.scene = self.scene.saturating_add_signed(by).min(last);
    }

    fn shift_octave(&mut self, by: i8) {
        let octave = &mut self.octave[self.track];
        *octave = (*octave + by).clamp(-3, 4);
        let message = text(format_args!("Octave {octave}"));
        self.say(message.as_str());
    }

    /// Left and Right move through tracks, steps, bars, lists or octaves.
    fn sideways(&mut self, by: isize, studio: &mut Studio) {
        let moved = |at: usize, count: usize| at.saturating_add_signed(by).min(count.max(1) - 1);
        let project = &studio.project;
        match self.page {
            Page::Seq => {
                let number = studio.engine.pattern(self.track);
                self.step_bar(by > 0, project, number);
            }
            Page::Tracks | Page::Launch => {
                let track = moved(self.track, TRACKS);
                self.choose_track(track);
            }
            Page::Scene => self.move_scene(by, project),
            Page::Song => self.part = moved(self.part, usize::from(project.song_len)),
            Page::Proj => self.pick_project(by),
            Page::Inst if self.tab() == PRESETS_TAB => self.browse(by),
            _ if pads(project.tracks[self.track].kind) > 0 => {
                let track = &project.tracks[self.track];
                let count = if track.kind == SAMPLER {
                    slices::count(track)
                } else {
                    PADS
                };
                let slot = &mut self.chosen[self.track];
                *slot = moved(usize::from(*slot), count) as u8;
            }
            _ => self.shift_octave(by as i8),
        }
    }

    /// A pad went down with this velocity, or up with 0.
    pub fn pad(&mut self, pad: usize, velocity: u8, studio: &mut Studio) {
        let down = velocity > 0;
        if self.pads[pad].down == down {
            return;
        }
        self.used();
        self.hands.touched();
        self.pads[pad].down = down;
        self.splash_until = 0;
        if !down {
            self.release(pad, studio);
            return;
        }
        self.held_used = true;
        if self.page == Page::Proj && self.view == View::Pads {
            self.pad_at = pad;
        }
        let column = pad % 8;
        match self.page {
            Page::Mixer if pad < 8 => self.toggle_mute(column, studio.project),
            Page::Mixer => {
                self.soloed ^= 1 << column;
                self.apply_mutes(studio.project);
            }
            Page::Launch if pad < PATTERNS => studio.engine.queue(self.track, pad),
            Page::Scene => self.launch_scene(pad, studio),
            Page::Song => arrange::add_part(self, studio.project, pad),
            Page::Fx if self.effect_slot() == TRACKS => {}
            Page::Tracks | Page::Inst | Page::Seq | Page::Fx => {
                self.play_pad(pad, velocity, studio)
            }
            Page::Launch | Page::Proj => {}
        }
    }

    fn play_pad(&mut self, pad: usize, velocity: u8, studio: &mut Studio) {
        if self.awaits_preview(studio.engine) {
            return;
        }
        let (track, key) = self.voice(studio.project, pad);
        self.played_half(pad);
        self.pads[pad] = self.sound(track, key, velocity, studio);
    }

    /// Start a note of a track, and record it if that is on. What holds it is kept until
    /// [`Ui::silence`].
    pub(super) fn sound(
        &mut self,
        track: usize,
        key: u8,
        velocity: u8,
        studio: &mut Studio,
    ) -> Pad {
        self.row_key[track] = key;
        if studio.project.tracks[track].kind == DRUMS {
            self.chosen[track] = key.saturating_sub(FIRST_PAD).min(PADS as u8 - 1);
        } else if let Some(slot) = studio.project.tracks[track].slot_for(key, velocity) {
            self.chosen[track] = slot as u8;
        }
        studio.engine.note_on(
            &crate::engine::Source {
                project: studio.project,
                bank: studio.bank,
                data: studio.data,
                streamed: crate::stream::Streamed::NONE,
            },
            track,
            key,
            velocity,
        );
        let noted = studio.engine.playing().then(|| {
            let now = played::now(studio.engine);
            self.played.down(now, track, key, velocity)
        });
        let mut recorded = None;
        if self.recording {
            let went_down = studio.engine.ticks();
            recorded = studio
                .engine
                .record(studio.project, track, (key, velocity), self.extras.timing())
                .map(|(pattern, start)| (pattern, start, went_down));
        }
        Pad {
            down: true,
            sounding: Some((track as u8, key)),
            recorded,
            noted,
        }
    }

    fn release(&mut self, pad: usize, studio: &mut Studio) {
        let held = core::mem::replace(&mut self.pads[pad], Pad::UP);
        self.silence(held, studio);
    }

    /// Let go of a note, and give a recorded one its length.
    pub(super) fn silence(&mut self, held: Pad, studio: &mut Studio) {
        let Some((track, key)) = held.sounding else {
            return;
        };
        studio.engine.note_off(
            &crate::engine::Source {
                project: studio.project,
                bank: studio.bank,
                data: studio.data,
                streamed: crate::stream::Streamed::NONE,
            },
            usize::from(track),
            key,
        );
        if let Some(place) = held.noted.filter(|_| studio.engine.playing()) {
            self.played.up(place, played::now(studio.engine), key);
        }
        let recorded = held.recorded.filter(|_| studio.engine.playing());
        if let Some((pattern, start, since)) = recorded {
            let held = studio.engine.ticks().saturating_sub(since);
            // On the grid, in whole steps.
            let held = match self.extras.timing() {
                Timing::Grid => ((held + STEP / 2) / STEP).max(1) * STEP,
                Timing::Played => held.max(1),
            };
            let pattern = &mut studio.project.tracks[usize::from(track)].patterns[pattern];
            let length = held.min(pattern.ticks()) as u16;
            let count = usize::from(pattern.count).min(NOTES);
            if let Some(note) = pattern.notes[..count]
                .iter_mut()
                .find(|note| note.key == key && note.start == start)
            {
                note.length = length;
            }
        }
    }

    pub(super) fn toggle_mute(&mut self, track: usize, project: &mut Project) {
        self.muted ^= 1 << track;
        self.apply_mutes(project);
    }

    fn toggle_solo(&mut self, track: usize, project: &mut Project) {
        self.soloed ^= 1 << track;
        self.apply_mutes(project);
    }

    /// A tap on the screen.
    pub fn touch(&mut self, x: i32, y: i32, studio: &mut Studio) {
        self.touch_down(x, y, studio);
        self.touch_up(studio);
    }

    /// A finger landed on the screen.
    pub fn touch_down(&mut self, x: i32, y: i32, studio: &mut Studio) {
        self.used();
        self.hands.finger(true);
        if self.now < self.splash_until {
            self.splash_until = 0;
            return;
        }
        let found = self.areas[..self.area_count]
            .iter()
            .rev()
            .find(|(area, _)| area.holds(x, y));
        if let Some(&(_, tap)) = found {
            self.held_used = true;
            self.tap(tap, (x, y), studio);
        }
        self.grab_waveform((x, y), studio);
    }

    /// The finger on the screen moved.
    pub fn touch_move(&mut self, x: i32, y: i32, studio: &mut Studio) {
        self.used();
        self.drag_roll((x, y), studio);
        self.drag_fader(y, studio.project);
        self.draw_on_lane((x, y), studio);
        self.drag_waveform(x, studio);
    }

    /// The finger is gone.
    pub fn touch_up(&mut self, studio: &mut Studio) {
        self.hands.finger(false);
        self.release_roll(studio);
        self.drop_stray_moves(studio);
        self.pencil = None;
        self.fader = None;
        self.grab = None;
        self.end_navigating();
    }

    /// One shot, gate, loop and round again, for the chosen sound.
    fn next_mode(&mut self, project: &mut Project) {
        let chosen = usize::from(self.chosen[self.track]);
        let track = &mut project.tracks[self.track];
        let mode = (track.slots[chosen].mode + 1) % (REPITCH + 1);
        if track.kind == SAMPLER {
            // All slices, as nobody wants to set each of them.
            let used = track.slots.iter_mut().filter(|slot| slot.sample != 0);
            used.for_each(|slot| slot.mode = mode);
        } else {
            let together = |n: &usize| track.kind == DRUMS && n % PADS == chosen;
            for n in (0..SOUNDS).filter(together) {
                track.slots[n].mode = mode;
            }
            track.slots[chosen].mode = mode;
        }
    }

    /// The metronome on or off, at once. It is saved with the volumes, so that nothing is
    /// written to the card while it plays.
    fn switch_click(&mut self, studio: &mut Studio) {
        self.extras.click.on = !self.extras.click.on;
        studio.engine.set_click(self.extras.click);
        self.volumes_turned = Some(self.now);
    }

    fn tap(&mut self, tap: Tap, at: (i32, i32), studio: &mut Studio) {
        // Anything chosen, or a tap beside it, closes the menu.
        self.menu_open = tap == Tap::Menu && !self.menu_open;
        match tap {
            Tap::Menu | Tap::Nothing => {}
            Tap::Click => self.switch_click(studio),
            Tap::Tab(tab) => (self.tabs[self.page as usize], self.view) = (tab, View::Project),
            Tap::Track(track) => self.tap_track(usize::from(track)),
            Tap::Split => self.toggle_split(),
            Tap::Mute(track) => self.toggle_mute(usize::from(track), studio.project),
            Tap::Solo(track) => self.toggle_solo(usize::from(track), studio.project),
            Tap::MixRow(row) => self.take_fader(row, at, studio.project),
            Tap::Level(number) => self.take_level(number, at, studio.project),
            Tap::Slot(slot) => self.chosen[self.track] = slot,
            Tap::Voicing(voicing) => studio.project.tracks[self.track].voicing = voicing,
            Tap::Filter(kind) => self.choose_filter(kind, studio.project),
            Tap::Note(pad) => self.choose_note(usize::from(pad), studio.project),
            Tap::Slices => self.choose_slice(at.0, studio),
            Tap::Zoom(closer) => self.zoom_by(closer, studio),
            Tap::Cut(at_hits) => {
                let own = &mut studio.project.tracks[self.track].own;
                own[instrument::SLICE_AT_HITS] = u16::from(at_hits);
                self.cut_slices(studio);
            }
            Tap::Switch(_) | Tap::Model(_) => self.tap_own(tap, studio.project),
            Tap::Make(kind) => self.make(kind, studio.project),
            Tap::StepBack => self.request = Some(Request::StepBack),
            Tap::Chords | Tap::Arp | Tap::Hold => self.tap_play(tap, studio.project),
            Tap::Keep(what) => self.tap_keep(what, studio.project),
            Tap::Mode => self.next_mode(studio.project),
            Tap::LoadSample => self.pick_sample(self.chosen[self.track], false),
            Tap::LoadFolder => self.pick_sample(self.chosen[self.track], true),
            Tap::LoadTable(table) => self.pick_sample(table, false),
            Tap::Preset(track) => {
                self.choose_track(usize::from(track));
                (self.page, self.tabs[Page::Inst as usize]) = (Page::Inst, PRESETS_TAB as u8);
            }
            Tap::MasterEffects => {
                (self.page, self.tabs[Page::Fx as usize]) = (Page::Fx, 1);
            }
            Tap::Grid => self.press_roll(at, studio),
            Tap::Ruler => self.press_ruler(at, studio),
            Tap::Row(key) if self.selection.on => {
                let number = studio.engine.pattern(self.track);
                let pattern = &studio.project.tracks[self.track].patterns[number];
                self.selection
                    .toggle_row((self.track, number), pattern, key);
            }
            Tap::Row(key) => self.choose_key(key, studio.project),
            Tap::Cell { track, pattern } => {
                self.choose_track(usize::from(track));
                studio
                    .engine
                    .queue(usize::from(track), usize::from(pattern));
            }
            Tap::Send(tap) => self.tap_sends(tap, studio.project),
            Tap::Insert(_)
            | Tap::ChangeEffect(_)
            | Tap::ToggleEffect(_)
            | Tap::PingPong(_)
            | Tap::SideTrack(_)
            | Tap::SideSound(_) => self.tap_effect(tap, studio.project),
            Tap::Record | Tap::Stems => self.tap_take(tap, studio),
            Tap::Scene(_)
            | Tap::SaveScene
            | Tap::OverwriteScene
            | Tap::RenameScene
            | Tap::Part(_)
            | Tap::AddPart
            | Tap::DuplicatePart
            | Tap::PartLeft
            | Tap::PartRight
            | Tap::RemovePart => arrange::tap(self, tap, studio),
            Tap::Ask(PresetAsk::Load) if self.tap_load_sample(studio.project) => {}
            Tap::Folder(_) | Tap::Entry(_) | Tap::Ask(_) | Tap::CancelSave => self.tap_presets(tap),
            Tap::Select => self.toggle_select(),
            Tap::Notes(action) => self.note_action(action, studio),
            Tap::CopyPattern => self.copy_pattern(studio),
            Tap::PastePattern => self.paste_pattern(studio, false),
            Tap::Question(edit) => self.question = Some(edit),
            Tap::Jam => self.toggle_jam(studio),
            Tap::Fill => studio.engine.filling = !studio.engine.filling,
            Tap::KeepFaults => self.keep_faults(studio),
            Tap::Source(_) | Tap::Lane(_) | Tap::ClearLane(_) => self.tap_matrix(tap, at, studio),
            Tap::Dismiss => self.question = None,
            Tap::Key(_)
            | Tap::KeySpace
            | Tap::KeyShift
            | Tap::KeyBack
            | Tap::KeyClear
            | Tap::KeyCancel
            | Tap::KeyDone
            | Tap::ReplaceProject
            | Tap::OtherName
            | Tap::RenameTrack => self.tap_keyboard(tap, studio.project),
            Tap::LaneRow(row) => self.choose_lane(row.into()),
            Tap::Touch(_) | Tap::ClearMoves | Tap::ClearNotes => self.tap_touch(tap, studio),
            Tap::Choose(strength) => self.answer(strength, studio),
            _ => self.tap_project(tap),
        }
    }

    /// The slice at this column of the sampler's waveform.
    fn choose_slice(&mut self, x: i32, studio: &Studio) {
        let track = &studio.project.tracks[self.track];
        let at = self.moment_at(x, studio);
        // A zoomed waveform doesn't jump to the slice that was tapped.
        self.hold_view(studio);
        let slices = &track.slots[..slices::count(track)];
        let found = slices.iter().rposition(|slice| slice.start <= at);
        self.chosen[self.track] = found.unwrap_or(0) as u8;
    }

    /// Ask for another instrument on the track, made out of what is there.
    fn make(&mut self, kind: u8, project: &Project) {
        let slot = &project.tracks[self.track].slots[usize::from(self.chosen[self.track])];
        if kind != WAVETABLE && slot.sample == 0 {
            self.say("There is no sample here");
        } else {
            (self.request, self.tabs[Page::Inst as usize]) = (Some(Request::Make(kind)), 0);
        }
    }

    /// A note under a multisample: its sample is the chosen one.
    fn choose_note(&mut self, pad: usize, project: &Project) {
        let key = self.key(project, pad);
        self.row_key[self.track] = key;
        if let Some(slot) = project.tracks[self.track].slot_for(key, 100) {
            self.chosen[self.track] = slot as u8;
        }
    }

    /// A switch of the kind of instrument, or a resonator's model.
    fn tap_own(&mut self, tap: Tap, project: &mut Project) {
        let own = &mut project.tracks[self.track].own;
        match tap {
            Tap::Switch(setting) => own[usize::from(setting)] ^= 1,
            Tap::Model(model) => own[instrument::MODEL] = model.into(),
            _ => {}
        }
    }

    fn tap_play(&mut self, tap: Tap, project: &mut Project) {
        let play = &mut project.tracks[self.track].play;
        match tap {
            Tap::Chords => play.chords = !play.chords,
            Tap::Arp => play.arp = !play.arp,
            _ => play.hold = !play.hold,
        }
    }

    /// The page for recording what is played (#69), and its two choices.
    fn choose_take(&mut self, tap: Tap) {
        match tap {
            Tap::ResampleFrom => self.take_source = (self.take_source + 1) % (TRACKS as u8 + 1),
            Tap::ResampleLength => {
                self.take_length = (self.take_length + 1) % resample::LENGTHS.len();
            }
            _ => self.view = View::Resample,
        }
    }

    /// Write the accidents of the time round that is playing, or played last, into the
    /// pattern, and turn the knob off, so that what was heard stays (#97).
    fn keep_faults(&mut self, studio: &mut Studio) {
        let round = studio.engine.round(studio.project, self.track, 0);
        let pattern = studio.engine.pattern(self.track);
        let track = &mut studio.project.tracks[self.track];
        if track.fault == 0 {
            self.say("This track has no faults: see Mixer");
            return;
        }
        let (changed, left_out) = crate::fault::keep(track, self.track, pattern, round);
        track.fault = 0;
        let message = match left_out {
            0 => text(format_args!("Kept {changed} notes. Fault is off")),
            _ => text(format_args!(
                "Kept {changed}, too many kinds for {left_out}"
            )),
        };
        self.say(message.as_str());
    }

    /// "Start" and "Export stems" of the Resample screen.
    fn tap_take(&mut self, tap: Tap, studio: &mut Studio) {
        if tap == Tap::Stems {
            self.ask_for_stems(studio);
        } else {
            self.record_take(studio);
        }
    }

    fn ask_for_stems(&mut self, studio: &mut Studio) {
        if studio.engine.playing() {
            self.say("Stop playing first");
            return;
        }
        (self.view, self.request) = (View::Project, Some(Request::ExportStems));
    }

    fn record_take(&mut self, studio: &mut Studio) {
        let bars = resample::LENGTHS[self.take_length];
        studio.engine.take.arm(self.take_source, bars);
        self.view = View::Project;
        if studio.engine.take.state() != resample::State::Armed {
            self.say("No memory to record into");
        } else if studio.engine.playing() {
            self.say("Records from the next bar");
        } else {
            self.say("Records from Play");
        }
    }

    fn tap_effect(&mut self, tap: Tap, project: &mut Project) {
        if let Tap::SideTrack(n) | Tap::SideSound(n) = tap {
            self.insert = usize::from(n);
            let slot = self.effect_slot();
            let key = project.inserts[slot][self.insert].key;
            project.inserts[slot][self.insert].key = match tap {
                Tap::SideTrack(_) => next_key_track(key),
                _ => next_key_sound(project, key),
            };
            return;
        }
        let (Tap::Insert(n) | Tap::ChangeEffect(n) | Tap::ToggleEffect(n) | Tap::PingPong(n)) = tap
        else {
            return;
        };
        self.insert = usize::from(n);
        let mut new = project.inserts[self.effect_slot()][self.insert];
        match tap {
            Tap::ChangeEffect(_) => {
                self.question = Some(Question::Effect);
                return;
            }
            Tap::ToggleEffect(_) => new.on = !new.on,
            Tap::PingPong(_) => new.ping_pong = !new.ping_pong,
            _ => return,
        }
        self.put_insert(new, project);
    }

    /// Peaks, and what is tapped of the two sends.
    fn tap_sends(&mut self, tap: SendTap, project: &mut Project) {
        match tap {
            SendTap::Page => {
                (self.page, self.tabs[Page::Fx as usize]) = (Page::Fx, FX_SENDS_TAB as u8);
            }
            SendTap::ReverbType => self.question = Some(Question::ReverbType),
            SendTap::DelayType => self.question = Some(Question::DelayType),
            _ => switch(&mut project.sends, tap, project.tempo),
        }
    }

    /// Change the chosen insert, unless it might take more time than there is (#48).
    pub(super) fn put_insert(&mut self, new: Insert, project: &mut Project) -> bool {
        let at = (self.effect_slot(), self.insert);
        let fits = effects::fits(&project.inserts, at, new);
        if fits {
            project.inserts[at.0][at.1] = new;
        } else {
            let name = effects::NAMES[usize::from(new.kind) % effects::NAMES.len()];
            self.say(text(format_args!("No time left for {name}")).as_str());
        }
        fits
    }

    pub(super) fn pick_project(&mut self, by: isize) {
        let last = self.project_count.max(1) - 1;
        self.project_at = self.project_at.saturating_add_signed(by).min(last);
    }

    /// Leave the open project for another one, asking first if that would lose changes.
    fn leave_for(&mut self, next: Request) {
        if self.changed {
            self.view = View::Ask(next);
        } else {
            self.go_on(next);
        }
    }

    /// Another idea takes the place of the project: without asking, if it is an idea that
    /// nothing was done to.
    fn another_idea(&mut self, next: Request) {
        if self.idea {
            (self.view, self.request) = (View::Project, Some(next));
        } else {
            self.leave_for(next);
        }
    }

    /// Do what was waiting behind the question about unsaved changes. Another project
    /// shows itself on Song.
    fn go_on(&mut self, next: Request) {
        if matches!(next, Request::Open(_) | Request::New) {
            (self.tabs[Page::Proj as usize], self.projects_shown) = (0, false);
            self.keep = 0;
        }
        (self.view, self.request) = (View::Project, Some(next));
    }

    fn tap_project(&mut self, tap: Tap) {
        match tap {
            Tap::Project(n) => self.project_at = usize::from(n),
            Tap::Load if self.project_count > 0 => self.leave_for(Request::Open(self.project_at)),
            Tap::Delete if self.project_count > 0 => {
                self.asking = Some(Request::Delete(self.project_at));
            }
            Tap::New => self.leave_for(Request::New),
            Tap::Idea if self.from_idea => self.view = View::Idea,
            Tap::Idea => self.another_idea(Request::Idea(0)),
            Tap::KeepPart(part) => self.keep ^= 1 << part,
            // With parts kept the project stays, so nothing is lost that was asked to stay.
            Tap::NewIdea if self.keep != 0 => {
                (self.view, self.request) = (View::Project, Some(Request::Idea(self.keep)));
            }
            Tap::NewIdea => self.another_idea(Request::Idea(0)),
            Tap::LastIdea if self.idea_back => self.another_idea(Request::IdeaBack),
            Tap::Save => self.request = Some(Request::Save),
            Tap::SaveCopy => self.request = Some(Request::SaveCopy),
            // A project that was never saved is named by saving it.
            Tap::Rename if self.project_name.as_str().is_empty() => {
                self.request = Some(Request::Save);
            }
            Tap::Rename => {
                let name = self.project_name;
                self.name_for(For::Rename, name.as_str());
            }
            Tap::Done => self.view = View::Project,
            Tap::Resample | Tap::ResampleFrom | Tap::ResampleLength => self.choose_take(tap),
            Tap::ResetMonitor => self.extras.monitor.reset(),
            Tap::ShowPads => {
                self.view = View::Pads;
                self.extras.highest = [0; 16];
            }
            Tap::PickPad(n) => self.pad_at = usize::from(n),
            Tap::ResetPads => {
                self.extras.levels = [PadLevels::DEFAULT; 16];
                self.system_changed = true;
            }
            Tap::SaveFirst | Tap::Discard => {
                let View::Ask(next) = self.view else {
                    return;
                };
                self.go_on(next);
                if tap == Tap::SaveFirst {
                    (self.request, self.then) = (Some(Request::Save), Some(next));
                }
            }
            Tap::SaveTemplate => self.request = Some(Request::SaveTemplate),
            Tap::SetupRow(row) => self.setup_row = row,
            Tap::Recover => (self.recovery, self.request) = (None, Some(Request::Recover)),
            Tap::ForgetRecovery => {
                (self.recovery, self.request) = (None, Some(Request::ForgetRecovery));
            }
            Tap::Card => self.leave_for(Request::CardMode),
            Tap::Read => self.missing = None,
            Tap::Answer(yes) => {
                let asked = self.asking.take();
                if yes {
                    self.request = asked;
                }
            }
            _ => {}
        }
    }

    /// Which pair of inserts the FX page shows.
    pub(super) fn effect_slot(&self) -> usize {
        if self.tabs[Page::Fx as usize] == 1 {
            TRACKS
        } else {
            self.track
        }
    }
}

/// What a finger holds on the Mixer.
#[derive(Debug, Clone, Copy)]
enum Held {
    /// The volume of a track.
    Volume(usize),
    /// A band of a track's EQ.
    Band(usize, usize),
    /// What a track sends to the reverb or the delay, or its fault: the row of the Sends tab.
    Share(usize, u8),
    /// What a send gives back, its place in [`Sends::returns`].
    Return(usize),
    /// How loud the headphones are.
    Master,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Fader {
    held: Held,
    /// Where the finger went down, and what the setting was then.
    from: (i32, i32),
}

impl Ui {
    /// Choose what the knobs turn, and take hold of the one under the finger (#176).
    fn take_fader(&mut self, row: u8, (x, y): (i32, i32), project: &Project) {
        self.mix_row = row;
        let track = (x / crate::ui::draw::COLUMN).clamp(0, TRACKS as i32 - 1) as usize;
        let held = match (self.shown_tab(project), row) {
            (0, 0) => Held::Volume(track),
            (EQ_TAB, 5..=7) => Held::Band(track, usize::from(row - 5)),
            (SENDS_TAB, 2..=4) => Held::Share(track, row),
            _ => return,
        };
        self.take(held, y, project);
    }

    /// Take hold of a level of the Master tab.
    fn take_level(&mut self, number: u8, (_, y): (i32, i32), project: &Project) {
        let held = match number {
            0 => Held::Return(0),
            1 => Held::Return(3),
            _ => Held::Master,
        };
        self.take(held, y, project);
    }

    fn take(&mut self, held: Held, y: i32, project: &Project) {
        let value = match held {
            Held::Volume(track) => i32::from(project.tracks[track].volume),
            Held::Band(track, band) => i32::from(project.sends.eq[track][band]),
            Held::Share(track, 2) => i32::from(project.sends.reverb[track]),
            Held::Share(track, 3) => i32::from(project.sends.delay[track]),
            Held::Share(track, _) => i32::from(project.tracks[track].fault),
            Held::Return(place) => i32::from(project.sends.returns[place]),
            Held::Master => i32::from(self.extras.master),
        };
        self.fader = Some(Fader {
            held,
            from: (y, value),
        });
    }

    /// Up is more. It moves from where it was, so a touch alone changes nothing.
    fn drag_fader(&mut self, y: i32, project: &mut Project) {
        let Some(Fader {
            held,
            from: (from_y, value),
        }) = self.fader
        else {
            return;
        };
        let up = from_y - y;
        // How far up `value` of 0 to `most` is after this much of a drag of `long` pixels.
        let moved = |most: i32, long: i32| (value + up * most / long).clamp(0, most) as u8;
        match held {
            // The fader is 250 pixels long.
            Held::Volume(track) => project.tracks[track].volume = moved(200, 250),
            Held::Band(track, band) => {
                project.sends.eq[track][band] = (value + up).clamp(-100, 100) as i8;
            }
            Held::Share(track, row) => {
                // All of the way is about as far as two rows are high.
                let share = moved(100, 250);
                match row {
                    2 => project.sends.reverb[track] = share,
                    3 => project.sends.delay[track] = share,
                    _ => project.tracks[track].fault = share,
                }
            }
            // As long as their meters are.
            Held::Return(place) => project.sends.returns[place] = moved(100, 290),
            Held::Master => {
                let master = moved(100, 214);
                if master != self.extras.master {
                    self.extras.master = master;
                    self.volumes_turned = Some(self.now);
                }
            }
        }
    }
}

/// Off, then each track as a whole.
fn next_key_track(key: u8) -> u8 {
    match sidechain::heard(key) {
        None => sidechain::code(0, None),
        Some((track, _)) if track + 1 < TRACKS => sidechain::code(track + 1, None),
        Some(_) => 0,
    }
}

/// All of a kit, then each of its pads that has a sound.
fn next_key_sound(project: &Project, key: u8) -> u8 {
    let Some((track, pad)) = sidechain::heard(key) else {
        return key;
    };
    let from = pad.map_or(0, |pad| pad + 1);
    let next = (from..PADS).find(|pad| project.tracks[track].slots[*pad].sample != 0);
    sidechain::code(track, next)
}

/// Peaks on the Mixer's Master tab, and the switches of the sends.
fn switch(sends: &mut Sends, tap: SendTap, tempo: u16) {
    let switch = match tap {
        SendTap::Peaks => &mut sends.loud,
        SendTap::PingPong => &mut sends.ping_pong,
        SendTap::Freeze => &mut sends.freeze,
        _ => {
            sends.returns[4] = effects::other_unit(sends.returns[4], tempo);
            return;
        }
    };
    *switch ^= true;
}
