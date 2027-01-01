//! The bottom bar, as `docs/shokado/ux.md` has it: the track, its pattern, the page's tabs
//! folded into icons, the play position and the menu.

use super::canvas::*;
use super::draw::BOTTOM;
use super::*;

/// Every tab there is, in the order of the icons in tools/icons.py, then those whose icon is
/// drawn here: the font is in the flashed build, so a new icon in it means flashing.
pub(super) const TABS: [&str; 21] = [
    "Sample",
    "Grain",
    "Envelope",
    "Filter",
    "Play",
    "Presets",
    "Tracks",
    "Sends",
    "Song",
    "Setup",
    "Track",
    "Master",
    "Bento",
    "Waves",
    "Notes",
    "Glitch",
    "Mod",
    "LFO",
    "EQ",
    "Projects",
    "Automation",
];
/// The chosen tab shows its name, the others only their icon.
const CHOSEN_WIDE: i32 = 150;
const FOLDED_WIDE: i32 = 48;
/// Where the tabs start beside the track and its pattern.
const AFTER_TRACK: i32 = 212;
/// At or below this many percent the bar shows the battery.
const BATTERY_LOW: u8 = 15;

/// Draw the icon of a tab, 20 by 20.
fn draw_icon(canvas: &mut Canvas, (x, y): (i32, i32), name: &str, ink: u16) {
    let at = TABS.iter().position(|tab| *tab == name).unwrap_or(0);
    if let Some(letter) = "abcdefghijkl".get(at..at + 1) {
        let mark = Rect::new(x, y, 20, 20);
        canvas.text(mark, letter, Face::Icons, ink, Align::Left);
        return;
    }
    if name == "Projects" {
        // A list.
        for row in 0..3 {
            canvas.fill(Rect::new(x + 2, y + 3 + row * 6, 3, 3), ink);
            canvas.fill(Rect::new(x + 7, y + 3 + row * 6, 11, 3), ink);
        }
        return;
    }
    if name == "Automation" {
        // A line from point to point, as drawn in a lane.
        for (n, up) in [3, 5, 8, 11, 13, 11, 8, 8, 8].into_iter().enumerate() {
            canvas.fill(Rect::new(x + 1 + n as i32 * 2, y + 17 - up, 2, 3), ink);
        }
        for (right, down) in [(0, 13), (8, 3), (16, 8)] {
            canvas.fill(Rect::new(x + right, y + down, 5, 5), ink);
        }
        return;
    }
    if name == "EQ" {
        // A curve through three bands.
        for (n, up) in [4, 7, 11, 12, 9, 7, 9, 13, 15].into_iter().enumerate() {
            canvas.fill(Rect::new(x + 1 + n as i32 * 2, y + 17 - up, 2, 3), ink);
        }
        return;
    }
    if name == "Waves" {
        // Once up and down.
        for (n, up) in [8, 13, 15, 13, 8, 3, 1, 3, 8].into_iter().enumerate() {
            canvas.fill(Rect::new(x + 1 + n as i32 * 2, y + 16 - up, 2, 4), ink);
        }
        return;
    }
    if name == "Notes" || name == "Glitch" {
        // Notes of a piano roll, and one cut into pieces.
        let bars: &[(i32, i32, i32)] = if name == "Notes" {
            &[(1, 3, 10), (7, 9, 10), (3, 15, 8)]
        } else {
            &[(1, 9, 6), (9, 9, 4), (15, 9, 2), (19, 9, 1)]
        };
        for &(right, down, wide) in bars {
            let high = if name == "Notes" { 3 } else { 6 };
            canvas.fill(Rect::new(x + right, y + down, wide, high), ink);
        }
        return;
    }
    if name == "Mod" {
        // The points of a matrix, three by three, one of them bigger.
        for n in 0..9 {
            let size = if n == 4 { 6 } else { 3 };
            let at = |place: i32| 3 + place * 6 - (size - 3) / 2;
            canvas.fill(Rect::new(x + at(n % 3), y + at(n / 3), size, size), ink);
        }
        return;
    }
    if name == "LFO" {
        // Once up and down, smoothly.
        for (n, up) in [8, 12, 15, 16, 15, 12, 8, 4, 1, 0, 1, 4, 8]
            .into_iter()
            .enumerate()
        {
            let at = x + n as i32 * 3 / 2;
            canvas.fill(Rect::new(at, y + 17 - up, 2, 3), ink);
        }
        return;
    }
    // Bars of a level, for the bento and how busy it is.
    for (n, high) in [6, 12, 9, 16].into_iter().enumerate() {
        canvas.fill(Rect::new(x + 1 + n as i32 * 5, y + 18 - high, 3, high), ink);
    }
}

impl Ui {
    #[inline(never)] // its own frame: drawing is deep in the stack
    pub(super) fn draw_bar(&mut self, canvas: &mut Canvas, studio: &Studio) {
        canvas.fill(Rect::new(0, BOTTOM, WIDTH as i32, 40), BAR_FILL);
        let tabs_at = if self.about_one_track() {
            self.draw_track(canvas, studio);
            AFTER_TRACK
        } else {
            4
        };
        self.draw_tabs(canvas, studio.project, tabs_at);
        self.draw_battery(canvas);
        self.draw_position(canvas, studio);
        if !self.menu(studio.project).is_empty() {
            for line in 0..3 {
                let bar = Rect::new(1240, BOTTOM + 11 + line * 8, 24, 3);
                canvas.fill(bar, TEXT);
            }
            self.area(Rect::new(1228, BOTTOM + 3, 48, 34), Tap::Menu);
        }
    }

