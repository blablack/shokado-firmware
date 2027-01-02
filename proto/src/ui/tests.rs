//! What the controls do, without looking at the picture.

use super::buttons::{self, FX, INST, LAUNCH, MIXER, PLAY, PROJ, SCENE, SEQ, STOP};
use super::canvas::{self, rgb, Canvas, Rect};
use super::presets::{first_shown, Listing, SHOWN};
use super::saver::Screen;
use super::*;
use crate::controls::Controls;
use crate::engine::{SampleInfo, EMPTY_BANK};
use crate::history::History;
use crate::modulation::{CUTOFF, LANE_A, VELOCITY};
use crate::project::boxed;
use crate::system::{PadLevels, START_LAST, START_TEMPLATE};
use crate::when;

struct Setup {
    ui: Box<Ui>,
    engine: Box<Engine>,
    project: Box<Project>,
    bank: Bank,
    data: Vec<i16>,
    picture: Vec<u16>,
    now: u32,
}

impl Setup {
    /// A kit of 16 sounds on every track, and two scenes.
    fn new() -> Self {
        let mut project = boxed();
        let mut bank = EMPTY_BANK;
        let number = project.sample("/Kits/A/Kick.wav").unwrap();
        bank[number] = SampleInfo {
            start: 0,
            frames: 100,
            channels: 1,
            ..SampleInfo::default()
        };
        for track in &mut project.tracks {
            for slot in &mut track.slots {
                slot.sample = number as u16 + 1;
            }
        }
        project.scene_count = 2;
        project.scenes[1] = [1; TRACKS];
        Self {
            ui: Box::new(Ui::new()),
            engine: Box::new(Engine::new()),
            project,
            bank,
            data: vec![1000; 100],
            picture: vec![0; WIDTH * HEIGHT],
            now: 0,
        }
    }

    fn with<R>(&mut self, work: impl FnOnce(&mut Ui, &mut Studio) -> R) -> R {
        let mut studio = Studio {
            engine: &mut self.engine,
            project: &mut self.project,
            bank: &self.bank,
            data: &self.data,
        };
        work(&mut self.ui, &mut studio)
    }

    fn draw(&mut self) {
        let mut picture = core::mem::take(&mut self.picture);
        let mut canvas = Canvas::new(&mut picture, WIDTH, HEIGHT);
        self.with(|ui, studio| ui.draw(&mut canvas, studio));
        self.picture = picture;
    }

    fn press(&mut self, button: usize) {
        self.with(|ui, studio| ui.button(button, true, studio));
        self.with(|ui, studio| ui.button(button, false, studio));
    }

    /// Let this many moments of sound go by.
    fn hear(&mut self, moments: usize) {
        let source = crate::engine::Source {
            project: &self.project,
            bank: &self.bank,
            data: &self.data,
            streamed: crate::stream::Streamed::NONE,
        };
        for _ in 0..moments {
            self.engine.next(&source);
        }
    }

    fn pad(&mut self, pad: usize) {
        self.with(|ui, studio| ui.pad(pad, 100, studio));
        self.with(|ui, studio| ui.pad(pad, 0, studio));
    }

    /// Tap the middle of whatever does this.
    fn tap(&mut self, tap: Tap) {
        self.draw();
        let areas = &self.ui.areas[..self.ui.area_count];
        let area = areas
            .iter()
            .find(|area| area.1 == tap)
            .unwrap_or_else(|| panic!("{tap:?} is not on the screen"))
            .0;
        let (x, y) = area.middle();
        self.with(|ui, studio| ui.touch(x, y, studio));
    }

    /// The middle of a sixteenth on a row of a kit's notes, rows counted from the top.
    fn cell(step: i32, row: i32) -> (i32, i32) {
        (150 + step * 70 + 35 + step / 2, 28 + row * 29 + 14)
    }

    /// A finger goes down, over to another place, and up.
    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.draw();
        self.with(|ui, studio| ui.touch_down(from.0, from.1, studio));
        self.with(|ui, studio| ui.touch_move(to.0, to.1, studio));
        self.with(|ui, studio| ui.touch_up(studio));
    }

    fn notes(&self) -> Vec<(u16, u16, u8)> {
        let notes = self.project.tracks[0].patterns[0].notes().iter();
        notes
            .map(|note| (note.start, note.length, note.key))
            .collect()
    }

    /// Turn a knob with the drawer already open.
    fn turn(&mut self, knob: usize, steps: i32) {
        self.with(|ui, studio| ui.knob(knob, 1, studio));
        self.with(|ui, studio| ui.knob(knob, steps, studio));
    }

    /// Time passes, with the frames that a running program draws.
    fn wait(&mut self, ms: u32) {
        let until = self.now + ms;
        while self.now < until {
            self.now = (self.now + 10).min(until);
            self.ui.frame(self.now);
        }
    }
}

#[test]
fn every_page_and_tab_draws() {
    let mut setup = Setup::new();
    for button in [
        buttons::TRACKS,
        INST,
        SEQ,
        LAUNCH,
        buttons::SONG,
        MIXER,
        FX,
        PROJ,
    ] {
        for _ in 0..4 {
            setup.press(button);
            setup.draw();
            assert_eq!(setup.ui.page(), Page::of_button(button).unwrap());
            assert!(
                setup.ui.area_count < AREAS,
                "no room for more places to tap"
            );
        }
    }
}

#[test]
fn a_held_page_button_goes_back() {
    let mut setup = Setup::new();
    setup.press(MIXER);
    assert_eq!(setup.ui.page(), Page::Mixer);
    setup.with(|ui, studio| ui.button(SEQ, true, studio));
    setup.wait(HOLD_MS);
    setup.with(|ui, studio| ui.button(SEQ, false, studio));
    assert_eq!(setup.ui.page(), Page::Mixer);
    // Also a short hold in which something else was done.
    setup.with(|ui, studio| ui.button(SEQ, true, studio));
    setup.pad(0);
    setup.with(|ui, studio| ui.button(SEQ, false, studio));
    assert_eq!(setup.ui.page(), Page::Mixer);
}

#[test]
fn a_tap_adds_a_note_and_two_take_it_away() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.draw();
    // Fourteen rows of a kit's sixteen: the third sound is the twelfth from the top.
    let (x, y) = Setup::cell(5, 11);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    let step = STEP as u16;
    assert_eq!(setup.notes(), [(5 * step, step, FIRST_PAD + 2)]);
    // The knobs change the note just made.
    setup.turn(4, -5);
    assert_eq!(setup.project.tracks[0].patterns[0].notes()[0].velocity, 90);
    setup.turn(5, 2);
    assert_eq!(setup.notes(), [(5 * step, 4 * step, FIRST_PAD + 2)]);
    // One tap later selects it, a second one right after takes it away.
    setup.wait(1000);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    assert_eq!(setup.notes().len(), 1);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    assert!(setup.notes().is_empty());
}

#[test]
fn a_new_note_can_be_dragged_at_once_and_is_never_doubled() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.draw();
    let (x, y) = Setup::cell(0, 13);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    let step = STEP as u16;
    setup.drag((x, y), Setup::cell(2, 13));
    assert_eq!(setup.notes(), [(2 * step, step, FIRST_PAD)]);
    // Grid 1/8: a tap beside the note, in the step of the grid where it starts.
    setup.wait(1000);
    setup.turn(7, -1);
    let beside = Setup::cell(3, 13);
    setup.draw();
    setup.with(|ui, studio| ui.touch(beside.0, beside.1, studio));
    assert_eq!(setup.notes().len(), 1);
}

#[test]
fn notes_are_dragged_and_resized() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.draw();
    let (x, y) = Setup::cell(0, 13);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    let step = STEP as u16;
    setup.wait(1000);
    // Two steps later and one sound up.
    setup.drag((x - 20, y), Setup::cell(2, 12));
    assert_eq!(setup.notes(), [(2 * step, step, FIRST_PAD + 1)]);
    // Its right end, three steps on.
    let (x, y) = Setup::cell(2, 12);
    setup.drag((x + 25, y), (x + 235, y));
    assert_eq!(setup.notes(), [(2 * step, 4 * step, FIRST_PAD + 1)]);
}

#[test]
fn a_held_note_is_changed_and_stays() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.draw();
    let (x, y) = Setup::cell(0, 13);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    setup.wait(1000);
    setup.with(|ui, studio| ui.touch_down(x, y, studio));
    // With a finger on it, the first turn already counts.
    setup.with(|ui, studio| ui.knob(6, -5, studio));
    setup.with(|ui, studio| ui.touch_up(studio));
    assert_eq!(setup.project.tracks[0].patterns[0].notes()[0].chance, 75);
    // That was no tap, so the next one doesn't take it away.
    setup.with(|ui, studio| ui.touch(x, y, studio));
    assert_eq!(setup.notes().len(), 1);
}

#[test]
fn the_end_marker_sets_the_length_and_the_roll_scrolls() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    setup.press(SEQ);
    // Two bars across: the marker of one bar is in the middle.
    setup.drag((670, 14), (1270, 14));
    assert_eq!(setup.project.tracks[0].patterns[0].steps, 32);
    // Right goes on by a bar, Left back.
    setup.press(buttons::RIGHT);
    setup.draw();
    setup.with(|ui, studio| ui.touch(100, 40, studio));
    assert_eq!(u32::from(setup.notes()[0].0), BAR);
    setup.press(buttons::LEFT);
    // Dragging empty space scrolls the other way, and adds nothing.
    setup.drag((900, 200), (300, 200));
    assert_eq!(setup.notes().len(), 1);
    setup.draw();
    setup.with(|ui, studio| ui.touch(200, 40, studio));
    assert!(u32::from(setup.notes()[1].0) > BAR);
    // Up goes an octave up.
    let key = setup.notes()[1].2;
    setup.press(buttons::UP);
    setup.wait(1000);
    setup.draw();
    setup.with(|ui, studio| ui.touch(300, 40, studio));
    assert_eq!(setup.notes()[2].2, key + 12);
}

#[test]
fn pads_play_on_the_notes_page() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.with(|ui, studio| ui.pad(3, 100, studio));
    assert_eq!(setup.ui.sounding(3), Some((0, FIRST_PAD + 3)));
    assert!(setup.notes().is_empty());
}

#[test]
fn a_slow_page_is_no_held_button() {
    let mut setup = Setup::new();
    setup.press(MIXER);
    setup.with(|ui, studio| ui.button(SEQ, true, studio));
    // The program was busy for a second, then saw the button let go.
    setup.now += 1200;
    setup.ui.frame(setup.now);
    setup.with(|ui, studio| ui.button(SEQ, false, studio));
    assert_eq!(setup.ui.page(), Page::Seq);
}

#[test]
fn the_first_nudge_only_opens_the_drawer() {
    let mut setup = Setup::new();
    setup.with(|ui, studio| ui.knob(6, 5, studio));
    assert!(setup.ui.drawer_open());
    assert_eq!(setup.project.tempo, 1200);
    setup.with(|ui, studio| ui.knob(6, 5, studio));
    assert_eq!(setup.project.tempo, 1250);
    setup.wait(DRAWER_MS);
    assert!(!setup.ui.drawer_open());
}

#[test]
fn microsd_mode_saves_first_if_asked_to() {
    let mut setup = Setup::new();
    setup.ui.set_project("One", true);
    for _ in 0..4 {
        setup.press(PROJ); // the fourth time: its Bento tab
    }
    // Coming to the tab has the card's free room counted.
    assert_eq!(setup.ui.take_request(), Some(Request::CardRoom));
    setup.tap(Tap::Menu);
    setup.tap(Tap::Card);
    assert_eq!(setup.ui.take_request(), None, "asked first");
    setup.tap(Tap::SaveFirst);
    assert_eq!(setup.ui.take_request(), Some(Request::Save));
    assert_eq!(setup.ui.take_request(), Some(Request::CardMode));
}

#[test]
fn deleting_a_project_is_asked_about() {
    let mut setup = Setup::new();
    setup.ui.set_projects(["One", "Two"].into_iter());
    setup.press(PROJ);
    setup.press(PROJ); // its Projects tab, which asks for the names
    assert_eq!(setup.ui.take_request(), Some(Request::Projects));
    setup.press(buttons::DOWN);
    setup.tap(Tap::Delete);
    setup.tap(Tap::Answer(false));
    assert_eq!(setup.ui.take_request(), None, "kept");
    setup.tap(Tap::Delete);
    // Moving on in the list while it asks doesn't change what was asked about.
    setup.press(buttons::UP);
    setup.tap(Tap::Answer(true));
    assert_eq!(setup.ui.take_request(), Some(Request::Delete(1)));
}

#[test]
fn unsaved_changes_are_asked_about() {
    let mut setup = Setup::new();
    setup.ui.set_projects(["One", "Two"].into_iter());
    setup.ui.set_project("One", true);
    setup.press(PROJ);
    setup.press(PROJ);
    assert_eq!(setup.ui.take_request(), Some(Request::Projects));
    setup.press(buttons::DOWN);
    setup.tap(Tap::Load);
    setup.tap(Tap::Done);
    assert_eq!(setup.ui.take_request(), None, "cancelled");
    setup.tap(Tap::Load);
    setup.tap(Tap::SaveFirst);
    assert_eq!(setup.ui.take_request(), Some(Request::Save));
    assert_eq!(setup.ui.take_request(), Some(Request::Open(1)));
    // When saving fails, nothing is thrown away.
    setup.press(PROJ); // back to the list, from Song
    assert_eq!(setup.ui.take_request(), Some(Request::Projects));
    setup.tap(Tap::New);
    setup.tap(Tap::SaveFirst);
    assert_eq!(setup.ui.take_request(), Some(Request::Save));
    setup.ui.give_up();
    assert_eq!(setup.ui.take_request(), None);
}

