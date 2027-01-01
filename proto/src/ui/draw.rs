//! The parts every page has: the bottom bar, the menu, the knob drawer and messages on top.

use super::canvas::*;
use super::saver::Screen;
use super::*;
use crate::when::{BACKWARDS, BOTH_WAYS, FORWARDS};

/// Where the bottom bar starts. Pages have everything above it.
pub(super) const BOTTOM: i32 = 440;
pub(super) const COLUMN: i32 = 160;

/// What a button on the screen looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    Plain,
    /// A lower one, on a panel.
    Soft,
    /// The one to tap, or the one that is on: white.
    Main,
    /// Takes something away.
    Danger,
    /// A choice among panels, and the chosen one in its track's colour.
    Panel,
    Chosen(u16),
}

impl Style {
    /// The fill and the text.
    fn colors(self) -> (u16, u16) {
        match self {
            Self::Plain => (BUTTON, TEXT),
            Self::Soft => (SOFT, TEXT),
            Self::Main => (WHITE, INK),
            Self::Danger => (BUTTON, RED),
            Self::Panel => (PANEL, TEXT),
            Self::Chosen(color) => (color, INK),
        }
    }

    pub(super) fn on(on: bool, off: Self) -> Self {
        if on {
            Self::Main
        } else {
            off
        }
    }
}

impl Ui {
    /// Draw the whole screen.
    pub fn draw(&mut self, canvas: &mut Canvas, studio: &Studio) {
        canvas.fill(Rect::new(0, 0, WIDTH as i32, HEIGHT as i32), BACKGROUND);
        // What the last page had stays where a finger finds it: a touch wakes the screen and
        // does what it would have done.
        let screen = self.screen();
        if self.loading.is_none() && screen != Screen::Page {
            if screen == Screen::Saver {
                self.draw_saver(canvas, studio);
            }
            return;
        }
        self.area_count = 0;
        if self.loading.is_some() || self.now < self.splash_until {
            draw_splash(canvas, self.loading.as_ref().map_or("", Text::as_str));
            return;
        }
        match self.page {
            Page::Tracks => self.draw_tracks(canvas, studio),
            Page::Inst => self.draw_inst(canvas, studio),
            Page::Seq => self.draw_seq(canvas, studio),
            Page::Launch => self.draw_launch(canvas, studio),
            Page::Scene => self.draw_scenes(canvas, studio),
            Page::Song => self.draw_song(canvas, studio),
            Page::Mixer => self.draw_mixer(canvas, studio),
            Page::Fx => self.draw_fx(canvas, studio),
            Page::Proj => self.draw_proj(canvas, studio),
        }
        self.draw_bar(canvas, studio);
        if self.menu_open {
            self.draw_menu(canvas, studio);
        }
        if self.drawer_open() {
            self.draw_drawer(canvas, studio);
        }
        self.draw_overlays(canvas, studio);
        self.draw_keyboard(canvas);
    }

    /// Say that a tap there does this.
    pub(super) fn area(&mut self, area: Rect, tap: Tap) {
        if let Some(free) = self.areas.get_mut(self.area_count) {
            *free = (area, tap);
            self.area_count += 1;
        }
    }

    /// A button on the screen.
    pub(super) fn push_button(
        &mut self,
        canvas: &mut Canvas,
        rect: Rect,
        (label, face): (&str, Face),
        style: Style,
        tap: Tap,
    ) {
        let (fill, ink) = style.colors();
        let radius = if rect.high >= 56 { 8 } else { 6 };
        canvas.round(rect, radius, fill);
        canvas.text(rect.inside(2), label, face, ink, Align::Center);
        self.area(rect, tap);
    }

