//! Shokado's USB serial protocol.
//!
//! The PC sends one command per line. Text replies are lines starting with `#`.
//! We ignore incoming lines that start with `#`, so a terminal that echoes our
//! own text back cannot start an endless conversation.
//!
//! A flash dump is a text line, then [`BLOCK_COUNT`] binary blocks, then a text
//! line. Each block is a [`HEADER_LEN`] byte header, [`BLOCK_DATA`] bytes of
//! flash and a CRC-32 over both. Everything is little endian.
//!
//! `load <bytes> <CRC-32 in hex>` starts sending a build. We answer `# load ready`,
//! the PC sends exactly that many bytes, and we answer `# loaded, starting it` or
//! `# load failed: <why>`.
#![cfg_attr(not(test), no_std)]

pub mod beeps;
pub mod browse;
pub mod card;
pub mod charger;
pub mod chords;
pub mod click;
pub mod clipper;
pub mod controls;
pub mod crash;
pub mod cutoff;
pub mod drum;
pub mod effects;
pub mod engine;
pub mod eq;
pub mod exfat;
pub mod fault;
pub mod fill;
pub mod gauge;
pub mod glitch;
pub mod granular;
pub mod history;
pub mod idea;
pub mod instrument;
pub mod json;
pub mod kit;
pub mod limiter;
pub mod mass_storage;
pub mod midi;
pub mod midi_clock;
pub mod modulation;
pub mod moves;
pub mod note_timing;
pub mod preset;
pub mod project;
pub mod project_file;
pub mod resample;
pub mod reverb;
pub mod rings;
pub mod sample;
pub mod sampler_filter;
pub mod second_chip;
pub mod sends;
pub mod sidechain;
pub mod slices;
pub mod sort;
pub mod stream;
pub mod stretch;
pub mod system;
pub mod tables;
pub mod tape;
pub mod tape_delay;
pub mod temperature;
pub mod transition;
pub mod ui;
pub mod usb_audio;
pub mod usb_host;
pub mod wav;
pub mod wavetable;
pub mod when;
pub mod wire;

pub const FLASH_START: u32 = 0x0800_0000;
pub const FLASH_LEN: u32 = 0x0020_0000;

/// Flash bytes per dump block.
pub const BLOCK_DATA: usize = 1024;
/// Flash is read, and can fail, in pieces of this size (one flash word).
pub const CHUNK: usize = 32;
pub const HEADER_LEN: usize = 16;
pub const BLOCK_LEN: usize = HEADER_LEN + BLOCK_DATA + 4;
pub const BLOCK_COUNT: u32 = FLASH_LEN / BLOCK_DATA as u32;
pub const MAGIC: [u8; 4] = *b"SHKB";

/// How long the name of a file or folder on the card can be in a command.
pub const PATH_MAX: usize = project::SAMPLE_PATH;

/// A file or folder on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path {
    bytes: [u8; PATH_MAX],
    len: usize,
}