#[test]
fn missing_samples_are_named() {
    let mut setup = Setup::new();
    for name in ["Snare drum.wav", "A very long name of a hat.wav", "Tom.wav"] {
        setup.project.sample(&format!("/Kits/A/{name}")).unwrap();
    }
    setup.with(|ui, studio| ui.opened(studio));
    let (title, line) = setup.ui.missing.expect("three weren't loaded");
    assert_eq!(title.as_str(), "3 samples are missing");
    assert_eq!(
        line.as_str(),
        "Snare drum.wav, A very long name of a hat.wav and 1 more"
    );
    setup.tap(Tap::Read);
    assert!(setup.ui.missing.is_none());

    setup.project.sample_count = 1;
    setup.with(|ui, studio| ui.opened(studio));
    assert!(setup.ui.missing.is_none(), "all of it is there");
}

#[test]
fn a_track_takes_a_typed_name_and_an_empty_one_gives_it_back() {
    let mut setup = Setup::new();
    for (typed, kept) in [(Some(b'A'), "A"), (None, "")] {
        setup.press(buttons::TRACKS);
        setup.tap(Tap::Menu);
        setup.tap(Tap::RenameTrack);
        setup.tap(Tap::KeyClear);
        if let Some(letter) = typed {
            setup.tap(Tap::Key(letter));
        }
        setup.tap(Tap::KeyDone);
        assert_eq!(setup.project.track_names[0].as_str(), kept);
    }
}

#[test]
fn a_bento_left_alone_shows_the_saver_and_then_nothing() {
    let mut setup = Setup::new();
    let start = 5_000;
    setup.ui.frame(start);
    for (minutes, screen) in [(1, Screen::Page), (2, Screen::Saver), (5, Screen::Dark)] {
        setup.ui.frame(start + minutes * 60_000);
        assert_eq!(setup.ui.screen(), screen, "after {minutes} minutes");
        setup.draw();
    }
    // A pad wakes it, and plays.
    setup.pad(0);
    assert_eq!(setup.ui.screen(), Screen::Page);
    // Never is never.
    (setup.ui.extras.saver_after, setup.ui.extras.off_after) = (0, 0);
    setup.ui.frame(start + 3_600_000);
    assert_eq!(setup.ui.screen(), Screen::Page);
}

#[test]
fn a_scenes_mix_is_the_projects() {
    let mut setup = Setup::new();
    setup.project.tracks[2].volume = 40;
    setup.project.tracks[2].pan = -30;
    setup.project.sends.reverb[2] = 70;
    setup.with(|ui, studio| ui.keep_sound(1, studio.project));
    setup.project.tracks[2].volume = 100;
    setup.project.tracks[2].pan = 0;
    setup.project.sends.reverb[2] = 0;
    // As after opening the saved project: the screens are new.
    setup.with(|ui, studio| ui.opened(studio));
    setup.with(|ui, studio| ui.launch_scene(1, studio));
    setup.with(|ui, studio| ui.follow(studio));
    let track = &setup.project.tracks[2];
    assert_eq!((track.volume, track.pan), (40, -30));
    assert_eq!(setup.project.sends.reverb[2], 70);
}

#[test]
fn presets_are_browsed_by_folder() {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Tab(PRESETS_TAB as u8));
    setup.ui.set_presets(&Listing {
        tries: true,
        path: "Presets / Bass",
        beside: &["Bass", "Keys"],
        here: 0,
        entries: &[
            ("Analog", Entry::Folder),
            ("Sub", Entry::Multisample),
            ("Pluck", Entry::Kit),
        ],
        first: 0,
        count: 3,
        at: 0,
    });
    assert_eq!(setup.ui.audition(), None, "a folder can't be played");
    setup.press(buttons::DOWN);
    assert_eq!(setup.ui.audition(), Some((0, 1)));
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Highlight(1)))
    );
    setup.press(buttons::LEFT);
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Up))
    );
    setup.tap(Tap::Entry(0));
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Into(0)))
    );
    setup.tap(Tap::Ask(PresetAsk::Load));
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Load))
    );
    assert_eq!(setup.ui.audition(), None, "back on the sound");
}

#[test]
fn a_long_folder_is_held_around_the_highlight() {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Tab(PRESETS_TAB as u8));
    let first = first_shown(300, ENTRIES);
    setup.ui.set_presets(&Listing {
        tries: true,
        path: "Presets",
        beside: &["Presets"],
        here: 0,
        entries: &[("Loop", Entry::Kit); SHOWN],
        first,
        count: ENTRIES,
        at: 300,
    });
    assert_eq!(setup.ui.audition(), Some((0, 300)));
    assert!(setup.ui.holds_entries(300));
    assert!(!setup.ui.holds_entries(0), "it has to be given again");
    assert!(!setup.ui.holds_entries(ENTRIES - 1));
    setup.draw();
    assert_eq!(first_shown(0, ENTRIES), 0);
    assert_eq!(first_shown(ENTRIES - 1, ENTRIES), ENTRIES - SHOWN);
    assert_eq!(first_shown(2, 3), 0);
}

#[test]
fn the_list_stays_while_the_next_folder_is_read() {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Tab(PRESETS_TAB as u8));
    // It asks for the folder as it comes up, before anything is listed.
    setup.ui.take_request();
    let beside = ["Bass", "Keys", "Pads"];
    setup.ui.set_presets(&Listing {
        tries: true,
        path: "Presets / Bass",
        beside: &beside,
        here: 0,
        entries: &[("Sub", Entry::Multisample)],
        first: 0,
        count: 1,
        at: 0,
    });
    for knob_at in [1, 2] {
        setup.turn(0, 1);
        assert_eq!(
            setup.ui.take_request(),
            Some(Request::Preset(PresetAsk::Beside(knob_at)))
        );
        // The program hasn't read it yet.
        setup
            .ui
            .set_reading("Presets / Keys", Some((&beside, knob_at)));
        assert_eq!(
            setup.ui.audition(),
            None,
            "what is listed is the last one's"
        );
        setup.tap(Tap::Entry(0));
        assert_eq!(setup.ui.take_request(), None);
    }
}

#[test]
fn a_single_sample_is_picked_in_the_browser() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[10].sample = 0;
    setup.press(INST);
    setup.tap(Tap::Slot(10));
    setup.tap(Tap::LoadSample);
    assert!(setup.ui.picks_samples());
    assert_eq!(setup.ui.sample_target(), 10);
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Show))
    );
    setup.ui.set_presets(&Listing {
        tries: true,
        path: "Card",
        beside: &["Card"],
        here: 0,
        entries: &[("Kits", Entry::Folder), ("Kick.wav", Entry::Sample)],
        first: 0,
        count: 2,
        at: 1,
    });
    assert_eq!(setup.ui.audition(), Some((0, 1)));
    setup.draw();
    // The pad is empty, so nothing is asked.
    setup.tap(Tap::Ask(PresetAsk::Load));
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Load))
    );
    assert!(setup.ui.picks_samples(), "the program still has to do it");
    // On a pad with a sound: replace it, or add an alternative.
    setup.ui.take_request();
    setup.tap(Tap::Slot(0));
    setup.tap(Tap::LoadSample);
    setup.ui.take_request();
    setup.tap(Tap::Ask(PresetAsk::Load));
    assert_eq!(setup.ui.take_request(), None, "asks first");
    setup.tap(Tap::Ask(PresetAsk::KeepBoth));
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::KeepBoth))
    );
    assert!(setup.ui.picks_samples(), "the program still has to do it");
    assert_eq!(setup.ui.take_request(), None);
    assert!(!setup.ui.picks_samples(), "back on the sound");
    // Leaving the page with the question open drops it.
    setup.tap(Tap::LoadSample);
    setup.tap(Tap::Ask(PresetAsk::Load));
    setup.ui.take_request();
    setup.press(buttons::TRACKS);
    setup.ui.take_request();
    assert!(!setup.ui.asks_about_pad());
}

#[test]
fn keys_get_a_piano_roll() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    setup.press(SEQ);
    setup.draw();
    setup.with(|ui, studio| ui.touch(300, 200, studio));
    assert_eq!(setup.project.tracks[0].patterns[0].count, 1);
    setup.wait(1000);
    setup.with(|ui, studio| ui.touch(300, 200, studio));
    setup.with(|ui, studio| ui.touch(300, 200, studio));
    assert_eq!(setup.project.tracks[0].patterns[0].count, 0);
}

