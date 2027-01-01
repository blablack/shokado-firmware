//! Proj: the open project, the list of projects, the settings and the bento itself.

use core::fmt::Write;

use crate::project::Project;
use crate::resample;
use crate::ui::canvas::*;
use crate::ui::draw::{draw_popup, BOTTOM};
use crate::ui::draw::{Style, COLUMN};
use crate::ui::knobs::{note_letter, Setting};
use crate::ui::*;

/// Project names on the screen at once.
const SHOWN: usize = 6;
/// Setup's two rows of groups: the column of each, how many it is wide, its name and
/// which of [`TRACK_COLORS`] it has.
const GROUPS: [[(i32, i32, &str, usize); 3]; 2] = [
    [
        (0, 3, "Screen", 5),
        (3, 2, "Pads", 7),
        (5, 3, "Controller", 6),
    ],
    [
        (0, 4, "Recording", 0),
        (4, 4, "Starting up", 3),
        (8, 0, "", 0),
    ],
];
/// The heights of the bars on "Random idea".
const IDEA: [i32; 8] = [22, 40, 30, 52, 36, 46, 26, 34];

/// How long the song is, in bars: each part as often as it repeats, as long as the longest
/// pattern of its scene.
fn song_bars(project: &Project) -> u32 {
    let parts = &project.song[..usize::from(project.song_len).min(SONG)];
    parts
        .iter()
        .map(|part| {
            let scene = project.scenes[usize::from(part.scene) % SCENES];
            let steps = (0..TRACKS)
                .map(|track| {
                    let pattern = usize::from(scene[track]) % PATTERNS;
                    project.tracks[track].patterns[pattern].steps
                })
                .max()
                .unwrap_or(16);
            u32::from(steps.max(1)).div_ceil(16) * u32::from(part.repeats)
        })
        .sum()
}

/// A head in colour.
fn chip(canvas: &mut Canvas, rect: Rect, name: &str, color: u16) {
    canvas.round(rect, 6, color);
    canvas.text(rect, name, Face::B18, INK, Align::Center);
}

/// The bar under a value, in the value's colour.
fn level_bar(canvas: &mut Canvas, bed: Rect, amount: u8, color: u16) {
    canvas.round(bed, 3, LINE);
    if amount > 0 {
        let wide = (bed.wide * i32::from(amount.min(100)) / 100).max(bed.high);
        canvas.round(Rect::new(bed.x, bed.y, wide, bed.high), 3, color);
    }
}

/// The biggest face in which `value` is no wider than `wide`.
fn face_for(value: &str, wide: i32) -> Face {
    [Face::B41, Face::B31, Face::B26]
        .into_iter()
        .find(|face| width(value, *face) <= wide)
        .unwrap_or(Face::S22)
}

/// The twelve notes, with those of the scale lit.
fn draw_scale(canvas: &mut Canvas, project: &Project) {
    let at = Rect::new(16, 246, 400, 26);
    canvas.text(at, "The scale's notes", Face::S19, DIM, Align::Left);
    let notes = SCALES[usize::from(project.scale) % SCALES.len()].1;
    for note in 0..12u8 {
        let rect = Rect::new(4 + i32::from(note) * 106, 276, 102, 72);
        let above = (note + 12 - project.root % 12) % 12;
        let (fill, ink) = match (above == 0, notes >> above & 1 != 0) {
            (true, _) => (GREEN, INK),
            (false, true) => (shade(GREEN, PANEL, 34), TEXT),
            (false, false) => (PANEL, DIM),
        };
        canvas.round(rect, 6, fill);
        let name = note_letter(note);
        canvas.text(rect, name.as_str(), Face::B26, ink, Align::Center);
    }
}

impl Ui {
    pub(in crate::ui) fn draw_proj(&mut self, canvas: &mut Canvas, studio: &Studio) {
        match self.view {
            View::Project => self.draw_proj_tab(canvas, studio),
            View::Pads => self.draw_pads(canvas),
            View::Resample => self.draw_resample(canvas),
            View::Idea => {
                self.draw_proj_tab(canvas, studio);
                self.draw_idea_box(canvas);
            }
            View::Ask(_) => {
                self.draw_proj_tab(canvas, studio);
                let name = self.shown_project();
                let title = text(format_args!("{} has changes", name.as_str()));
                self.draw_question(
                    canvas,
                    title.as_str(),
                    "They are lost if you don't save them.",
                    &[
                        ("Save, then go on", Tap::SaveFirst),
                        ("Don't save", Tap::Discard),
                        ("Cancel", Tap::Done),
                    ],
                );
            }
        }
    }