impl Path {
    pub fn new(path: &str) -> Option<Self> {
        let mut bytes = [0; PATH_MAX];
        bytes
            .get_mut(..path.len())?
            .copy_from_slice(path.as_bytes());
        Some(Self {
            bytes,
            len: path.len(),
        })
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Hello,
    Info,
    Dump,
    Reboot,
    /// Restart into the ready screen, where a PC can load builds over USB.
    DevMode,
    Load {
        len: u32,
        crc: u32,
    },
    /// Save the bytes that follow as this file on the card.
    Put {
        len: u32,
        crc: u32,
        path: Path,
        /// A file that is there already may be replaced.
        replace: bool,
    },
    /// Send this file of the card to the PC.
    Get(Path),
    /// Start the screen.
    Screen,
    /// Paint with the fingers, and say where they are.
    Touch,
    /// Show the pads, knobs and buttons, and say what they do.
    Controls,
    /// Like Controls, and the first eight pads beep, this loud in percent.
    Sound(u32),
    /// Look at the SD card, and read this many MB from it twice.
    Card(u32),
    /// List a folder of the card. An empty path is the top one.
    Files(Path),
    /// Time the card while many files of a folder are read in turns.
    Streams(Path),
    /// Play a WAV from the card on the headphones, this loud in percent.
    Play(u32, Path),
    /// Start the groovebox, this loud in percent.
    Groove(u32),
    /// Load from the card onto a track, counted from 0, as this kind of instrument: a
    /// folder as a drum kit, a folder or a file as anything else.
    Instrument(u8, u32, Path),
    /// Save the project under this name.
    Save(Path),
    /// Open the project of this name.
    Open(Path),
    /// Show the battery charger's registers.
    Charger,
    /// Look what the main chip's second core does, and start our program on it if true.
    SecondCore(bool),
    /// Ask a patched second chip for 32 bytes at this address.
    Peek(u32),
    /// Test this many MB of the big memory.
    Memory(u32),
    /// Draw the picture in this colour, 0xRRGGBB.
    Color(u32),
    /// Backlight in percent.
    Light(u32),
    /// Send what is on the screen to the PC.
    Picture,
    /// Push a button of the groovebox and let it go, counted from 0.
    Press(usize),
    /// Tap the groovebox's screen here.
    Tap(i32, i32),
    /// Turn a knob of the groovebox, counted from 0, by so many steps to the right.
    Turn(usize, i32),
    /// Bytes as if they came in over MIDI, and how many.
    Midi([u8; MIDI_BYTES], usize),
    Unknown,
}

/// The most that one `midi` command takes.
pub const MIDI_BYTES: usize = 8;

const LINE_MAX: usize = PATH_MAX + 32;

/// Collects bytes into lines and turns each line into a [`Command`].
pub struct LineParser {
    line: [u8; LINE_MAX],
    len: usize,
    too_long: bool,
}

impl LineParser {
    pub const fn new() -> Self {
        Self {
            line: [0; LINE_MAX],
            len: 0,
            too_long: false,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.too_long = false;
    }

    /// Returns a command when `byte` ends a line that is not empty or a comment.
    pub fn push(&mut self, byte: u8) -> Option<Command> {
        if byte != b'\n' && byte != b'\r' {
            if self.len < LINE_MAX {
                self.line[self.len] = byte;
                self.len += 1;
            } else {
                self.too_long = true;
            }
            return None;
        }
        let line = self.line[..self.len].trim_ascii();
        let command = match line {
            [] | [b'#', ..] => None,
            _ if self.too_long => Some(Command::Unknown),
            b"hello" => Some(Command::Hello),
            b"info" => Some(Command::Info),
            b"dump" => Some(Command::Dump),
            b"reboot" => Some(Command::Reboot),
            b"devmode" => Some(Command::DevMode),
            b"screen" => Some(Command::Screen),
            b"charger" => Some(Command::Charger),
            b"picture" => Some(Command::Picture),
            b"m4" => Some(Command::SecondCore(false)),
            b"m4 start" => Some(Command::SecondCore(true)),
            b"touch" => Some(Command::Touch),
            b"controls" => Some(Command::Controls),
            b"files" => Path::new("").map(Command::Files),
            b"streams" => Path::new("").map(Command::Streams),
            b"groove" => Some(Command::Groove(beeps::GROOVE_LOUDNESS)),
            b"sound" => Some(Command::Sound(beeps::DEFAULT_LOUDNESS)),
            _ => Some(with_values(line).unwrap_or(Command::Unknown)),
        };
        self.clear();
        command
    }
}

/// The folder and name of a file that the PC puts on the card.
pub fn put_target(path: &str) -> Result<(&str, &str), &'static str> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if name.is_empty() {
        return Err("that is not the name of a file");
    }
    Ok((folder, name))
}