#[test]
fn solo_silences_the_others_and_gives_mutes_back() {
    let mut setup = Setup::new();
    setup.press(MIXER);
    setup.tap(Tap::Mute(1));
    setup.tap(Tap::Solo(3));
    let muted: Vec<u8> = setup
        .project
        .tracks
        .iter()
        .map(|track| track.mute)
        .collect();
    assert_eq!(muted, [1, 1, 1, 0, 1, 1, 1, 1]);
    // The solo is saved apart from the mutes made by hand.
    let mut text = String::new();
    setup
        .ui
        .write_project(&mut setup.project, &mut text)
        .unwrap();
    let mut saved = boxed();
    crate::project_file::read(&mut saved, &text).unwrap();
    let muted: Vec<u8> = saved.tracks.iter().map(|track| track.mute).collect();
    assert_eq!(muted, [0, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(saved.solo, 1 << 3);
    assert_eq!(setup.project.tracks[0].mute, 1);
    assert_eq!(
        setup.project.solo, 0,
        "writing leaves the project as it was"
    );

    // Opened again, the solo is back, and taking it off leaves the mute made by hand.
    let mut again = Setup::new();
    crate::project_file::read(&mut again.project, &text).unwrap();
    again.with(|ui, studio| ui.opened(studio));
    assert_eq!(again.project.tracks[0].mute, 1);
    assert_eq!(again.project.tracks[3].mute, 0);
    again.press(MIXER);
    again.tap(Tap::Solo(3));
    assert_eq!(again.project.tracks[0].mute, 0);
    assert_eq!(again.project.tracks[1].mute, 1);
    setup.tap(Tap::Solo(3));
    let muted: Vec<u8> = setup
        .project
        .tracks
        .iter()
        .map(|track| track.mute)
        .collect();
    assert_eq!(muted, [0, 1, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_kits_choke_group_is_set_on_its_inst_page() {
    let mut setup = Setup::new();
    setup.press(INST);
    let mut turn = |steps| {
        setup.with(|ui, studio| ui.knob(6, steps, studio));
        setup.project.tracks[0].slots[0].choke
    };
    // The first nudge only opens the drawer.
    assert_eq!(turn(1), 0);
    assert_eq!(turn(1), 1);
    assert_eq!(turn(20), 8);
    assert_eq!(turn(-20), 0);
    assert_eq!(setup.project.tracks[0].slots[1].choke, 0, "only the chosen");
}

#[test]
fn a_pattern_is_made_longer_by_the_knob_while_its_end_is_held() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.draw();
    // The end of a bar is at the right edge of the ruler.
    setup.with(|ui, studio| ui.touch_down(1270, 12, studio));
    let mut turn = |steps| {
        setup.with(|ui, studio| ui.knob(5, steps, studio));
        setup.project.tracks[0].patterns[0].steps
    };
    assert_eq!(turn(1), 17, "by the grid, a sixteenth");
    assert_eq!(turn(1000), 512, "32 bars at most");
    assert_eq!(turn(-1000), 1);
}

#[test]
fn the_preset_browser_stops_the_song_and_takes_no_play() {
    let mut setup = Setup::new();
    setup.press(PLAY);
    setup.press(buttons::TRACKS);
    assert!(setup.engine.playing());
    setup.tap(Tap::Preset(0));
    setup.with(|ui, studio| ui.follow(studio));
    assert!(!setup.engine.playing());
    setup.press(PLAY);
    assert!(!setup.engine.playing());
    setup.press(SEQ);
    setup.press(PLAY);
    assert!(setup.engine.playing());
}

#[test]
fn the_progress_bar_fills_the_bottom_edge() {
    let lit = |done, all| {
        let mut picture = vec![0; WIDTH * HEIGHT];
        let mut canvas = Canvas::new(&mut picture, WIDTH, HEIGHT);
        draw_progress(&mut canvas, done, all);
        let above = &picture[..WIDTH * (HEIGHT - PROGRESS_HIGH)];
        assert!(above.iter().all(|&pixel| pixel == 0), "only the bottom");
        let row = &picture[WIDTH * (HEIGHT - 8)..][..WIDTH];
        row.iter().filter(|&&pixel| pixel == canvas::TEXT).count()
    };
    assert_eq!(lit(0, 10), 0);
    assert_eq!(lit(5, 10), 636);
    assert_eq!(lit(10, 10), 1272);
    assert_eq!(lit(3, 0), 0, "a project without samples");
}

#[test]
fn the_songs_loop_is_set_by_its_knobs() {
    let mut setup = Setup::new();
    setup.project.song_len = 4;
    setup.press(buttons::SONG);
    let mut turn = |knob, steps| {
        setup.with(|ui, studio| ui.knob(knob, steps, studio));
        setup.project.song_loop()
    };
    // The first nudge only opens the drawer.
    assert_eq!(turn(3, -1), (0, 4), "the whole song at first");
    assert_eq!(turn(3, -1), (0, 3));
    assert_eq!(turn(2, 9), (2, 3), "never past the end of it");
    assert_eq!(turn(3, 9), (2, 4));
    // That is the end, wherever it is.
    setup.project.song_len = 6;
    assert_eq!(setup.project.song_loop(), (2, 6));
}

#[test]
fn a_song_is_made_of_scenes() {
    let mut setup = Setup::new();
    setup.press(buttons::SONG);
    setup.pad(0);
    setup.pad(1);
    setup.pad(5); // there is no such scene
    setup.tap(Tap::PartLeft);
    let song = |setup: &Setup| -> Vec<u8> {
        setup.project.song[..usize::from(setup.project.song_len)]
            .iter()
            .map(|part| part.scene)
            .collect()
    };
    assert_eq!(song(&setup), [1, 0]);
    setup.tap(Tap::DuplicatePart);
    assert_eq!(song(&setup), [1, 1, 0]);
    setup.tap(Tap::RemovePart);
    setup.tap(Tap::RemovePart);
    assert_eq!(song(&setup), [1]);
    setup.press(PLAY);
    assert_eq!(setup.engine.part(), Some(0));
}

#[test]
fn a_scene_keeps_what_is_playing() {
    let mut setup = Setup::new();
    setup.press(LAUNCH);
    setup.tap(Tap::Cell {
        track: 4,
        pattern: 1, // what the second scene has
    });
    setup.press(SCENE);
    setup.tap(Tap::Menu);
    setup.tap(Tap::SaveScene);
    assert_eq!(setup.project.scene_count, 3);
    assert_eq!(setup.project.scenes[2], [0, 0, 0, 0, 1, 0, 0, 0]);
    // Scene is a page like the others. Held, it lets go back to where we were.
    setup.press(MIXER);
    setup.with(|ui, studio| ui.button(SCENE, true, studio));
    assert_eq!(setup.ui.page(), Page::Scene);
    setup.pad(1);
    setup.with(|ui, studio| ui.button(SCENE, false, studio));
    assert_eq!(setup.engine.pattern(0), 1);
    assert_eq!(setup.ui.page(), Page::Mixer);
    // Pressed alone it stays, and the chosen scene can be written over.
    setup.press(SCENE);
    assert_eq!(setup.ui.page(), Page::Scene);
    setup.tap(Tap::Menu);
    setup.tap(Tap::OverwriteScene);
    assert_eq!(setup.project.scenes[1], [1; TRACKS]);
}

#[test]
fn tracks_are_played_and_chosen() {
    let mut setup = Setup::new();
    setup.project.tracks[1].kind = KEYS;
    setup.pad(0);
    assert_eq!(setup.ui.track(), 0, "a pad plays, it doesn't choose");
    setup.press(buttons::UP);
    assert_eq!(setup.ui.octave[0], 0, "drums have no octaves");
    setup.press(buttons::RIGHT);
    assert_eq!(setup.ui.track(), 1);
    setup.press(buttons::UP);
    assert_eq!(setup.ui.octave[1], 1);
    setup.turn(6, 5);
    assert_eq!(setup.project.tempo, 1250);
    // The playhead is where Play starts.
    setup.with(|ui, studio| ui.knob(7, 2, studio));
    setup.press(PLAY);
    assert_eq!(setup.engine.ticks(), 2 * BAR);
}

#[test]
fn pads_play_while_on_the_effects() {
    let mut setup = Setup::new();
    setup.press(FX);
    setup.press(buttons::DOWN);
    setup.with(|ui, studio| ui.pad(9, 100, studio));
    assert_eq!(setup.ui.pads[9].sounding, Some((1, FIRST_PAD + 9)));
    setup.with(|ui, studio| ui.pad(9, 0, studio));
    assert_eq!(setup.ui.pads[9].sounding, None);
}

#[test]
fn stop_and_play_held_go_back_to_stock() {
    let mut setup = Setup::new();
    setup.with(|ui, studio| ui.button(STOP, true, studio));
    setup.with(|ui, studio| ui.button(PLAY, true, studio));
    setup.wait(STOCK_HOLD_MS - 1);
    assert_eq!(setup.ui.take_request(), None);
    setup.wait(1);
    assert_eq!(setup.ui.take_request(), Some(Request::BackToStock));
}

#[test]
fn proj_goes_round_its_four_tabs() {
    let mut setup = Setup::new();
    let shown = |setup: &mut Setup| {
        setup.draw();
        setup.ui.tabs[Page::Proj as usize]
    };
    for tab in [0, 1, 2, 3, 0] {
        setup.press(PROJ);
        assert_eq!(shown(&mut setup), tab);
    }
}

#[test]
fn another_project_shows_itself_on_song() {
    let mut setup = Setup::new();
    setup.ui.set_projects(["One", "Two"].into_iter());
    setup.press(PROJ);
    setup.press(PROJ);
    assert_eq!(setup.ui.take_request(), Some(Request::Projects));
    setup.turn(0, 1);
    setup.draw();
    setup.tap(Tap::Load);
    assert_eq!(setup.ui.take_request(), Some(Request::Open(1)));
    assert_eq!(setup.ui.tabs[Page::Proj as usize], 0);
}

#[test]
fn the_click_is_switched_on_song_and_keeps_its_volume() {
    let mut setup = Setup::new();
    setup.press(PROJ);
    setup.draw();
    setup.tap(Tap::Click);
    let click = setup.ui.extras.click;
    assert_eq!((click.on, click.level), (true, 50));
    assert_eq!(setup.ui.take_request(), None, "no write while playing");
    assert!(setup.ui.volumes_wait(0));
    setup.tap(Tap::Click);
    assert!(!setup.ui.extras.click.on);
}

#[test]
fn setup_turns_the_row_that_was_chosen() {
    let mut setup = Setup::new();
    for _ in 0..3 {
        setup.press(PROJ);
    }
    let knob = |setup: &mut Setup, knob, steps| {
        setup.with(|ui, studio| ui.knob(knob, steps, studio));
    };
    knob(&mut setup, 1, 1);
    assert_eq!(setup.ui.extras.saver_after, 5);
    knob(&mut setup, 5, 1);
    assert!(setup.ui.extras.mpe);
    setup.tap(Tap::SetupRow(1));
    knob(&mut setup, 1, 1);
    assert_eq!(setup.ui.extras.click.count_in, 1);
    setup.press(buttons::UP);
    knob(&mut setup, 1, 1);
    assert_eq!(setup.ui.extras.saver_after, 10);
    setup.press(buttons::DOWN);
    knob(&mut setup, 0, -20);
    assert_eq!(setup.ui.extras.click.level, crate::click::QUIETEST);
}

#[test]
fn the_lights_and_the_velocity_curve_wait_to_be_saved() {
    // Each on its own: turned on Setup, where the bento may be turned off right away.
    for (knob, steps) in [(0, 5), (3, -2), (4, 1)] {
        let mut setup = Setup::new();
        for _ in 0..3 {
            setup.press(PROJ);
        }
        assert!(!setup.ui.settings_wait());
        setup.with(|ui, studio| ui.knob(knob, steps, studio));
        assert!(setup.ui.settings_wait(), "knob {}", knob + 1);
        assert_eq!(setup.ui.take_request(), None, "no write on the page");
        setup.press(buttons::TRACKS);
        setup.wait(1);
        assert_eq!(setup.ui.take_request(), Some(Request::SaveSystem));
    }
}

#[test]
fn drawing_stays_inside_the_picture() {
    let mut pixels = vec![0; 20 * 10];
    let mut canvas = Canvas::new(&mut pixels, 20, 10);
    canvas.round(Rect::new(-50, -50, 200, 200), 8, 1);
    canvas.outline(Rect::new(-5, -5, 40, 40), 8, 4, 3);
    canvas.play_mark(Rect::new(15, 5, 13, 16), 5);
    canvas.dim(Rect::new(-3, -3, 100, 100));
    canvas.text(
        Rect::new(-7, -9, 300, 60),
        "Wide text, åäö",
        canvas::Face::B52,
        2,
        canvas::Align::Left,
    );
    canvas.fill(Rect::new(100, 100, -5, -5), 3);
    assert_eq!(rgb(0x00FF_FFFF), 0xFFFF);
}

#[test]
fn a_knob_on_setup_leaves_the_project_alone() {
    let mut setup = Setup::new();
    for _ in 0..3 {
        setup.press(PROJ);
    }
    setup.press(buttons::DOWN);
    setup.turn(5, 1);
    setup.turn(6, 1);
    assert_eq!(
        (setup.ui.extras.new_root, setup.ui.extras.new_scale),
        (2, 2)
    );
    assert_eq!((setup.project.root, setup.project.scale), (0, 0));
    setup.press(PROJ);
    setup.turn(5, 1);
    assert_eq!(setup.ui.extras.new_root, 2);
}

#[test]
fn the_root_and_scale_are_the_projects() {
    let mut setup = Setup::new();
    setup.press(PROJ);
    setup.turn(2, 3);
    setup.turn(3, 1);
    assert_eq!((setup.project.root, setup.project.scale), (4, 2));
}

#[test]
fn a_scene_brings_its_mix_back_when_its_patterns_start() {
    let mut setup = Setup::new();
    setup.press(SCENE);
    setup.tap(Tap::Menu);
    setup.tap(Tap::SaveScene);
    let saved = setup.project.scene_count - 1;
    setup.project.tracks[0].volume = 30;
    // Scenes without a saved mix leave it alone.
    setup.tap(Tap::Scene(0));
    assert_eq!(setup.project.tracks[0].volume, 30);
    setup.tap(Tap::Scene(saved));
    assert_eq!(setup.project.tracks[0].volume, 100);
    // Without the levels, the volume stays.
    setup.tap(Tap::Keep(1));
    setup.project.tracks[0].volume = 30;
    setup.tap(Tap::Scene(saved));
    assert_eq!(setup.project.tracks[0].volume, 30);
}

/// The screens of each kind of instrument, and what the buttons get to on the way.
fn every_screen(setup: &mut Setup, mut check: impl FnMut(&mut Setup)) {
    for button in [
        buttons::TRACKS,
        INST,
        SEQ,
        LAUNCH,
        SCENE,
        buttons::SONG,
        MIXER,
        FX,
        PROJ,
    ] {
        setup.press(button);
        check(setup);
    }
    // The other tabs of Proj, and the list of effects.
    for _ in 0..3 {
        setup.press(PROJ);
        check(setup);
    }
    setup.press(FX);
    setup.tap(Tap::ChangeEffect(0));
    check(setup);
    setup.tap(Tap::Dismiss);
    for kind in [KEYS, SAMPLER, GRANULAR, WAVETABLE] {
        setup.project.tracks[0].kind = kind;
        setup.press(INST);
        for _ in 0..5 {
            check(setup);
            setup.press(INST);
        }
    }
}

/// The bento draws the screen in strips. Together they must be the whole picture.
#[test]
fn strips_make_the_same_picture() {
    const ROWS: usize = 16;
    let mut setup = Setup::new();
    every_screen(&mut setup, |setup| {
        let mut whole = vec![0; WIDTH * HEIGHT];
        let mut strips = vec![0x1234; WIDTH * HEIGHT];
        let studio = Studio {
            engine: &mut setup.engine,
            project: &mut setup.project,
            bank: &setup.bank,
            data: &setup.data,
        };
        setup
            .ui
            .draw(&mut Canvas::new(&mut whole, WIDTH, HEIGHT), &studio);
        for (number, strip) in strips.chunks_mut(WIDTH * ROWS).enumerate() {
            let mut canvas = Canvas::strip(strip, WIDTH, number * ROWS);
            setup.ui.draw(&mut canvas, &studio);
        }
        assert!(whole == strips, "page {:?}", setup.ui.page());
        assert!(
            setup.ui.area_count < AREAS,
            "no room for more places to tap"
        );
    });
}

/// What the bento's blitter does, into a picture turned like its panel.
struct Turned {
    picture: Vec<u16>,
    letters: Vec<u8>,
    calls: usize,
}

impl Turned {
    /// The pixels of a box, in the order of the panel.
    fn at(rect: Rect) -> impl Iterator<Item = usize> {
        let on_screen = rect.x >= 0
            && rect.y >= 0
            && rect.wide > 0
            && rect.high > 0
            && rect.x + rect.wide <= WIDTH as i32
            && rect.y + rect.high <= HEIGHT as i32;
        assert!(on_screen, "{rect:?}");
        let (left, top) = (rect.x as usize, rect.y as usize);
        let (wide, high) = (rect.wide as usize, rect.high as usize);
        let first = (WIDTH - left - wide) * HEIGHT + top;
        (0..wide * high).map(move |n| first + n / high * HEIGHT + n % high)
    }
}

impl canvas::Painter for Turned {
    fn fill(&mut self, rect: Rect, color: u16) {
        self.calls += 1;
        for at in Self::at(rect) {
            self.picture[at] = color;
        }
    }

    fn letter(&mut self, letter: canvas::Letter, color: u16) {
        self.calls += 1;
        let high = letter.rect.high as usize;
        for (n, at) in Self::at(letter.rect).enumerate() {
            let part = self.letters[letter.first + n + n / high * letter.skip];
            assert_eq!(part % 17, 0);
            let percent = u32::from(part / 17) * 100;
            // `shade` rounds down, so give it the smallest that makes this part of 15.
            let under = self.picture[at];
            self.picture[at] = canvas::shade(color, under, percent.div_ceil(15));
        }
    }

    fn dim(&mut self, rect: Rect) {
        self.calls += 1;
        for at in Self::at(rect) {
            self.picture[at] = self.picture[at] >> 2 & 0x39E7;
        }
    }
}

/// The bento's blitter draws the screens too. It must come out the same.
#[test]
fn a_painter_makes_the_same_picture() {
    let mut turned = Turned {
        picture: vec![0; WIDTH * HEIGHT],
        letters: vec![0; canvas::LETTERS],
        calls: 0,
    };
    canvas::turn_letters(&mut turned.letters);
    // Painted with only what changed since the screen before.
    let mut kept = Turned {
        picture: vec![0; WIDTH * HEIGHT],
        letters: turned.letters.clone(),
        calls: 0,
    };
    let (mut prints, mut known) = (tiles::Prints::NONE, false);
    let mut ops = vec![tiles::Op::NONE; 16_384];
    let mut setup = Setup::new();
    let mut most = 0;
    let mut same = |setup: &mut Setup| {
        let mut whole = vec![0; WIDTH * HEIGHT];
        let studio = Studio {
            engine: &mut setup.engine,
            project: &mut setup.project,
            bank: &setup.bank,
            data: &setup.data,
        };
        let mut canvas = Canvas::new(&mut whole, WIDTH, HEIGHT);
        setup.ui.draw(&mut canvas, &studio);
        turned.calls = 0;
        let mut canvas = Canvas::painter(&mut turned, WIDTH, HEIGHT);
        setup.ui.draw(&mut canvas, &studio);
        for (at, pixel) in turned.picture.iter().enumerate() {
            let (x, y) = (WIDTH - 1 - at / HEIGHT, at % HEIGHT);
            let want = whole[y * WIDTH + x];
            assert_eq!(*pixel, want, "page {:?} at {x} {y}", setup.ui.page());
        }
        most = most.max(turned.calls);
        for again in [false, true] {
            kept.calls = 0;
            tiles::paint_changes(&mut prints, known, &mut ops, &mut kept, |canvas| {
                setup.ui.draw(canvas, &studio);
            });
            known = true;
            assert!(!again || kept.calls == 0, "nothing changed");
            assert!(kept.picture == turned.picture, "page {:?}", setup.ui.page());
        }
    };
    every_screen(&mut setup, &mut same);
    setup.press(PROJ);
    setup.tap(Tap::Menu);
    same(&mut setup);
    // With too little room for the list, all of it is painted.
    let studio = Studio {
        engine: &mut setup.engine,
        project: &mut setup.project,
        bank: &setup.bank,
        data: &setup.data,
    };
    kept.calls = 0;
    let mut little = [tiles::Op::NONE; 4];
    tiles::paint_changes(&mut prints, true, &mut little, &mut kept, |canvas| {
        setup.ui.draw(canvas, &studio);
    });
    assert!(kept.calls > 4 && kept.picture == turned.picture);
    println!("at most {most} boxes and letters");
}

#[test]
fn a_multisample_has_chords_and_an_arpeggiator() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    // Sample, Envelope, Filter, then Play.
    for _ in 0..4 {
        setup.press(INST);
    }
    setup.tap(Tap::Arp);
    assert!(setup.project.tracks[0].play.arp);
    assert!(!setup.project.tracks[0].play.chords);
    // Its values are on the screen, so the first turn counts.
    setup.with(|ui, studio| ui.knob(7, 10, studio));
    assert_eq!(setup.project.tracks[0].play.gate, 70);
    assert!(!setup.ui.drawer_open());
    setup.press(INST);
    assert_eq!(setup.ui.tab(), MOD_TAB);
}

#[test]
fn a_multisample_has_voices_and_glide() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    for _ in 0..4 {
        setup.press(INST);
    }
    setup.tap(Tap::Voicing(LEGATO));
    assert_eq!(setup.project.tracks[0].voicing, LEGATO);
    setup.with(|ui, studio| ui.knob(3, 20, studio));
    assert_eq!(setup.project.tracks[0].glide, 20);
    setup.with(|ui, studio| ui.knob(3, 500, studio));
    assert_eq!(setup.project.tracks[0].glide, 2000);
    setup.tap(Tap::Voicing(POLY));
    assert_eq!(setup.project.tracks[0].voicing, POLY);
}

/// A project file may hold more than the knobs can set.
#[test]
fn a_strum_and_a_glide_past_the_knobs_are_shown() {
    let mut setup = Setup::new();
    let track = &mut setup.project.tracks[0];
    (track.kind, track.glide, track.play.strum) = (KEYS, 65_530, 255);
    for _ in 0..4 {
        setup.press(INST);
    }
    setup.draw();
    for knob in 0..8 {
        setup.with(|ui, studio| ui.knob(knob, 5, studio));
    }
    setup.draw();
    assert!(setup.project.tracks[0].glide <= 10_000);
}

#[test]
fn any_touch_says_that_someone_is_there() {
    let mut setup = Setup::new();
    setup.ui.frame(1_000);
    setup.ui.frame(61_000);
    assert_eq!(setup.ui.left_alone(), 60_000);
    setup.with(|ui, studio| ui.touch(640, 200, studio));
    assert_eq!(setup.ui.left_alone(), 0);
    setup.ui.frame(62_000);
    assert_eq!(setup.ui.left_alone(), 1_000);
    setup.with(|ui, studio| ui.pad(0, 100, studio));
    assert_eq!(setup.ui.left_alone(), 0);
}

#[test]
fn envelope_and_filter_have_their_own_screens() {
    let mut setup = Setup::new();
    setup.project.tracks[0].slots[0].sample = 1;
    setup.press(INST);
    setup.press(INST);
    assert_eq!(setup.ui.tab(), ENVELOPE_TAB);
    // The values are on the screen, so the first turn counts and no drawer opens.
    setup.with(|ui, studio| ui.knob(2, -10, studio));
    assert_eq!(setup.project.tracks[0].slots[0].sustain, 80);
    assert!(!setup.ui.drawer_open());
    setup.press(INST);
    assert_eq!(setup.ui.tab(), FILTER_TAB);
    setup.tap(Tap::Filter(HIGH_PASS));
    setup.with(|ui, studio| ui.knob(1, -10, studio));
    let slots = &setup.project.tracks[0].slots;
    assert_eq!((slots[0].filter, slots[0].cutoff), (HIGH_PASS, 90));
    assert_eq!(slots[1].filter, NO_FILTER, "only the chosen sound of a kit");
    assert!(!setup.ui.drawer_open());
}

#[test]
fn a_tab_that_a_kit_lacks_shows_its_sample() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    for _ in 0..4 {
        setup.press(INST);
    }
    // The next track is a kit, which has nothing to play chords with.
    setup.press(buttons::DOWN);
    assert_eq!(setup.ui.shown_tab(&setup.project), 0);
    setup.turn(4, 5);
    let slot = setup.project.tracks[1].slots[0];
    assert_eq!(slot.volume, 110, "the knobs of the sample");
}

#[test]
fn the_second_chips_messages_work_the_screens() {
    let mut setup = Setup::new();
    let mut hands = bento::Hands::new();
    let mut said = String::new();
    let mut message = Controls::default();
    let mut send = |setup: &mut Setup, message: &Controls, said: &mut String| {
        setup.with(|ui, studio| hands.controls(message, ui, studio, said));
    };
    send(&mut setup, &message, &mut said);
    // A pad sounds once its push has been measured, as hard as the hardest of it.
    message.pads[2] = 40_000;
    send(&mut setup, &message, &mut said);
    message.pads[2] = 10_000;
    send(&mut setup, &message, &mut said);
    assert_eq!(said, "");
    send(&mut setup, &message, &mut said);
    assert_eq!(said, "# groove pad 3 D1 on track 1 velocity 127\r\n");
    message.pads[2] = 0;
    send(&mut setup, &message, &mut said);
    assert_eq!(setup.ui.sounding(2), None);
    // A knob turns by 3 degrees a step, also across 0.
    for degrees in [35_700, 0, 300] {
        message.knobs[6] = degrees;
        send(&mut setup, &message, &mut said);
    }
    // The first step only opens the drawer.
    assert_eq!(setup.project.tempo, 1220);
    message.buttons = 1 << MIXER;
    send(&mut setup, &message, &mut said);
    assert_eq!(setup.ui.page(), Page::Mixer);
    let lit = setup.with(|ui, studio| ui.lights(studio));
    let lights = bento::lights(&lit, 60);
    assert_eq!((lights.brightness, lights.buttons), (600, 1 << MIXER));
    assert!(lights.pads.iter().take(8).all(|pad| *pad != 0), "not muted");
}

/// Issue #28, with the readings of the user's bento.
#[test]
fn weak_readings_are_no_hit_and_a_stuck_pad_is_released() {
    let mut setup = Setup::new();
    let mut hands = bento::Hands::new();
    let mut said = String::new();
    setup.ui.extras.levels[3] = PadLevels::new(3_500, 3_500);
    let mut message = Controls::default();
    let mut send = |setup: &mut Setup, pads: &[(usize, u16)], said: &mut String| {
        message.pads = [0; 16];
        for &(pad, push) in pads {
            message.pads[pad] = push;
        }
        setup.with(|ui, studio| hands.controls(&message, ui, studio, said));
    };
    // A ghost on pad 4, and noise on another.
    for _ in 0..4 {
        send(&mut setup, &[(3, 3_005), (11, 935)], &mut said);
    }
    send(&mut setup, &[], &mut said);
    assert_eq!(said, "");
    // A soft tap on another pad still sounds.
    for _ in 0..3 {
        send(&mut setup, &[(2, 1_655)], &mut said);
    }
    assert!(said.starts_with("# groove pad 3 "), "{said}");
    // Pad 4 is let go, but keeps reading something: released, and ready for the next hit.
    for _ in 0..2 {
        said.clear();
        for _ in 0..3 {
            send(&mut setup, &[(3, 14_000)], &mut said);
        }
        assert!(said.starts_with("# groove pad 4 "), "{said}");
        send(&mut setup, &[(3, 2_750)], &mut said);
        assert_eq!(setup.ui.sounding(3), None);
    }
}

#[test]
fn the_pads_levels_are_set_on_their_own_screen_and_kept_on_leaving_it() {
    let mut setup = Setup::new();
    for _ in 0..3 {
        setup.press(buttons::PROJ);
    }
    // The menu, then its only entry.
    setup.tap(Tap::Menu);
    setup.tap(Tap::ShowPads);
    // The second row's fourth pad.
    setup.tap(Tap::PickPad(11));
    let knob = |setup: &mut Setup, knob, steps| {
        setup.with(|ui, studio| ui.knob(knob, steps, studio));
    };
    knob(&mut setup, 0, 25);
    knob(&mut setup, 1, 10);
    assert_eq!(setup.ui.extras.levels[11], PadLevels::new(3_500, 1_800));
    // Hitting a pad chooses it.
    setup.with(|ui, studio| ui.pad(3, 100, studio));
    knob(&mut setup, 0, -5);
    assert_eq!(setup.ui.extras.levels[3], PadLevels::new(500, 500));
    setup.wait(1);
    assert_eq!(setup.ui.take_request(), None);
    setup.press(buttons::TRACKS);
    setup.wait(1);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveSystem));
}