    /// What the menu offers here: actions, never places.
    pub(super) fn menu(&self, project: &Project) -> &'static [(&'static str, Tap)] {
        let jamming = self.jam.on();
        match self.page {
            Page::Tracks if self.split.on() => &[
                ("One track", Tap::Split),
                ("Fill effect", Tap::Question(Question::FillEffect)),
                ("Voice priority", Tap::Question(Question::Priority)),
                ("Output", Tap::Question(Question::Output)),
            ],
            Page::Tracks => &[
                ("Split pads", Tap::Split),
                ("Fill effect", Tap::Question(Question::FillEffect)),
                ("Rename track", Tap::RenameTrack),
                ("Pressure", Tap::Touch(false)),
                ("Slide", Tap::Touch(true)),
                ("Voice priority", Tap::Question(Question::Priority)),
                ("Output", Tap::Question(Question::Output)),
            ],
            Page::Seq if self.lane_row > 0 => &[
                ("Notes", Tap::SeqView),
                ("Quantize", Tap::Question(Question::Quantize)),
                ("Humanize", Tap::Question(Question::Humanize)),
                ("Play direction", Tap::Question(Question::Direction)),
                ("Keep faults", Tap::KeepFaults),
            ],
            Page::Seq => &[
                ("Automation", Tap::SeqView),
                ("Quantize", Tap::Question(Question::Quantize)),
                ("Humanize", Tap::Question(Question::Humanize)),
                ("Clear notes", Tap::ClearNotes),
                ("Clear expression", Tap::ClearMoves),
                ("Play direction", Tap::Question(Question::Direction)),
                ("Keep faults", Tap::KeepFaults),
            ],
            Page::Launch if jamming => &[
                ("End jam", Tap::Jam),
                ("Copy pattern", Tap::CopyPattern),
                ("Paste pattern", Tap::PastePattern),
            ],
            Page::Launch => &[
                ("Record jam", Tap::Jam),
                ("Copy pattern", Tap::CopyPattern),
                ("Paste pattern", Tap::PastePattern),
            ],
            Page::Scene if jamming => &[
                ("End jam", Tap::Jam),
                ("Save playing here", Tap::OverwriteScene),
                ("Save as new scene", Tap::SaveScene),
                ("Rename scene", Tap::RenameScene),
            ],
            Page::Scene => &[
                ("Record jam", Tap::Jam),
                ("Save playing here", Tap::OverwriteScene),
                ("Save as new scene", Tap::SaveScene),
                ("Rename scene", Tap::RenameScene),
            ],
            Page::Mixer if self.shown_tab(project) == MASTER_TAB => {
                &[("Fill effect", Tap::Question(Question::FillEffect))]
            }
            Page::Song if jamming => &[("End jam", Tap::Jam)],
            Page::Song => &[("Record jam", Tap::Jam)],
            Page::Inst if self.shown_tab(project) == PRESETS_TAB => &[
                ("Rename", Tap::Later),
                ("Move to folder", Tap::Later),
                ("New folder", Tap::Later),
                ("Delete", Tap::Later),
            ],
            Page::Inst => &[
                ("New instrument", Tap::Question(Question::NewKind)),
                ("Slice this sound", Tap::Make(SAMPLER)),
                ("Granulate this sound", Tap::Make(GRANULAR)),
            ],
            Page::Proj if self.view == View::Project && self.tab() == 0 => &[
                ("Save", Tap::Save),
                ("Save as a copy", Tap::SaveCopy),
                ("Rename", Tap::Rename),
                ("Save as template", Tap::SaveTemplate),
                ("Resample", Tap::Resample),
                ("Export stems", Tap::Stems),
            ],
            Page::Proj if self.view == View::Project && self.tab() == SETUP_TAB => {
                &[("Pad settings", Tap::ShowPads)]
            }
            Page::Proj if self.view == View::Project && self.tab() == BENTO_TAB => {
                &[("microSD mode", Tap::Card)]
            }
            Page::Proj if self.view == View::Pads => &[("Reset all pads", Tap::ResetPads)],
            _ => &[],
        }
    }

    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_menu(&mut self, canvas: &mut Canvas, studio: &Studio) {
        // Nothing behind the menu can be tapped, and a tap there closes it.
        self.area_count = 0;
        self.area(Rect::new(0, 0, WIDTH as i32, HEIGHT as i32), Tap::Menu);
        let items = self.menu(studio.project);
        // Where notes and patterns are played, a fill can be asked for, after the rest.
        let fill = if studio.engine.filling {
            "End fill"
        } else {
            "Fill"
        };
        let fill = matches!(self.page, Page::Seq | Page::Launch).then_some((fill, Tap::Fill));
        let count = items.len() + usize::from(fill.is_some());
        // A long menu has its rows closer together, to stay on the screen.
        let apart = ((BOTTOM - 16) / count.max(1) as i32).min(56);
        let high = count as i32 * apart + 12;
        let popup = Rect::new(908, BOTTOM - 4 - high, 368, high);
        draw_popup(canvas, popup, 10);
        for (n, (label, tap)) in items.iter().copied().chain(fill).enumerate() {
            let rect = Rect::new(916, popup.y + 8 + n as i32 * apart, 352, apart - 4);
            self.push_button(canvas, rect, (label, Face::S22), Style::Plain, tap);
        }
    }

    /// What all eight knobs do, over the top of the page while one is turned.
    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_drawer(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let drawer = Rect::new(0, 0, WIDTH as i32, 80);
        canvas.fill(drawer, BACKGROUND);
        canvas.fill(Rect::new(0, 80, WIDTH as i32, 3), WHITE);
        self.area(drawer, Tap::Nothing);
        for (n, setting) in self.settings(studio.project).into_iter().enumerate() {
            let x = n as i32 * COLUMN;
            let slot = Rect::new(x + 4, 4, COLUMN - 8, 68);
            canvas.round(slot, 8, PANEL);
            if setting == knobs::Setting::Nothing {
                continue;
            }
            // The knob turned last, or all that change the note under a finger.
            let change_note = if self.tab() == GLITCH_TAB { 2..8 } else { 4..7 };
            let held = self.press.is_some() && self.page == Page::Seq && change_note.contains(&n);
            let chosen = n == self.drawer_knob || held;
            if chosen {
                canvas.outline(slot, 8, WHITE, 2);
            }
            let shown = self.show(setting, studio);
            let name = Rect::new(x + 16, 7, 132, 20);
            let ink = if chosen { TEXT } else { DIM };
            canvas.text(name, shown.name.as_str(), Face::M17, ink, Align::Left);
            let value = Rect::new(x + 16, 27, 132, 34);
            canvas.text(value, shown.value.as_str(), Face::B31, TEXT, Align::Left);
            draw_amount(canvas, Rect::new(x + 16, 62, 128, 5), shown.amount, TEXT);
        }
    }

    #[inline(never)] // its own frame: drawing is deep in the stack
    fn draw_overlays(&mut self, canvas: &mut Canvas, studio: &Studio) {
        if let Some(name) = self.recovery {
            let title = match name.as_str() {
                "" => text(format_args!("Unsaved work was kept")),
                name => text(format_args!("Unsaved work on {name}")),
            };
            let line = "Kept as the bento turned off. The saved project is as it was.";
            let choices = [
                ("Bring it back", Tap::Recover),
                ("Throw it away", Tap::ForgetRecovery),
            ];
            self.draw_question(canvas, title.as_str(), line, &choices);
        } else if let Some(Request::Delete(number)) = self.asking {
            let name = self.project_at(number).unwrap_or("it");
            let title = text(format_args!("Delete {name}?"));
            self.draw_question(
                canvas,
                title.as_str(),
                "It can't be brought back. Its samples stay on the card.",
                &[
                    ("Keep it", Tap::Answer(false)),
                    ("Delete", Tap::Answer(true)),
                ],
            );
        } else if let Some(question) = self.question {
            self.draw_menu_question(canvas, question, studio);
        } else if let Some((title, line)) = self.missing {
            self.draw_question(canvas, title.as_str(), line.as_str(), &[("OK", Tap::Read)]);
        } else if !self.message.as_str().is_empty() {
            let message = self.message.as_str();
            let wide = width(message, Face::B31) + 64;
            let rect = Rect::new(640 - wide / 2, 180, wide, 72);
            draw_popup(canvas, rect, 12);
            canvas.text(rect.inside(8), message, Face::B31, TEXT, Align::Center);
        }
    }

    fn draw_menu_question(&mut self, canvas: &mut Canvas, question: Question, studio: &Studio) {
        let project = &*studio.project;
        if question == Question::ReplacePattern {
            let title = "That pattern has notes";
            let line = "The copied pattern takes their place.";
            let choices = [("Replace", Tap::Choose(0)), ("Cancel", Tap::Dismiss)];
            self.draw_question(canvas, title, line, &choices);
            return;
        }
        let grid = roll::GRIDS[usize::from(self.grid) % roll::GRIDS.len()].0;
        let (title, line, names) = match question {
            Question::ReplacePattern => return,
            Question::Keep => (
                text(format_args!("Keep what you just played")),
                "The last bars become a pattern of its own.",
                ["1 bar", "2 bars", "4 bars"],
            ),
            Question::Quantize => (
                text(format_args!("Quantize to {grid}")),
                "How far every note of the pattern moves towards the grid.",
                ["100 %", "50 %", "25 %"],
            ),
            Question::Humanize => (
                text(format_args!("Humanize")),
                "Every note of the pattern, a bit off in time and velocity, at random.",
                ["Little", "Some", "A lot"],
            ),
            Question::Direction => {
                self.draw_direction_question(canvas, studio);
                return;
            }
            Question::Priority => {
                self.draw_priority_question(canvas, project);
                return;
            }
            Question::Output => {
                self.draw_output_question(canvas, project);
                return;
            }
            Question::Target => {
                self.draw_target_question(canvas, studio);
                return;
            }
            Question::NewKind => {
                self.draw_new_question(canvas, project);
                return;
            }
            Question::Effect => {
                self.draw_effect_question(canvas, project);
                return;
            }
            Question::FillEffect => {
                self.draw_fill_question(canvas, project);
                return;
            }
        };
        let choices = [
            (names[0], Tap::Choose(0)),
            (names[1], Tap::Choose(1)),
            (names[2], Tap::Choose(2)),
            ("Cancel", Tap::Dismiss),
        ];
        // Nothing is set here, so no button is in white.
        self.draw_choices(canvas, title.as_str(), line, &choices, None);
    }

    fn draw_direction_question(&mut self, canvas: &mut Canvas, studio: &Studio) {
        let number = studio.engine.pattern(self.track);
        let direction = studio.project.tracks[self.track].patterns[number].direction;
        let title = "Which way round the pattern goes";
        let line = "Backwards: the last step first. Both ways: every other time round.";
        let choices = [
            ("Forwards", Tap::Choose(FORWARDS)),
            ("Backwards", Tap::Choose(BACKWARDS)),
            ("Both ways", Tap::Choose(BOTH_WAYS)),
            ("Cancel", Tap::Dismiss),
        ];
        let now = usize::from(direction.min(BOTH_WAYS));
        self.draw_choices(canvas, title, line, &choices, Some(now));
    }

    /// The questions that show a setting have the white button on what is set now.
    fn draw_priority_question(&mut self, canvas: &mut Canvas, project: &Project) {
        let (now, name) = match project.tracks[self.track].priority {
            HIGH_PRIORITY => (0, "High"),
            LOW_PRIORITY => (2, "Low"),
            _ => (1, "Normal"),
        };
        let title = text(format_args!(
            "Voice priority of track {}: {name}",
            self.track + 1
        ));
        let line = "When there are too many voices, those of low priority go first.";
        let choices = [
            ("High", Tap::Choose(0)),
            ("Normal", Tap::Choose(1)),
            ("Low", Tap::Choose(2)),
            ("Cancel", Tap::Dismiss),
        ];
        self.draw_choices(canvas, title.as_str(), line, &choices, Some(now));
    }

    fn draw_output_question(&mut self, canvas: &mut Canvas, project: &Project) {
        let output = project.tracks[self.track].output;
        let now = OUTPUT_CHOICES
            .iter()
            .position(|&(_, choice)| choice == output)
            .unwrap_or(0);
        let title = text(format_args!(
            "Output of track {}: {}",
            self.track + 1,
            OUTPUT_CHOICES[now].0
        ));
        let line = "Out 1 to 3: no sends or master FX. A track on Out 1 takes it from Main.";
        let mut choices = [("Cancel", Tap::Dismiss); OUTPUT_CHOICES.len() + 1];
        for (n, (choice, &(name, _))) in choices.iter_mut().zip(&OUTPUT_CHOICES).enumerate() {
            *choice = (name, Tap::Choose(n as u8));
        }
        self.draw_choices(canvas, title.as_str(), line, &choices, Some(now));
    }

    /// A question in the middle of the screen. The first choice is the one in white.
    pub(super) fn draw_question(
        &mut self,
        canvas: &mut Canvas,
        title: &str,
        line: &str,
        choices: &[(&str, Tap)],
    ) {
        self.draw_choices(canvas, title, line, choices, Some(0));
    }

    /// A question with the choice number `white` in white, if any.
    pub(super) fn draw_choices(
        &mut self,
        canvas: &mut Canvas,
        title: &str,
        line: &str,
        choices: &[(&str, Tap)],
        white: Option<usize>,
    ) {
        // Nothing behind the question can be tapped.
        self.area_count = 0;
        canvas.dim(Rect::new(0, 0, WIDTH as i32, BOTTOM));
        draw_popup(canvas, Rect::new(240, 110, 800, 220), 12);
        let at = Rect::new(268, 130, 744, 44);
        canvas.text(at, title, Face::B31, TEXT, Align::Left);
        let at = Rect::new(268, 182, 744, 30);
        canvas.text(at, line, Face::S22, DIM, Align::Left);
        for (n, &(label, tap)) in choices.iter().enumerate() {
            // Three fit at their full width, more share it.
            let count = choices.len() as i32;
            let wide = ((744 - 12 * (count - 1)) / count).min(240);
            let rect = Rect::new(268 + n as i32 * (wide + 12), 246, wide, 60);
            let danger = matches!(tap, Tap::Discard | Tap::ForgetRecovery | Tap::Answer(true));
            let style = match (white == Some(n), danger) {
                (true, _) => Style::Main,
                (_, true) => Style::Danger,
                _ => Style::Plain,
            };
            self.push_button(canvas, rect, (label, Face::S22), style, tap);
        }
    }
}

