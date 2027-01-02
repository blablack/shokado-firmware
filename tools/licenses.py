#!/usr/bin/env python3
"""Collect the licences of everything that ends up in the firmware, for THIRD-PARTY-LICENSES.txt.

  tools/licenses.py           write the file
  tools/licenses.py --check   only see whether it is up to date

A library brings its licence along. What doesn't is in tools/licenses/, from each project's own
repository: two libraries, and the parts of Rust 1.100.1 that programs without its standard
library use. The simulator isn't handed out as a program, so its libraries aren't in here.
"""

import json
import re
import subprocess
import sys

import image

OUT = image.ROOT / "THIRD-PARTY-LICENSES.txt"
KEPT = image.ROOT / "tools/licenses"
PROGRAMS = ["shokado", "shokado-controller"]
NAMES = ["LICENSE-MIT", "LICENSE.txt", "LICENSE"]
RUST = {
    "rust-core": "Rust's core library (MIT OR Apache-2.0)",
    "rust-unicode": "Unicode data in Rust's core library (Unicode-3.0)",
    "rust-compiler-builtins": "Rust's compiler-builtins (MIT AND Apache-2.0 WITH LLVM-exception)",
}
INTRO = """\
Shokado, a firmware for the 1010music bento
Copyright (C) 2026 Aurélien Leblond
GPL-3.0-or-later, see LICENSE. Source: https://github.com/blablack/shokado-firmware

bento1.bin, bento2.bin and shokado-usb.bin also have parts of the works below, under these terms.
Where a work gives a choice of licences, it is used under the MIT license.
Made by tools/licenses.py.
"""


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=image.ROOT, check=True, capture_output=True, text=True).stdout


def libraries():
    """Name, version, licence and folder of each library that is linked into a program."""
    linked = set()
    for program in PROGRAMS:
        tree = cargo("tree", "--locked", "-p", program, "--target", image.TARGET, "-e", "normal,no-proc-macro",
                     "--prefix", "none", "--format", "{p}")
        linked |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    known = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    found = [one for one in known if (one["name"], "v" + one["version"]) in linked and one["source"]]
    if len(found) < 10:
        sys.exit("cargo named hardly any libraries, stopping")
    return sorted(found, key=lambda one: (one["name"], one["version"]))


def library_text(library):
    name, license_name = library["name"], library["license"] or "no licence"
    if "MIT" not in re.split(r"[ /()]+", license_name) or " AND " in license_name:
        sys.exit(f"{name} is under {license_name}: see whether we may use it, and what it asks for")
    folder = image.Path(library["manifest_path"]).parent
    for path in [folder / file for file in NAMES] + [KEPT / f"{name}.txt"]:
        if path.exists():
            return path.read_text()
    sys.exit(f"{name} brings no licence. Get it from {library['repository']} and put it in tools/licenses/{name}.txt")


def notice(file, end):
    """The notice at the top of one of our files with ported code, from its copyright to `end`."""
    lines = (image.ROOT / file).read_text().splitlines()
    first = next(n for n, line in enumerate(lines) if line.startswith("//! Copyright"))
    last = next(n for n, line in enumerate(lines) if line == f"//! {end}")
    return "\n".join(line[4:] for line in lines[first : last + 1])


def collected():
    clouds = notice("proto/src/granular.rs", "THE SOFTWARE.")
    clipper = notice("proto/src/clipper.rs", "SOFTWARE.")
    works = [("The grains of Mutable Instruments Clouds (MIT)", clouds)]
    works += [("The resonator of Mutable Instruments Rings (MIT)", notice("proto/src/rings.rs", "THE SOFTWARE."))]
    works += [("The clipper of Airwindows ClipOnly3 (MIT)", clipper)]
    works += [("The EQ of Airwindows SmoothEQ3 (MIT)", notice("proto/src/eq.rs", "SOFTWARE."))]
    works += [("The filters of Airwindows ZLowpass2, ZHighpass2 and ZBandpass2 (MIT)", notice("proto/src/sampler_filter.rs", "SOFTWARE."))]
    works += [("The tape of Airwindows TapeHack2 and Flutter2 (MIT)", notice("proto/src/tape.rs", "SOFTWARE."))]
    works += [("The tape delay of Airwindows TapeDelay2 (MIT)", notice("proto/src/tape_delay.rs", "SOFTWARE."))]
    works += [("The drum effect's Point and OrbitKick of Airwindows (MIT)", notice("proto/src/drum.rs", "SOFTWARE."))]
    works += [("The font Barlow Semi Condensed (OFL-1.1)", (image.ROOT / "proto/src/ui/fonts/OFL.txt").read_text())]
    works += [(f"{one['name']} {one['version']} ({one['license']})", library_text(one)) for one in libraries()]
    works += [(title, (KEPT / f"{file}.txt").read_text()) for file, title in RUST.items()]
    line = "=" * 80
    contents = "\n".join(f"- {title}" for title, _ in works)
    parts = [f"{line}\n{title}\n{line}\n\n{text.strip()}\n" for title, text in works]
    return "\n".join([INTRO, contents + "\n", *parts]), len(works)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(__doc__)
    text, count = collected()
    if not sys.argv[1:]:
        OUT.write_text(text)
    elif not OUT.exists() or OUT.read_text() != text:
        sys.exit(f"{OUT.name} is out of date, run tools/licenses.py")
    print(f"{OUT.name}: {count} works")


if __name__ == "__main__":
    main()