#[test]
fn turned_volumes_wait_to_be_saved() {
    let mut setup = Setup::new();
    setup.press(buttons::MIXER);
    setup.wait(1);
    assert!(!setup.ui.volumes_wait(0), "nothing was turned");
    setup.press(buttons::TRACKS);
    setup.turn(0, -5);
    setup.wait(1);
    assert!(setup.ui.extras.master < 100);
    assert!(!setup.ui.volumes_wait(3_000), "not while being turned");
    setup.wait(3_000);
    assert!(setup.ui.volumes_wait(3_000));
    setup.ui.settings_saved();
    assert!(!setup.ui.volumes_wait(0));
}

#[test]
fn a_zoomed_waveform_stays_at_what_is_turned_and_turns_finer() {
    let mut setup = Setup::new();
    let number = usize::from(setup.project.tracks[0].slots[0].sample) - 1;
    setup.bank[number].frames = 64_000;
    setup.press(buttons::INST);
    setup.turn(0, 30);
    let coarse = setup.project.tracks[0].slots[0].start;
    assert_eq!(coarse, 30 * 320, "a two hundredth of the sample each step");
    setup.wait(5_000);
    for _ in 0..3 {
        setup.tap(Tap::Zoom(true));
    }
    let view = setup.with(|ui, studio| ui.view_of(studio));
    assert_eq!((view.from, view.len), (5_600, 8_000), "around the start");
    setup.turn(0, 10);
    assert_eq!(setup.project.tracks[0].slots[0].start, coarse + 10 * 40);
    let view = setup.with(|ui, studio| ui.view_of(studio));
    assert_eq!(
        view.from + view.len / 2,
        coarse + 400,
        "the start is in the middle"
    );
    // The end, at the other side of the sample.
    setup.turn(1, -1);
    let view = setup.with(|ui, studio| ui.view_of(studio));
    assert_eq!((view.from, view.len), (56_000, 8_000));
    setup.wait(5_000);
    for _ in 0..20 {
        setup.tap(Tap::Zoom(true));
    }
    assert_eq!(
        setup.with(|ui, studio| ui.view_of(studio)).len,
        500,
        "no closer"
    );
    // Another track is shown whole.
    setup.press(buttons::TRACKS);
    setup.with(|ui, studio| ui.button(buttons::INST, true, studio));
    setup.with(|ui, _| ui.track = 1);
    let view = setup.with(|ui, studio| ui.view_of(studio));
    assert_eq!((view.from, view.len), (0, 64_000));
}

#[test]
fn two_fingers_zoom_the_waveform_and_one_moves_along_it() {
    let mut setup = Setup::new();
    let number = usize::from(setup.project.tracks[0].slots[0].sample) - 1;
    setup.bank[number].frames = 62_000;
    setup.press(buttons::INST);
    let view = |setup: &mut Setup| setup.with(|ui, studio| ui.view_of(studio));
    let pinch = |setup: &mut Setup, left, right| {
        setup.with(|ui, studio| ui.pinch(Some([(left, 150), (right, 150)]), studio));
    };
    setup.with(|ui, studio| ui.touch_down(560, 150, studio));
    pinch(&mut setup, 560, 720);
    // The moment between them, a quarter of the waveform and more.
    let under = setup.with(|ui, studio| ui.moment_at(640, studio));
    pinch(&mut setup, 520, 760);
    assert_eq!(view(&mut setup).len, 31_000, "once as far apart again");
    assert_eq!(setup.with(|ui, studio| ui.moment_at(640, studio)), under);
    pinch(&mut setup, 560, 720);
    assert_eq!(view(&mut setup).len, 62_000, "and back");
    pinch(&mut setup, 520, 760);
    setup.with(|ui, studio| ui.touch_up(studio));
    // One finger to the left shows what comes after.
    let before = view(&mut setup);
    setup.drag((700, 150), (695, 150));
    assert_eq!(view(&mut setup), before, "a shaking finger moves nothing");
    setup.drag((700, 150), (400, 150));
    assert!(view(&mut setup).from > before.from);
    assert_eq!(view(&mut setup).len, before.len);
}

#[test]
fn the_system_monitor_keeps_the_highest_and_counts_from_the_reset() {
    let mut setup = Setup::new();
    for _ in 0..4 {
        setup.press(buttons::PROJ);
    }
    let busy = crate::ui::monitor::Measured {
        sound: 60,
        late: 5,
        gaps: 40,
        ..Default::default()
    };
    setup.ui.measured(busy);
    setup
        .ui
        .measured(crate::ui::monitor::Measured { sound: 10, ..busy });
    setup.tap(Tap::ResetMonitor);
    setup.ui.measured(crate::ui::monitor::Measured {
        sound: 30,
        late: 7,
        ..busy
    });
    let shown = format!("{:?}", setup.ui.extras.monitor);
    assert!(shown.contains("late_before: 5"), "{shown}");
    assert!(shown.contains("gaps_before: 40"), "{shown}");
    setup.press(buttons::TRACKS);
    setup.wait(1);
    assert_eq!(setup.ui.take_request(), None, "nothing to keep");
}

