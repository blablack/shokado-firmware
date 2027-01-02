//! The kinds of instrument that the screens know, and their tabs.

use super::canvas::*;
use super::*;
use crate::modulation::sine;

/// What kind of instrument a track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Kit,
    Multisample,
    Sampler,
    Granular,
    Wavetable,
    Rings,
}

impl Look {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Kit => "Drum kit",
            Self::Multisample => "Multisample",
            Self::Sampler => "Sampler",
            Self::Granular => "Granular",
            Self::Wavetable => "Wavetable",
            Self::Rings => "Resonator",
        }
    }

    /// What Inst's menu offers: a new instrument, and what the chosen sound can be made into.
    pub(super) fn menu(self) -> &'static [(&'static str, Tap)] {
        const NEW: (&str, Tap) = ("New instrument", Tap::Question(Question::NewKind));
        const SLICE: (&str, Tap) = ("Slice this sound", Tap::Make(SAMPLER));
        const GRANULATE: (&str, Tap) = ("Granulate this sound", Tap::Make(GRANULAR));
        const ALL: &[(&str, Tap)] = &[NEW, SLICE, GRANULATE];
        match self {
            Self::Kit | Self::Multisample => ALL,
            Self::Sampler => &[NEW, GRANULATE],
            Self::Granular => ALL.split_at(2).0,
            Self::Wavetable | Self::Rings => ALL.split_at(1).0,
        }
    }

    /// The tabs of the Sound page: what each is called, and what it shows.
    fn tabs(self) -> &'static [(&'static str, usize)] {
        const SAMPLE: (&str, usize) = ("Sample", 0);
        const ENVELOPE: (&str, usize) = ("Envelope", ENVELOPE_TAB);
        const FILTER: (&str, usize) = ("Filter", FILTER_TAB);
        const PLAY: (&str, usize) = ("Play", PLAY_TAB);
        const PRESETS: (&str, usize) = ("Presets", PRESETS_TAB);
        const MOD: (&str, usize) = ("Mod", MOD_TAB);
        const LFO: (&str, usize) = ("LFO", LFO_TAB);
        match self {
            Self::Kit | Self::Sampler => &[SAMPLE, ENVELOPE, FILTER, MOD, LFO, PRESETS],
            Self::Multisample => &[SAMPLE, ENVELOPE, FILTER, PLAY, MOD, LFO, PRESETS],
            Self::Granular => &[("Grain", 0), ENVELOPE, FILTER, PLAY, MOD, LFO, PRESETS],
            Self::Wavetable => &[("Waves", 0), ENVELOPE, FILTER, PLAY, MOD, LFO, PRESETS],
            Self::Rings => &[("Strike", 0), ENVELOPE, FILTER, PLAY, MOD, LFO, PRESETS],
        }
    }
}

/// The places and sizes of an icon's blocks, in a square of 22.
type Blocks = &'static [(i32, i32, i32, i32)];

/// Four pads.
const PADS_ICON: Blocks = &[
    (0, 0, 10, 10),
    (12, 0, 10, 10),
    (0, 12, 10, 10),
    (12, 12, 10, 10),
];
/// Three white keys, with room for the two black ones between them.
const KEYS_ICON: Blocks = &[
    (0, 0, 4, 12),
    (0, 12, 6, 10),
    (10, 0, 2, 12),
    (8, 12, 6, 10),
    (18, 0, 4, 12),
    (16, 12, 6, 10),
];
/// A sound that is cut in two.
const SLICES_ICON: Blocks = &[
    (0, 7, 3, 8),
    (4, 2, 3, 18),
    (8, 6, 3, 10),
    (14, 0, 3, 22),
    (18, 5, 3, 12),
];
/// Grains.
const GRAINS_ICON: Blocks = &[
    (1, 9, 4, 4),
    (6, 3, 4, 4),
    (7, 14, 5, 5),
    (12, 8, 4, 4),
    (15, 1, 3, 3),
    (16, 16, 4, 4),
    (19, 8, 3, 3),
];
impl Look {
    /// Its icon, 22 by 22. Drawn here and not a letter of a font: the fonts are in the
    /// flashed build, so a new one there means flashing.
    pub(super) fn draw_icon(
        self,
        canvas: &mut Canvas,
        (x, y): (i32, i32),
        (ink, ground): (u16, u16),
    ) {
        let blocks = match self {
            Self::Kit => PADS_ICON,
            Self::Multisample => KEYS_ICON,
            Self::Sampler => SLICES_ICON,
            Self::Granular => GRAINS_ICON,
            Self::Wavetable => return draw_wave(canvas, (x, y), (ink, ground)),
            Self::Rings => return draw_string(canvas, (x, y), (ink, ground)),
        };
        for &(right, down, wide, high) in blocks {
            canvas.fill(Rect::new(x + right, y + down, wide, high), ink);
        }
    }
}