/// Commands with values after them.
fn with_values(line: &[u8]) -> Option<Command> {
    let line = core::str::from_utf8(line).ok()?;
    // Names may have spaces, so they take the rest of the line.
    if let Some(path) = line.strip_prefix("files ") {
        return Path::new(path.trim_ascii()).map(Command::Files);
    }
    if let Some(path) = line.strip_prefix("get ") {
        return Path::new(path.trim_ascii()).map(Command::Get);
    }
    if let Some(path) = line.strip_prefix("streams ") {
        return Path::new(path.trim_ascii()).map(Command::Streams);
    }
    if let Some(rest) = line.strip_prefix("play ") {
        let (percent, path) = rest.trim_ascii_start().split_once(' ')?;
        let percent = percent.parse().ok()?;
        let good = (1..=beeps::LOUDEST).contains(&percent);
        return Path::new(path.trim_ascii())
            .filter(|_| good)
            .map(|path| Command::Play(percent, path));
    }
    for (word, replace) in [("put ", false), ("replace ", true)] {
        if let Some(rest) = line.strip_prefix(word) {
            let (len, rest) = rest.split_once(' ')?;
            let (crc, path) = rest.split_once(' ')?;
            let (len, crc) = (len.parse().ok()?, hex(crc, 8)?);
            return Path::new(path.trim_ascii()).map(|path| Command::Put {
                len,
                crc,
                path,
                replace,
            });
        }
    }
    for (word, command) in [
        ("save ", Command::Save as fn(Path) -> Command),
        ("open ", Command::Open),
    ] {
        if let Some(name) = line.strip_prefix(word) {
            return Path::new(name.trim_ascii()).map(command);
        }
    }
    if let Some(instrument) = instrument(line) {
        return instrument;
    }
    let mut words = line.split_ascii_whitespace();
    let command = match words.next()? {
        "load" => Command::Load {
            len: words.next()?.parse().ok()?,
            crc: hex(words.next()?, 8)?,
        },
        "color" => Command::Color(hex(words.next()?, 6)?),
        "peek" => Command::Peek(hex(words.next()?, 8).filter(|address| address % 32 == 0)?),
        "memory" => Command::Memory(
            words
                .next()?
                .parse()
                .ok()
                .filter(|mb| (1..=128).contains(mb))?,
        ),
        "sound" => Command::Sound(
            words
                .next()?
                .parse()
                .ok()
                .filter(|percent| (1..=beeps::LOUDEST).contains(percent))?,
        ),
        "card" => Command::Card(
            words
                .next()?
                .parse()
                .ok()
                .filter(|mb| (1..=32).contains(mb))?,
        ),
        "groove" => Command::Groove(
            words
                .next()?
                .parse()
                .ok()
                .filter(|percent| (1..=beeps::LOUDEST).contains(percent))?,
        ),
        "light" => Command::Light(
            words
                .next()?
                .parse()
                .ok()
                .filter(|percent| *percent <= 100)?,
        ),
        "press" | "tap" | "turn" | "midi" => return by_hand(line),
        _ => return None,
    };
    words.next().is_none().then_some(command)
}

/// `kit 1 /Kits/A` and the like: a kind of instrument, a track and where its sounds are.
/// Nothing if it is another command, and nothing inside if it is a wrong one.
fn instrument(line: &str) -> Option<Option<Command>> {
    const KINDS: [(&str, u8); 5] = [
        ("kit ", project::DRUMS),
        ("keys ", project::KEYS),
        ("sampler ", project::SAMPLER),
        ("granular ", project::GRANULAR),
        ("wavetable ", project::WAVETABLE),
    ];
    let named = |(word, kind)| Some((line.strip_prefix(word)?, kind));
    let (rest, kind) = KINDS.into_iter().find_map(named)?;
    let command = || {
        let (track, path) = rest.trim_ascii_start().split_once(' ')?;
        let track: u32 = track.parse().ok()?;
        let good = (1..=project::TRACKS as u32).contains(&track);
        Path::new(path.trim_ascii())
            .filter(|_| good)
            .map(|path| Command::Instrument(kind, track - 1, path))
    };
    Some(command())
}

