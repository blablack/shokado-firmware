# Shokado

A from-scratch Rust firmware for the 1010music bento. Claude writes the code. The
user decides how it should work and tests it on their bento. No Playground or
other stock mods: the goal is to get off the stock firmware because of its
stability, performance and features.

## License

GPL-3.0-or-later, chosen by the user on 2026-12-23. Code from other GPL-3 compatible projects,
such as the Deluge firmware, may be used: keep their copyright notices and say where it came
from. So far: the grains of Mutable Instruments Clouds (MIT, `proto/src/granular.rs`), and from
Chris Johnson's Airwindows (MIT) the clipper of ClipOnly3 (`proto/src/clipper.rs`) and the EQ of
SmoothEQ3 (`proto/src/eq.rs`), and the filters of ZLowpass2, ZHighpass2 and ZBandpass2
(`proto/src/sampler_filter.rs`), TapeHack2 and Flutter2 (`proto/src/tape.rs`), TapeDelay2
(`proto/src/tape_delay.rs`), and Point and
OrbitKick (`proto/src/drum.rs`), and the resonator of Mutable Instruments Rings, with the parts
of stmlib it uses (MIT, `proto/src/rings.rs`).

`THIRD-PARTY-LICENSES.txt` has the notices of everything in the firmware, and goes with every
release. `tools/licenses.py` makes it. `tools/check.sh` fails if it is out of date: run it after
a library changes, and update `tools/licenses/rust-*.txt` with a new Rust version.

## Safety rules

- Never write to the bootloader (of either chip), calibration area or option bytes. No
  flash-writing code at all.