    /// "Random idea" on an idea: which of its parts stay, and another one or the last.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_idea_box(&mut self, canvas: &mut Canvas) {
        // Nothing behind the box can be tapped.
        self.area_count = 0;
        canvas.dim(Rect::new(0, 0, WIDTH as i32, BOTTOM));
        draw_popup(canvas, Rect::new(240, 80, 800, 300), 12);
        let at = Rect::new(268, 100, 744, 44);
        canvas.text(at, "Random idea", Face::B31, TEXT, Align::Left);
        let at = Rect::new(268, 152, 744, 30);
        let line = "Tap the parts to keep.";
        canvas.text(at, line, Face::S22, DIM, Align::Left);
        for (n, name) in ["Drums", "Bass", "Chords", "Lead"].into_iter().enumerate() {
            let rect = Rect::new(268 + n as i32 * 189, 194, 177, 72);
            let kept = self.keep & 1 << n != 0;
            let style = Style::on(kept, Style::Plain);
            let label = if kept {
                text(format_args!("Keep {name}"))
            } else {
                text(format_args!("{name}"))
            };
            let tap = Tap::KeepPart(n as u8);
            self.push_button(canvas, rect, (label.as_str(), Face::S22), style, tap);
        }
        let new = Rect::new(268, 290, 240, 60);
        let label = ("New idea", Face::S22);
        self.push_button(canvas, new, label, Style::Main, Tap::NewIdea);
        if self.idea_back {
            let back = Rect::new(520, 290, 240, 60);
            let label = ("Last one", Face::S22);
            self.push_button(canvas, back, label, Style::Plain, Tap::LastIdea);
        }
        let cancel = Rect::new(772, 290, 240, 60);
        let label = ("Cancel", Face::S22);
        self.push_button(canvas, cancel, label, Style::Plain, Tap::Done);
    }

    fn draw_proj_tab(&mut self, canvas: &mut Canvas, studio: &Studio) {
        match self.tab() {
            PROJECTS_TAB => self.draw_projects(canvas),
            SETUP_TAB => self.draw_setup(canvas, studio),
            BENTO_TAB => self.draw_bento(canvas),
            _ => self.draw_song_settings(canvas, studio),
        }
    }

    fn shown_project(&self) -> Text {
        let name = self.project_name.as_str();
        let name = if name.is_empty() { "New project" } else { name };
        text(format_args!("{name}"))
    }

    /// The open project: its name, what belongs to the whole song, and its key.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_song_settings(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let name = self.shown_project();
        let at = Rect::new(16, 8, 1100, 46);
        canvas.text(at, name.as_str(), Face::B41, TEXT, Align::Left);
        let (state, color) = if self.changed {
            ("Changes not saved", AMBER)
        } else {
            ("Saved", DIM)
        };
        let at = Rect::new(16, 52, 600, 26);
        canvas.text(at, state, Face::S19, color, Align::Left);
        self.draw_song_tiles(canvas, studio);
        self.draw_idea_button(canvas);
        self.draw_click_button(canvas);
        draw_scale(canvas, studio.project);
        self.draw_facts(canvas, studio);
    }

    /// The settings of the knobs, as tiles in the knobs' columns.
    fn draw_song_tiles(&self, canvas: &mut Canvas, studio: &Studio) {
        let colors = [0, 1, 3, 3].map(|n| TRACK_COLORS[n]);
        let settings = self.settings(studio.project);
        for (column, (setting, color)) in settings.into_iter().zip(colors).enumerate() {
            if setting == Setting::Nothing {
                continue;
            }
            let shown = self.show(setting, studio);
            let unit = if setting == Setting::Tempo { "BPM" } else { "" };
            let name = if setting == Setting::Tempo {
                "Tempo"
            } else {
                shown.name.as_str()
            };
            let x = column as i32 * COLUMN + 4;
            canvas.round(Rect::new(x, 84, 152, 150), 8, PANEL);
            chip(canvas, Rect::new(x + 8, 92, 136, 30), name, color);
            let value = shown.value.as_str();
            let at = Rect::new(x + 4, 130, 144, 56);
            canvas.text(at, value, face_for(value, 140), TEXT, Align::Center);
            let at = Rect::new(x, 186, 152, 22);
            canvas.text(at, unit, Face::M17, DIM, Align::Center);
            level_bar(canvas, Rect::new(x + 12, 218, 128, 8), shown.amount, color);
        }
    }

    fn draw_idea_button(&mut self, canvas: &mut Canvas) {
        let rect = Rect::new(648, 84, 468, 150);
        canvas.round(rect, 8, TRACK_BED);
        let at = Rect::new(rect.x, 104, rect.wide, 50);
        canvas.text(at, "Random idea", Face::B41, TEXT, Align::Center);
        for (n, (high, color)) in IDEA.into_iter().zip(TRACK_COLORS).enumerate() {
            let bar = Rect::new(750 + n as i32 * 34, 224 - high, 24, high);
            canvas.round(bar, 4, color);
        }
        self.area(rect, Tap::Idea);
    }

    /// The metronome, on or off.
    fn draw_click_button(&mut self, canvas: &mut Canvas) {
        let on = self.extras.click.on;
        let rect = Rect::new(1124, 84, 152, 150);
        canvas.round(rect, 8, TRACK_BED);
        let head = Rect::new(1132, 92, 136, 30);
        canvas.round(head, 6, if on { RED } else { LINE });
        let ink = if on { INK } else { TEXT };
        canvas.text(head, "Click", Face::B18, ink, Align::Center);
        let at = Rect::new(rect.x, 130, rect.wide, 56);
        let (word, ink) = if on { ("On", TEXT) } else { ("Off", DIM) };
        canvas.text(at, word, Face::B41, ink, Align::Center);
        let at = Rect::new(rect.x, 196, rect.wide, 22);
        canvas.text(at, "tap to switch", Face::M17, DIM, Align::Center);
        self.area(rect, Tap::Click);
    }

    fn draw_facts(&self, canvas: &mut Canvas, studio: &Studio) {
        let project = &*studio.project;
        let scenes = text(format_args!("{}", project.scene_count));
        let bars = song_bars(project);
        // A bar has four beats, and the tempo is in tenths of beats a minute.
        let seconds = bars * 2400 / u32::from(project.tempo.max(1));
        let song = text(format_args!(
            "{bars} bars, {}:{:02}",
            seconds / 60,
            seconds % 60
        ));
        // Of a streamed sample, only its start takes memory.
        let bytes: usize = studio
            .bank
            .iter()
            .map(|info| {
                let kept = match info.head {
                    0 => info.frames,
                    head => head.min(info.frames),
                };
                kept as usize * usize::from(info.channels) * 2
            })
            .sum();
        let mut samples = text(format_args!(
            "{}, {}",
            project.sample_count,
            bytes.div_ceil(1_000_000)
        ));
        match self.extras.monitor.memory() {
            0 => _ = samples.write_str(" MB"),
            memory => _ = write!(samples, " of {memory} MB"),
        }
        let mut file = text(format_args!("{}", self.project_name.as_str()));
        if file.as_str().is_empty() {
            let _ = file.write_str("Not saved yet");
        } else {
            let _ = file.write_str(".shk");
        }
        for (column, (name, value, color)) in [
            ("Scenes", scenes.as_str(), 6),
            ("Song", song.as_str(), 5),
            ("Samples", samples.as_str(), 4),
            ("File", file.as_str(), 2),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(4 + column as i32 * 320, 362, 312, 70);
            canvas.round(rect, 8, PANEL);
            let line = |y, high| Rect::new(rect.x + 14, rect.y + y, rect.wide - 20, high);
            canvas.text(
                line(6, 24),
                name,
                Face::M17,
                TRACK_COLORS[color],
                Align::Left,
            );
            canvas.text(line(32, 30), value, Face::B26, TEXT, Align::Left);
        }
    }

    /// Every saved project, and what can be done with one that isn't open.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_projects(&mut self, canvas: &mut Canvas) {
        let at = Rect::new(16, 8, 800, 40);
        canvas.text(at, "Projects", Face::B31, TEXT, Align::Left);
        let first = self.project_at / SHOWN * SHOWN;
        for (row, number) in (first..self.project_count.min(first + SHOWN)).enumerate() {
            let rect = Rect::new(4, 52 + row as i32 * 55, 1272, 49);
            let on = number == self.project_at;
            canvas.round(rect, 8, if on { TRACK_COLORS[5] } else { PANEL });
            let name = self.projects[number];
            let ink = if on { INK } else { TEXT };
            let at = Rect::new(24, rect.y, 1000, rect.high);
            canvas.text(at, name.as_str(), Face::B26, ink, Align::Left);
            if name.as_str() == self.project_name.as_str() {
                let mark = Rect::new(1150, rect.y + 9, 108, 31);
                chip(canvas, mark, "Open now", GREEN);
            }
            self.area(rect, Tap::Project(number as u8));
        }
        if self.project_count == 0 {
            let at = Rect::new(24, 70, 600, 40);
            canvas.text(at, "None saved yet", Face::B26, DIM, Align::Left);
        }
        // Delete is far from the others, so that neither is hit for the other.
        let delete = Rect::new(4, 386, 152, 48);
        let label = ("Delete", Face::B26);
        self.push_button(canvas, delete, label, Style::Danger, Tap::Delete);
        for (x, word, color, tap) in [
            (964, "New", GREEN, Tap::New),
            (1124, "Open", TRACK_COLORS[5], Tap::Load),
        ] {
            let rect = Rect::new(x, 386, 152, 48);
            canvas.round(rect, 6, color);
            canvas.text(rect, word, Face::B26, INK, Align::Center);
            self.area(rect, tap);
        }
    }

    /// The bento's settings in two rows of groups. The knobs turn the framed row.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_setup(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let turned = self.setup_row;
        for (row, groups) in GROUPS.into_iter().enumerate() {
            let y = 4 + row as i32 * 220;
            for (column, wide, name, color) in groups {
                if wide == 0 {
                    continue;
                }
                let rect = Rect::new(column * COLUMN + 4, y, wide * COLUMN - 8, 212);
                canvas.round(rect, 10, PANEL);
                if usize::from(turned) == row {
                    canvas.outline(rect, 10, WHITE, 2);
                }
                let head = Rect::new(rect.x + 8, y + 8, rect.wide - 16, 30);
                chip(canvas, head, name, TRACK_COLORS[color]);
                self.area(rect, Tap::SetupRow(row as u8));
            }
            // The row's settings, whether or not the knobs are on it.
            self.setup_row = row as u8;
            let settings = self.settings(studio.project);
            for (column, setting) in settings.into_iter().enumerate() {
                if setting != Setting::Nothing {
                    let color = GROUPS[row]
                        .iter()
                        .find(|(from, wide, ..)| (*from..from + wide).contains(&(column as i32)))
                        .map_or(TEXT, |group| TRACK_COLORS[group.3]);
                    self.draw_setup_cell(canvas, studio, (column, row), (setting, color));
                }
            }
        }
        self.setup_row = turned;
    }

    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_setup_cell(
        &self,
        canvas: &mut Canvas,
        studio: &Studio,
        (column, row): (usize, usize),
        (setting, color): (Setting, u16),
    ) {
        let shown = self.show(setting, studio);
        let x = column as i32 * COLUMN + 12;
        let y = 50 + row as i32 * 220;
        canvas.round(Rect::new(x, y, 136, 150), 6, TRACK_BED);
        let at = Rect::new(x, y + 14, 136, 24);
        canvas.text(at, shown.name.as_str(), Face::S19, DIM, Align::Center);
        let value = shown.value.as_str();
        let at = Rect::new(x, y + 50, 136, 50);
        canvas.text(at, value, face_for(value, 132), TEXT, Align::Center);
        level_bar(
            canvas,
            Rect::new(x + 12, y + 124, 112, 8),
            shown.amount,
            color,
        );
    }

    /// The bento itself: what it is, and how busy.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_bento(&mut self, canvas: &mut Canvas) {
        let unknown = text(format_args!("Not known"));
        let battery = match self.extras.battery {
            Some(percent) if self.extras.charging => text(format_args!("{percent} %, charging")),
            Some(percent) => text(format_args!("{percent} %")),
            None => unknown,
        };
        // The current and what was learned, small, beside the word.
        let mut name = Text::EMPTY;
        let _ = name.write_str("Battery");
        if let Some(current) = self.extras.milliamps {
            let _ = write!(name, ", {current} mA");
        }
        if self.extras.gauge.capacity > 0 {
            let _ = write!(name, ", holds {} mAh", self.extras.gauge.capacity);
        }
        let card = self
            .extras
            .card_free
            .map_or(unknown, |free| text(format_args!("{free} GB free")));
        for (column, (name, value, color)) in [
            (name.as_str(), battery.as_str(), 3),
            ("SD card", card.as_str(), 2),
            ("Version", env!("CARGO_PKG_VERSION"), 6),
            ("Turns off", "10 min, no USB", 4),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(4 + column as i32 * 320, 4, 312, 92);
            canvas.round(rect, 8, PANEL);
            let head = Rect::new(rect.x + 8, 12, rect.wide - 16, 28);
            chip(canvas, head, name, TRACK_COLORS[color]);
            let at = Rect::new(rect.x, 46, rect.wide, 42);
            canvas.text(at, value, Face::B31, TEXT, Align::Center);
        }
        self.draw_monitor(canvas);
    }

    /// What to record of what is played, and for how long.
    fn draw_resample(&mut self, canvas: &mut Canvas) {
        let at = Rect::new(16, 10, 800, 46);
        canvas.text(at, "Resample", Face::B41, TEXT, Align::Left);
        let from = match self.take_source {
            resample::MIX => text(format_args!("The whole mix")),
            track => text(format_args!("Track {track}")),
        };
        let length = match resample::LENGTHS[self.take_length] {
            0 => text(format_args!("Until Stop")),
            1 => text(format_args!("1 bar")),
            bars => text(format_args!("{bars} bars")),
        };
        for (row, (name, value, tap)) in [
            ("Record", from, Tap::ResampleFrom),
            ("Length", length, Tap::ResampleLength),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 90 + row as i32 * 84;
            let at = Rect::new(24, y, 200, 72);
            canvas.text(at, name, Face::B26, DIM, Align::Left);
            let button = Rect::new(240, y, 560, 72);
            let label = (value.as_str(), Face::S22);
            self.push_button(canvas, button, label, Style::Plain, tap);
        }
        let note = "From the start of a bar. It is saved in the card's folder \"record\".";
        let at = Rect::new(24, 280, 1200, 32);
        canvas.text(at, note, Face::S22, DIM, Align::Left);
        let note =
            "Stems: a file for each track, of the patterns that Play would play, once round.";
        let at = Rect::new(24, 316, 1200, 32);
        canvas.text(at, note, Face::S22, DIM, Align::Left);
        let stems = Rect::new(4, 390, 240, 46);
        let label = ("Export stems", Face::S22);
        self.push_button(canvas, stems, label, Style::Plain, Tap::Stems);
        let cancel = Rect::new(964, 390, 152, 46);
        let label = ("Cancel", Face::S22);
        self.push_button(canvas, cancel, label, Style::Plain, Tap::Done);
        let go = Rect::new(1124, 390, 152, 46);
        let label = ("Start", Face::S22);
        self.push_button(canvas, go, label, Style::Main, Tap::Record);
    }

    /// The 16 pads as they lie on the bento, with what each reads, to find the noisy ones.
    fn draw_pads(&mut self, canvas: &mut Canvas) {
        let at = Rect::new(16, 10, 500, 46);
        canvas.text(at, "Pad settings", Face::B41, TEXT, Align::Left);
        for pad in 0..16 {
            let x = 4 + (pad % 8) as i32 * COLUMN;
            let rect = Rect::new(x, 66 + (pad / 8) as i32 * 126, 152, 118);
            canvas.round(rect, 8, PANEL);
            if pad == self.pad_at {
                canvas.outline(rect, 8, WHITE, 2);
            }
            let line = |y, high| Rect::new(rect.x + 12, rect.y + y, rect.wide - 16, high);
            let name = text(format_args!("Pad {}", pad + 1));
            canvas.text(line(4, 22), name.as_str(), Face::M17, DIM, Align::Left);
            let reads = text(format_args!("{}", self.extras.readings[pad]));
            let ink = if self.pads[pad].down { GREEN } else { TEXT };
            canvas.text(line(28, 34), reads.as_str(), Face::B31, ink, Align::Left);
            let top = text(format_args!("top {}", self.extras.highest[pad]));
            canvas.text(line(66, 22), top.as_str(), Face::M17, DIM, Align::Left);
            let levels = self.extras.levels[pad];
            let set = text(format_args!("{} / {}", levels.press, levels.release));
            canvas.text(line(90, 22), set.as_str(), Face::M17, DIM, Align::Left);
            self.area(rect, Tap::PickPad(pad as u8));
        }
        let levels = self.extras.levels[self.pad_at];
        for (column, name, level) in [
            (0, "Goes down at", levels.press),
            (1, "Lets go below", levels.release),
        ] {
            let rect = Rect::new(4 + column * COLUMN, 322, 152, 76);
            canvas.round(rect, 8, PANEL);
            let line = |y, high| Rect::new(rect.x + 12, rect.y + y, rect.wide - 16, high);
            canvas.text(line(6, 24), name, Face::M17, DIM, Align::Left);
            let value = text(format_args!("{level}"));
            canvas.text(line(34, 34), value.as_str(), Face::B31, TEXT, Align::Left);
        }
        let at = Rect::new(332, 340, 760, 40);
        let note = "Hit or tap a pad to choose it. Its numbers: now, highest, down / let go.";
        canvas.text(at, note, Face::S19, DIM, Align::Left);
        let done = Rect::new(1124, 390, 152, 46);
        self.push_button(canvas, done, ("Done", Face::S22), Style::Main, Tap::Done);
    }
}