    fn about_one_track(&self) -> bool {
        match self.page {
            Page::Tracks | Page::Inst | Page::Seq | Page::Launch => true,
            // The FX page has the tracks as big buttons, or is about the master.
            _ => false,
        }
    }

    /// The track in its colour, and the letter of its pattern where that matters.
    fn draw_track(&self, canvas: &mut Canvas, studio: &Studio) {
        let color = TRACK_COLORS[self.track];
        let name = self.track_name(studio.project, self.track);
        let track = text(format_args!("{}  {}", self.track + 1, name.as_str()));
        let chip = Rect::new(4, BOTTOM + 4, 152, 32);
        canvas.round(chip, 6, color);
        canvas.text(
            chip.inside(2),
            track.as_str(),
            Face::B18,
            INK,
            Align::Center,
        );
        if matches!(self.page, Page::Tracks | Page::Launch | Page::Seq) {
            let pattern = studio.engine.pattern(self.track);
            let letter = text(format_args!("{}", (b'A' + pattern as u8) as char));
            let rect = Rect::new(164, BOTTOM + 4, 36, 32);
            canvas.outline(rect, 6, color, 2);
            canvas.text(rect, letter.as_str(), Face::B18, color, Align::Center);
        }
    }

    /// The tabs as one row of connected parts.
    fn draw_tabs(&mut self, canvas: &mut Canvas, project: &Project, from: i32) {
        let tabs = self.tabs_of(self.page, project);
        if tabs.is_empty() {
            return;
        }
        let chosen = self.shown_tab(project);
        let wide = CHOSEN_WIDE + FOLDED_WIDE * (tabs.len() as i32 - 1) + 4;
        canvas.outline(Rect::new(from, BOTTOM + 4, wide, 32), 8, EDGE, 2);
        let play = project.tracks[self.track].play;
        let mut x = from + 2;
        // Whether there is no line to draw before this tab.
        let mut joined = true;
        for &(name, shows) in tabs {
            let on = shows == chosen;
            let part = if on { CHOSEN_WIDE } else { FOLDED_WIDE };
            let ink = if on { INK } else { TEXT };
            if on {
                canvas.round(Rect::new(x, BOTTOM + 6, part, 28), 6, WHITE);
                let label = Rect::new(x + 42, BOTTOM + 6, part - 46, 28);
                // The preset browser says when it goes through samples instead (#55).
                let shown = if name == "Presets" && self.picks_samples() {
                    "Samples"
                } else {
                    name
                };
                canvas.text(label, shown, Face::B18, ink, Align::Left);
            } else if !joined {
                canvas.fill(Rect::new(x, BOTTOM + 10, 1, 20), EDGE);
            }
            draw_icon(canvas, (x + 14, BOTTOM + 10), name, ink);
            if name == "Play" && (play.arp || play.chords) {
                let dot = Rect::new(x + part - 12, BOTTOM + 8, 7, 7);
                canvas.round(dot, 3, GREEN);
            }
            self.area(Rect::new(x, BOTTOM, part, 40), Tap::Tab(shows as u8));
            joined = on;
            x += part;
        }
    }

    /// Only when it is almost empty.
    fn draw_battery(&self, canvas: &mut Canvas) {
        let low = self
            .extras
            .battery
            .filter(|percent| *percent <= BATTERY_LOW && !self.extras.charging);
        if let Some(percent) = low {
            let battery = text(format_args!("{percent} %"));
            let rect = Rect::new(1010, BOTTOM, 80, 40);
            canvas.text(rect, battery.as_str(), Face::B18, RED, Align::Right);
        }
    }

    /// Green while it plays, red while it records.
    fn draw_position(&self, canvas: &mut Canvas, studio: &Studio) {
        let playing = studio.engine.playing();
        let beats = if playing {
            // The tick that was played last.
            studio.engine.ticks().saturating_sub(1) / BEAT
        } else {
            self.playhead * BAR / BEAT
        };
        let resampling = studio.engine.take.state() == resample::State::Recording;
        let color = match (self.recording || resampling || self.jam.on(), playing) {
            (true, _) => RED,
            (false, true) => GREEN,
            (false, false) => DIM,
        };
        canvas.play_mark(Rect::new(1110, BOTTOM + 12, 13, 16), color);
        // In a count-in, the beats that are left.
        let counting = studio.engine.counting();
        let position = if playing && counting > 0 {
            text(format_args!("in {}", counting.div_ceil(BEAT)))
        } else {
            text(format_args!("{}.{}", beats / 4 + 1, beats % 4 + 1))
        };
        let rect = Rect::new(1134, BOTTOM, 80, 40);
        canvas.text(rect, position.as_str(), Face::B18, color, Align::Left);
    }
}