/// What a hand would do in the groovebox: `press inst`, `tap 640 240` or `turn 1 -3`.
fn by_hand(line: &str) -> Option<Command> {
    let (what, rest) = line.split_once(' ')?;
    let rest = rest.trim_ascii();
    if what == "midi" {
        return midi_bytes(rest);
    }
    if what == "press" {
        let named = |known: &&str| known.eq_ignore_ascii_case(rest);
        return Some(Command::Press(ui::buttons::NAMES.iter().position(named)?));
    }
    let (first, second) = rest.split_once(' ')?;
    let (first, second) = (first.parse().ok()?, second.trim_ascii_start().parse().ok()?);
    match what {
        "tap" => {
            let on_screen =
                (0..ui::WIDTH as i32).contains(&first) && (0..ui::HEIGHT as i32).contains(&second);
            on_screen.then_some(Command::Tap(first, second))
        }
        _ => {
            let good = (1..=8).contains(&first) && (-100..=100).contains(&second);
            good.then(|| Command::Turn(first as usize - 1, second))
        }
    }
}

/// `midi 90 3c 64`: bytes as if they came in over MIDI.
fn midi_bytes(words: &str) -> Option<Command> {
    let (mut bytes, mut count) = ([0; MIDI_BYTES], 0);
    for word in words.split_ascii_whitespace() {
        *bytes.get_mut(count)? = hex(word, 2)? as u8;
        count += 1;
    }
    (count > 0).then_some(Command::Midi(bytes, count))
}

fn hex(word: &str, digits: usize) -> Option<u32> {
    let good = word.len() == digits && word.bytes().all(|byte| byte.is_ascii_hexdigit());
    good.then(|| u32::from_str_radix(word, 16).ok())?
}

/// Where a build that was loaded over USB runs, and how big it can be.
pub const IMAGE_START: u32 = 0x2401_0000;
pub const IMAGE_MAX: usize = 0x7_0000;
/// The fast memory for code at address 0 (ITCM), which a build can also fill. Such a build
/// ends in that code and then `FAST_MARK` behind the length of each of the two parts.
pub const FAST_MAX: usize = 0x1_0000;
pub const FAST_MARK: [u8; 8] = *b"SHOKFAST";
const TRAILER: usize = 16;
/// The biggest build that can be sent.
pub const LOAD_MAX: usize = IMAGE_MAX + FAST_MAX + TRAILER;

/// How long a build's two parts are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    /// Goes to `IMAGE_START`.
    pub ram: usize,
    /// Comes right behind it in the file, and goes to address 0.
    pub fast: usize,
}

fn parts(image: &[u8]) -> Option<Parts> {
    if !image.ends_with(&FAST_MARK) {
        return Some(Parts {
            ram: image.len(),
            fast: 0,
        });
    }
    let before = image.len().checked_sub(TRAILER)?;
    let word = |at: usize| u32::from_le_bytes(core::array::from_fn(|n| image[before + at + n]));
    let (ram, fast) = (word(0) as usize, word(4) as usize);
    let whole = ram.checked_add(fast) == Some(before);
    let eights = ram.is_multiple_of(8) && fast.is_multiple_of(8);
    (whole && eights && fast <= FAST_MAX).then_some(Parts { ram, fast })
}
/// Every build puts its stack here, right below its data.
const STACK_TOP: u32 = 0x2400_4000;
const VECTORS_LEN: usize = 166 * 4;

/// Was this built to run from memory? A build for flash, or something that isn't
/// ours at all, must not be started.
pub fn check_image(image: &[u8]) -> Result<Parts, &'static str> {
    const ERROR: Result<Parts, &str> = Err("not a Shokado build for memory");
    let Some(parts) = parts(image) else {
        return ERROR;
    };
    if parts.ram <= VECTORS_LEN || parts.ram > IMAGE_MAX {
        return ERROR;
    }
    let mut vectors = image[..VECTORS_LEN]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w));
    let code = IMAGE_START + VECTORS_LEN as u32..IMAGE_START + parts.ram as u32;
    if vectors.next() == Some(STACK_TOP)
        && vectors.all(|vector| vector & 1 == 1 && code.contains(&(vector - 1)))
    {
        Ok(parts)
    } else {
        ERROR
    }
}