- Lock the flash as the very first thing our code does.
- We make our own `bento2.bin` for the second chip (allowed on 2026-12-23: the bootloader
  doesn't need it for REC, see Known from the binaries. Written since 2026-12-28, `controller/`). It must lock that chip's flash first
  and never write it: its own bootloader is there, and REC depends on that. It must also never
  send commands to its QSPI flash chip (QUADSPI, 0x52005000): the bootloader needs that chip to
  answer normally, and resetting the processor probably doesn't reset it. Its memory protection shuts both off, keep that. The stock
  `bento1.bin` and `bento2.bin` are the way back and are never changed.
- The bento has a battery: our code must restart by itself if it hangs.
- The base (see below) takes the place of stock's main app. The way back to stock is the
  bootloader: hold power about 5 s from off, then REC, with stock's files on the SD card
  (`private/hello_world/2_restore_stock`). Stop and Play for 3 s restart into the base, which
  drops a loaded build. While off only the power button works, held for 1 s. Unplug USB and hold the power button for up to 15 s worked on
  2026-12-22 (probably the charger chip's own reset). Keep Stop and Play working in every
  build. Test build 4, the earlier base, doesn't have it.
- The base marks itself as "running" in RTC backup register 0 (value 1), so the bootloader
  starts it again after a restart. The bootloader reads only the low byte of that register;
  in the upper half the base remembers that it was turned off (allowed on 2026-12-26). That
  and the USB voltage and power pins below are all it writes to the power controller and the
  backup registers. Registers 1 to 3 are the bootloader's, never write them.
- Leave power and battery charging hardware alone. Exceptions the user allowed
  on 2026-12-22, all as stock's disk mode does: power pins PJ4, PG3 and PJ8 high, PD4
  low, the core voltage at stock's level, and the USB voltage detector (USB33DEN). Since
  2026-12-26 PD4 may be high while off, which holds the second chip in reset, with its four
  link pins low as stock does. The charger stays off limits, except for the next two rules.
- Power supply setup (allowed on 2026-12-25, as stock's app does it): after a cold start, and
  only if it isn't set up, set the low six bits of PWR_CR3 to the chip's own regulator alone.
  Without this there is no full speed (issue #26).
  Our `bento2.bin` may do the same on the second chip (allowed on 2026-12-28), as stock's does:
  only the low three bits of its PWR_CR3, only if it isn't set up.
- Charger (allowed on 2026-12-23): the writes in `proto/src/charger.rs` and nothing else.
  Charge 240 mA up to 4.1 V, 1.5 A from USB, stock's other limits and safety timers, the
  battery's temperature sensor ignored as stock does (0x1A = BD, allowed on 2026-12-26: there
  is none, and otherwise it never charges), no forced discharge. Charging goes on once a battery is
  seen. All its registers may be read (since 2026-12-26). Any other write needs asking first.
- Power off (allowed on 2026-12-23): read the charger's register 0x18 and write it back with
  only the low four bits changed, to `0010` (ship mode), as stock does. Only without a PC
  and without USB power (the USB voltage, since 2026-12-26), and only after the power
  button was held, or after 10 minutes with no PC and nothing pressed or playing.
  Since 2026-12-28 (#37) it may also be asked for while off with USB power, where it takes
  effect when that goes. It must then be taken back (the same register, low four bits `0000`)
  before anything turns the bento on, and at every start.
- USB MIDI controller (allowed on 2026-12-30): PB15 high powers what is plugged into the
  second USB port, only while the groovebox is open. `firmware/src/usb_host.rs`. No other
  write to power or charging hardware goes with it.
- The audio chip shares its two wires (I2C1) with the charger. The user allowed on
  2026-12-22 to send the audio chip its six settings over them, and on 2026-12-28 to change the
  last one from stock's (0x52 = 70, its unused inputs asleep), and to put its outputs to sleep
  when the sound stops (0x42 = F0, `sound::stop`). Those and the charger rules
  above are all. Anything more on these wires needs asking first.
- Chip temperature (allowed on 2026-12-27): `firmware/src/temperature.rs` may write the third
  converter's (ADC3) registers for it, and switch on its clock. It only measures.
- If we ever use a debug probe, never remove read protection: it erases the chip.
- The SD card is only written by `proto/src/exfat/write.rs`, which only saves files and
  deletes projects (`delete_project`: only files right in `/Projects`, the user, 2026-12-30).
  Saving may write blocks that follow each other in one go (CMD25, the user, 2026-12-30,
  #146), in the same order as one at a time: never block 0, both ends inside the filesystem,
  from a multiple of 4 and not from DTCM (`Card::write_blocks`). It hasn't run on a real
  card yet.
  The one exception to the above is microSD mode (#103, the user, 2026-12-28): there the PC
  may write any block, block 0 included, and only while the mode is on (`Card::write_any`,
  from `card_mode.rs`). The user allowed building that on 2026-12-23. Test any change to it on card images
  (`cargo test`), and tell the user while it hasn't run on a real card.
- Always tell the user what is tested on the real device and what isn't.
- Don't tell the user to flash 0.0.1 until hello_world has worked and they have
  been back to stock once.
- The 1010music files, decompiled code and flash dumps stay private. They are
  git-ignored, keep it that way.

## Status

| What | On the real bento |
|---|---|
| Back to stock with `private/hello_world/2_restore_stock` | worked, reported 2026-12-22 |
| `private/hello_world/1_test` | worked, reported 2026-12-22. So the bootloader accepts a changed `bento1.bin` |
| Test build 1 (doesn't touch PJ4) | flashed 2026-12-22. Runs and restarts into stock by itself after 2 minutes. USB does not work yet: the PC sees a broken low-speed device |
| Test build 2 (tries three USB setups) | flashed 2026-12-22. None of the setups worked, the PC saw no device at all. Restarted into stock by itself after 43.5 s |
| Test build 3 (all of stock's power setup, four USB setups) | **USB works.** Flashed 2026-12-22. The first setup (like stock) connected at high speed 2 s after stock left. hello, info, the 2 MB dump and reboot into stock all work |
| Test build 4 (loads builds over USB) | **Loading works.** Flashed 2026-12-22. 13 loads in a row worked, also from inside a loaded build. A damaged build was refused |
| Screen in one colour, build loaded over USB | **Works**, reported 2026-12-22: all orange, except one blue column of pixels at the very left. Gone with the main app's timing, reported the same day |
| "Shokado" as text, build loaded over USB | **Works**, reported 2026-12-22: white on orange, the right way up |
| 128 MB memory, build loaded over USB | **Works**, 2026-12-22: every byte right, tested twice with opposite patterns, 8 s |
| Full 1280x480 picture from that memory | **Works**, reported 2026-12-22: colours right, all four edges visible, except x = 0 |
| Touch, build loaded over USB | **Works**, reported 2026-12-22: taps, three fingers at once, fast swipes as joined-up lines |
| Sound, build loaded over USB | **Works**, reported 2026-12-22: clean beeps on all eight outputs, each on the right side. 8.5 minutes without being late once |
| Stop and Play for 3 s, build loaded over USB | **Works**, reported 2026-12-22: stock was back on USB after 1.6 s |
| Reading the SD card, build loaded over USB | **Works**, 2026-12-22: 16 MB read twice without a difference, 7.7 and 9.3 MB/s. Only blocks so far, no files |
| Listing folders on the card, build loaded over USB | **Works**, 2026-12-22 |
| Playing a WAV from the card, build loaded over USB | **Works**, reported 2026-12-22: sounds OK now that the sound stays on between samples. The first try was distorted and clicked, cause of the distortion never found. A 2.5 MB file was read exactly as on the PC |
| Groovebox: a kit and a multisample from the card, pads, recording and playing, build loaded over USB | **Works**, reported 2026-12-23. 16 drum files (48 kHz) loaded in 2.4 s, 16 piano files (44.1 kHz, 7 MB) in 80 s. Slowest fill 2143 of 5333 us, never late, about a minute of playing. How many notes sounded at once isn't known. See `docs/shokado/groovebox.md` |
| Saving and opening a project (writes to the card), build loaded over USB | **Works**, reported 2026-12-23: `/Shokado/Test.shk`, 7633 bytes, saved in 1.56 s. Opened in an empty groovebox after 80 s (32 samples, none missing) and everything came back as expected. One save only. After it, `fsck.exfat -n` on a PC found the card clean |
| Pads, knobs, buttons and their lights, build loaded over USB | **Works**, reported 2026-12-22: all 16 pads, 8 knobs and 16 buttons, each with the right light |
| Bootloader screen (hold power about 5 s from off) | Says "Bootloader version 1.0.8-cont-1", reported 2026-12-23. So the second chip runs its own bootloader there, not `bento2.bin`. Left restarts into stock, Right opens the hardware tests and REC starts the firmware upgrade, so that bootloader reads buttons |
| Patched `bento2.bin` that reads the second chip's flash (`tools/patch_controller.py`) | **Works**, 2026-12-23: 128 KB read twice, identical, 49 s. The user reported stock's pads, knobs, buttons and lights working with it, and the bootloader screen and Left too. Stock's `bento2.bin` replaced it when the base was flashed on 2026-12-23 (seen from the card's history, and the patched read no longer answers, 2026-12-25) |
| Power off (hold power 2 s, let go), build loaded over USB | **Works** on battery, reported 2026-12-23: black for about 4 minutes, so past the 2 minutes without USB, and the power button started stock. Not tried: with a PC connected, on a wall charger, charging afterwards |
| The base, loaded over USB on top of test build 4 (compiled for size, 195,644 bytes) | **Works**, reported 2026-12-23: ready screen with battery 96%, 4.07 V, charging. So the charger answers and takes the settings. Power off works on battery (dark, stayed dark, power button started stock). Not tried: its idle off |
| The base flashed in place of stock's main app, started by the bootloader | **Works**, 2026-12-23: flashed with REC, starts, answers on USB, flash as built, bootloader and calibration areas unchanged |
| Loading a build from the flashed base | **Works**, 2026-12-23, also a build on top of a loaded one (200,252 bytes). The first tries hung until the watchdog: the display controller was written to without its pixel clock. Fixed in the loaded build, so the installed base doesn't have the fix and doesn't need it |
| The base after a cold power-on | **Fails**, 2026-12-25, seen twice: stays at 64 MHz, no screen, `load` refused. Works after going through the bootloader screen (then Left). Issue #26, fixed by the next line |
| The base with the power supply setup, flashed with REC | **Works**, 2026-12-25: flash as built, bootloader and calibration areas unchanged. One cold start on battery, USB plugged in afterwards: full speed, screen, pads answered. Not tried: starting with a PC or a charger connected |
| Files up to 48 kHz at their own rate, build loaded over USB (9592bba) | **Works**, 2026-12-25: 16 drum files loaded in 2.6 s, 16 piano files at 44.1 kHz in 3.4 s, in tune and clean, also 2 octaves away. About 20 notes at once clicked: slowest fill 5194 of 5333 us, late 52 and rising |
| Reading many files at once, `streams`, build loaded over USB (b2e0d84) | **Works**, 2026-12-25: with 1 to 24 voices and pieces of 8 to 64 KB the card kept up every time. 17 files only. 24 voices: slowest round 34 of 43 ms at 8 KB, 85 of 171 ms at 32 KB |
| Streaming long samples, first try (c62306d) | **Fails**, 2026-12-25: three long notes crackled. Copying a 32 KB piece took up to 6.4 ms, longer than the sound can wait |
| Streaming long samples, copied in slices, data cache on, quick 24 bit reading, build loaded over USB (ae72983) | **Works**, 2026-12-26: 3 and 8 long stereo notes, 16 bit and 24 bit, no crackles. 8 notes: fill up to 3627 of 5333 us, never late. Saving during a note: it went on, project saved. The card wasn't checked on a PC afterwards, and `open` wasn't tried. Issue #27 |
| Many voices at once, same build | **Fails**, 2026-12-26: fast drumming on all pads distorts. Fill up to 6843 of 5333 us, late 1271 times. The engine allows 24 voices, about 12 stereo notes fit |
| The screens of design A with the groovebox, build loaded over USB (f76470f) | **Works**, reported 2026-12-26: as the user expected, except some screen tearing. Playing while drawing was late 17 times and the card fell behind, from the log. Saving and opening from the screens not tried |
| Pad levels against ghost and stuck pads, pad 4 at 3500 / 3500, build loaded over USB (#28) | **Works**, reported 2026-12-26: "seems fine" after a short try. Pad 4 reads up to about 3000 by itself and can stay at 400 to 2700 after a hit |
| Pad settings screen and `/Shokado/system.json`, build loaded over USB | Saved to the card, 2026-12-26 (from the log), and there after a restart. The user hasn't said yet whether the screen showed the kept levels again |
| `put`, a file from the PC to the card, build loaded over USB | **Works**, 2026-12-26: 96 KB in 1.4 s, read back the same. Later the same day `bento1.bin` (1.6 MB) replaced in 9.5 s, read back and the same. Not tried: a new folder |
| Groovebox starting by itself, build loaded over USB | **Works**, reported 2026-12-26: a project loads from the screens, and pad 4 still reads 3500 / 3500. Taken out again the same day: the user doesn't want it for now |
| The base of c9afd3c, put on the card over USB and flashed with REC | **Works**, 2026-12-26: runs from flash, flash as built, bootloader and calibration areas unchanged |
| The base of 9ceeccb (no groovebox at power on), flashed the same way | **Works**, 2026-12-26: runs from flash, flash as built, bootloader and calibration areas unchanged |
| The base with off and charging (not committed when flashed), flashed with REC | **Works**, reported 2026-12-26: off unplugged is dark. Plugged into a computer or a wall charger while off, it shows the battery for 4 s and stays off, Play shows it again, power starts it. So the USB voltage reading works |
| The buzz at the charging socket (#35), same build | **Not fixed**, 2026-12-26: buzzes whenever the screen is on after USB power woke it, silent with the screen dark, and gone after a start with the power button. So the early restart doesn't cure it. The buttons also stay lit while off |
| Off with the second chip held in reset, build loaded over USB (a2120a9f, not committed) | **Works**, reported 2026-12-26, plugged into a computer: all lights dark, a short press of power shows the battery for 4 s, holding it 1 s starts the bento again. Not tried: on battery, on a wall charger |
| `charger`, build loaded over USB (a2120a9f, not committed) | **Works**, 2026-12-26. It shows that **the battery doesn't charge with our firmware**: 0 mA into it, and the charger reports its temperature sensor as too cold. The sensor input reads 85.2 %, exactly what TI's usual resistors give without a sensor. Stock ignores that input, we don't (0x1A) |
| Charging with the missing temperature sensor ignored, build loaded over USB (6d250dd7, not committed) | **Works**, 2026-12-26: 228 to 232 mA into the battery, no fault, on a computer with the bento on. Not measured yet: while off, on a wall charger, and whether it stops when full |
| The base with charging fixed, buttons dark while off and `charger`, not committed when flashed, flashed with REC | **Works**, 2026-12-26: runs from flash, flash as built, bootloader and calibration areas unchanged. It is installed now. Plugged into a computer while off: battery for 4 s, then dark, about 155 mA into the battery, 55 mA while the picture shows. **No buzz**, at plugging in and at four presses of power. The same on a wall charger, reported the same day: battery for 4 s, no buzz, a short press shows it again, 1 s starts it, and unplugging while on leaves it on. Turned off unplugged, holding power about 2 s starts it. Not tried: a full battery |
| The limit for USB current after plugging in while off, same build | Measured 2026-12-26: 500 mA, although we set 1500. The charger sets it itself a moment after plugging in, and it stays until the next start. Unplugged and plugged in again while on, it is 3200 mA (the bento stays on, and takes about 745 mA). Probably part of the buzz (#35): with no charging, the screen ran right at that limit. So it might come back with a full battery |
| Putting the limit for USB current back to 1500 mA, build loaded over USB (7d3ccba0, not committed) | **Works**, 2026-12-26: 1500 mA after unplugging and plugging in again while on, where it was 3200 before. Not tried: after plugging in while off |
| `load` while off, from and to a build loaded over USB (7d3ccba0) | **Works**, 2026-12-26: turned off with USB plugged in, took the build, came on by itself, and the second chip answered again after being held in reset. Not tried from the flashed base, or after USB power woke it |
| `dump` while the groovebox runs | **Fails**, 2026-12-26: mostly zeros, different each time, with all checksums right. Cause not found. Close the groovebox first (`screen`) |
| The buzz (#35) with a full battery, build loaded over USB | **No buzz**, reported 2026-12-26: charging stopped by itself (0 mA, 4.07 V), and the battery picture was silent. #35 closed. The percentage then read 96 (#39) |
| Fading out voices when mixing gets slow, `proto/` compiled for speed, build loaded over USB (5c27874c) | **Partly**, 2026-12-26: "crackles a little" when playing many samples really fast. Slowest fill 4270 of 5333 us, 2 voices dropped, but late a few hundred times: drawing a strip takes up to 3.7 ms in the same loop as the sound. #29 stays open |
| Drawing into a hidden picture and swapping (#30), same build | **Works**, reported 2026-12-26: no tearing. The screens feel a bit sluggish |
| The card after that build was loaded while off | **Failed once**, 2026-12-26: "the card doesn't wake up", also from the flashed base after a restart. Taking the card out and putting it back fixed it. Cause not found |
| Waking the M4 with a semaphore, as stock seems to do (880d5ac0, not committed) | **Fails**, 2026-12-26: it slept on. The emulator had wrongly assumed that this is enough |
| Our own program on the M4, woken with an event, build loaded over USB (0d3865e6, not committed) | **Works**, 2026-12-26: `m4 start` twice from a fresh restart with small differences in the build. It counts and answers, core id 410fc241, and goes on while a build is loaded (the same one again). A restart puts it back to sleep in stock's code. Only a test program so far. Not tried: together with the groovebox, after a restart by the watchdog or Stop and Play |
| Our Rust code on the M4, build loaded over USB (4d2dcf7e, not committed) | **Works**, 2026-12-26: from a fresh restart the M4 runs a function of ours and gets the same result as the M7. Its memory protection is on, but hasn't been tried against a forbidden access. The screens are still drawn by the M7 |
| The M4 draws the screens, after `m4 start`, first build loaded over USB (0c6f8ea1, not committed) | **Works, slowly**, 2026-12-26: screens and touch fine, reported by the user, and no crackles (never late in the log). About 250 ms to react, pictures up to 589 ms |
| The same with the M4's instruction cache (ART), build loaded over USB (1671b278 and later, not committed) | 361 ms per picture without, 160 with, 153 with the project copied in pieces (643b7716). The user hasn't tried it yet: in the one try before 643b7716 the M7 had given up on the M4 when the project opened |
| The same, tried by the user (643b7716) | **No crackles, but the screen is very slow**, reported 2026-12-26: 153 ms per picture, up to 250 ms when all of it changes |
| Faster filling, text, comparing and turning of the strips, build loaded over USB (f2cf1883, not committed) | **No crackles, more reactive, but not at stock's level**, reported 2026-12-26. 153 ms per picture down to 69, and 135 when all of it changes |
| The M4 draws with the chip's blitter (DMA2D), build loaded over USB (b4b05e14, not committed) | 21 ms per picture, 32 pictures a second, which is all that the panel shows, measured 2026-12-26. No errors at the display. Tried by the user the same day: "this is amazing now". That session's log: never late, slowest fill 4295 of 5333 us, 2 voices dropped, the M4 never gave up. The user didn't say how each page looks |
| `groove` starting the M4 by itself, build loaded over USB (977ca36d) | **Works**, 2026-12-26: from a fresh restart, and again with the M4 already running. Test opened. Not tried: from the flashed base, which needs flashing |
| `get`, a file from the card to the PC, build loaded over USB (0b98b293, not committed) | **Works**, 2026-12-27: stock's `bento2.bin` came byte for byte. Then `put` saved 91 new preset files into folders that were there, and `get` read all back the same. The card wasn't checked on a PC afterwards |
| Preset files loaded in the groovebox, more than 16 zones, build loaded over USB (d2d84610, not committed) | **Loading works**, 2026-12-27: Club Kit in 0.3 s, E Piano (109 zones) in 4.2 s, Medium Muff (255 zones) in 13 s, together 48% of the memory for samples. The user played and recorded with them: "screen feels amazing", "the whole bento feels good". Log: slowest fill 4261 of 5333 us, late 9 times while playing the 255 zones, 2 voices dropped, a turn up to 6.8 ms, looking at the controls up to 1.2 ms (0.96 before). Saving and opening: see the next rows. The time a picture takes isn't measured yet |
| Preset browser (Inst, Presets), build loaded over USB (cf382381) | **Works**, reported 2026-12-27: "it feels awesome". From the log: 26 presets listed in 0.14 s, 65 in 1.2 s, a kit loaded in 0.3 s, 85 sounds in 2.7 s, never late. Playing the highlighted preset from the pads and "Save here" aren't built yet |
| Voice modes of a multisample: poly, mono, legato and glide (#43), build loaded over USB (f1b22559) | **Works**, reported 2026-12-27: "legato, glide, etc... all working awesome". That session's log: never late, no voices dropped. Saving and opening them: see the next row |
| Saving and opening a project with preset files loaded and voice modes, from the screens, build loaded over USB (f1b22559) | **Works**, reported 2026-12-27: after a restart "everything came back all right". The user was asked to check the kit, the multisample, legato, glide and recorded notes. Log: `Project 2.shk` opened, 271 samples, none missing, in 13.1 s. The card wasn't checked on a PC afterwards |
| Trying presets on the pads and "Save here", build of `night/all` loaded over USB (0ad52f0) | **Works**, 2026-12-27: trial, Load, and saving with the question before replacing, the first preset saves on the real card. A saved preset read back right and loaded again. Cancel in that question does nothing (#82), and Stop in the browser makes the sound stutter (#81). "Keep both" not tried. The card wasn't checked on a PC afterwards |
| Preset name on Tracks, a scene's mix, root and scale, and the box for missing samples, same build | **Work**, reported 2026-12-27, the first three after saving and opening (the mix and the scale also after a restart). Of the mix, the mute and "Next bar" were tried. Launch says "Track N" (#84) |
| Loop crossfade (`loop_fade`), same build | **Partly**, reported 2026-12-27: takes the click out of a loop that starts early in a long sample. It does nothing for a loop that starts after the first 0.68 s of one |
| Mixing from the fast memory (#78), `main` of f5ebee3 against `night/78-cpu-budget` (461329a) | **Works**, 2026-12-27, the same heavy playing on `Project 2`, no crackles heard on either. Logs: slowest fill 4603 to 2732 of 5333 us, late 7 to 0, voices dropped 7 to 0, with more pad hits on the second |
| Battery percentage and "Battery full", build of `night/all` (0ad52f0) | **Partly**, reported 2026-12-27: 100 % when full at rest, 99 % while charging, "Battery full" while off. Unplugged it read 78 % after 3 minutes, far too low (#39) |
| Why it restarted (#62), build of `night/62-restart-reason` (d58b2ba) | **Works** for a panic, 2026-12-27: after a panic on purpose, `info` and the ready screen said so. So the record survives a restart through the bootloader. A hang and a fault not tried |
| Seq as a piano roll (#44) with the new bottom bar (#80), build of `night/44-piano-roll` loaded over USB (cd1b76df) | **Works**, 2026-12-27: "this is awesome". Which gestures and pages were tried isn't known, and the sequencer didn't run in that session's log, so drawing while playing isn't measured. The fixes from the code review afterwards, among them one finger being followed on the screen, haven't run on a bento |
| Inst after reading a long preset folder | **Failed**, 2026-12-27, same build: Inst jumped straight back, as the 1.2 s of reading counted as holding the button. Fixed, loaded (59d0a738), no result reported yet |
| The piano roll with the review fixes and both zoom knobs zooming in to the right, build of `main` loaded over USB (9263b80d) | **Works**, 2026-12-27: "it's brilliant", after the user asked to check the zooms. Two fingers (a note held, a second finger resting, the first lifted) reported working the same day. Drawing while playing not reported |
| Filter, Drive and Delay inserts (#48), build of `effects` loaded over USB (2402ab7e) | **Works**, 2026-12-27: "yepo they good". Which tracks, settings and the master tab were tried isn't known. The CPU cost isn't measured. Changed afterwards, not on a bento: the reverb insert is no longer offered |
| Reverb and delay sends (#49), build of `effects` loaded over USB (bf70d54d) | **Works**, 2026-12-27: "yep it cool... no crackles". The back got warmer than the day before, cause not known (#77). Slowest fill with a kit and a piano playing: 2818 of 5333 us without effects, 3588 with both sends, 3822 with 6 inserts (Filter, Drive, Delay) on top, never late during a fill, no voices dropped. Voices fade out from about 4000 |
| The chip's own temperature (#77), in `info` and every 10 s in the groovebox's log, build loaded over USB (ffbde49e) | **Works**, 2026-12-27: 52 C just after loading, then 51 to 56 C over about 10 minutes of groovebox, mostly 53 to 54, no climb. The heaviest load then: slowest fill 1917 of 5333 us. Plugged into a computer. This is before anything sleeps |
| The M4 sleeps between jobs and the M7 wakes it with an event (#77), build loaded over USB (f39c1896) | **Works**, 2026-12-28: the screens react as before. It made no difference to the temperature: 50 to 55 C over about 6 minutes, mostly 53 to 54, sequencer not playing |
| The base of before stock was tried, flashed back with REC | **Works**, 2026-12-28: starts, answers, takes a build |
| The sound chip's unused inputs asleep (#77), build loaded over USB (inputs off, not committed when tested) | **Works**, 2026-12-28: "it sounds perfect to me". From USB with a full battery: sound alone 842 to 704 mA (each build measured twice, in turns), groovebox with nothing loaded about 920 to 780 (once). The chip read 48 to 51 C over 6 minutes of playing, against mostly 53 to 54 the evening before, when it may have been charging. The back "feels cool enough right now", reported the same day. Stock felt a lot cooler than ours before this, cause not found: it sets the sound chip up with the inputs on |
| The sound chip asleep while no sound runs (#77), build loaded over USB (not committed when tested) | **Works**, 2026-12-28: ready screen after sound 626 to 544 mA, three times. Not while the groovebox is open, and not on a restart with Stop and Play. Starting the sound pops, stopping doesn't, reported the same day. It also pops without the sleep, sometimes louder and sometimes quieter, so the sleep isn't the cause. Not tried: while off with USB plugged in |
| The reverb at half rate, to make it cheaper (#48), build loaded over USB (not committed when tested) | **Works**, 2026-12-28: "it's quite dark, but I like it". Below about 6 kHz as before, darker above. Takes 42% less time on a PC. Not measured on the bento: nothing was played with the sequencer. 559 pad hits in that session, no complaint about crackles. Afterwards the biggest font lost the letters that nothing uses, and the reverb's code changed a little without changing its sound: only run in the emulator |
| Compressor, Crusher and Chorus inserts (#48), build loaded over USB (memory-effects-all, committed as new-effects) | **Works**, 2026-12-28: "yeah they sound good". Which settings were tried isn't known. Slowest fill 1199 of 5333 us while the sequencer played, nothing late or dropped, but that was a light load. Their cost under heavy playing isn't measured. The same evening a pattern on the half rate reverb's build peaked at 3263, with what in it isn't known |
| `save` over USB of a project that was open, then `open` after loading another build | **Works**, 2026-12-28: 75,729 bytes in 1.1 s, 271 samples, none missing |
| The second core after stock has run | **Fails**, 2026-12-28: "it isn't asleep in stock's code", so the M7 draws. Stock leaves its mark (DEADBEEF at 3003A928) in memory that survives restarts. Being properly off for 10 s without USB fixes it. Not fixed in our code |
| Code in the fast memory (ITCM), without flashing: `1-receiver.bin`, then `2-fast.bin`, builds of `night/fonts` (296563d) loaded over USB | **Works**, 2026-12-28: also loads from itself, 30 files read from the card were the same as before, saving and opening a project (287 samples, none missing), kit, effects and recording without crackles. A second track of chords set to poly crackled a little: slowest fill 4078 of 5333 us, late twice, 1 voice dropped |
| The card with many long notes at once, same builds and `night/monitor` | **Falls behind sometimes**, 2026-12-28 (#116): 59,113 holes over 2 minutes in one run, 244 in another, none in the other runs of the same project. The user heard nothing in a busy mix. It happened before the fast memory too. Cause not found |
| The card after the first saves with those builds, `fsck.exfat -n` on a PC | **Clean** but for `/TESTDATA.BIN` (empty, with a block reserved), 2026-12-28. Our code doesn't have that name, 1010music's bootloader does. What was written later that day isn't checked. The card in use now is a 16 GB one |
| The base of `night/fonts` (296563d), with the fonts, put on the card over USB and flashed with REC | **Works**, 2026-12-28: runs from flash, flash as built, bootloader and calibration areas unchanged. It is installed now. `after-flash.bin` and `night/monitor` take their fonts from it, text shows |
| `dump` while the groovebox runs (#34), build of `night/monitor` loaded over USB (00a2375) | **Works**, 2026-12-28: twice the same as with it closed, a project open but not playing |
| Unsaved work kept when turning off (#46), same build | **Works**, 2026-12-28, from the log: saved, off, on, brought back with none missing. "Throw it away" works too, tapped by the user on 2026-12-29 (the file on the card was empty afterwards). Not tried: without a card, turning off by itself |
| Starting with the last project (#74), and a damaged project file, same build | **Work**, 2026-12-28. The groovebox doesn't start by itself after a restart. The damaged file is refused, the project from before unchanged on the card. Not tried: Empty, Template |
| Undo and redo (#61), same build | **Works**, reported 2026-12-28, also for a preset. An early first note of a recording goes with the round before (#113) |
| Outputs (#50), same build | **Work**, reported 2026-12-28: the master mix on Out 1, a track on Out 2 or 3, the volume knobs. A track can't be sent to Out 1 alone (#118) |
| Loop crossfade of a loop that starts 1.5 s into a sample (#86), same build | **Works**, reported 2026-12-28 with a made sound: a click each time round without `loop_fade`, none with 50 |
| Selecting notes and copying patterns (#75), quantize and humanize (#65), metronome and count-in (#64), names of tracks (#84), scenes (#83), Cancel (#82), mute and solo when saving (#85), Save in the menu (#87), keyboard (#54), system monitor (#42), the length in words (#100), same build | **Work**, reported 2026-12-28. The user's wishes from trying them are #109 to #119 |
| Voice priority (#63), same build | The menu **works** and is saved, 2026-12-28. Only 3 voices were dropped, so its effect isn't proven |
| Root and scale on the pads (#53), and the record of a fault (#62), same build | Not tried |
| `/Projects` and `/Presets` (#104), build loaded over USB (not committed when tested) | **Work**, 2026-12-28, from the log: 12 projects and 91 presets copied there with `put`, which made the folders itself, all read back the same. The last project opened by itself from `/Projects` (287 samples, none missing), and a preset loaded from `/Presets`. The card wasn't checked on a PC afterwards |
| Time that the granular and wavetable engines take (#19, #105), a build only for measuring | Measured 2026-12-28, in `docs/shokado/groovebox.md`: 16 wavetable notes at most 3786 of 5333 us, 8 thick granular notes 3638. Nothing late or dropped |
| Sampler, granular and wavetable tracks (#51, #19, #105), build loaded over USB (not committed when tested) | **Load**, 2026-12-28, from the log: a wavetable in 0.2 s, a grain sample in 0.1 s, a drum loop cut into 16 slices in 0.7 s, saved in a project. Nobody has listened yet. Not tried: Random, Step back, the screens |
| Chords (#14) and the arpeggiator (#13), build loaded over USB (not committed when tested) | **Work**, reported 2026-12-28: "this is absolutely amazing", after the user was asked to try chords, the arpeggiator and Hold on a wavetable track. Strum, saving and opening work too. Not tried as far as we know: in a pattern. **"A lot of crackling"** the same day, on a test card that isn't the user's fast one. In the 80 s of log read while it was in use: slowest fill 3939 of 5333 us, never late, no new gaps from the card |
| Wavetable notes without a click at their start, chords that share their loudness, and a limiter in place of distortion, made after that report | Not listened to yet, 2026-12-28. Before, a full chord peaked at 1.6 of full scale on a PC |
| Monitor as a tab (#42), and the Envelope (#120) and Filter (#121) screens, same build | Not looked at by the user yet. Monitor and Envelope look right in pictures taken over USB |
| `picture` and `press`, build loaded over USB (not committed when tested) | **Work**, 2026-12-28: 28 pictures, all whole, 1.2 to 1.4 s each with the sequencer stopped and 2.6 to 3.9 s while it plays |
| Our own `bento2.bin` (a313684), flashed with REC | **Fails**, 2026-12-28: the second chip answers with zeros only, no pads or buttons. USB, the screen and the card go on working. In the emulator it hangs when started as after a power-on: it never set up the chip's power supply, so it waited for the core voltage for good. The emulator had said "ready" too early, and doesn't any more |
| Our own `bento2.bin` with the power supply set up (f07ea8f), flashed with REC over the broken one | **Starts**, 2026-12-28: `info` says that the second chip runs ours, all pads 0 and no buttons at rest. So REC works with a `bento2.bin` that doesn't run. **All pads, knobs, buttons and their lights work**, reported the same day on the test screen (`controls`). It is installed now. Not tried: playing with it for long, turning off and on, on battery |
| The code that wakes the M4, changed for our own `sleeper.rs`, build loaded over USB (0e7f2b98, not committed) on the installed base | **Works** with stock's M4 code in flash, 2026-12-28: from a fresh restart, and `groove` has the M4 draw. `info` says that the second chip runs stock's. With `sleeper.rs` in flash: see the next rows |
| `bento1.bin` with nothing of stock's (e250325), flashed with REC, stock's `bento2.bin` | **Works**, 2026-12-28: runs from flash, flash as built, bootloader and calibration areas unchanged. The groovebox opens by itself about 1.5 s after USB is back, with USB plugged in, and the last project after it (290 samples, none missing, 14.5 s). The second core, started by `sleeper.rs`, draws. Not tried: with a button held. |
| Playing from the flashed build (e250325) | **Works**, reported 2026-12-28: about 5 minutes making a 3 track song (LoFi Kit, a multisample with chords, one with the arpeggiator), "i really enjoy it a lot more than the original bento". From the Monitor page: up to 18 voices, slowest piece 75 %, nothing late or dropped, the card never behind. No effects in it |
| The USB dev mode | Only in the emulator, 2026-12-28. The ready screen with "Press Play to start" was seen in a picture over USB |
| The battery read while the groovebox runs, build loaded over USB (ed5e98c) | Ran for about 30 s after a project of 290 samples opened, 2026-12-28, without being late. Nothing was played |
| Off and on again on battery, with our own firmware on both chips | **Works**, reported 2026-12-28: "seems all fine", after the user was asked to unplug USB, turn it off, wait 10 s and turn it on, and to look whether the last song, pads, knobs and buttons came back |
| The splash as the first picture at power on, and while the last project loads (cb59619), `bento1.bin` put on the card over USB and flashed with REC | **Works**, reported 2026-12-28: "looks lovely". Runs from flash, flash as built, bootloader and calibration areas unchanged. It is installed now, with our `bento2.bin` from before. Not tried: the ready screen in place of the splash, with a button held or after a crash |
| `tap` and `turn`, and pictures of every page, menu and some questions for the website's manual, build loaded over USB (14a656e2, not committed when tested) | **Work**, 2026-12-29, with a song made for it (`/Projects/Evening set.shk`, 151 samples, all five kinds of track). While it played: up to 16 voices, slowest piece 76 %, nothing late, 2 dropped, the card never behind. Nobody listened to it. Found: leaving the preset browser after trying a preset says "Changes not saved" (the trial's file names stayed behind the end of the list of samples), and the song's Loop from and Loop to do nothing. Both changed in the next row |
| Recording as played (#114), previews loaded in pieces (#107, #108), a trial leaves nothing behind (#122), the song's loop (#123), icons on Tracks and the empty pattern on Launch (#115, #112), black before the light goes out (#124), build loaded over USB (e44fe074) | **Work**, 2026-12-29. Recording as played: "perfect !", reported by the user. From pictures and answers over USB: the screens are right, the project stays "Saved" after trying presets, a loop of one scene still goes round at bar 22, and while a preview of 15 sounds loads the bento answers after at most 0.13 s. Reported by the user: browsing is "a lot better", and turned off with USB plugged in, power shows the battery without the old picture before it. Opening a long folder still takes about 1 s |
| "Powering down" while the bento turns off (#125), `bento1.bin` of c8c5218 put on the card over USB and flashed with REC, our `bento2.bin` from before | **Works**, reported 2026-12-29. It is installed now. The flash isn't compared with the build yet, as the bento was off |
| The card after that build was loaded while off | **Failed again**, 2026-12-29, as on 2026-12-26: "the card doesn't wake up". It answers every command, but says busy for good (00FF8000), at 100 and 400 kHz, with other voltages, without command 8, and after 6 s. Taking the card out and putting it back fixed it. So the card's own chip is stuck, and only cutting its power can help. What gets it there isn't known. Both times the bento had been off with USB plugged in |
| Branch `night/2026-12-29`, loaded over USB and driven from the PC: nobody listened or touched it. Sound was checked on takes made with Resample, so after the track, not at the jacks | **Works**, 2026-12-29: modulation and LFOs (#59, level, pitch, pan, envelope, a drawn lane), Stretch and Repitch loops with tempo changes (#68), resampling (#69), the sidechain (#72), alternatives (#67), choke groups (#126), when a note plays and the play direction (#71), glitches (#96), the filter sweep into a scene (#52), Record jam (#90), Load sample with Add as alternative (#55), the browser stopping the song (#81), solo saved (#117), Mixer meters (#102), zoom to 16 bars (#100). Every new thing in a project file came back the same after saving and opening. Not tried: everything that needs a pad or a held button (#89, #95 playing, #113, #111, knobs into lanes), Out 1 at the jack, #37 |
| A full project (8 tracks x 8 patterns x 512 notes, glitches, lanes), same branch | **Works**, 2026-12-29: 2.1 MB, opened in 0.24 s, saved in 11 s with everything the same. The bento does nothing else while it saves |
| Stretched loops, same branch | **Failed** then **fixed**, 2026-12-29: 4 voices took up to 87% of a piece, and of 8 only 6 played while the card fell behind. After reading each place only once in the search: 39% and 68%, all 8 play, the card keeps up, and the take is the same to the bit |
| How many voices fit, same branch with that fix, from the Monitor page | 2026-12-29: 20 plain voices (the engine's limit) 38%. With a filter and 3 modulations each, 10 about 49%, voices are dropped from 12. 12 streamed stereo are fine, 8 modulated ones drop 2. 8 stretched 68%. The sound was never late. The card falls behind with 16 or more streamed voices (#116), also on `main` |
| Also found and fixed in that test | 2026-12-29: scenes made by Record jam had no name in Song. The count of a pad's alternatives was invisible on the chosen pad, and then showed `?2` (no such letter in the font). Glitch marks covered narrow notes when zoomed out |
| Resampling and the card, same branch | Saving a take stops everything for about as long as it is: 4 s of sound in 4 s, 8 s in 7 to 10 s, 2026-12-29 |
| Seen once, same branch | 2026-12-29: in the first take of a session a long looped note was let go at the start of bar 2 and came back 1.9 s later. Not seen again in 9 takes. Cause not found |
| A loop that starts at the first sample of its file | **Clicks** each time round, 2026-12-29: there is nothing before it to blend with, though #67 says every loop is blended. How it should behave isn't decided |
| The same branch, tried by the user with ears and fingers, build loaded over USB | **Works**, reported 2026-12-29: a real drum loop on Stretch with tempo changes, split pads (#95), keeping what was played with Rec and Play (#89), a knob recorded into a lane (#59, "very subtle"), the drawer opening on undo and redo (#111), Out 1 alone (#118), the progress bar (#106). Drawing a lane with a finger wasn't reported. Rec and Play pressed together ask what to keep, as built |
| The groovebox's loudness at 10% of the audio chip's full level, it was 2% | **Better**, reported 2026-12-29: "so much better". 2% was too quiet on headphones with every knob at the top. The flashed build still has 2% until it is flashed again |
| A **Clear** button on the lanes of the LFO tab, and no badge behind "Left pads" and "Right pads" | Seen in pictures over USB, 2026-12-29: Clear empties a drawn lane. Not tried by the user |
| A loop from the first sample of its file fades out and in instead of clicking, build loaded over USB | **Works**, reported 2026-12-29: no tick, and Loop fade makes the dip longer |
| Moving the Playhead back while playing (Tracks, knob 8), same branch | **Crashed**, 2026-12-29, then **fixed**: a subtraction below zero in the engine, from #71. It restarted into the flashed build and said why (#62). After the fix the playhead moved on and back over USB without a crash |
| The pop when the sound starts (#98), test builds loaded over USB, none of it committed | **Not fixed**, parked 2026-12-29. After the outputs slept, waking them popped. 0x41 = 87 (sleep at the middle level) didn't reliably cure it, and a start without the sleep popped too |
| `bento1.bin` of `main` (b86f19f, with the night/2026-12-29 branch), put on the card over USB and flashed with REC, our `bento2.bin` as before | **Works**, 2026-12-29: runs from flash, flash as built, bootloader and calibration areas unchanged. It is installed now |
| Load sample with Replace, Resample onto a pad, Glitch, fills and times round and play direction, choke groups, undo of a recording with an early note, the master's effects on Sends, flashed build | **Work**, tried by the user, 2026-12-29. Also found: solo silences a preview (#142), and the sound stutters when moving on while a preview plays (#143) |
| Built on 2026-12-29 with the user away, for #142, #143, #128, #107, #127, #33, #70, #97 and #88: previews heard despite solo, no stutter when moving on from one, volumes saved, long folders read in parts, waveform zoom, projects as JSON, stem export, the Fault knob and the random idea | **Not tried on a bento**, only in the tests and the emulator. Projects saved before no longer open |
| USB sound to the computer, eight channels (#76), build of `usb-audio` loaded over USB | **Works** on a Linux PC, 2026-12-29: recorded with `arecord`, a loop came out the same to the sample every round, and matched its exported stems at full level. The serial port went on working, 8 opens and a killed recorder did no harm. The interrupt takes 3.5% of the processor while recording, 0.1% otherwise. Nobody listened. Not tried: Windows, macOS, iPad, another cable or port, from the flashed build. `tests/emulate.py` accepts the timer and the interrupt controller since 2026-12-30, as the user allowed |
| MIDI in (#58), build of `midi` loaded over USB | **Works from the computer only**, 2026-12-29: bytes sent with `tools/shokado.py midi` played and recorded notes, velocity, sustain pedal and running status right. Nothing stray on the four inputs with nothing plugged in. **The MIDI jack itself hasn't been tried**: which pins it is on is only read from stock |
| USB MIDI controller plugged into the bento (#58), build of `midi` loaded over USB | **Not tried with a controller**, 2026-12-30. With nothing plugged in the port reports that, and the screen looks normal with the changed pixel clock (reported by the user). Logic tested on the PC against a made-up keyboard, the register code not at all |
| USB MIDI controller plugged into the bento, an Intuitive Instruments Exquis (2985:0007), build of `main` of 680e099 with the stack fix, loaded over USB | **Works**, reported 2026-12-30: "it's nice :)... it's amazing even". The "freeze" after about a minute, with the Exquis turning off, was Claude running `get` from the PC, which closes the groovebox: the port loses its power and the last picture stays on the screen. Recording, clock and pitch bend not reported |
| Reverb and delay sends that sleep while unused (#152), same build | **Work**, reported 2026-12-30: the tails die away naturally, and after a minute of silence both come straight back without a click, after a few minutes of playing the trumpet |
| The faster mixing path (#150), same build | **Works**, reported 2026-12-30: long notes high and low from the Exquis are clean, a preset of loops goes round smoothly, and no crackles with both at once |
| Finding samples from where the last one was found (#156), the same project on 373571a and on `main`, both loaded over USB | **Slower** for this one, 2026-12-30: 238 samples in 11.4 s on `main`, 10.7 s on 373571a, each timed three times. 222 of them are Northern Trumpet, whose preset doesn't list them in folder order, so most searches run to the end and start over. 38,101 entries looked at against 24,753, counted from the project file |
| The same, looking only 2 entries past the last find before starting over, loaded over USB | **Works**, 2026-12-30: the same project opens in 9.2 s, three times, none missing (from the PC). Saving it over itself took 4.9 s for 98 KB, cause not looked into |
| The unsaved mark and undo with the check once a millisecond (#157), and saving and opening, same `main` build on the reorganised card | **Work**, 2026-12-30: saved `Check 30 Dec` (238 samples), the mark appeared after a tempo change and cleared when changed back, reopened with none missing (from the PC). Four notes recorded over MIDI from the PC: undone with Rec and Left and brought back with Rec and Right, four times each, reported by the user. The card wasn't checked on a PC afterwards |
| Reading the next piece from the card while the last is copied (#148), `main` against 373571a, both loaded over USB, notes held over MIDI from the PC, nothing writing | **Much better**, 2026-12-30: with 12 long stereo voices (New Dawn and Dream Poly) the card was behind 4,610 and 9,527 times on `main`, 46,473 and 50,540 on 373571a, in about 8 s each. Still not without holes. Never late, none dropped. More than 12 voices weren't reached, cause not looked into. Nobody listened. Not tried: resampling and stem export while streaming |
| A pattern to the second chip and back (#79), our `bento2.bin` with `echo.rs` and `bento1.bin` with the `loopback` test flashed with REC, then a build loaded over USB with the receiving edge changed | **Works**, 2026-12-30: 128 of 128 words came back, three times, 65 words late, so one channel on (not explained). Only a test pattern, no sound yet. The flashed build's test still has the wrong edge and reports a failure. Pads, knobs, buttons and lights with the new `bento2.bin`: all work, reported the same day |
| MIDI clock in and out (#73), build of `midi` loaded over USB | **Not tried with any gear**, 2026-12-30. Following works on the bento with a clock sent from the computer (test command): Start and Stop, 100.0 BPM from 100 sent. Sending only against a made-up keyboard. See `docs/shokado/ux.md`, MIDI clock |
| microSD mode (#103), build of `midi` loaded over USB, on a Linux PC | **Works**, 2026-12-30: the PC mounts the card (15.7 GB exFAT), 166 files read back identical to their backup at about 5 MB/s, 31 MB of new files written in 17 s and the same after a remount, `fsck.exfat` found nothing new (only the bootloader's `TESTDATA.BIN`). Ejecting ends the mode and the last project reopens. The user saw that Linux's "safely remove" left the mode on: a plain stop counts as eject since then, not tried on the bento. That "safely remove" also takes the serial port and sound away until the cable is plugged in again. Not tried: Windows, macOS, the Left button by hand, unplugging while writing |
| Delete on the Load screen (#110), build of `midi` loaded over USB | **Works**, 2026-12-30, driven from the PC: two test projects deleted, one of them the open one. It became "New project", `system.json` forgot it, `fsck.exfat` found nothing new and the other files were as before. Not tried by hand. The list shows the first 16 projects only |
| Speed changes of 2026-12-30 (#148 to #157, without #146 and #147), in the tests only | **Not tried on a bento.** Emulator run of #148 and before with #147 in: 47 passed, 7 failed; not rerun complete since #147 was taken out. The emulator's 4 KB of spare stack is already missed by `test_recovery` without these changes |
| The Resonator track (#173), build of `all-issues` (54ca64d) loaded over USB | **Works**, reported 2026-12-30: "Resonator is nice". Which models were played isn't known, and its time isn't measured |
| The Plaits track (#174), same build | Sounds, but **"very atonal"**, reported 2026-12-30. A new track had Analog's second oscillator 11.46 semitones below the first. Changed in b89e589 to start at unison. Taken out again the same day: the user chose to drop Plaits, as its raw models need a lot of effects to be something |
| Saving many blocks at once (#146), build of `all-issues` (12f739a) loaded over USB, driven from the PC | **Works**, 2026-12-30: files of 4 and 3 MB written (the second replacing the first) and read back the same. A project saved, saved over, and reopened with none missing (238 samples). `fsck.exfat -n` on a PC afterwards: clean, reported the same day. Not tried: saving while something plays, resampling and stem export |
| The base of `main` (3424b57, 665 KB, past the old 640 KB), put on the card over USB and flashed with REC, our `bento2.bin` as before | **Works**, 2026-12-31: runs from flash, flash as built, bootloader and calibration areas unchanged. All buttons, pads and knobs work, reported the same day. It is installed now. The `bento2.bin` on the card is d5629b4's |
| Not waiting for the second chip's message (#147), build of `spi-147` (814f770) loaded over USB | **Works**, reported 2026-12-31: "seems all good" after being asked to try pads, knobs, buttons, lights and Stop and Play (afterwards it ran from flash, so that worked), and "seems all fine" after power off. The time it saves isn't measured. Not in the flashed build yet |
| Which channel lands where between the chips (#79), `bento1.bin` and `bento2.bin` of `second-chip-sends` (7b84f38) flashed with REC | **Works**, 2026-12-31, from the PC, three times: all 128 words, one channel on on the way to the second chip, none on the way back. So #147 is in the installed firmware too. The second chip's program is compiled at the newer speed level for the first time: pads, knobs, buttons and lights work with it, reported the same day |
| The sends on the second chip (#79), `bento1.bin` and `bento2.bin` of `second-chip-sends` (bc96370) flashed with REC | **Fails**, 2026-12-31: no button answered and the ready screen stayed, as the second chip only reported its bootloader's version 1. In the emulator the program runs, so the cause isn't known. REC with d5629b4's `bento2.bin` put back over USB brought it back, reported the same day. The new `bento1.bin` stays installed and runs the sends itself |
| The sends on the second chip with the safety net (#79), `bento1.bin` and `bento2.bin` of `second-chip-sends` (eda765a) flashed with REC | **Works**, 2026-12-31: buttons and pads work, reverb and delay "working brilliantly", and no restart was reported by the chip. But the pad lights shimmered ("kinda vibrates"). Not measured: the time it saves, the echoes' 11 ms, resampling |
| The same, with the light timing changed and the sends in smaller steps (36bc083), flashed with REC | **Fails**, 2026-12-31: no pads, "Press Play to start", the second chip only said version 1. Cause not found |
| The sends in smaller steps with the light timing as before (6bb15ef), flashed with REC | **Partly**, 2026-12-31: pads work, and the pad lights shimmer only while the reverb rings, not with the delay |
| The pad lights driven by a timer's interrupt (#79, ede7b66), flashed with REC | **Better**, 2026-12-31: still shimmers a bit, "a lot less than before". It is on the branch `second-chip-sends`, installed. Next to try for the rest: run the interrupt's code from the chip's fast memory, as it now comes from the QSPI chip (a guess, not measured). Not checked: the time the sends save, the echoes' 11 ms, resampling |
| Bug fixes and speed-ups from reading all of the code, 2026-12-31: among them searching the card for free room a byte at a time, microSD mode's answers, what keeps the bento from turning itself off, and the reverb's settings worked out every 32 moments on the second chip too (#186) | **Not tried on a bento**, only in the tests and the emulator. On a PC the sends take less than a third of the time they did, in the second chip's steps of two moments. The card's part hasn't run on a real card. It changes `bento2.bin` too: keep the installed one (ede7b66) at hand, as 36bc083 passed in the emulator and still didn't run |
| Load folder, wavetable tables by hand, keeping parts of a random idea and the menu changes, `bento1.bin` and `bento2.bin` flashed with REC | **Partly**, 2026-12-31: flash as built (`bento1.bin`), reported flashed by the user. Driven from the PC: every page photographed for the website, a table loaded with **Load**, the SD card's free room shown (65 GB), saving a file works again after `fsck.exfat -y`. **Random idea made only drums and bass**: preset paths over 64 letters were cut off, also in "Save here". Fixed after that flash, so only in the emulator. Not tried: Load folder, Last one, the pads and buttons as far as we know |
| Effect pictures (#193), two fingers in Seq (#192), Clear notes (#190), fill effects (#189) and the folder index for loading (#188), `bento1.bin` and `bento2.bin` of a2e7510 put on the card over USB and flashed with REC | **Work**, reported 2027-01-01: "they are good". Which effects and gestures were tried isn't known, and their processor time isn't measured. Loading isn't timed: in a test on a PC, finding 222 samples listed out of folder order took 85 card blocks instead of 10,285. The flash isn't compared with the build |
| Card holes with many long notes (#116): copying goes on until a sound fill is due, and a voice fades when holes go on for a second. Build loaded over USB (not committed), driven from the PC, 128 GB card | **Much better, not gone**, 2027-01-01, nobody listened. Held 48 kHz stereo notes of New Dawn and Dream Poly. No effects: 20 voices without a hole, also on the flashed a2e7510. Tape and chorus on three tracks, 16 voices: about 50,000 holes on a2e7510, 11,600 with the copying, 6,600 with the fading too, never late. Then the holes stopped growing. Voices dropped: 10, by slow mixing and the card together |
| Smooth curves (#195), same build | Looked at in pictures over USB, 2027-01-01. The FX page with tape and chorus takes 49 ms a picture, 38 with the jagged curves, both loaded over USB. Not seen by the user. LFO, Envelope and Filter screens only in the simulator |
| Projects list not reread when Proj shows it (#191), same build | The list shows, 2027-01-01. **Not listened to**, so the click isn't confirmed gone |
| Full battery saved while off (#194), same build | **Not tried on a bento**, only in the tests and the emulator |
| Smooth tab icons, EQ knobs, send dots, track icons and wavetable curves, build loaded over USB (not committed) | Looked at in pictures over USB, 2027-01-01, before a last change to the EQ icon, which is only seen in the simulator. Pictures while knobs turn: Mixer EQ at most 43 ms (26 on the flashed build), wavetable with one table 40. Not seen by the user |
| The work for #194, #195, #191, #116 and the smoother icons and knobs, `bento1.bin` put on the card over USB (not committed), our `bento2.bin` unchanged | **Looks all good**, reported 2027-01-01 after it was put on the card to be flashed. What was tried isn't known, and a full battery charged while off (#194) in particular. The flash isn't compared with the build |
| Only the tiles that changed are painted (`ui/tiles.rs`), build loaded over USB (not committed) | **Works**, 2027-01-02, pictures over USB, not seen by the user. Screen core on Proj, Bento with nothing playing: 44% and 14 ms a picture on the flashed build, 18% and 6 ms with it. Mixer EQ, loaded builds: 24 ms a picture still, about 34 while knobs turn (43 before). Going through a page and then again to paint it was tried first, and made turning slower (59 ms) |
| The output stage a block at a time, starting and dropping voices out of the fast memory, builds loaded over USB | **Small gain**, 2027-01-02, nobody listened. Measured with temporary cycle counters, as a share of the processor: mixing with nothing playing 20.8% to 17.3%, with `Evening set` playing 60.2% to 59.9%. Of that song: voices about 20%, inserts 10% (delay 5.7, reverb 2.9), each track's meter and mixing 6% (before it was merged into one pass), sends 2%, the link to the second chip 2%. Saving it (78 KB) took 93 ms and opening it 2.6 s, on the 128 GB card |
| The delay insert finding where to read once for both sides, build loaded over USB | **Faster**, 2027-01-02, nobody listened. The two delays of `Evening set` together: 5.7% of the processor to 4.1%. A test compares it with the old way of reading, to the bit |
| The sends as effects on FX, and the tape delay (TapeDelay2), builds loaded over USB | **Screens work**, 2027-01-02, pictures over USB. **Nobody has listened.** The main chip ran the sends, as the installed `bento2.bin` is older and its mark is no longer taken: the tape delay alone took 11.3% of the processor, Digital 5.9%. Not run on the second chip: that needs `bento1.bin` and `bento2.bin` flashed |
| The sends on the second chip with a fixed channel shift, as flashed until 2027-01-02 | **Fails sometimes**, reported 2027-01-02: reverb with nothing sent to it, and the delay only on the left. That is the way there landing on time, where it was one channel late on 2026-12-31. Since then the main chip marks a channel and the second chip reads from where the mark landed (`wire::arrived`). With that fix, `bento1.bin` and `bento2.bin` flashed the same day: **works**, "all good", reported by the user after being asked to check the reverb with nothing sent to it, the delay on both sides, and pads, buttons and lights. Tape tried too: "sounds good" |

The version stays 0.0.1 until the user says otherwise. Test builds 2 and 3 called
themselves 0.0.2 and 0.0.3.

Update this table when the user reports a result.

## Plan

1. The user reinstalls stock as recovery practice, then flashes hello_world, then
   goes back to stock. Done.
2. 0.0.1 in the disk mode slot: lock flash, be a USB serial port called
   "Shokado", say hello, send the full 2 MB flash to the PC on request (backup,
   and to study the bootloader). Done.
3. Load builds over USB into RAM, so we stop flashing for every test. Done.
4. Screen and the 128 MB memory: done. Touch, pads, knobs, buttons, sound: done. Next: SD card (reading, saving and opening
   done) and faster sample conversion.
5. Replace stock completely. Groovebox: 8 tracks, multisample, drum machine with
   step sequencer, 2 insert FX per track, master FX chain. Samples stream from the
   SD card (changed on 2026-12-24 by the user, to get it right from the start: without it the
   preset browser of `docs/shokado/ux.md` can't play a preset at once). The design follows the
   Deluge's: the start of every sample stays in memory, the rest is read while it plays.
   In this order: samples at their own rate (done), a test on the bento that reads many files
   at once (done), then streaming (done, works on the bento since 2026-12-26), dropping voices
   when mixing gets too slow as the Deluge does, and drawing the screens on the second core
   (both done, work on the bento since 2026-12-26).
   On 2026-12-23 the user chose to try the screens and the workflow on the PC first
   (`docs/shokado/prototype.md`), before more work on the device.

## Commands

Rust is in `~/.cargo`, not on the PATH: `export PATH=$HOME/.cargo/bin:$PATH`.

Setup in a new pod (the apt packages are gone after every restart):
`sudo apt-get update && sudo apt-get install -y gcc libc6-dev python3-venv exfatprogs`. Rust is
rustup with target `thumbv7em-none-eabihf` and component `llvm-tools`. Ghidra 12.2 is in
`~/tools`, with its own JDK 25 in `~/tools/jdk-25`.

- `tools/decompile.py`: decompile stock into `private/stock/decompiled/` and `private/stock/disasm/` (about 5 minutes)
- `tools/image.py build`: compile, make `private/builds/shokado-<version>/`: `bento1.bin` and
  `bento2.bin` for the SD card, and `memory.bin`. Needs none of stock's files, and has nothing of
  them. If they are there, it makes sure of that
- `tools/image.py verify`: only the checks
- `tools/image.py memory`: only make `memory.bin`, the same program built to run from
  memory (cargo feature `ram`)
- `tools/shokado.py screen`, then `color ff8000` and `light 50`: try the screen
- `tools/shokado.py picture [file]`: save what is on the bento's screen as a PNG, by default in
  `private/pictures/`. `press <button>` pushes one of the groovebox's buttons, `tap <x> <y>` its
  screen and `turn <knob> <steps>` a knob. The website's pictures were made with these
- `tools/shokado.py touch [seconds]`: paint with the fingers, and show where they are
- `tools/shokado.py controls [seconds]`: show the pads, knobs and buttons
- `tools/shokado.py sound [percent]`: pads 1 to 8 beep on one output each
- `tools/shokado.py card`: look at the SD card and test reading it
- `tools/shokado.py files [folder]`, `play <file> [percent] [original]`: the card
- `tools/shokado.py streams [folder]`: time the card with many files read in turns
- `tools/shokado.py get <card path> <file>`: copy a file of the card onto the PC, checked by
  its checksum. Needs a build that has it, so load one first. It closes the groovebox, as `card`,
  `play`, `sound`, `touch` and `controls` do, and the screen keeps its last picture
- `tools/port_presets.py private/stock/presets private/presets`: stock's kits and multisamples
  as Shokado presets (`docs/shokado/formats.md`). The XML comes from the card with `get`
- `tools/shokado.py put <file> <card path> [--replace]`: save a file of the PC on the card over
  USB, also `bento1.bin` and `bento2.bin` (the user's choice, 2026-12-26), and read it back to
  compare. Worked on the real
  card on 2026-12-26 (one 96 KB file in a folder that was there)
- `tools/shokado.py groove [percent]`: the groovebox, see `docs/shokado/groovebox.md`. `kit`,
  `keys`, `sampler`, `granular` and `wavetable` load a sound onto a track
- `cargo run --release -p shokado-sim`: the screens and controls in a window on the PC, with
  sound, see `docs/shokado/prototype.md`. `-- --shots <folder>` writes pictures of all pages. Needs
  `libasound2-dev libx11-dev libxkbcommon-dev`. `tools/check.sh` doesn't lint it: run
  `cargo clippy -p shokado-sim`
- `cargo run --release --example demo -- <folder>`: the engine on the PC, into WAV files
- `tools/shokado.py memory`: test all 128 MB on the bento
- `tools/shokado.py load [file]`: send a build over USB and start it, until the next
  restart. Default is `memory.bin`
- `cargo test`: tests of everything in `proto/` (needs `exfatprogs` for the card images)
- `.venv/bin/python tests/controller.py`: run our `bento2.bin` in an emulator, and stock's next to
  it: the same readings, buttons and messages must give the same. `--alone` leaves stock out
- `.venv/bin/python tests/emulate.py`: run the finished image in an emulator
  (setup: `python3 -m venv .venv && .venv/bin/pip install unicorn`)
- `python3 tests/pc_tool.py`: test the PC tool
- `tools/shokado.py hello | info | dump | reboot | devmode`: talk to a real Shokado
- `tools/patch_controller.py`: make `private/builds/controller-dump/bento2.bin`, stock's plus
  `tools/controller_patch.rs`. `.venv/bin/python tests/controller_patch.py` runs it in an
  emulator, `tools/check.sh` doesn't
- `tools/shokado.py charger`: the battery charger's registers, only read
- `tools/shokado.py m4 [start]`: what the main chip's second core does, or start our program on it
- `tools/shokado.py second`: read the second chip's flash into `private/dumps/`, needs that
  `bento2.bin` installed

Run all of them before giving the user an image: `tools/check.sh --all`.

## Checks

The code must pass `tools/check.sh`: formatting, clippy (both builds of the firmware,
and the second chip's), ruff, `cargo test`, the PC tool test, the image build and the second chip in the
emulator. `--all` adds the comparison with stock's second chip and the main emulator. Two
things run it: the git pre-commit hook (`tools/githooks`) and a Claude Code Stop hook
(`.claude/settings.json`, `tools/claude_stop_hook.py`).

On GitHub, `.github/workflows/firmware.yml` runs `tools/check.sh` only
for a new release (the user, 2026-12-28) or when started by hand, and adds `bento1.bin`, `bento2.bin` and
`memory.bin` (as `shokado-usb.bin`) to the release. It has no stock files, so it can't compare with stock or
run the main emulator: run `--all` before a release. Its Rust, ruff and unicorn versions are written there.

Warnings are errors. No one-letter names, no too-long functions (`Cargo.toml`,
`ruff.toml`). Never skip, weaken or edit a check, a rule or a hook without asking the
user: no `--no-verify`, and no new `#[allow]` or `noqa` to get past one. The linters can't
tell whether a name is a good one, so that is still to be taken care of.

Once per clone: `git config core.hooksPath tools/githooks`,
`rustup component add clippy rustfmt`, `.venv/bin/pip install ruff`.

## Layout

- `controller/`: our `bento2.bin`, for the second chip. One loop, and one interrupt, a timer's for the
  lights. `echo.rs` runs the reverb and delay for the main chip (#79). `start.rs` locks its
  flash, `protection.rs` shuts off the flash and QSPI controllers, `scan.rs` reads pads, knobs and
  buttons, `lights.rs` and `link.rs` do the rest. The sums are in `proto/src/second_chip.rs`, the
  messages in `proto/src/controls.rs`. `tests/second_chip.py` is its emulator.
- `firmware/`: runs on the bento. `start.rs` has the first instructions.
- `firmware/src/app.rs`: what the program does between USB messages: screen, touch, sound,
  controls and the groovebox. `main.rs` handles USB and the PC's commands.
- `firmware/src/usb_host.rs`: the second USB port, for a controller. What is said to it is in
  `proto/src/usb_host.rs`. Its 48 MHz come from the screen's PLL, so the pixel clock is
  0.07% below stock's (the user's OK, 2026-12-30).
- `firmware/src/screen.rs`: the screen. `tests/stock_screen.py` records what stock's own
  code does, and `emulate.py` compares ours with it write by write.
- `firmware/src/sdram.rs`: the 128 MB memory at C0000000, with its test. Set up like stock,
  also compared by `emulate.py`. The picture is at its start.
- `firmware/src/touch.rs`: the touch chip. Only ever writes 0 to its status, never its
  settings. The emulator fails if anything else is written or another address is used.
- `firmware/src/i2c.rs`: messages to the touch chip, the audio chip and the charger.
- `firmware/src/charger.rs`: the only thing that talks to the charger. What it may send is in
  `proto/src/charger.rs`, and the emulator has its own copy of the list.
- `firmware/src/handover.rs`: undoes what the bootloader left running.
- `firmware/src/status.rs`: the ready screen with the battery. Opening the groovebox from there or at
  power on is in `app.rs` (`run_autostart`, `open_if_asked`).
- `firmware/src/sound.rs`: the audio chip, and playing from memory. `proto/src/beeps.rs` makes
  the test beeps.
- microSD mode (#103): `proto/src/mass_storage.rs` is the drive, `firmware/src/usb_storage.rs`
  its USB side and `card_mode.rs`, a part of app.rs, the mode. The drive is always there and
  has no card in it outside of the mode.
- `firmware/src/card.rs`: the SD card. Reads, and writes one block at a time or many that
  follow each other, never block 0 (but see microSD mode).
  The emulator fails on any other command, and on writes outside the tests that expect them.
- The card's folders (#104): projects in `/Projects`, presets only in `/Presets`
  (`browse::holds`), our own files in `/Shokado`, samples anywhere else. `docs/shokado/ux.md`,
  The card.
- `firmware/src/groove.rs`: the groovebox on the device: loading samples, saving, opening, and
  working the screens of `proto/src/ui/`. When the M4 doesn't draw, `display.rs`
  draws them a strip at a time into a hidden picture, then swaps.
  `engines.rs`, a part of it, makes sampler, granular and wavetable tracks, and Random.
  `audition.rs`, another, is the preset browser's work on a track: a preset on trial, whose
  track's own sounds are kept aside, and "Save here". `idea.rs`, another, looks through the
  presets and loads them for a random idea.
- `firmware/src/recovery.rs`, a part of groove.rs: unsaved work is kept in
  `/Shokado/recovery.json` before turning off (#46), and offered back when the groovebox next
  starts. An empty file keeps nothing, as we can't delete files.
- `firmware/src/startup.rs`, a part of groove.rs: what the groovebox opens with (#74), the
  template (`/Shokado/template.json`) and the name of the last project in `system.json`.
  What is being opened is marked in D3 SRAM (`crash.rs`), so that it isn't tried again right
  after a restart it caused.
- `firmware/src/undo.rs`, a part of groove.rs: undo and redo. `proto/src/history.rs` keeps a
  copy of the project and records the bytes that each gesture changed, so an edit doesn't have
  to say what it does. What must not be undone is named there (the mixer), and
  `proto/src/ui/history.rs` says when a gesture is going on. The copy and the steps take
  4.5 MB from the end of the samples' memory.
- `firmware/src/stream.rs`: long samples: loading their start, and reading the rest while it
  plays. `proto/src/stream.rs` decides what to read. `firmware/src/streams.rs` is the card test.
- `firmware/src/cache.rs`: the data cache, only for the samples, the rings, the project and the
  bank. What the card writes by itself must never be cached. `timing.rs` measures the parts of
  the main loop.
- `firmware/src/fast_stack.rs`: the sound is mixed on a stack in DTCM, where the engine is too
  (#78). The card can't reach that memory, so nothing that uses the card may run on it. In DTCM,
  from 20000000: the strip being drawn (A000 long), the mixing stack from 2000E000,
  the screens' state from 20010000, the engine from 2001A000 to the end.
- `firmware/src/temperature.rs`: the chip's own temperature, `proto/src/temperature.rs` the sums.
- `firmware/src/crash.rs`: why the last restart happened (#62), kept in D3 SRAM (38000000),
  which nothing else of ours uses. `proto/src/crash.rs` has the words. A panic leaves the
  build's checksum and code addresses from the stack, not the source line, which would cost
  28 KB of every build: `llvm-addr2line -e <the build's ELF>` says what they are. `restart`
  and `fault` in start.rs write to it too.
- `firmware/src/files.rs`: listing folders and playing a WAV. `proto/src/exfat.rs` and
  `wav.rs` do the reading, `tests/exfat_image.py` makes the test card.
- `firmware/src/controls.rs`: the link to the second chip, always running because of the way
  out. Sends the message for the lights, and for `peek` the question that only the patched
  `bento2.bin` answers. The messages themselves are in `proto/src/controls.rs`.
- `firmware/src/sleeper.rs`: what the chip starts the M4 with, in flash at 08100000: it sleeps until
  the M7 gives it an address. The bootloader takes the firmware as missing without it.
- `firmware/src/second_core.rs`: our program on the M4 (#40), started through sleeper.rs. Under a base
  from before that, with stock's M4 code in flash, it changes the address that code goes back to.
  `tests/second_core.py` runs either in the emulator up to there.
- `firmware/src/blitter.rs`: fills boxes and blends letters with the chip's blitter, for the M4.
  It ignores the memory protection, so it checks every box itself, and the emulator does too.
- `firmware/src/second_screen.rs`: `groove` starts the M4 if it can, and then the groovebox's
  screens are drawn by it from a copy in its own memory, and the M7 only shows them. If it can't,
  or the M4 stops answering, the M7 draws.
- `firmware/src/load.rs`: loading a build over USB, with the memory map. `put.rs` takes a file
  for the card the same way.
- `proto/src/fill.rs`: what a track or the mix does during a fill (#189). `exfat/index.rs`: the
  folders a load has read (#188). `ui/navigate.rs`: two fingers on Seq (#192).
  `ui/pages/effect_pictures.rs`: the pictures of the inserts (#193).
- `proto/`: serial protocol, shared logic that is testable on the PC. `engine.rs` (voices and
  sequencer), `effects.rs` (the inserts), `sends.rs` and `reverb.rs` (the two sends; their and the delays'
  memory is at the end of the big memory), `project.rs` and `project_file.rs` (the song and its JSON file, `docs/shokado/formats.md`), `sample.rs`
  (conversion to 48 kHz), `kit.rs`,
  `limiter.rs` (turns a too loud mix down), `chords.rs` (chords and the arpeggiator, `engine/play.rs` puts them between keys and voices),
  `instrument.rs` (what `Track.own` holds, per kind of track), `granular.rs`, `wavetable.rs`,
  `slices.rs` (cutting a sample), `tables.rs` (the card's wavetables, for Random),
  `fault.rs` (the Fault knob, #97), `idea.rs` (the random idea, #88), `sort.rs` (instead of
  the library's sort, which costs several KB for every kind of list),
  `preset.rs` (preset files, `docs/shokado/formats.md`) with `json.rs`, `browse.rs` (the
  preset browser's folders),
  `exfat/write.rs` (saving), `system.rs` (the bento's own settings, `system.json`).
- `proto/src/ui/`: the screens of `docs/shokado/ux.md` (design A since 2026-12-24) and what every
  control does, drawn into a 1280x480 picture. The firmware's groovebox shows them.
  `ui/bento.rs` turns the second chip's messages into pads, buttons and
  knobs. `tools/font.py` makes its fonts (Barlow Semi Condensed, see `ui/fonts/OFL.txt`).
  `ui/pages/shape.rs` draws Envelope and Filter, `ui/pages/engines.rs` the sampler, granular and
  wavetable. `ui/roll.rs` is the piano roll's touch and knobs, `ui/pages/seq.rs` draws it.
  `ui/bar.rs` is the bottom bar; `tools/icons.py` makes its tabs' icons, as a font.
- `sim/`: runs those screens on a PC.
- `site/`: the website, plain HTML: the front page, the manual and how to install. `.github/workflows/site.yml` puts it on GitHub Pages. It says
  what works, so change it when that changes, and only use pictures from the real bento.
- `docs/shokado/canvas/`: the drawn screens of design A, the same files as the user's claude.ai
  canvas "Shokado design A". A change to the design goes into `ux.md`, the canvas, this folder
  and the prototype.
- `docs/bento/`: what we know about the bento, for other people too. No 1010music code, data,
  function names or log messages in there, only facts in our own words. Add new findings.
- `private/` (ignored): everything with 1010music's material. Never commit anything from it.
  - `stock/`: stock 1.7.7. `bento1.bin` and `bento2.bin` must never change. `decompiled/` has
    Ghidra C, `disasm/` assembly and function CSVs, both made by `tools/decompile.py`: app,
    diskmode, m4 and bento2.
  - `hello_world/`: `1_test` is stock with only the startup text changed from "by 1010music" to
    "hello world". `2_restore_stock` has the originals.
  - `builds/`: built images. `dumps/`: what was read from the bento.
  - `DelugeFirmware/`: a clone of the Deluge Community Firmware, to look things up in (see
    License, and From modders' notes).

## Known from the binaries

- Main chip STM32H747: M7 480 MHz and M4 240 MHz, 2 MB flash. `bento1.bin` loads at
  0x08040000: M7 app there, disk mode at 0x080E0000 (128 KB slot, file offset
  0xA0000), M4 app/UI at 0x08100000.
- The bootloader is at 0x08000000-0x0803FFFF and is in neither file. Hold power to
  enter it, REC installs from the SD card.
- Second chip STM32H750 runs `bento2.bin` from QSPI at 0x90000000. It reads
  buttons, knobs and pads and drives the LEDs.
- The second chip's own bootloader, "BENTOCONTROLLER 1.0.4", read from
  `private/dumps/second-20261223-153459.bin`: 40 KB in its internal flash. For 250 ms after reset it
  looks at PC10, PC12 and PB4. All high at once: it stays, whatever `bento2.bin` is. Otherwise it
  starts `bento2.bin`, unless the first 32 bytes are all FF, then it stays too. It scans the
  buttons with its own code. For REC it takes the whole file into memory, checks size (up to
  0x7B6FE) and CRC, and only then erases the QSPI chip, writes and compares. It has no code to
  unlock its internal flash. No read or write protection is set.
- What that means, from reading the code, not from a test with a broken `bento2.bin`: a bad
  `bento2.bin` can't take REC away, as long as it keeps to the safety rules above.
- How the main chip uses it:
  PA4, PD7, PG9 and PG11 high while it leaves reset keeps it there (the main bootloader does
  this), low starts `bento2.bin` (stock's M7 app). It sends version 1 where `bento2.bin` 1.0.15
  sends 15 (bytes 4-5), shown as "cont-N" on the bootloader screen. REC and flashing
  `bento2.bin` go through it. The power button is PI8, read by the main chip.
- Stock M7 `main()` starts disk mode when the low byte of RTC backup register 0 is
  4. It resets that to 1, sets VTOR to 0x080E0000 and calls the reset vector. It
  doesn't set the stack pointer. This is before stock locks the flash.
- Stock locks flash until reset by setting the lock bits in FLASH CR1, CR2 and
  OPTCR, then writing a wrong key (0) to KEYR1, KEYR2 and OPTKEYR with the bus
  fault masked.
- Before the jump, stock's startup puts the chip back on its internal 64 MHz
  oscillator, sets SLEEPDEEP, and waits for the M4 to be asleep. The M4 stays asleep.
- Crystal: 6.144 MHz (from the PLL settings; the notes agree).
- USB: USB1_OTG_HS at 0x40040000, external USB chip on ULPI. CK PA5, DIR PI11,
  STP PC0, NXT PH4, D0-D7 PA3 PB0 PB1 PB10 PB11 PB12 PB13 PB5, all AF10. The USB chip supplies the 60 MHz clock.
- Power pins, all driven high by stock except PD4: PJ4, PG3, PJ8 are switched off
  in stock's sleep mode. PD4 is driven low, and high just before a restart. The
  charger is on I2C at 0x6B.
- Stock's M7 app resets the USB core with only PJ4 of those three high, and that
  reset needs the USB chip's clock. The M4, which switches on PG3 and PJ8, is only
  woken after that. So the clock needs PJ4 at most. That says nothing about the
  connection to the PC: it may still need PG3 or PJ8.
- Stock's disk mode, before USB: PD4 low, core voltage, PLL, then PJ4, PG3, PJ8 high
  in that order, 20 ms apart, then the USB pins, then USB33DEN in PWR_CR3.
- Memory: 59 pins on ports D to I, none of them power, USB or screen. 32 bits wide, clock
  96 MHz from PLL1's Q output.
- Touch: address 0x5D on I2C4 (PB8 AF6, PD13 AF4), alone there in stock's code. The charger
  (0x6B) and the chip at 0x44 are on I2C1 (PB6, PB7).
- Link to the second chip: SPI1, we are in charge. PA4, PD7, PG9, PG11, all AF5. 72 bytes both
  ways at once. Stock clocks it from PLL2: 12.288 MHz / 16 = 0.77 MHz. We use PLL1 / 256.
  Its checksum is a CRC-32 with a signed shift, not the common one. Stock never notices a
  damaged message: it compares the checksum it calculated with itself.
- The second chip takes two kinds of message: lights (2) and reverb settings (7). It has new
  values every 2 ms, and starts over after 100 ms without a message. After that it only
  listens to the first message, then sends a few empty ones.
- Audio: a PCM3168A at 0x44 on I2C1, 8 outputs and 6 inputs. PI14 low then high resets it, and
  seems to reset the USB chip too, so never pull it low while USB runs. It gets its clocks and
  samples from SAI1 A (PE2, PE4, PE5, PB2, all AF6): 48 kHz, eight samples of 32 bits in one
  go, 12.288 MHz from PLL2's P output. SAI1 B (PE3) looks like the inputs. SAI2 (PD11, PG10)
  goes somewhere else, probably the second chip's reverb. Not used yet.
- SD card: SDMMC1, D0-D3 on PC8-PC11, clock PC12, command PD2, all AF12. PI12 is low when a
  card is in. Stock's disk mode reads at 24 MHz over four wires. Always 3.3 V, and stock never
  switches the card's power. The bootloader installs from the same card.
- PB15 seems to switch the 5 V of the USB port for MIDI gear. Not touched.
- PJ5 is the screen's reset, PJ1 is low meanwhile (probably the touch chip's address), PJ6 is
  the backlight (TIM8 channel 2). PD4 high holds the second chip in reset, it seems.

## Measured on the real bento

- 2026-12-22, test build 1: stock left USB at 19:28:42 and was back 122.4 s later. That is
  our 120 s "no PC" timer plus boot time. So our code got past the flash lock check,
  the watchdog and clock setup work, and the USB core reset finished without us
  touching PJ4, so the USB chip has a clock.
- From 1 s after the start, Linux logged "new low-speed USB device" and error -71,
  4 tries, then gave up. We should connect as full speed, then high speed.
- 2026-12-22, test build 2: stock left USB at 20:13:14 and was back 43.5 s later, so n = 0:
  no good answer from the USB chip in setup 1 or 3, and PJ4 read low at the start.
  This code can't tell "no clock" from "clock but garbled answers". Unlike test build 1,
  Linux logged nothing at all in between.
- 2026-12-22, test build 3: setup 1 worked straight away. So USB needs something test build 2 didn't
  have: PG3, PJ8, PD4 low, full speed or USB33DEN. We don't know which one. Best guess:
  the USB chip gets its power through PG3 or PJ8. PD4 was already an output and low.
  test build 2's chip check could also have been in the way.
- `info`: chip id 20036450, read protection byte aa (level 0, so no read protection),
  PWR_CR3 05000042, reset cause 01460000. PJ4, PG3, PJ8 read low in their reset state,
  PD4 was already output low.
- Full dump: 2 MB in 0.5 s, read twice, identical. `private/dumps/flash-20261222-202827.bin`
  has bootloader and calibration data. Its bento1 area is test build 3, not stock.
- The very first `hello`, 1 s after connecting, printed nothing. Later ones worked.
  Probably ModemManager on the PC, which opens every new serial port. The PC tool now
  takes the port for itself and asks again.
- 2026-12-22, test build 4: a 26 KB build is over in 0.01 s and answers about 4 s after the
  command. After 12 loads a new full dump showed bootloader and calibration unchanged and
  bento1 exactly as flashed. A build made to hang left USB after 4.4 s (watchdog) and
  stock was back after 6.0 s.
- 2026-12-22, screen: ST7703 controller, it answers with ID 38 21 1f. 600x1280 pixels, two
  DSI lanes, 16 bit colour. With disk mode's timing (36 pictures a second) DSI_ISR1 was 80
  after the start and the left edge, the panel's last row, showed the opposite of our
  colour. With the main app's timing (32 pictures a second, 17 rows before and 18 after the
  picture instead of 4 and 31) both are gone.
- The bento holds the panel sideways, 1280 wide and 480 high: x = 0 is the panel's row 1279.
  Stock's drawing and touch code count y from the bottom.
- Measured with a ruler picture: of the panel's 600 columns only 60 to 539 are visible, and
  all rows but the last one, so x = 0 never shows and x = 1 is the first. Our picture starts at column 60. Stock's main app uses 15 and disk mode 0,
  we don't know why.
- A full picture takes 4 ms to draw, 5 to 6 ms measured from the PC. One ruler build
  reported 29 ms, not explained.
- 2026-12-22, touch: the chip says "911", version 1060, size 480 x 1280, which is the visible
  part of the screen. Its first number runs down our picture, its second from right to left.
  Five careful taps on crosses were off by at most 13 pixels: x by -13 to 9, y always 7 to 11
  too low. Probably just the finger, so not corrected. A resting finger gives the same
  position every time. A fast finger moves up to 61 pixels between two reports.
- 2026-12-22, link to the second chip: at 12 MHz the bits blurred into each other. At 0.75 MHz
  it works. With nothing touched: no buttons, all pads 0, all knobs within 0.21 degrees of 0.
- 2026-12-22, controls, all reacted: pads and knobs are numbered from left to right, the top
  row first. The buttons are, from 0: Left Up Tracks Launch Song Mixer FX Proj Down Right
  Inst Seq Scene Rec Stop Play. Their lights have other numbers, measured by the user.
  Stock's disk mode has the same table, but counts the lights from the other end. Turning a
  knob to the right counts down. Pad taps peaked at 1200 to 42000 of 65535.
- 2026-12-22, sound: all eight outputs beep, reported by the user. Samples in order:
  headphones left and right, then left and right of Out 1, Out 2 and Out 3. That build pulled
  PI14 low, and USB was gone within half a second. The program kept running without USB, and
  didn't restart after 2 minutes either, because it never noticed. Since then we watch the
  frame number that the PC sends (`Frames` in usb.rs), only tested in the emulator. Without
  pulling PI14 low USB stays connected. 2 percent loudness is fine on headphones.
- The stack is only 16 KB, and test build 4 expects it where it is. Keep big things off it.
  The emulator tests fail if less than 4 KB stays untouched. Saving a project goes deepest,
  about 10 KB.
- The flash slot holds 128 KB, and the build is 118 KB since the sound engine (60 KB before
  it). It only matters for flashing. Builds loaded over USB can be 448 KB (`memory-ram.x`; since 2026-12-30 `tools/image.py` inlines less in these builds, not in the flashed one, which frees room and costs the sound about 4 points of its time, measured at an inline threshold of 75; since 2027-01-01 it is 25, not measured), and on
  2026-12-29 this one had only 9 KB to spare. Step 5 replaces
  all of stock and has far more room.
- Speed of the engine, counted in the emulator on 2026-12-23: about 640,000 instructions per
  fill for 16 transposed stereo notes. `groove` turns the instruction cache on, the data cache
  stays off. On the bento the same day the slowest fill was 2143 of 5333 us, none late, with
  drums recorded and piano pads played over them. If it gets late: data cache next, which
  needs care with the sound and card DMA.
- 2026-12-23: loading is slow for files that need converting to 48 kHz (80 s for 7 MB at
  44.1 kHz, against 2.4 s for 5.6 MB at 48 kHz). The conversion is the likely cause, not
  measured on its own.
- 2026-12-22, playing: filling 5.3 ms of sound takes at most 1.4 ms, never late, so the
  distortion is not that. 44.1 kHz is converted with straight lines, which is crude in the
  high end. Better conversion still to do. 1.3 MB loaded in 124 to 520 ms, the first time is slowest.
- 2026-12-22, SD card: the user's card is a 128 GB one ("SR128"), exFAT, partition from block
  2048. The user decided on 2026-12-22: exFAT only, no FAT32 for now.
- Normal stock shows up as USB 368e:000e "bento", which is a handy cable test.
- The menu item is Proj -> microSD Mode.

## From modders' notes, not verified by us

- Factory calibration at 0x081E0000. The second chip
  also runs the reverb.
- Panel 600x1280 over DSI. Touch on I2C4 at 0x5D. The link to the second chip is
  SPI with 72-byte frames.
- Main reference, chosen by the user: github.com/hunting-ghosts/bento-community-lab
  (GPL: use for facts, don't copy code). Its flashing steps are in
  `k16_work/bento_controls/DEVICE_TEST.md`.
- Also a reference, chosen by the user on 2026-12-23: the Deluge Community Firmware,
  github.com/SynthstromAudible/DelugeFirmware. Different hardware, but it has solved many of
  the problems of a groovebox on tight hardware. Its code may be used too, see License.
- Also: github.com/darkglove/bento-firmware-research (no license as far as we
  know, facts only). github.com/romanjeff/bento_enhanced was gone on 2026-12-22.
- github.com/mstaack/blackbox-rs (MIT/Apache): similar hardware, different pins.

## The base

Ours in place of stock's main app and disk mode (0x08040000, 768 KB; 640 KB until the user
allowed both on 2026-12-30). Since 2026-12-28 nothing of stock's is in
`bento1.bin` any more: the place of its disk mode is empty, and the second core starts with
`sleeper.rs`. The files are as long as stock's, so that REC does what it always did. Installed
since the same day. The base never wakes the second core: it goes to sleep at once after
every reset. Only the groovebox (or `m4 start`) wakes it.
microSD Mode is gone, so putting files on the card needs a reader on the PC.

The bootloader calls our reset vector with its clocks, caches and peripherals still on.
`handover.rs` and `clock::init` undo that. Then: charger settings, the screen with the
splash (or the ready screen, with the battery), USB. It stays on while a PC is connected. Without one it turns off after
10 minutes with nothing pressed or playing.

On and off works like a phone (the user, 2026-12-26). Turned off with USB power it stays dark
and charges. Plugged in while off, it shows a battery for 4 s and stays off. A short press of
the power button shows the battery again, holding it for 1 s starts it. The second chip is
held in reset while off, because it never turns its button lights quite off. With a PC it is
still on USB while off, and takes `load` (which turns it on), `charger` and `reboot`, but
refuses the rest. After flashing it may show the battery and stay off, then hold the button.

The flashed build opens the groovebox by itself at power on (the user, 2026-12-28), as loud as
`groove` without a number. `docs/shokado/ux.md`, Start, says when it stays on the ready screen
instead. A build loaded over USB never does: `groove` or Play starts it.

For work from the PC there is the USB dev mode (`tools/shokado.py devmode`, no button since #183):
the ready screen, with the second core asleep, over restarts too. A running build from before
doesn't know the command. `load` also works while the groovebox runs. The mark for it is in
D3 SRAM (`crash.rs`), so losing power ends it. The emulator's tests set it, unless they ask for
`autostart`.

`load`: the build arrives in a separate part of memory. It only starts if size, checksum
and vectors are right. A small copy routine outside both areas then moves it into place
and jumps to its reset vector, so it locks the flash first like any other build. Power
pins stay on in between. A loaded build can load the next one. `hello` says whether it
runs from flash or from memory, with the build's checksum. Any restart drops it.

A loaded build carries no fonts: they are a quarter of the program. It reads those of the
flashed build, which has them at 0x08040400 (`proto/src/ui/faces.rs`, `firmware/link.x`).
If they differ, or the flashed build is from before this, it shows no text and `hello` says
so: flash that build's `bento1.bin` once. That is needed again only when a font changes.

## The fast memory

A build loaded over USB also uses ITCM (64 KB at address 0), so that there is more room: the
sound and the code that reads the card run there (`firmware/fast-ram.x`), but not what writes
it, or reads project and preset files: it is full (it overflowed on 2026-12-29). The flashed build never does, so
a mistake there can't keep it from starting. Works on the bento since 2026-12-28.

- `memory.bin` ends in the code for ITCM, the two lengths and `SHOKFAST`. `load.rs` copies it.
  A build from before this can't: the PC tool refuses, and a build whose code wasn't copied
  restarts. Its receiver must be loaded or flashed first.
- The M4 can't reach ITCM. `tools/image.py` follows everything the M4 runs and fails if any of
  it is there. It follows calls and addresses, not tables of functions: the emulator, where
  the M4 has nothing at address 0, is the other guard.
- Nothing writes it once a build runs (memory protection, in every build).

## The second core

The M4 draws the groovebox's screens, the M7 does the sound and everything else (#40). See
`docs/bento/main-chip.md` for how it is woken, `sleeper.rs` and `second_core.rs`.

- It is only touched if it sleeps exactly where we expect it, or already runs our program. Otherwise the M7 draws, and says why. Any restart puts it back to sleep.
- A loaded build may find the program of the build before it still running. So change
  `ALIVE_MARK` with every change to that program. It then says to restart first.
- It sleeps between jobs. Whatever the M7 writes for it must be followed by an event
  (`second_core::signal`), or it sleeps on. The emulator fails without one.
- It runs one function at a time (`second_core::run`), with code of the running build. That
  code must use no statics, only memory that both cores see. Before another build is loaded it
  must be done (`second_core::rest`).
- The project and the sample table it reads where they are, in the big memory, so anything that
  changes many of them at once calls `rest_screen` first. The screens' own state and the engine
  are copied into D2 SRAM (`second_screen.rs`), which it can reach. It can't reach DTCM.
  Whatever `Ui::draw` changes must come back in `Ui::take_drawn`, or it is lost. Whatever the
  screens read that isn't in `Studio` has to be copied too.
- Its own memory protection keeps it from writing flash, and from the flash and power
  controllers, the RTC with its backup registers and the charger's wires. Not tried against a
  forbidden access.
- The blitter (DMA2D) ignores all memory protection. `blitter.rs` checks that every box is on
  the screen, and the emulator fails on a write outside the hidden picture. Keep both.
- It paints only the 80x80 tiles that changed since that picture was painted (`ui/tiles.rs`). So
  whatever else draws into a picture must go through `SecondScreen::rest` first, or old tiles stay.
- The canvas draws in two ways, into pixels (PC, M7) and through a `Painter` (the blitter). A
  new way of drawing needs both, and `a_painter_makes_the_same_picture` must cover it.
- Whatever it uses of the big memory must be in `tests/second_core.py` too.
- Measured on the bento with `Test.shk`, when the project was still copied: 21 ms a picture,
  32 a second, all the panel shows.