#[test]
fn a_compressors_key_goes_through_tracks_and_pads() {
    let mut setup = Setup::new();
    setup.press(buttons::FX);
    setup.project.tracks[0]
        .slots
        .fill(crate::project::Slot::EMPTY);
    setup.project.tracks[0].slots[0].sample = 1;
    setup.project.tracks[0].slots[3].sample = 2;
    let slot = setup.ui.effect_slot();
    setup.project.inserts[slot][0] = crate::effects::chosen(crate::effects::COMPRESSOR);
    let key = |setup: &Setup| crate::sidechain::heard(setup.project.inserts[slot][0].key);
    setup.draw();
    setup.tap(Tap::SideTrack(0));
    assert_eq!(key(&setup), Some((0, None)));
    let pads: Vec<_> = (0..3)
        .map(|_| {
            setup.draw();
            setup.tap(Tap::SideSound(0));
            key(&setup).unwrap().1
        })
        .collect();
    assert_eq!(pads, [Some(0), Some(3), None]);
    for _ in 0..8 {
        setup.draw();
        setup.tap(Tap::SideTrack(0));
    }
    assert_eq!(key(&setup), None);
}

#[test]
fn resampling_is_chosen_and_armed() {
    let mut setup = Setup::new();
    let memory = Box::leak(vec![0; 64].into_boxed_slice());
    setup.engine.take.set_memory(memory);
    setup.press(buttons::PROJ);
    for tap in [
        Tap::Menu,
        Tap::Resample,
        Tap::ResampleFrom,
        Tap::ResampleLength,
        Tap::Record,
    ] {
        setup.draw();
        setup.tap(tap);
    }
    assert_eq!(setup.engine.take.state(), crate::resample::State::Armed);
    assert_eq!(setup.engine.take.track(), Some(0));
}

#[test]
fn what_was_just_played_is_kept_as_a_pattern() {
    let mut setup = Setup::new();
    setup.press(PLAY);
    // Half a bar in, a pad for a quarter note, without Rec.
    setup.hear(48_000);
    setup.with(|ui, studio| ui.pad(3, 100, studio));
    setup.hear(24_000);
    setup.with(|ui, studio| ui.pad(3, 0, studio));
    setup.hear(48_000);
    setup.with(|ui, studio| ui.button(crate::ui::buttons::REC, true, studio));
    setup.press(PLAY);
    setup.with(|ui, studio| ui.button(crate::ui::buttons::REC, false, studio));
    assert!(!setup.ui.recording, "Rec was part of the two");
    setup.draw();
    setup.tap(Tap::Choose(1));
    let pattern = &setup.project.tracks[0].patterns[1];
    assert_eq!((pattern.steps, pattern.count), (32, 1));
    let note = pattern.notes()[0];
    assert_eq!((note.start, note.velocity), (8 * STEP as u16, 100));
    assert_eq!(u32::from(note.length), 4 * STEP);
    assert_eq!(setup.engine.queued(0), Some(1));
    assert!(setup.project.tracks[0].patterns[0].count == 0);
}

#[test]
fn a_jam_becomes_the_song() {
    let mut setup = Setup::new();
    // Pattern B of track 0 has a note, C is empty for muting with H.
    for number in [0, 1] {
        setup.project.tracks[0].patterns[number].add(crate::project::Note {
            start: 0,
            length: STEP as u16,
            key: FIRST_PAD,
            velocity: 100,
            chance: 100,
            extra: 0,
        });
    }
    setup.press(buttons::LAUNCH);
    setup.draw();
    setup.tap(Tap::Menu);
    setup.draw();
    setup.tap(Tap::Jam);
    setup.press(PLAY);
    // A bar at 120 beats a minute. Two bars of the first scene, then B on track 0.
    let bar = 96_000;
    let go = |setup: &mut Setup, halves: usize| {
        for _ in 0..halves {
            setup.hear(bar / 2);
            setup.with(|ui, studio| ui.follow(studio));
        }
    };
    go(&mut setup, 3);
    setup.engine.queue(0, 1);
    go(&mut setup, 5);
    setup.with(|ui, studio| ui.toggle_mute(0, studio.project));
    go(&mut setup, 2);
    setup.press(STOP);
    setup.with(|ui, studio| ui.follow(studio));
    let parts: Vec<_> = setup.project.song[..usize::from(setup.project.song_len)]
        .iter()
        .map(|part| {
            let scene = setup.project.scenes[usize::from(part.scene)];
            (scene[0], part.repeats)
        })
        .collect();
    // The first scene was there already. The mute is an empty pattern, H.
    assert_eq!(parts, [(0, 2), (1, 2), (7, 1)]);
    assert_eq!(setup.project.song[0].scene, 0);
    for part in &setup.project.song[..usize::from(setup.project.song_len)] {
        let name = setup.ui.extras.scene_names[usize::from(part.scene)];
        assert!(!name.as_str().is_empty(), "Song shows the part by it");
    }
    assert_eq!(setup.project.tracks[0].mute, 0, "it is in the song now");
    assert!(!setup.ui.jam.on());
}

#[test]
fn split_pads_play_two_tracks() {
    let mut setup = Setup::new();
    setup.project.tracks[1].kind = KEYS;
    setup.press(buttons::TRACKS);
    for tap in [Tap::Menu, Tap::Split, Tap::Track(1)] {
        setup.draw();
        setup.tap(tap);
    }
    // Top left is the kit's first sound, top right of the middle the other track.
    let play = |setup: &mut Setup, pad: usize| {
        setup.with(|ui, studio| ui.pad(pad, 100, studio));
        let sounding = setup.ui.pads[pad].sounding;
        setup.with(|ui, studio| ui.pad(pad, 0, studio));
        sounding.unwrap()
    };
    assert_eq!(play(&mut setup, 0), (0, FIRST_PAD));
    assert_eq!(play(&mut setup, 8), (0, FIRST_PAD + 4));
    let (low, high) = (play(&mut setup, 12), play(&mut setup, 4));
    assert!(low.0 == 1 && high.0 == 1 && low.1 < high.1);
    // Up moves the half that was played last, here the keys.
    setup.press(buttons::UP);
    assert_eq!(play(&mut setup, 12), (1, low.1 + 12));
    play(&mut setup, 0);
    setup.press(buttons::UP);
    assert_eq!(play(&mut setup, 0), (0, FIRST_PAD + 8));
    // The screen stays on the left track, and choosing one ends it.
    assert_eq!(setup.ui.track, 0);
    setup.draw();
    setup.tap(Tap::Track(2));
    assert_eq!(play(&mut setup, 4).0, 2);
}

#[test]
fn every_tab_has_an_icon_of_its_own() {
    let mut setup = Setup::new();
    for page in [Page::Inst, Page::Mixer, Page::Fx, Page::Proj] {
        for kind in [DRUMS, KEYS, SAMPLER, GRANULAR, WAVETABLE] {
            setup.project.tracks[0].kind = kind;
            for (name, _) in setup.ui.tabs_of(page, &setup.project) {
                assert!(super::bar::TABS.contains(name), "{name} has no icon");
            }
        }
    }
}

#[test]
fn the_effects_names_have_all_their_letters() {
    // Their font holds no others, see tools/font.py.
    for (kind, name) in (0..).zip(crate::effects::NAMES) {
        for letter in name.chars() {
            let mut pixels = vec![0; 80 * 80];
            let mut canvas = Canvas::strip(&mut pixels, 80, 0);
            let place = Rect::new(0, 0, 80, 80);
            let face = super::draw::name_face(kind);
            canvas.text(place, &letter.to_string(), face, 1, canvas::Align::Left);
            assert!(pixels.iter().any(|&pixel| pixel != 0), "no {letter}");
        }
    }
}

#[test]
fn cancel_closes_the_question_about_a_taken_preset_name() {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Tab(PRESETS_TAB as u8));
    setup.ui.preset_taken("Track 1 sound");
    // Coming to the browser asked for its folder.
    setup.ui.take_request();
    setup.tap(Tap::CancelSave);
    setup.draw();
    let areas = &setup.ui.areas[..setup.ui.area_count];
    assert!(!areas.iter().any(|area| area.1 == Tap::CancelSave));
    assert_eq!(setup.ui.take_request(), None);
}

#[test]
fn saving_into_a_scene_that_is_not_there_says_something() {
    let mut setup = Setup::new();
    setup.project.scene_count = 0;
    setup.press(SCENE);
    setup.tap(Tap::Menu);
    setup.tap(Tap::OverwriteScene);
    assert_eq!(setup.project.scene_count, 1);
    setup.ui.scene = 5;
    setup.tap(Tap::Menu);
    setup.tap(Tap::OverwriteScene);
    assert_eq!(setup.project.scene_count, 1);
}

#[test]
fn a_track_is_called_after_its_preset() {
    let mut setup = Setup::new();
    setup.project.tracks[0].preset = SamplePath::new("/Presets/Soft kit.json").unwrap();
    assert_eq!(setup.ui.track_name(&setup.project, 0).as_str(), "Soft kit");
    assert_eq!(setup.ui.track_name(&setup.project, 1).as_str(), "Track 2");
}

#[test]
fn the_notes_are_quantized_from_the_menu() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.project.tracks[0].patterns[0].add(Note {
        start: 10,
        length: 24,
        key: 36,
        velocity: 100,
        chance: 100,
        extra: 0,
    });
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::Quantize));
    setup.tap(Tap::Choose(1));
    assert_eq!(setup.project.tracks[0].patterns[0].notes()[0].start, 5);
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::Humanize));
    setup.tap(Tap::Dismiss);
    assert_eq!(setup.ui.question, None);
    assert_eq!(setup.project.tracks[0].patterns[0].notes()[0].start, 5);
}

#[test]
fn the_metronome_is_kept_on_leaving_the_system_settings() {
    let mut setup = Setup::new();
    for _ in 0..3 {
        setup.press(PROJ);
    }
    setup.press(buttons::DOWN);
    setup.with(|ui, studio| ui.knob(0, 4, studio));
    assert_eq!(setup.ui.extras.click.level, 70);
    setup.wait(10);
    assert_eq!(setup.ui.take_request(), None, "still on the page");
    setup.press(SEQ);
    setup.wait(10);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveSystem));
}

/// Two kicks, a sixteenth each, on the first two beats, and the piano roll with Select on.
fn two_notes_to_select() -> Setup {
    let mut setup = Setup::new();
    setup.press(SEQ);
    for start in [0, BEAT as u16] {
        setup.project.tracks[0].patterns[0].add(Note {
            start,
            length: STEP as u16,
            key: FIRST_PAD,
            velocity: 100,
            chance: 100,
            extra: 0,
        });
    }
    setup.tap(Tap::Select);
    setup
}

fn starts_of(setup: &Setup, pattern: usize) -> Vec<u16> {
    let notes = setup.project.tracks[0].patterns[pattern].notes();
    let mut starts: Vec<u16> = notes.iter().map(|note| note.start).collect();
    starts.sort_unstable();
    starts
}

#[test]
fn a_box_chooses_notes_which_are_duplicated_and_deleted() {
    let mut setup = two_notes_to_select();
    // Over the first two beats of the lowest row, without adding or moving anything.
    let low = 420;
    setup.drag((160, low - 30), (750, low));
    assert_eq!(starts_of(&setup, 0), [0, 96]);
    setup.tap(Tap::Notes(NoteAction::Duplicate));
    // They span a beat and a sixteenth, and the grid is sixteenths.
    assert_eq!(starts_of(&setup, 0), [0, 96, 120, 216]);
    // The copies are the chosen ones now.
    setup.tap(Tap::Notes(NoteAction::Delete));
    assert_eq!(starts_of(&setup, 0), [0, 96]);
}

#[test]
fn a_rows_name_chooses_it_and_copies_go_to_another_pattern() {
    let mut setup = two_notes_to_select();
    setup.tap(Tap::Row(FIRST_PAD));
    setup.tap(Tap::Notes(NoteAction::Copy));
    setup.with(|_, studio| studio.engine.queue(0, 1));
    setup.tap(Tap::Notes(NoteAction::Paste));
    assert_eq!(starts_of(&setup, 1), [0, 96]);
    // Pasting again over them doesn't double them.
    setup.tap(Tap::Notes(NoteAction::Paste));
    assert_eq!(starts_of(&setup, 1), [0, 96]);
    // Turning Select off ends it: a tap adds a note again.
    setup.tap(Tap::Select);
    let (x, y) = Setup::cell(6, 13);
    setup.with(|ui, studio| ui.touch(x, y, studio));
    assert_eq!(starts_of(&setup, 1).len(), 3);
}

#[test]
fn a_pattern_is_copied_from_the_launch_page() {
    let mut setup = two_notes_to_select();
    setup.press(LAUNCH);
    setup.tap(Tap::Menu);
    setup.tap(Tap::CopyPattern);
    setup.with(|_, studio| studio.engine.queue(0, 1));
    setup.tap(Tap::Menu);
    setup.tap(Tap::PastePattern);
    assert_eq!(starts_of(&setup, 1), [0, 96]);
    // Over notes, it asks.
    setup.project.tracks[0].patterns[1].remove(|note| note.start == 0);
    setup.tap(Tap::Menu);
    setup.tap(Tap::PastePattern);
    assert_eq!(starts_of(&setup, 1), [96]);
    setup.tap(Tap::Choose(0));
    assert_eq!(starts_of(&setup, 1), [0, 96]);
}

fn leaked(len: usize) -> &'static mut [u8] {
    Box::leak(vec![0; len].into_boxed_slice())
}

/// The screens with an undo history, followed as the program does.
struct Undoing {
    setup: Setup,
    history: History,
}

