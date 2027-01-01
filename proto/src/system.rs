//! The bento's own settings, which belong to no project, and the JSON file they are kept in:
//! `{"pads": [[down, let go], ...], "brightness": n, "pad_lights": n, "velocity": n, "click": [level or 0 if off, count-in bars, output],
//! "click_level": n, "root": n, "scale": n,
//! "volumes": [master, Out 1, Out 2, Out 3], "start": n, "as_played": n, "saver": n, "screen_off": n, "mpe": n,
//! "battery": [capacity, drawn, mV], "last": "name"}`, one
//! pair of pads for each of the 16 pads.

use core::fmt::{self, Write as _};

use crate::click;
use crate::gauge;
use crate::ui::bento;
use crate::ui::saver;
use crate::ui::scale::{from_old_choice, ROOT_RANDOM, SCALE_RANDOM};
use crate::ui::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub pads: [PadLevels; 16],
    /// The screen's and the pad lights', in percent (#184).
    pub brightness: u8,
    pub pad_lights: u8,
    /// The velocity curve, one of [`bento::CURVES`] (#185).
    pub curve: u8,
    pub click: click::Settings,
    /// The key and mode of new projects, choices of [`crate::ui::scale::new_key`].
    pub root: u8,
    pub scale: u8,
    /// Loudness in percent: the headphones', then Out 1 to 3 (#128).
    pub volumes: [u8; 4],
    /// What the groovebox opens with: [`START_EMPTY`], [`START_LAST`] or
    /// [`START_TEMPLATE`].
    pub start: u8,
    /// Recording keeps notes where they were played, instead of on the grid.
    pub as_played: bool,
    /// Minutes until the screensaver, and until the screen is off, 0 being never (#158).
    pub saver_after: u8,
    /// MPE is on (#159).
    pub mpe: bool,
    pub off_after: u8,
    /// What is known of the battery (#39).
    pub battery: gauge::Saved,
    /// The name of the project that was last opened or saved, which may be none.
    pub last: Text,
}

pub const START_EMPTY: u8 = 0;
pub const START_LAST: u8 = 1;
pub const START_TEMPLATE: u8 = 2;

/// The card's folder has this file next to the projects.
pub const FILE: &str = "system.json";

/// The range and step of what a pad's levels can be set to.
pub const LOWEST: u16 = 100;
pub const HIGHEST: u16 = 20_000;
pub const STEP: u16 = 100;

/// A pad goes down when it reads at least `press`, and is let go when it reads less than
/// `release`. Anything weaker is the hardware's noise, which differs from pad to pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadLevels {
    pub press: u16,
    pub release: u16,
}

impl PadLevels {
    pub const DEFAULT: Self = Self {
        press: 1_000,
        release: 800,
    };

    /// Within the range, and never let go above where it goes down.
    pub fn new(press: u16, release: u16) -> Self {
        let press = press.clamp(LOWEST, HIGHEST);
        Self {
            press,
            release: release.clamp(LOWEST, press),
        }
    }
}

pub fn write(settings: &Settings, to: &mut impl fmt::Write) -> fmt::Result {
    let (pads, click) = (&settings.pads, settings.click);
    to.write_str("{\n  \"pads\": [\n")?;
    for (n, pad) in pads.iter().enumerate() {
        let comma = if n + 1 < pads.len() { "," } else { "" };
        writeln!(to, "    [{}, {}]{comma}", pad.press, pad.release)?;
    }
    // Builds from before take a level of 0 as off, and don't know the one kept apart.
    let level = if click.on { click.level } else { 0 };
    let (count_in, output) = (click.count_in, click.output);
    writeln!(to, "  ],\n  \"brightness\": {},", settings.brightness)?;
    writeln!(to, "  \"pad_lights\": {},", settings.pad_lights)?;
    writeln!(to, "  \"velocity\": {},", settings.curve)?;
    writeln!(to, "  \"click\": [{level}, {count_in}, {output}],")?;
    writeln!(to, "  \"click_level\": {},", click.level)?;
    writeln!(to, "  \"root\": {},", settings.root)?;
    writeln!(to, "  \"scale\": {},", settings.scale)?;
    let [master, first, second, third] = settings.volumes;
    writeln!(to, "  \"volumes\": [{master}, {first}, {second}, {third}],")?;
    writeln!(to, "  \"as_played\": {},", u8::from(settings.as_played))?;
    writeln!(to, "  \"saver\": {},", settings.saver_after)?;
    writeln!(to, "  \"mpe\": {},", u8::from(settings.mpe))?;
    writeln!(to, "  \"screen_off\": {},", settings.off_after)?;
    let gauge::Saved {
        capacity,
        drawn,
        millivolts,
    } = settings.battery;
    writeln!(to, "  \"battery\": [{capacity}, {drawn}, {millivolts}],")?;
    // A project's name can't have a quote or a backslash, which are no file name's.
    let (start, last) = (settings.start, settings.last.as_str());
    writeln!(to, "  \"start\": {start},\n  \"last\": \"{last}\"\n}}")
}