/// A box that lies over the page.
fn draw_popup(canvas: &mut Canvas, rect: Rect, radius: i32) {
    canvas.round(rect, radius, POPUP);
    canvas.outline(rect, radius, POPUP_EDGE, 2);
}

/// The bar under a value, filled as far as the value is.
pub(super) fn draw_amount(canvas: &mut Canvas, bed: Rect, amount: u8, color: u16) {
    canvas.round(bed, 3, LINE);
    let wide = bed.wide * i32::from(amount.min(100)) / 100;
    canvas.round(Rect::new(bed.x, bed.y, wide, bed.high), 3, color);
}

/// Says that a track plays chords or an arpeggio.
pub(super) fn draw_badge(canvas: &mut Canvas, x: i32, y: i32, word: &str) {
    let rect = Rect::new(x, y, 48, 20);
    canvas.round(rect, 4, WHITE);
    canvas.text(rect, word, Face::B14, INK, Align::Center);
}

/// The name and the version, under a bar in each track's colour, and what is going on.
pub fn draw_splash(canvas: &mut Canvas, doing: &str) {
    canvas.fill(Rect::new(0, 0, WIDTH as i32, HEIGHT as i32), BACKGROUND);
    for (n, color) in TRACK_COLORS.into_iter().enumerate() {
        let bar = Rect::new(n as i32 * COLUMN + 4, 4, 152, 12);
        canvas.round(bar, 6, color);
    }
    let name = Rect::new(0, 140, WIDTH as i32, 150);
    canvas.text(name, "Shokado", Face::B148, TEXT, Align::Center);
    let version = text(format_args!("Version {}", env!("CARGO_PKG_VERSION")));
    let at = Rect::new(0, 300, WIDTH as i32, 34);
    canvas.text(at, version.as_str(), Face::B26, DIM, Align::Center);
    let at = Rect::new(0, 400, WIDTH as i32, 34);
    canvas.text(at, doing, Face::B26, TEXT, Align::Center);
}