impl Undoing {
    fn new() -> Self {
        let setup = Setup::new();
        let shadow = leaked(core::mem::size_of::<Project>());
        let history = History::new(shadow, leaked(1 << 16), &setup.project);
        Self { setup, history }
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            self.setup.wait(10);
            let history = &mut self.history;
            self.setup.with(|ui, studio| {
                ui.follow(studio);
                ui.follow_history(history, studio);
            });
        }
    }

    /// Rec held with Left or Right, as the program then does it.
    fn rec_with(&mut self, button: usize) {
        self.setup
            .with(|ui, studio| ui.button(buttons::REC, true, studio));
        self.setup.press(button);
        self.setup
            .with(|ui, studio| ui.button(buttons::REC, false, studio));
        let redo = match self.setup.ui.take_request() {
            Some(Request::Undo) => false,
            Some(Request::Redo) => true,
            other => panic!("{other:?}"),
        };
        let history = &mut self.history;
        self.setup
            .with(|ui, studio| ui.step_history(history, studio, redo));
    }

    fn notes(&self) -> usize {
        self.setup.project.tracks[0].patterns[0].notes().len()
    }
}

#[test]
fn rec_with_left_undoes_and_with_right_redoes() {
    let mut undoing = Undoing::new();
    undoing.setup.press(SEQ);
    for step in [0, 4] {
        let (x, y) = Setup::cell(step, 13);
        undoing.setup.draw();
        undoing.setup.with(|ui, studio| ui.touch(x, y, studio));
        undoing.settle();
    }
    assert_eq!(undoing.notes(), 2);
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.notes(), 1);
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.notes(), 0);
    undoing.rec_with(buttons::RIGHT);
    assert_eq!(undoing.notes(), 1);
    assert!(!undoing.setup.ui.recording, "Rec didn't start recording");
    undoing.setup.press(buttons::REC);
    assert!(undoing.setup.ui.recording, "alone it does");
}

#[test]
fn undoing_a_knob_opens_the_drawer_on_it() {
    let mut undoing = Undoing::new();
    undoing.setup.press(INST);
    // The sixth knob of a kit is its pan. The first nudge only opens the drawer.
    for _ in 0..2 {
        undoing.setup.with(|ui, studio| ui.knob(5, 1, studio));
    }
    undoing.settle();
    undoing.setup.wait(10_000);
    assert!(!undoing.setup.ui.drawer_open());
    undoing.rec_with(buttons::LEFT);
    assert!(undoing.setup.ui.drawer_open());
    assert_eq!(undoing.setup.ui.drawer_knob, 5);
    assert_eq!(undoing.setup.project.tracks[0].slots[0].pan, 0);
}

#[test]
fn each_time_round_a_recording_is_a_step() {
    let mut undoing = Undoing::new();
    undoing.setup.press(SEQ);
    undoing.setup.press(buttons::REC);
    undoing.setup.press(PLAY);
    for key in [0, 1] {
        undoing.settle();
        undoing.setup.with(|ui, studio| ui.pad(key, 100, studio));
        undoing.setup.with(|ui, studio| ui.pad(key, 0, studio));
        // A little more than the bar of two seconds.
        for _ in 0..220 {
            undoing.setup.hear(480);
            let history = &mut undoing.history;
            undoing
                .setup
                .with(|ui, studio| ui.follow_history(history, studio));
        }
    }
    assert_eq!(undoing.notes(), 2);
    undoing.setup.press(STOP);
    undoing.settle();
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.notes(), 1);
}

#[test]
fn a_hit_just_before_the_bar_line_is_undone_with_the_round_it_lands_in() {
    let mut undoing = Undoing::new();
    undoing.setup.press(SEQ);
    undoing.setup.press(buttons::REC);
    undoing.setup.press(PLAY);
    // A bar is 96,000 moments, so the second hit is 2,000 before its end.
    let mut heard = 0;
    for (at, key) in [(24_000, 0), (94_000, 1), (120_000, 2)] {
        while heard < at {
            undoing.setup.hear(500);
            heard += 500;
            let history = &mut undoing.history;
            undoing
                .setup
                .with(|ui, studio| ui.follow_history(history, studio));
        }
        undoing.setup.with(|ui, studio| ui.pad(key, 100, studio));
        undoing.setup.with(|ui, studio| ui.pad(key, 0, studio));
    }
    undoing.setup.press(STOP);
    undoing.settle();
    assert_eq!(undoing.notes(), 3);
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.notes(), 1, "the early hit went with its round");
}

#[test]
fn what_a_scene_brings_back_is_no_step() {
    let mut undoing = Undoing::new();
    undoing.setup.press(SCENE);
    undoing.setup.tap(Tap::Menu);
    undoing.setup.tap(Tap::SaveScene);
    undoing.settle();
    undoing.setup.project.inserts[0][0] = crate::effects::chosen(1);
    undoing.settle();
    let scenes = undoing.setup.project.scene_count;
    // The scene puts its own effects back.
    undoing.setup.tap(Tap::Scene(scenes - 1));
    undoing.settle();
    assert_eq!(undoing.setup.project.inserts[0][0].kind, 0);
    // The last step is still the effect chosen by hand.
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.setup.project.inserts[0][0].kind, 0);
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.setup.project.scene_count, scenes - 1);
    assert!(undoing.setup.ui.scene < usize::from(scenes - 1).max(1));
}

#[test]
fn the_tracks_menu_chooses_a_tracks_output() {
    let mut setup = Setup::new();
    for (choice, output) in [(2, OUT_2), (3, OUT_3), (1, OUT_1), (0, MAIN)] {
        setup.tap(Tap::Menu);
        setup.tap(Tap::Question(Question::Output));
        setup.tap(Tap::Choose(choice));
        assert_eq!(setup.project.tracks[0].output, output);
    }
}

#[test]
fn a_name_is_typed_with_capitals_at_the_start_of_words() {
    let mut setup = Setup::new();
    setup.press(PROJ);
    setup.ui.ask_name("Project 1");
    setup.tap(Tap::KeyClear);
    for tap in [
        Tap::Key(b'M'),
        Tap::Key(b'Y'),
        Tap::KeySpace,
        Tap::Key(b'D'),
        Tap::KeyShift,
        Tap::Key(b'J'),
        Tap::Key(b'X'),
        Tap::KeyBack,
        Tap::Key(b'2'),
        Tap::KeySpace,
        Tap::KeyDone,
    ] {
        setup.tap(tap);
    }
    assert_eq!(setup.ui.typed_name(), "My DJ2");
    assert_eq!(setup.ui.take_request(), Some(Request::SaveAs));
}

#[test]
fn what_follows_a_first_save_waits_for_the_name() {
    let mut setup = Setup::new();
    setup.ui.set_project("", true);
    setup.press(PROJ);
    setup.press(PROJ);
    setup.tap(Tap::New);
    setup.tap(Tap::SaveFirst);
    assert_eq!(setup.ui.take_request(), Some(Request::Save));
    // As the program does for a project without a name.
    setup.ui.ask_name("Project 1");
    assert_eq!(setup.ui.take_request(), None, "nothing is lost yet");
    setup.tap(Tap::KeyDone);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveAs));
    // Another project has the name: ask, and keep waiting.
    setup.ui.project_taken();
    assert_eq!(setup.ui.take_request(), None);
    setup.tap(Tap::OtherName);
    setup.tap(Tap::KeyDone);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveAs));
    setup.ui.project_taken();
    setup.tap(Tap::ReplaceProject);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveOver));
    assert_eq!(setup.ui.take_request(), Some(Request::New));
}

#[test]
fn leaving_the_keyboard_drops_what_waited() {
    for leave in [None, Some(SEQ)] {
        let mut setup = Setup::new();
        setup.ui.set_project("", true);
        setup.press(PROJ);
        setup.press(PROJ);
        setup.tap(Tap::New);
        setup.tap(Tap::SaveFirst);
        setup.ui.take_request();
        setup.ui.ask_name("Project 1");
        match leave {
            Some(button) => setup.press(button),
            None => setup.tap(Tap::KeyCancel),
        }
        assert_eq!(setup.ui.take_request(), None);
        setup.draw();
        assert!(!setup.ui.areas[..setup.ui.area_count]
            .iter()
            .any(|area| area.1 == Tap::KeyDone));
    }
}

#[test]
fn kept_work_is_asked_about_until_answered() {
    for (tap, request) in [
        (Tap::Recover, Request::Recover),
        (Tap::ForgetRecovery, Request::ForgetRecovery),
    ] {
        let mut setup = Setup::new();
        setup.ui.offer_recovery("My song");
        setup.draw();
        assert_eq!(setup.ui.area_count, 2, "only the answers can be tapped");
        // Buttons don't take the question away.
        setup.press(LAUNCH);
        setup.press(SEQ);
        setup.tap(tap);
        assert_eq!(setup.ui.take_request(), Some(request));
        setup.draw();
        assert!(setup.ui.area_count > 2);
    }
}

#[test]
fn recording_as_played_is_chosen_on_the_system_settings() {
    for played in [false, true] {
        let mut setup = Setup::new();
        for _ in 0..3 {
            setup.press(PROJ);
        }
        setup.press(buttons::DOWN);
        setup.turn(3, if played { 1 } else { -1 });
        setup.press(SEQ);
        setup.press(buttons::REC);
        setup.press(PLAY);
        setup.hear(8_100);
        setup.with(|ui, studio| ui.pad(1, 100, studio));
        setup.hear(5_000);
        setup.with(|ui, studio| ui.pad(1, 0, studio));
        let note = setup.project.tracks[0].patterns[0].notes()[0];
        // A tick is 250 moments. On the grid both are whole sixteenths of 24.
        let place = (note.start, note.length);
        let want = if played { (32, 20) } else { (24, 24) };
        assert_eq!(place, want);
    }
}

#[test]
fn what_the_groovebox_starts_with_is_chosen_on_the_system_settings() {
    let mut setup = Setup::new();
    for _ in 0..3 {
        setup.press(PROJ);
    }
    setup.press(buttons::DOWN);
    assert_eq!(setup.ui.extras.start, START_LAST);
    setup.turn(4, 1);
    assert_eq!(setup.ui.extras.start, START_TEMPLATE);
    setup.ui.frame(0);
    assert_eq!(setup.ui.take_request(), None, "kept on leaving, not before");
    setup.press(SEQ);
    setup.ui.frame(1);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveSystem));
}

#[test]
fn the_project_menu_saves_the_template() {
    let mut setup = Setup::new();
    setup.press(PROJ);
    setup.tap(Tap::Menu);
    setup.tap(Tap::SaveTemplate);
    assert_eq!(setup.ui.take_request(), Some(Request::SaveTemplate));
}

#[test]
fn a_sample_is_cut_and_trimmed() {
    let mut setup = Setup::new();
    let kit_sample = setup.project.tracks[0].slots[0].sample;
    assert!(kit_sample > 0);
    setup.press(INST);
    setup.tap(Tap::Menu);
    setup.tap(Tap::Make(SAMPLER));
    assert_eq!(setup.ui.take_request(), Some(Request::Make(SAMPLER)));
    // As the program does it.
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (SAMPLER, crate::instrument::usual(SAMPLER));
    track.slots[1..].fill(Slot::EMPTY);
    setup.tap(Tap::Cut(false));
    let count = |setup: &Setup| crate::slices::count(&setup.project.tracks[0]);
    assert_eq!(count(&setup), 16);
    setup.turn(5, -4);
    assert_eq!(count(&setup), 12);
    // The third slice, from the pads. Its start moves alone.
    setup.pad(2);
    let before = setup.project.tracks[0].slots;
    setup.turn(0, 3);
    setup.turn(2, 2);
    let after = &setup.project.tracks[0].slots;
    assert!(after[2].start > before[2].start && after[2].tune > 0);
    assert_eq!((after[1], after[3]), (before[1], before[3]));
    // The way it plays is for all of them.
    setup.tap(Tap::Mode);
    let slots = &setup.project.tracks[0].slots[..12];
    assert!(slots.iter().all(|slot| slot.mode == slots[0].mode));
}

#[test]
fn a_wavetable_has_its_knobs_and_buttons() {
    let mut setup = Setup::new();
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (WAVETABLE, crate::instrument::usual(WAVETABLE));
    track.slots.fill(Slot::EMPTY);
    setup.press(INST);
    setup.turn(5, 7);
    // With the drawer open, `turn` begins with a step up.
    setup.turn(6, -2);
    let tunes = [0, 1].map(|n| setup.project.tracks[0].slots[n].tune);
    assert_eq!(tunes, [-1200, -1193], "the octave takes the detune along");
    setup.turn(0, 9);
    assert_eq!(setup.project.tracks[0].own[0], 50);
    setup.tap(Tap::Make(WAVETABLE));
    assert_eq!(setup.ui.take_request(), Some(Request::Make(WAVETABLE)));
    setup.tap(Tap::StepBack);
    assert_eq!(setup.ui.take_request(), Some(Request::StepBack));
    setup.tap(Tap::Switch(crate::instrument::WAY as u8));
    assert_eq!(setup.project.tracks[0].own[crate::instrument::WAY], 1);
}

#[test]
fn the_splash_stays_while_the_first_project_loads() {
    let mut setup = Setup::new();
    setup.draw();
    let page = setup.picture.clone();
    // It was on the screen for a second before the groovebox opened.
    setup.with(|ui, _| {
        ui.frame(5_000);
        ui.splash(4_000);
    });
    setup.draw();
    let splash = setup.picture.clone();
    assert!(splash != page);
    setup.with(|ui, _| ui.loading("Project 4"));
    setup.draw();
    let named = setup.picture.clone();
    assert!(named != splash && named != page);
    setup.with(|ui, _| ui.frame(20_000));
    setup.draw();
    assert!(setup.picture == named, "it went away while loading");
    setup.with(|ui, _| ui.loaded());
    setup.draw();
    assert!(setup.picture == page);
    // Turning off says so, until it is dark or something went wrong.
    setup.with(|ui, _| ui.leaving("Powering down"));
    setup.draw();
    assert!(setup.picture != page && setup.picture != named);
    setup.with(|ui, _| ui.give_up());
    setup.draw();
    assert!(setup.picture == page);
    // Without anything to load it goes by itself.
    setup.with(|ui, _| ui.splash(20_000));
    setup.with(|ui, _| ui.frame(21_999));
    setup.draw();
    assert!(setup.picture == splash);
    setup.with(|ui, _| ui.frame(22_000));
    setup.draw();
    assert!(setup.picture == page);
}