const BAD: &str = "system.json looks damaged";

/// The numbers from here on, whatever stands between them.
fn numbers(text: &str) -> impl Iterator<Item = Result<u16, &'static str>> + '_ {
    text.split(|letter: char| !letter.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .map(|digits| digits.parse::<u16>().map_err(|_| BAD))
}

/// The key and mode of new projects. A file from before has one `"key"` for both, or
/// nothing, which is the first choice.
fn read_key(text: &str) -> Result<(u8, u8), &'static str> {
    let number = |name| match text.split_once(name) {
        Some((_, value)) => numbers(value).next().ok_or(BAD)?.map(Some),
        None => Ok(None),
    };
    let (root, scale) = match (number("\"root\"")?, number("\"scale\"")?) {
        (None, None) => return Ok(from_old_choice(number("\"key\"")?.unwrap_or(0))),
        (root, scale) => (root.unwrap_or(0), scale.unwrap_or(0)),
    };
    let most = |value, most: u8| u8::try_from(value).map_or(most, |value| value.min(most));
    Ok((most(root, ROOT_RANDOM), most(scale, SCALE_RANDOM)))
}

/// The 16 pairs after `"pads"`, and the three numbers after `"click"`, which a file from
/// before the metronome doesn't have. Spaces and line ends don't matter.
pub fn read(text: &str) -> Result<Settings, &'static str> {
    let (_, list) = text.split_once("\"pads\"").ok_or(BAD)?;
    let mut numbers_of_pads = numbers(list);
    let mut pads = [PadLevels::DEFAULT; 16];
    for pad in &mut pads {
        let press = numbers_of_pads.next().ok_or(BAD)??;
        let release = numbers_of_pads.next().ok_or(BAD)??;
        *pad = PadLevels::new(press, release);
    }
    let mut click = click::Settings::DEFAULT;
    if let Some((_, list)) = text.split_once("\"click\"") {
        let mut of_click = numbers(list);
        let mut next = || {
            let number = of_click.next().ok_or(BAD)??;
            Ok::<_, &'static str>(u8::try_from(number).unwrap_or(u8::MAX))
        };
        click = click::Settings::new(next()?, next()?, next()?);
    }
    if let Some((_, value)) = text.split_once("\"click_level\"") {
        let level = numbers(value).next().ok_or(BAD)??.min(100) as u8;
        click.level = level.max(click::QUIETEST);
    }
    let (root, scale) = read_key(text)?;
    // A file from before has them all full.
    let mut volumes = [100; 4];
    if let Some((_, list)) = text.split_once("\"volumes\"") {
        let mut of_volumes = numbers(list);
        for volume in &mut volumes {
            *volume = of_volumes.next().ok_or(BAD)??.min(100) as u8;
        }
    }
    // Files from before have neither.
    let start = match text.split_once("\"start\"") {
        Some((_, value)) => numbers(value).next().ok_or(BAD)??,
        None => u16::from(START_LAST),
    };
    let as_played = match text.split_once("\"as_played\"") {
        Some((_, value)) => numbers(value).next().ok_or(BAD)?? != 0,
        None => false,
    };
    let small = |name, usual| match text.split_once(name) {
        Some((_, value)) => Ok(numbers(value).next().ok_or(BAD)??.min(100) as u8),
        None => Ok::<u8, &'static str>(usual),
    };
    let saver_after = small("\"saver\"", saver::SAVER_AFTER)?;
    let off_after = small("\"screen_off\"", saver::OFF_AFTER)?;
    let mpe = small("\"mpe\"", 0)? != 0;
    // The screen is never so dark that it can't be turned up again.
    let brightness = small("\"brightness\"", 50)?.clamp(5, 100);
    let pad_lights = small("\"pad_lights\"", 60)?.min(100);
    let curve = small("\"velocity\"", bento::MEDIUM)?.min(bento::CURVES.len() as u8 - 1);
    let mut battery = gauge::Saved::NONE;
    if let Some((_, list)) = text.split_once("\"battery\"") {
        let mut of_battery = numbers(list);
        let mut next = || of_battery.next().ok_or(BAD)?;
        battery = gauge::Saved {
            capacity: next()?,
            drawn: next()?,
            millivolts: next()?,
        };
    }
    let mut last = Text::EMPTY;
    let value = text.split_once("\"last\"").map(|(_, value)| value);
    if let Some(name) = value.and_then(|value| value.split('"').nth(1)) {
        last.write_str(name).map_err(|_| BAD)?;
    }
    Ok(Settings {
        pads,
        brightness,
        pad_lights,
        curve,
        click,
        root,
        scale,
        volumes,
        start: u8::try_from(start).map_or(START_LAST, |start| start.min(START_TEMPLATE)),
        as_played,
        saver_after,
        off_after,
        mpe,
        battery,
        last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(name: &str) -> Text {
        let mut text = Text::EMPTY;
        text.write_str(name).unwrap();
        text
    }

    #[test]
    fn what_is_written_is_read_back() {
        let mut pads = [PadLevels::DEFAULT; 16];
        pads[3] = PadLevels::new(3_500, 3_500);
        let settings = Settings {
            pads,
            brightness: 100,
            pad_lights: 0,
            curve: 3,
            click: click::Settings::new(60, 2, 3),
            root: 3,
            scale: 2,
            volumes: [80, 100, 0, 46],
            start: START_TEMPLATE,
            as_played: true,
            saver_after: 10,
            mpe: true,
            off_after: 0,
            battery: gauge::Saved {
                capacity: 4_000,
                drawn: gauge::NO_COUNT,
                millivolts: 3_900,
            },
            last: name("My click pads start 2"),
        };
        let mut text = String::new();
        write(&settings, &mut text).unwrap();
        assert_eq!(read(&text), Ok(settings));
        assert_eq!(
            read(&text.replace(",\n", ",")),
            Ok(settings),
            "line ends don't matter"
        );
        // A file from before the metronome.
        let (old, _) = text.split_once("\"click\"").unwrap();
        let old = read(old).unwrap();
        assert_eq!(
            (old.click, old.root, old.scale),
            (click::Settings::DEFAULT, 0, 0)
        );
        assert_eq!((old.brightness, old.pad_lights, old.curve), (100, 0, 3));
        let older = usual();
        assert_eq!(
            (older.brightness, older.pad_lights, older.curve),
            (50, 60, 1)
        );
        assert_eq!(old.volumes, [100; 4]);
        assert_eq!((old.start, old.last), (START_LAST, Text::EMPTY));
        assert!(!old.as_played);
        assert_eq!(old.battery, gauge::Saved::NONE);
    }

    #[test]
    fn a_click_that_is_off_keeps_its_volume() {
        let off = click::Settings {
            on: false,
            ..click::Settings::new(70, 0, 0)
        };
        let mut text = String::new();
        let settings = Settings {
            click: off,
            ..usual()
        };
        write(&settings, &mut text).unwrap();
        assert_eq!(read(&text).unwrap().click, off);
        // As a build from before reads it: no click.
        assert!(text.contains("\"click\": [0, 0, 0]"), "{text}");
    }

    /// What a file with only the pads is read as.
    fn usual() -> Settings {
        let pads = "[1000, 800],".repeat(16);
        read(&format!("{{\"pads\": [{pads}]}}")).unwrap()
    }

    #[test]
    fn a_damaged_file_is_refused_and_odd_numbers_are_kept_in_range() {
        assert!(read("").is_err());
        assert!(read("{\"pads\": [[1000, 800]]}").is_err());
        let odd = format!("{{\"pads\": [{}]}}", "[5, 900],".repeat(16));
        assert_eq!(read(&odd).unwrap().pads[0], PadLevels::new(100, 100));
    }
}