impl Default for LineParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Builds dump block number `index` in `out`.
///
/// `read` fills one [`CHUNK`] from the given address and returns false if the
/// chip refused the read. Refused chunks are sent as zeros and marked in the
/// header, so they can't be mistaken for real data.
pub fn build_block(
    index: u32,
    out: &mut [u8; BLOCK_LEN],
    mut read: impl FnMut(u32, &mut [u8; CHUNK]) -> bool,
) {
    let addr = FLASH_START + index * BLOCK_DATA as u32;
    let mut refused = 0u32;
    let mut chunk = [0u8; CHUNK];
    for i in 0..BLOCK_DATA / CHUNK {
        if !read(addr + (i * CHUNK) as u32, &mut chunk) {
            refused |= 1 << i;
            chunk = [0; CHUNK];
        }
        let at = HEADER_LEN + i * CHUNK;
        out[at..at + CHUNK].copy_from_slice(&chunk);
    }
    out[0..4].copy_from_slice(&MAGIC);
    out[4..8].copy_from_slice(&addr.to_le_bytes());
    out[8..12].copy_from_slice(&(BLOCK_DATA as u32).to_le_bytes());
    out[12..16].copy_from_slice(&refused.to_le_bytes());
    let crc = crc32(&out[..HEADER_LEN + BLOCK_DATA]);
    out[HEADER_LEN + BLOCK_DATA..].copy_from_slice(&crc.to_le_bytes());
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
};

/// The common CRC-32, same as Python's `zlib.crc32`.
pub fn crc32(data: &[u8]) -> u32 {
    !crc32_more(!0, data)
}