/// Once up and down, for a wavetable.
fn draw_wave(canvas: &mut Canvas, (x, y): (i32, i32), (ink, ground): (u16, u16)) {
    let line = Line {
        left: x,
        wide: 22,
        thick: 3,
        color: ink,
        above: ground,
        below: ground,
    };
    canvas.curve(&line, &|right| y as f32 + 9.5 - 8.0 * sine(right / 22.0));
}

/// A plucked string between its two ends.
fn draw_string(canvas: &mut Canvas, (x, y): (i32, i32), (ink, ground): (u16, u16)) {
    canvas.fill(Rect::new(x, y + 3, 3, 16), ink);
    canvas.fill(Rect::new(x + 19, y + 3, 3, 16), ink);
    let points = [(3.0, 12.0), (12.0, 7.0), (19.0, 12.0)]
        .map(|(right, down)| (x as f32 + right, y as f32 + down));
    for two in points.windows(2) {
        canvas.stroke([two[0], two[1]], 3.0, ink, ground);
    }
}

/// Nothing is loaded on this track. It counts as a drum kit, but nobody chose one. An empty
/// instrument of another kind was chosen (#175).
pub(super) fn is_empty(track: &Track) -> bool {
    track.kind == DRUMS && track.slots.iter().all(|slot| slot.sample == 0)
}

impl Ui {
    pub(super) fn look(&self, project: &Project, track: usize) -> Look {
        match project.tracks[track].kind {
            DRUMS => Look::Kit,
            SAMPLER => Look::Sampler,
            GRANULAR => Look::Granular,
            WAVETABLE => Look::Wavetable,
            RINGS => Look::Rings,
            _ => Look::Multisample,
        }
    }

    /// The tabs of the page: what each is called, and what it shows.
    pub(super) fn tabs_of(
        &self,
        page: Page,
        project: &Project,
    ) -> &'static [(&'static str, usize)] {
        match page {
            Page::Inst => self.look(project, self.track).tabs(),
            Page::Mixer => &[
                ("Tracks", 0),
                ("EQ", EQ_TAB),
                ("Sends", SENDS_TAB),
                ("Master", MASTER_TAB),
            ],
            Page::Proj => &[
                ("Song", 0),
                ("Projects", PROJECTS_TAB),
                ("Setup", SETUP_TAB),
                ("Bento", BENTO_TAB),
            ],
            Page::Fx => &[("Track", 0), ("Sends", FX_SENDS_TAB), ("Master", 1)],
            Page::Seq => &[
                ("Notes", 0),
                ("Automation", AUTOMATION_TAB),
                ("Glitch", GLITCH_TAB),
            ],
            _ => &[],
        }
    }

    /// What the page shows. A tab that the chosen track doesn't have counts as the first.
    pub(super) fn shown_tab(&self, project: &Project) -> usize {
        let tab = self.tab();
        let tabs = self.tabs_of(self.page, project);
        if tabs.iter().any(|(_, shows)| *shows == tab) {
            tab
        } else {
            0
        }
    }

    pub(super) fn next_tab(&mut self, project: &Project) {
        let tabs = self.tabs_of(self.page, project);
        if tabs.is_empty() {
            return;
        }
        let tab = self.shown_tab(project);
        let at = tabs.iter().position(|(_, shows)| *shows == tab);
        let next = tabs[(at.unwrap_or(0) + 1) % tabs.len()].1;
        self.tabs[self.page as usize] = next as u8;
    }
}