#[test]
fn the_chance_knob_goes_on_to_the_times_round_and_a_fill_is_asked_for() {
    let mut setup = two_notes_to_select();
    setup.tap(Tap::Select);
    // The first turn only shows what the knobs do.
    setup.with(|ui, studio| ui.knob(6, 1, studio));
    setup.with(|ui, studio| ui.knob(6, 2, studio));
    assert_eq!(setup.ui.when, 2);
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::Direction));
    setup.tap(Tap::Choose(1));
    assert_eq!(
        setup.project.tracks[0].patterns[0].direction,
        when::BACKWARDS
    );
    setup.tap(Tap::Menu);
    setup.tap(Tap::Fill);
    assert!(setup.engine.filling);
}

#[test]
fn the_glitch_tab_changes_the_selected_note() {
    let mut setup = two_notes_to_select();
    setup.tap(Tap::Select);
    // Seq goes from the notes to Automation, and from there to Glitch.
    setup.press(SEQ);
    setup.press(SEQ);
    assert_eq!(usize::from(setup.ui.tabs[Page::Seq as usize]), GLITCH_TAB);
    setup.tap(Tap::Grid);
    setup.ui.note = Some((0, FIRST_PAD));
    // The first turn only shows what the knobs do.
    for steps in [1, 3] {
        setup.with(|ui, studio| ui.knob(2, steps, studio));
    }
    let pattern = &setup.project.tracks[0].patterns[0];
    assert_eq!(pattern.glitch(&pattern.notes()[0]).repeats, 4);
    assert!(pattern.glitch(&pattern.notes()[1]).is_none());
    // Copied and pasted with the note.
    setup.press(SEQ);
    setup.tap(Tap::Select);
    let low = 420;
    setup.drag((160, low - 30), (750, low));
    setup.tap(Tap::Notes(NoteAction::Duplicate));
    let pattern = &setup.project.tracks[0].patterns[0];
    let glitched = pattern.notes().iter();
    let glitched = glitched.filter(|note| pattern.glitch(note).repeats == 4);
    assert_eq!(glitched.count(), 2);
}

/// Inst, on this tab of the chosen kit.
fn on_tab(tab: usize) -> Setup {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Tab(tab as u8));
    setup
}

#[test]
fn the_matrix_has_a_row_of_knobs_and_the_lfos_their_own() {
    let mut setup = on_tab(MOD_TAB);
    setup.tap(Tap::Source(VELOCITY as u8));
    setup.with(|ui, studio| ui.knob(CUTOFF, 10, studio));
    let of = &setup.project.tracks[0].modulation;
    assert_eq!(of.amounts[VELOCITY][CUTOFF], 20);
    let mut setup = on_tab(LFO_TAB);
    setup.with(|ui, studio| ui.knob(1, 2, studio));
    setup.with(|ui, studio| ui.knob(7, 1, studio));
    let of = &setup.project.tracks[0].modulation;
    assert_eq!(of.lfos[0].rate, 5);
    assert!(of.decay > 500);
}

#[test]
fn a_finger_draws_a_lane() {
    let mut setup = on_tab(LFO_TAB);
    setup.draw();
    setup.with(|ui, studio| ui.touch_down(120, 260, studio));
    setup.with(|ui, studio| ui.touch_move(696, 260, studio));
    setup.with(|ui, studio| ui.touch_up(studio));
    setup.with(|ui, studio| ui.touch_move(1200, 260, studio));
    let lane = &setup.project.tracks[0].patterns[0].lanes[0];
    // Half of a bar's sixteen steps, and the one the finger ended on.
    assert!(lane[..9].iter().all(|value| *value == 100), "{lane:?}");
    assert!(lane[9..].iter().all(|value| *value == 0));
}

#[test]
fn a_lane_is_cleared_and_its_row_with_the_last_drawing() {
    let mut setup = on_tab(LFO_TAB);
    setup.project.tracks[0].modulation.amounts[LANE_A][CUTOFF] = 100;
    setup.project.tracks[0].patterns[0].lanes[0][3] = 50;
    setup.project.tracks[0].patterns[1].lanes[0][3] = 50;
    setup.draw();
    setup.tap(Tap::ClearLane(0));
    let track = &setup.project.tracks[0];
    assert_eq!(track.patterns[0].lanes[0][3], 0);
    assert_eq!(
        track.modulation.amounts[LANE_A][CUTOFF], 100,
        "B draws in it"
    );
    setup.project.tracks[0].patterns[1].lanes[0][3] = 0;
    setup.project.tracks[0].patterns[0].lanes[0][3] = 50;
    setup.draw();
    setup.tap(Tap::ClearLane(0));
    assert_eq!(
        setup.project.tracks[0].modulation.amounts[LANE_A][CUTOFF],
        0
    );
}

#[test]
fn a_knob_turned_while_recording_goes_into_a_lane() {
    let mut setup = on_tab(FILTER_TAB);
    setup.press(crate::ui::buttons::REC);
    setup.press(PLAY);
    // Past the count-in.
    setup.hear(96_000 * 2);
    let before = setup.project.tracks[0].slots[0].cutoff;
    setup.with(|ui, studio| ui.knob(1, -5, studio));
    setup.hear(24_000);
    setup.with(|ui, studio| ui.follow(studio));
    let track = &setup.project.tracks[0];
    assert_eq!(track.slots[0].cutoff, before);
    assert_eq!(track.modulation.amounts[LANE_A][CUTOFF], 100);
    let lane = &track.patterns[0].lanes[0];
    let written = lane.iter().filter(|value| **value == -10).count();
    // A quarter of the pattern went by.
    assert!((3..7).contains(&written), "{written} {lane:?}");
}

#[test]
fn seq_shows_a_lane_and_a_finger_draws_what_it_is_given_to_change() {
    let mut setup = Setup::new();
    setup.press(SEQ);
    setup.tap(Tap::Tab(AUTOMATION_TAB as u8));
    // A lane with nothing to change asks first, and draws nothing.
    setup.tap(Tap::Lane(0));
    assert_eq!(setup.project.tracks[0].patterns[0].lanes[0][8], 0);
    setup.tap(Tap::Choose(CUTOFF as u8));
    assert_eq!(
        setup.project.tracks[0].modulation.amounts[LANE_A][CUTOFF],
        100
    );
    setup.draw();
    setup.with(|ui, studio| ui.touch(728, 100, studio));
    let lane = &setup.project.tracks[0].patterns[0].lanes[0];
    assert!(lane[7] > 50 && lane[6] == 0 && lane[8] == 0, "{lane:?}");
    // The velocity of the note under the finger.
    setup.project.tracks[0].patterns[0].add(crate::project::Note {
        start: 0,
        length: 24,
        key: FIRST_PAD,
        velocity: 100,
        chance: 100,
        extra: 0,
    });
    setup.tap(Tap::LaneRow(2));
    setup.draw();
    setup.with(|ui, studio| ui.touch(200, 420, studio));
    assert!(setup.project.tracks[0].patterns[0].notes[0].velocity < 20);
}

#[test]
fn a_bend_is_recorded_with_its_note_and_played_back() {
    use crate::midi::Message;
    use crate::moves::{self, BEND};
    let mut setup = Setup::new();
    setup.press(crate::ui::buttons::REC);
    setup.press(PLAY);
    setup.hear(96_000 * 2);
    let key = 38;
    let on = Message::NoteOn {
        channel: 1,
        key,
        velocity: 100,
    };
    let send = |setup: &mut Setup, message| {
        setup.with(|ui, studio| ui.midi(message, 0, studio));
    };
    setup.with(|ui, _| ui.extras.mpe = true);
    send(&mut setup, on);
    setup.hear(12_000);
    let bend = Message::Bend {
        channel: 1,
        value: 1024,
    };
    send(&mut setup, bend);
    setup.hear(2400);
    send(&mut setup, Message::NoteOff { channel: 1, key });
    let pattern = setup.engine.pattern(0);
    let moved = setup.project.moves.of(moves::place(0, pattern));
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(
        (moved[0].what, moved[0].value, moved[0].key),
        (BEND, 6 * 256, key)
    );
    assert!(moved[0].start > 0);
}

#[test]
fn a_loop_can_follow_the_tempo_and_has_its_length_on_a_knob() {
    let mut setup = Setup::new();
    setup.press(INST);
    for _ in 0..3 {
        setup.tap(Tap::Mode);
    }
    assert_eq!(setup.project.tracks[0].slots[0].mode, STRETCH);
    // The first turn only shows what the knobs do.
    setup.with(|ui, studio| ui.knob(7, 1, studio));
    setup.with(|ui, studio| ui.knob(7, 3, studio));
    assert_eq!(setup.project.tracks[0].slots[0].beats, 3);
}

#[test]
fn a_midi_keyboard_plays_the_chosen_track_and_records() {
    use crate::midi::Message;
    let mut setup = Setup::new();
    let message = |setup: &mut Setup, message| setup.with(|ui, studio| ui.midi(message, 0, studio));
    let on = Message::NoteOn {
        channel: 0,
        key: 38,
        velocity: 90,
    };
    let off = Message::NoteOff {
        channel: 0,
        key: 38,
    };
    setup.press(buttons::REC);
    setup.press(PLAY);
    message(&mut setup, on);
    setup.hear(20_000);
    message(&mut setup, off);
    let pattern = &setup.project.tracks[0].patterns[0];
    assert_eq!(pattern.count, 1);
    assert_eq!((pattern.notes[0].key, pattern.notes[0].velocity), (38, 90));
    assert!(u32::from(pattern.notes[0].length) >= 2 * STEP);

    // Under the sustain pedal a note goes on until the pedal is let go.
    setup.project.tracks[0].patterns[0].count = 0;
    message(&mut setup, Message::Sustain(true));
    message(&mut setup, on);
    setup.hear(6_000);
    message(&mut setup, off);
    setup.hear(30_000);
    message(&mut setup, Message::Sustain(false));
    let note = setup.project.tracks[0].patterns[0].notes[0];
    assert!(u32::from(note.length) >= 4 * STEP, "{}", note.length);

    // More keys than are kept, then all let go: nothing stays held.
    for key in 0..40 {
        message(
            &mut setup,
            Message::NoteOn {
                channel: 0,
                key,
                velocity: 1,
            },
        );
    }
    for key in 0..40 {
        message(&mut setup, Message::NoteOff { channel: 0, key });
    }
    assert!(setup.ui.keys_down() == 0);
}

#[test]
fn a_clock_from_outside_starts_stops_and_sets_the_tempo() {
    use crate::midi::Message;
    let mut setup = Setup::new();
    let mut now = 0;
    let send = |setup: &mut Setup, message, now| {
        setup.with(|ui, studio| ui.midi(message, now, studio));
    };
    // With Rec on, which would count in if Play was pressed.
    setup.press(buttons::REC);
    send(&mut setup, Message::Start, now);
    assert!(!setup.engine.playing(), "it waits for the first clock");
    // 100 beats a minute: a clock every 25 ms, 1200 moments of sound.
    for _ in 0..100 {
        send(&mut setup, Message::Clock, now);
        setup.hear(1_200);
        now += 25;
    }
    assert!(setup.engine.playing() && setup.engine.counting() == 0);
    assert_eq!(setup.project.tempo, 1000);
    // The next clock, the 100th after the first, is 400 ticks in.
    let ticks = setup.engine.ticks();
    assert!(ticks.abs_diff(400) <= 6, "{ticks}");
    assert!(setup.with(|ui, _| ui.follows_clock(now)));
    send(&mut setup, Message::Stop, now);
    assert!(!setup.engine.playing());
}

#[test]
fn a_new_instrument_is_empty_and_can_be_cancelled() {
    let mut setup = Setup::new();
    setup.press(INST);
    let notes = setup.project.tracks[0].patterns[0].count;
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::NewKind));
    setup.draw();
    setup.tap(Tap::Dismiss);
    assert_eq!(setup.project.tracks[0].slots[0].sample, 1, "kept");
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::NewKind));
    // Sampler.
    setup.tap(Tap::Choose(2));
    let track = &setup.project.tracks[0];
    assert_eq!(track.kind, SAMPLER);
    assert!(track.slots.iter().all(|slot| *slot == Slot::EMPTY));
    assert_eq!(track.patterns[0].count, notes, "the notes stay");
    setup.draw();
    for (choice, kind) in [DRUMS, KEYS, SAMPLER, GRANULAR, WAVETABLE]
        .into_iter()
        .enumerate()
    {
        setup.tap(Tap::Menu);
        setup.tap(Tap::Question(Question::NewKind));
        setup.tap(Tap::Choose(choice as u8));
        assert_eq!(setup.project.tracks[0].kind, kind);
        setup.draw();
        for knob in 0..8 {
            setup.with(|ui, studio| ui.knob(knob, 1, studio));
        }
        setup.draw();
    }
}

#[test]
fn an_empty_instrument_is_kept_in_the_project_file() {
    let mut project = boxed();
    for (track, kind) in [KEYS, SAMPLER, GRANULAR, WAVETABLE].into_iter().enumerate() {
        project.tracks[track].kind = kind;
        project.tracks[track].own = crate::instrument::usual(kind);
    }
    let mut written = String::new();
    crate::project_file::write(&project, &mut written).unwrap();
    let mut back = boxed();
    crate::project_file::read(&mut back, &written).unwrap();
    for (before, after) in project.tracks.iter().zip(&back.tracks) {
        assert_eq!((before.kind, before.own), (after.kind, after.own));
    }
}