/// How high the bar is that shows how far something has got.
pub const PROGRESS_HIGH: usize = 16;

/// A bar along the bottom edge: `done` of `all` are done. It is drawn over whatever is there,
/// and only needs the last [`PROGRESS_HIGH`] rows to be drawn.
pub fn draw_progress(canvas: &mut Canvas, done: usize, all: usize) {
    let top = (HEIGHT - PROGRESS_HIGH) as i32;
    let strip = Rect::new(0, top, WIDTH as i32, PROGRESS_HIGH as i32);
    canvas.fill(strip, BACKGROUND);
    let bed = Rect::new(4, top + 2, WIDTH as i32 - 8, PROGRESS_HIGH as i32 - 4);
    canvas.round(bed, 6, PANEL);
    // These may be bytes of a long file.
    let part = done.min(all) as u64 * bed.wide as u64 / all.max(1) as u64;
    let wide = part as i32;
    canvas.round(Rect::new(bed.x, bed.y, wide, bed.high), 6, TEXT);
}

/// What a tile shows: a setting's name, its value, what it is in, and how far up it is.
pub(super) struct Tile<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub unit: &'a str,
    pub amount: u8,
    /// The colours of the value and of the bar.
    pub colors: (u16, u16),
}

/// A setting in the column of its knob.
pub(super) fn draw_tile(canvas: &mut Canvas, rect: Rect, tile: &Tile) {
    canvas.round(rect, 8, PANEL);
    let line = |y, high| Rect::new(rect.x + 12, rect.y + y, rect.wide - 18, high);
    canvas.text(line(8, 26), tile.name, Face::S19, DIM, Align::Left);
    let fits = |face| width(tile.value, face) <= rect.wide - 18;
    let face = [Face::B41, Face::B31]
        .into_iter()
        .find(|face| fits(*face))
        .unwrap_or(Face::B26);
    let (ink, bar) = tile.colors;
    canvas.text(line(40, 56), tile.value, face, ink, Align::Left);
    canvas.text(line(98, 22), tile.unit, Face::M17, DIM, Align::Left);
    let bed = Rect::new(rect.x + 12, rect.y + 130, rect.wide - 24, 7);
    draw_amount(canvas, bed, tile.amount, bar);
}

/// The face of an effect's name on its card. The biggest one has no capital T.
pub(super) fn name_face(kind: u8) -> Face {
    if kind == crate::effects::TAPE {
        Face::B41
    } else {
        Face::B52
    }
}