/// The same in pieces: start with all ones, and flip the bits at the end.
pub fn crc32_more(state: u32, data: &[u8]) -> u32 {
    data.iter().fold(state, |crc, byte| {
        CRC_TABLE[((crc ^ *byte as u32) & 0xFF) as usize] ^ (crc >> 8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_command() {
        let put = |replace| Command::Put {
            len: 12,
            crc: 0x00C0_FFEE,
            path: Path::new("/Kits/My kit/a.wav").unwrap(),
            replace,
        };
        assert_eq!(
            parse(b"put 12 00c0ffee /Kits/My kit/a.wav\nreplace 12 00c0ffee /Kits/My kit/a.wav\n"),
            [put(false), put(true)]
        );
        assert_eq!(parse(b"put 12 /a\n"), [Command::Unknown]);
    }

    #[test]
    fn where_a_put_file_goes() {
        assert_eq!(put_target("/Kits/A/a.wav"), Ok(("/Kits/A", "a.wav")));
        assert_eq!(put_target("a.wav"), Ok(("", "a.wav")));
        assert_eq!(put_target("/bento1.bin"), Ok(("", "bento1.bin")));
        assert!(put_target("/Kits/").is_err());
    }

    #[test]
    fn load_command() {
        let load = Command::Load {
            len: 23140,
            crc: 0x00C0_FFEE,
        };
        assert_eq!(parse(b"load 23140 00c0ffee\r\n"), [load]);
        for bad in [
            "load",
            "load 1",
            "load x 00c0ffee",
            "load 1 c0ffee",
            "load -1 00c0ffee",
            "load 1 00c0ffee 2",
            "loads 1 00c0ffee",
            "load 4294967296 00c0ffee",
        ] {
            assert_eq!(
                parse(format!("{bad}\n").as_bytes()),
                [Command::Unknown],
                "{bad}"
            );
        }
    }

    #[test]
    fn second_core_commands() {
        assert_eq!(
            parse(b"m4\nm4 start\nm4 stop\nm4start\n"),
            [
                Command::SecondCore(false),
                Command::SecondCore(true),
                Command::Unknown,
                Command::Unknown
            ]
        );
    }

    #[test]
    fn picture_and_press_commands() {
        assert_eq!(
            parse(b"picture\npress inst\npress Play\npress\npress 3\npress Inst Seq\n"),
            [
                Command::Picture,
                Command::Press(ui::buttons::INST),
                Command::Press(ui::buttons::PLAY),
                Command::Unknown,
                Command::Unknown,
                Command::Unknown
            ]
        );
    }

    #[test]
    fn tap_and_turn_commands() {
        assert_eq!(
            parse(b"tap 0 479\ntap 1280 0\ntap -1 5\ntap 5\nturn 8 -3\nturn 0 1\nturn 1 101\nturn 9 1\n"),
            [
                Command::Tap(0, 479),
                Command::Unknown,
                Command::Unknown,
                Command::Unknown,
                Command::Turn(7, -3),
                Command::Unknown,
                Command::Unknown,
                Command::Unknown
            ]
        );
    }

    #[test]
    fn groove_commands() {
        let path = |path| Path::new(path).unwrap();
        for (line, want) in [
            ("groove", Command::Groove(beeps::GROOVE_LOUDNESS)),
            ("groove 10", Command::Groove(10)),
            (
                "kit 1 /Kits/My kit",
                Command::Instrument(project::DRUMS, 0, path("/Kits/My kit")),
            ),
            (
                "keys 8  /a.wav ",
                Command::Instrument(project::KEYS, 7, path("/a.wav")),
            ),
            (
                "sampler 2 /a.wav",
                Command::Instrument(project::SAMPLER, 1, path("/a.wav")),
            ),
            (
                "granular 3 /a.wav",
                Command::Instrument(project::GRANULAR, 2, path("/a.wav")),
            ),
            ("save My song", Command::Save(path("My song"))),
            ("open x", Command::Open(path("x"))),
        ] {
            assert_eq!(parse(format!("{line}\n").as_bytes()), [want], "{line}");
        }
        for bad in [
            "groove 21",
            "kit 0 /a",
            "kit 9 /a",
            "kit 1",
            "keys x /a",
            "save",
        ] {
            let got = parse(format!("{bad}\n").as_bytes());
            assert_eq!(got, [Command::Unknown], "{bad}");
        }
    }

    #[test]
    fn screen_commands() {
        assert_eq!(parse(b"screen\n"), [Command::Screen]);
        assert_eq!(parse(b"devmode\n"), [Command::DevMode]);
        assert_eq!(parse(b"touch\n"), [Command::Touch]);
        assert_eq!(parse(b"controls\n"), [Command::Controls]);
        assert_eq!(parse(b"memory 128\n"), [Command::Memory(128)]);
        assert_eq!(parse(b"color ff8000\n"), [Command::Color(0xFF8000)]);
        assert_eq!(
            parse(b"light 0\nlight 100\n"),
            [Command::Light(0), Command::Light(100)]
        );
        for bad in [
            "color",
            "color red",
            "color fff",
            "color +f8000",
            "light",
            "memory",
            "memory 0",
            "memory 129",
            "light 101",
            "light 5 5",
        ] {
            assert_eq!(
                parse(format!("{bad}\n").as_bytes()),
                [Command::Unknown],
                "{bad}"
            );
        }
    }

    #[test]
    fn a_build_may_bring_code_for_the_fast_memory() {
        let mut ram = 0x2400_4000_u32.to_le_bytes().to_vec();
        (0..165).for_each(|_| ram.extend(0x2401_0299_u32.to_le_bytes()));
        ram.resize(0x2A0, 0);
        let with = |ram: &[u8], fast: usize, says: (usize, usize)| {
            let mut image = ram.to_vec();
            image.resize(ram.len() + fast, 0xAA);
            image.extend((says.0 as u32).to_le_bytes());
            image.extend((says.1 as u32).to_le_bytes());
            image.extend(FAST_MARK);
            image
        };
        let len = ram.len();
        assert_eq!(
            check_image(&with(&ram, 64, (len, 64))),
            Ok(Parts { ram: len, fast: 64 })
        );
        for bad in [
            with(&ram, 64, (len, 56)),
            with(&ram, 64, (len + 4, 60)),
            with(&ram, 68, (len, 68)),
            with(&ram, FAST_MAX + 8, (len, FAST_MAX + 8)),
            with(&ram, 0, (len, usize::MAX)),
            FAST_MARK.to_vec(),
        ] {
            assert!(check_image(&bad).is_err());
        }
    }

    #[test]
    fn only_builds_for_memory_are_accepted() {
        let image = |stack: u32, vector: u32| {
            let mut vectors = stack.to_le_bytes().to_vec();
            (0..165).for_each(|_| vectors.extend(vector.to_le_bytes()));
            vectors.extend([0; 64]);
            vectors
        };
        let good = image(0x2400_4000, 0x2401_0299);
        let all = |ram| Ok(Parts { ram, fast: 0 });
        assert_eq!(check_image(&good), all(good.len()));
        assert!(check_image(&good[..664]).is_err());
        assert!(check_image(&[]).is_err());
        assert!(check_image(&vec![0; IMAGE_MAX + 4]).is_err());
        for (stack, vector) in [
            (0x2400_4000, 0x080E_0299), // built for flash
            (0x2400_4000, 0x2401_0298), // not Thumb
            (0x2400_4000, 0x2401_0001), // inside the vectors
            (0x2400_4000, 0x2401_02D9), // behind the end
            (0x2400_4000, 0),
            (0x2404_0000, 0x2401_0299),
        ] {
            assert!(check_image(&image(stack, vector)).is_err(), "{vector:x}");
        }
        let mut one_bad = good;
        one_bad[400..404].copy_from_slice(&0x080E_0299u32.to_le_bytes());
        assert!(check_image(&one_bad).is_err());
    }

    fn parse(input: &[u8]) -> Vec<Command> {
        let mut parser = LineParser::new();
        input.iter().filter_map(|byte| parser.push(*byte)).collect()
    }

    #[test]
    fn commands() {
        assert_eq!(
            parse(b"hello\ninfo\r\n dump \nreboot\rcharger\n"),
            [
                Command::Hello,
                Command::Info,
                Command::Dump,
                Command::Reboot,
                Command::Charger
            ]
        );
        assert_eq!(parse(b"AT\r\nDUMP\n"), [Command::Unknown, Command::Unknown]);
    }

    #[test]
    fn empty_and_echoed_lines_are_ignored() {
        assert_eq!(parse(b"\r\n\n  \n# Shokado 0.0.1\r\n"), []);
    }

    #[test]
    fn long_lines_do_not_hide_a_command() {
        let mut input = vec![b'x'; 500];
        input.extend(b"dump\nhello\n");
        assert_eq!(parse(&input), [Command::Unknown, Command::Hello]);
        // Cut off at the buffer size this would read "dump".
        let mut padded = b"dump".to_vec();
        padded.extend([b' '; LINE_MAX]);
        padded.extend(b"x\n");
        assert_eq!(parse(&padded), [Command::Unknown]);
    }

    #[test]
    fn paths() {
        let path = |parser| Path::new(parser).unwrap();
        assert_eq!(
            parse(b"files\nfiles /My Kits/808 \nplay 3 /a b.wav\n"),
            [
                Command::Files(path("")),
                Command::Files(path("/My Kits/808")),
                Command::Play(3, path("/a b.wav")),
            ]
        );
        assert_eq!(
            parse(b"play /a.wav\nplay 21 /a.wav\nplay 3\n"),
            [Command::Unknown; 3]
        );
    }

    #[test]
    fn crc_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn block_layout_and_refused_chunks() {
        let mut out = [0xAA; BLOCK_LEN];
        build_block(3, &mut out, |addr, chunk| {
            chunk.fill((addr / CHUNK as u32) as u8);
            addr != FLASH_START + 3 * 1024 + 2 * 32
        });
        assert_eq!(&out[..4], b"SHKB");
        assert_eq!(out[4..8], (FLASH_START + 3 * 1024).to_le_bytes());
        assert_eq!(out[12..16], 0b100u32.to_le_bytes());
        assert_eq!(out[16], 96);
        assert!(out[16 + 64..16 + 96].iter().all(|byte| *byte == 0));
        assert_eq!(out[16 + 96], 99);
        let crc = crc32(&out[..HEADER_LEN + BLOCK_DATA]);
        assert_eq!(out[HEADER_LEN + BLOCK_DATA..], crc.to_le_bytes());
        assert_eq!(BLOCK_COUNT as usize * BLOCK_DATA, 2 * 1024 * 1024);
    }
}
