# Shokado

A from-scratch firmware in Rust for the 1010music bento. It is early: it takes the place of
stock's firmware on both chips and starts as a groovebox. Not affiliated with 1010music.

**No warranty, at your own risk.** Changed firmware can break your bento, and this one also controls
how its battery is charged. It has been tried on one bento only.

It is being discussed on [Discord](https://discord.gg/gM692Pj5xU).

## What is where

| Folder | |
|---|---|
| `firmware/` | runs on the bento |
| `proto/` | logic that also runs and is tested on a PC: engine, project files, screens |
| `controller/` | runs on the bento's second chip: pads, knobs, buttons and lights |
| `sim/` | the screens in a window on a PC |
| `tools/` | building, talking to the bento, checks |
| `tests/` | tests in Python, with an emulator |
| `site/` | the website |
| `docs/bento/` | what we found out about the bento itself, for anyone writing firmware for it |
| `docs/shokado/` | how Shokado works and is meant to work |
| `private/` | **never committed.** Contains 1010music's material and what was read from a bento |
| `target/` | temporary: the compiler's output. Safe to delete |

In `private/`:

| Folder | |
|---|---|
| `stock/` | 1010music's official `bento1.bin` and `bento2.bin`, and what was decompiled from them |
| `hello_world/` | the first test, a changed startup text, and a stock pair to go back with |
| `dumps/` | read from a bento: flash, bootloaders, calibration. Can't be downloaded again |
| `builds/` | what `tools/image.py build` makes: `bento1.bin` and `bento2.bin` for the SD card, and `memory.bin` to load over USB |

A fresh clone has no `private/`. Everything builds without it: none of 1010music's code or files is in
ours. The display panel's settings are the same numbers, because the panel needs them.
The tests that compare with stock are then left out.

## Working on it

`tools/check.sh` runs formatting, linters and tests. The commands, safety rules and findings are
in [CLAUDE.md](CLAUDE.md).

For each release GitHub runs the same checks and adds `bento1.bin` and `bento2.bin` for the SD card, and
`shokado-usb.bin` to load over USB, with the licences.

## License

Copyright (C) 2026 Aurélien Leblond. GPL-3.0-or-later, see [LICENSE](LICENSE). That covers our code
and notes, nothing of 1010music's. The works of others in the firmware, with their licences, are in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

Shokado has code ported from [Mutable Instruments Clouds and Rings](https://github.com/pichenettes/eurorack)
(MIT, Emilie Gillet) and [Airwindows](https://github.com/airwindows/airwindows) (MIT, Chris Johnson).