#[test]
fn a_zones_root_and_keys_are_set_by_knobs() {
    let mut setup = Setup::new();
    let track = &mut setup.project.tracks[0];
    track.kind = KEYS;
    track.slots.fill(Slot::EMPTY);
    for slot in &mut track.slots[..2] {
        (slot.sample, slot.root, slot.low, slot.high) = (1, 60, 40, 80);
    }
    setup.press(INST);
    setup.draw();
    // The first turn only shows what the knobs do.
    setup.with(|ui, studio| ui.knob(4, 1, studio));
    for (knob, steps) in [(4, 2), (5, 3), (6, -5)] {
        setup.with(|ui, studio| ui.knob(knob, steps, studio));
    }
    let slots = &setup.project.tracks[0].slots;
    assert_eq!((slots[0].root, slots[0].low, slots[0].high), (62, 43, 75));
    assert_eq!((slots[1].root, slots[1].low, slots[1].high), (60, 40, 80));
    // The lowest note stops at the highest.
    setup.with(|ui, studio| ui.knob(5, 100, studio));
    assert_eq!(setup.project.tracks[0].slots[0].low, 75);
}

#[test]
fn an_effect_is_chosen_from_a_list_and_only_if_it_fits() {
    use crate::effects;
    let place = |kind| {
        effects::OFFERED
            .iter()
            .position(|&offered| offered == kind)
            .unwrap() as u8
    };
    let mut setup = Setup::new();
    // All that there is time for, on the other tracks.
    for chain in &mut setup.project.inserts[1..8] {
        chain[0] = effects::chosen(effects::TAPE);
    }
    setup.project.inserts[0][0] = effects::chosen(effects::CRUSHER);
    setup.project.inserts[0][0].settings[0] = 7;
    setup.press(FX);
    setup.tap(Tap::ChangeEffect(0));
    // The one that is there keeps its knobs.
    setup.tap(Tap::Choose(place(effects::CRUSHER)));
    assert_eq!(setup.project.inserts[0][0].settings[0], 7);
    setup.tap(Tap::ChangeEffect(0));
    setup.tap(Tap::Choose(place(effects::TAPE)));
    assert_eq!(
        setup.project.inserts[0][0].kind,
        effects::CRUSHER,
        "no time for it"
    );
    setup.tap(Tap::ChangeEffect(0));
    setup.tap(Tap::Choose(place(effects::DRUM)));
    assert_eq!(setup.project.inserts[0][0].kind, effects::DRUM);
}

#[test]
fn the_sends_are_dragged_as_they_are_drawn() {
    let mut setup = Setup::new();
    setup.press(MIXER);
    setup.tap(Tap::Tab(SENDS_TAB as u8));
    // The third track's reverb, up, and its fault.
    setup.drag((400, 150), (400, 100));
    assert_eq!(setup.project.sends.reverb[2], 20);
    setup.drag((400, 380), (400, 130));
    assert_eq!(setup.project.tracks[2].fault, 100);
    setup.tap(Tap::Tab(MASTER_TAB as u8));
    let master = setup.ui.extras.master;
    setup.drag((1100, 300), (1100, 300));
    assert_eq!(
        setup.ui.extras.master, master,
        "a touch alone changes nothing"
    );
    setup.drag((1100, 250), (1100, 400));
    assert_eq!(setup.ui.extras.master, master.saturating_sub(70));
    let delay = setup.project.sends.returns[3];
    setup.drag((700, 200), (700, 171));
    assert_eq!(setup.project.sends.returns[3], (delay + 10).min(100));
}

#[test]
fn the_sends_are_set_up_on_fx() {
    let mut setup = Setup::new();
    setup.press(MIXER);
    setup.tap(Tap::Tab(MASTER_TAB as u8));
    setup.tap(Tap::Send(SendTap::Page));
    // Room and Digital have two settings each.
    setup.turn(2, 5);
    setup.turn(6, 5);
    assert_eq!(
        (setup.project.sends.shimmer, setup.project.sends.flutter),
        (0, 50)
    );
    setup.draw();
    setup.tap(Tap::Send(SendTap::ReverbType));
    setup.tap(Tap::Choose(1));
    setup.tap(Tap::Send(SendTap::DelayType));
    setup.tap(Tap::Choose(1));
    assert!(setup.project.sends.cloud);
    assert_eq!(setup.project.sends.delay_type, crate::project::TAPE_DELAY);
    let before = setup.project.sends;
    for knob in [0, 1, 2, 4, 5, 6, 7] {
        setup.turn(knob, 3);
    }
    let after = setup.project.sends;
    assert_ne!(after.shimmer, before.shimmer);
    assert_ne!(after.flutter, before.flutter);
    assert_ne!(after.delay_tone, before.delay_tone);
    for place in [1, 2, 4, 5] {
        assert_ne!(after.returns[place], before.returns[place], "{place}");
    }
    assert_eq!(setup.project.inserts[0], [crate::project::Insert::EMPTY; 2]);
}

#[test]
fn a_resonator_needs_no_sample() {
    let mut setup = Setup::new();
    setup.press(INST);
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::NewKind));
    setup.tap(Tap::Choose(5));
    assert_eq!(setup.project.tracks[0].kind, RINGS);
    setup.tap(Tap::Model(2));
    assert_eq!(setup.project.tracks[0].own[crate::instrument::MODEL], 2);
    // Its knobs set the one sound, which has no sample.
    setup.turn(6, -5);
    assert!(setup.project.tracks[0].slots[0].volume < 100);
    let track = &setup.project.tracks[0];
    assert_eq!(
        (track.slot_for(20, 1), track.sounding(&[60; 16])),
        (Some(0), u16::MAX)
    );
}

/// Both fingers where they land, then where they go, then gone.
fn two_fingers(setup: &mut Setup, from: [(i32, i32); 2], to: &[[(i32, i32); 2]]) {
    setup.with(|ui, studio| ui.touch_down(from[0].0, from[0].1, studio));
    setup.with(|ui, studio| ui.pinch(Some(from), studio));
    for &at in to {
        setup.with(|ui, studio| ui.touch_move(at[0].0, at[0].1, studio));
        setup.with(|ui, studio| ui.pinch(Some(at), studio));
    }
    setup.with(|ui, studio| ui.touch_up(studio));
}

fn roll_of(setup: &mut Setup) -> (u32, u32, u8, i32) {
    setup.with(|ui, studio| {
        let view = ui.roll_view(studio.project, 0);
        (view.scroll, view.span, view.low, view.rows)
    })
}

#[test]
fn two_fingers_zoom_and_scroll_the_piano_roll() {
    let mut setup = Setup::new();
    setup.press(buttons::TRACKS);
    setup.with(|ui, _| ui.track = 1);
    setup.project.tracks[1].kind = KEYS;
    setup.press(SEQ);
    let before = roll_of(&mut setup);
    // Spread sideways: half as much time, and no note is added.
    two_fingers(
        &mut setup,
        [(500, 200), (700, 200)],
        &[[(470, 200), (730, 200)], [(380, 200), (820, 200)]],
    );
    let after = roll_of(&mut setup);
    assert_eq!(after.1, before.1 / 2, "zoomed in time");
    assert_eq!(after.3, before.3, "not in pitch");
    assert!(setup.project.tracks[1].patterns[0].notes().is_empty());
    // Both upwards: the rows go up with them, so lower keys come into view.
    two_fingers(
        &mut setup,
        [(500, 300), (700, 300)],
        &[[(500, 270), (700, 270)], [(500, 150), (700, 150)]],
    );
    let scrolled = roll_of(&mut setup);
    assert!(scrolled.2 < after.2, "{scrolled:?} {after:?}");
    assert_eq!(scrolled.1, after.1);
    assert!(setup.project.tracks[1].patterns[0].notes().is_empty());
}

#[test]
fn a_second_finger_puts_back_the_note_the_first_moved_but_resting_does_not() {
    let mut setup = two_notes_to_select();
    setup.tap(Tap::Select);
    let (x, y) = (170, 420);
    setup.with(|ui, studio| ui.touch_down(x, y, studio));
    setup.with(|ui, studio| ui.touch_move(x + 140, y, studio));
    let moved = starts_of(&setup, 0);
    assert_ne!(moved, [0, 96], "the note was dragged");
    // A finger resting changes nothing.
    setup.with(|ui, studio| ui.pinch(Some([(x + 140, y), (900, 200)]), studio));
    setup.with(|ui, studio| ui.pinch(Some([(x + 150, y), (902, 201)]), studio));
    assert_eq!(starts_of(&setup, 0), moved);
    // Once it moves too, they are two fingers, and the note goes back.
    setup.with(|ui, studio| ui.pinch(Some([(x + 150, y), (960, 200)]), studio));
    assert_eq!(starts_of(&setup, 0), [0, 96]);
    setup.with(|ui, studio| ui.touch_up(studio));
    assert_eq!(starts_of(&setup, 0), [0, 96]);
}

#[test]
fn a_second_finger_undoes_what_the_first_drew_in_the_lane_view() {
    let mut setup = two_notes_to_select();
    // Out of selecting again, to the Automation tab.
    // Out of selecting, to the Automation tab.
    setup.tap(Tap::Select);
    setup.tap(Tap::Tab(AUTOMATION_TAB as u8));
    setup.tap(Tap::LaneRow(2));
    // A tap goes by what was last drawn.
    setup.draw();
    let velocities = |setup: &Setup| {
        let notes = setup.project.tracks[0].patterns[0].notes();
        notes.iter().map(|note| note.velocity).collect::<Vec<_>>()
    };
    setup.with(|ui, studio| ui.touch_down(185, 400, studio));
    assert_ne!(velocities(&setup), [100, 100], "drawn");
    setup.with(|ui, studio| ui.pinch(Some([(185, 400), (700, 200)]), studio));
    setup.with(|ui, studio| ui.pinch(Some([(185, 400), (760, 200)]), studio));
    assert_eq!(velocities(&setup), [100, 100]);
}

#[test]
fn the_menu_clears_every_note_of_the_pattern_and_undo_brings_them_back() {
    let mut undoing = Undoing::new();
    undoing.setup.press(SEQ);
    for step in [0, 4] {
        let (x, y) = Setup::cell(step, 13);
        undoing.setup.draw();
        undoing.setup.with(|ui, studio| ui.touch(x, y, studio));
        undoing.settle();
    }
    let steps = undoing.setup.project.tracks[0].patterns[0].steps;
    undoing.setup.tap(Tap::Menu);
    undoing.setup.tap(Tap::ClearNotes);
    undoing.settle();
    assert_eq!(undoing.notes(), 0);
    assert_eq!(undoing.setup.project.tracks[0].patterns[0].steps, steps);
    undoing.rec_with(buttons::LEFT);
    assert_eq!(undoing.notes(), 2);
}

#[test]
fn the_longest_menu_stays_on_the_screen() {
    let mut setup = two_notes_to_select();
    setup.tap(Tap::Menu);
    setup.draw();
    let areas = &setup.ui.areas[..setup.ui.area_count];
    assert!(areas.iter().all(|(area, _)| area.y >= 0), "{areas:?}");
}

#[test]
fn the_fill_effect_is_chosen_from_the_menus() {
    let mut setup = Setup::new();
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::FillEffect));
    setup.tap(Tap::Choose(crate::fill::STUTTER));
    assert_eq!(setup.project.sends.fill[0], crate::fill::STUTTER);
    // The master's, from the Mixer's Master tab.
    for _ in 0..4 {
        setup.press(buttons::MIXER);
    }
    setup.tap(Tap::Menu);
    setup.tap(Tap::Question(Question::FillEffect));
    setup.tap(Tap::Choose(crate::fill::KILL));
    assert_eq!(setup.project.sends.fill[TRACKS], crate::fill::KILL);
}

#[test]
fn load_folder_and_a_table_open_the_samples() {
    let mut setup = Setup::new();
    setup.project.tracks[0].kind = KEYS;
    setup.press(INST);
    setup.tap(Tap::LoadFolder);
    assert!(setup.ui.picks_folder());
    setup.ui.take_request();
    setup.tap(Tap::Ask(PresetAsk::Load));
    // Still a folder when the program gets to it.
    assert_eq!(
        setup.ui.take_request(),
        Some(Request::Preset(PresetAsk::Load))
    );
    assert!(setup.ui.picks_folder());

    let mut setup = Setup::new();
    let track = &mut setup.project.tracks[0];
    (track.kind, track.own) = (WAVETABLE, crate::instrument::usual(WAVETABLE));
    track.slots.fill(Slot::EMPTY);
    setup.press(INST);
    setup.tap(Tap::LoadTable(1));
    assert!(setup.ui.picks_samples() && !setup.ui.picks_folder());
    assert_eq!(setup.ui.sample_target(), 1);
}

#[test]
fn parts_of_an_idea_are_kept_and_the_last_one_comes_back() {
    let mut setup = Setup::new();
    setup.ui.set_project("", false);
    setup.press(PROJ);
    setup.tap(Tap::Idea);
    assert_eq!(setup.ui.take_request(), Some(Request::Idea(0)));
    // As the program does it, and then something is changed.
    setup.ui.idea_made(false);
    setup.ui.set_idea(false);
    setup.ui.set_project("", true);
    setup.tap(Tap::Idea);
    setup.tap(Tap::KeepPart(0));
    setup.tap(Tap::KeepPart(2));
    // With parts kept nothing is asked, and there is nothing to go back to yet.
    setup.tap(Tap::NewIdea);
    assert_eq!(setup.ui.take_request(), Some(Request::Idea(0b101)));
    setup.ui.idea_made(true);
    setup.ui.set_idea(true);
    setup.tap(Tap::Idea);
    setup.tap(Tap::LastIdea);
    assert_eq!(setup.ui.take_request(), Some(Request::IdeaBack));
}

#[test]
fn a_loaded_table_keeps_the_settings_of_its_oscillator() {
    let mut project = crate::project::boxed();
    project.clear();
    let track = &mut project.tracks[0];
    track.kind = WAVETABLE;
    crate::kit::put_sample(track, 0, 1, 60, false, false).unwrap();
    track.slots[0].tune = 700;
    crate::kit::put_sample(track, 1, 2, 48, false, false).unwrap();
    crate::kit::put_sample(track, 0, 3, 48, false, false).unwrap();
    assert_eq!((track.slots[0].sample, track.slots[0].tune), (3, 700));
    assert_eq!(track.slots[1].sample, 2);
}
