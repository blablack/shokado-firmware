#!/usr/bin/env python3
"""Turn stock's presets into Shokado presets (docs/shokado/formats.md).

  tools/port_presets.py <stock folder> <output folder>

Reads <stock folder>/Patches/<kind>/*/patch.xml, and the same under UserPatches, and writes
<output folder>/Presets/<folder>/<preset>.json, for the same folder on the card: OneShots as
drum kits, SampInst as multisamples, Granular, Wavetable, Slicer as samplers and Loops as
kits of stretched loops. Those of UserPatches go to "My drum kits" and so on. The samples
stay where they were, and the presets name them by their full paths. What the numbers in stock's files mean is in docs/bento/presets.md.
"""

import itertools
import json
import re
import sys
import wave
import xml.etree.ElementTree as ET
from pathlib import Path

PADS = 16
# SAMPLE_PATH in proto/src/project.rs.
LONGEST_PATH = 208
# The name of a preset's list of sounds, by its kind.
LISTS = ("pads", "zones", "sounds", "oscillators", "slices")
# Stock's wave position goes up to this, ours up to 1000.
LAST_WAVE_POSITION = 255
# Stock's envelope knobs, 0 to 1000, are cubed and go up to this.
LONGEST_MS = 38_000
# What a field is when a preset leaves it out.
ENVELOPE = {"attack_ms": 0, "decay_ms": 0, "sustain": 100, "release_ms": 10}
SOUND = {
    "gain_db": 0,
    "pan": 0,
    "tune_cents": 0,
    "choke": 0,
    "voices": 0,
    "velocity": 100,
    "drive": 0,
    "loop_fade": 0,
}
# Stock's voice settings: one, or so many at once. 0 is no limit.
VOICES = (1, 2, 4, 6, 8, 0)


def milliseconds(knob):
    return round(LONGEST_MS * (knob / 1000) ** 3)


def filter_of(params):
    """Below 0 is a low-pass, above it a high-pass, and each is wide open next to 0."""
    knob = int(params.get("dualfilcutoff", 0))
    if knob == 0:
        return None
    steps = knob if knob > 0 else 1000 + knob
    kind = "highpass" if knob > 0 else "lowpass"
    return {
        "type": kind,
        "cutoff_hz": round(20 * 2 ** (steps / 100)),
        "resonance": round(int(params["res"]) / 10),
    }


def mode_of(params):
    # 0 plays to the end. The others play while held, which includes stock's "none".
    if params["samtrigtype"] == "0":
        return "oneshot"
    return "loop" if params["loopmodes"] == "1" else "gate"


def number(value):
    """Without ".0" on whole numbers."""
    return int(value) if value == int(value) else value


def sound(params):
    """The settings of a pad or an instrument, without those that are as usual."""
    values = {
        "gain_db": number(int(params["gaindb"]) / 1000),
        "pan": round(int(params["panpos"]) / 10),
        "tune_cents": round(int(params["pitch"]) / 10),
        "choke": int(params.get("chokegrp", 0)),
        "voices": VOICES[int(params.get("polymode", 0))],
        "velocity": round(int(params.get("velamount", 1000)) / 10),
        "drive": round(int(params.get("overdrive", 0)) / 10),
        "loop_fade": round(int(params.get("loopfadeamt", 0)) / 10),
    }
    out = {name: value for name, value in values.items() if value != SOUND[name]}
    envelope = {
        "attack_ms": milliseconds(int(params["envattack"])),
        "decay_ms": milliseconds(int(params["envdecay"])),
        "sustain": round(int(params["envsus"]) / 10),
        "release_ms": milliseconds(int(params["envrel"])),
    }
    if envelope != ENVELOPE:
        out["envelope"] = envelope
    if found := filter_of(params):
        out["filter"] = found
    return out


def part(params, loops):
    """Which part of which file."""
    start = int(params["samstart"])
    out = {
        "sample": params["filename"].replace("\\", "/"),
        "start": start,
        "end": start + int(params["samlen"]),
    }
    if loops:
        out["loop"] = [int(params["loopstart"]), int(params["loopend"])]
    return out


def cells(path):
    """Stock's list: each instrument, followed by the samples it plays."""
    found = []
    for cell in ET.fromstring(path.read_text(encoding="utf-8-sig")).iter("cell"):
        params = cell.find("params").attrib
        if cell.get("type") == "saminst":
            found.append((params, []))
        elif cell.get("type") == "samasst":
            found[-1][1].append(params)
    return found


def drumkit(path):
    pads = []
    for params, samples in cells(path):
        if not samples:
            continue
        if len(samples) != 1:
            raise ValueError(f"a pad with {len(samples)} samples")
        mode = mode_of(params)
        pad = {
            "pad": int(params["celldisppos"]) + 1,
            **part(samples[0], mode == "loop"),
        }
        if mode != "oneshot":
            pad["mode"] = mode
        pads.append(pad | sound(params))
    pads.sort(key=lambda pad: pad["pad"])
    numbers = [pad["pad"] for pad in pads]
    if len(set(numbers)) != len(numbers) or not all(1 <= n <= PADS for n in numbers):
        raise ValueError(f"pads {numbers}")
    return {"shokado": "drumkit", "version": 1, "pads": pads}


def zone(params, loops):
    keys = [int(params["keyrangebottom"]), int(params["keyrangetop"])]
    # Stock counts from 0 and up to 128, a note that sounds has 1 to 127.
    velocities = [
        max(1, int(params["velrangebottom"])),
        min(127, int(params["velrangetop"])),
    ]
    out = {**part(params, loops), "root": int(params["rootnote"]), "keys": keys}
    if velocities != [1, 127]:
        out["velocities"] = velocities
    return out


def multisample(path):
    ((params, samples),) = [found for found in cells(path) if found[1]]
    mode = mode_of(params)
    zones = [zone(sample, mode == "loop") for sample in samples]
    zones.sort(
        key=lambda one: (
            one["root"],
            one["keys"],
            one.get("velocities", [1, 127]),
            one["sample"],
        )
    )
    return {
        "shokado": "multisample",
        "version": 1,
        "mode": mode,
        **sound(params),
        "zones": zones,
    }


def all_cells(path):
    """Every cell of a preset, as its type and what it says."""
    root = ET.fromstring(path.read_text(encoding="utf-8-sig"))
    return [(cell.get("type"), cell) for cell in root.iter("cell")]


def of_type(path, kind):
    return [
        cell.find("params").attrib for found, cell in all_cells(path) if found == kind
    ]


def amp_envelope(path):
    """The first envelope of a preset, which is that of the loudness."""
    params = of_type(path, "env")[0]
    return {
        "attack_ms": milliseconds(int(params["envattack"])),
        "decay_ms": milliseconds(int(params["envdecay"])),
        "sustain": round(int(params["envsus"]) / 10),
        "release_ms": milliseconds(int(params["envrel"])),
    }


def file_name(params):
    return params["filename"].replace("\\", "/")


def granular(path):
    """Ours plays one sound, so the first of stock's grain oscillators."""
    params = of_type(path, "grainosc")[0]
    settings = {
        "position": min(1000, int(params["grainfreezepos"])),
        "size": round(int(params["grainsizeperc"]) / 10),
        "density": round(int(params["graindensity"]) / 10),
        "jitter": round(int(params["grainjitter"]) / 10),
        "spread": round(int(params["grainpanrnd"]) / 10),
        "moves": 0 if params["grainfreezemode"] == "1" else 1,
    }
    return {
        "shokado": "granular",
        "version": 1,
        "settings": settings,
        "envelope": amp_envelope(path),
        "sounds": [{"sample": file_name(params), "root": 60}],
    }


def wavetable(path):
    first, second = of_type(path, "wavetable")[:2]
    levels = [int(first["level"]), int(second["level"])]
    position = [
        round(int(one["wavepos"]) * 1000 / LAST_WAVE_POSITION)
        for one in (first, second)
    ]
    settings = {
        "first": position[0],
        "second": position[1],
        "mix": round(100 * levels[1] / max(1, sum(levels))),
    }
    return {
        "shokado": "wavetable",
        "version": 1,
        "settings": settings,
        "envelope": amp_envelope(path),
        "oscillators": [{"sample": file_name(one)} for one in (first, second)],
    }


def slicer(path):
    ((_, cell),) = [found for found in all_cells(path) if found[0] == "samasst"]
    params = cell.find("params").attrib
    starts = sorted(int(one.get("pos")) for one in cell.iter("slice"))
    ends = [*starts[1:], int(params["samlen"])]
    slices = [
        {"sample": file_name(params), "start": start, "end": end}
        for start, end in zip(starts, ends, strict=True)
    ]
    settings = {"at_hits": 0, "count": len(slices)}
    return {"shokado": "sampler", "version": 1, "settings": settings, "slices": slices}


def beats(path, frames):
    """How many beats a loop is long, from the tempo in its name. 0 lets Shokado guess."""
    tempo = re.search(r"(\d+)BPM", path.name)
    if not tempo:
        return 0
    with wave.open(str(path)) as sound_file:
        seconds = frames / sound_file.getframerate()
    found = round(seconds * int(tempo.group(1)) / 60)
    return found if found <= 255 else 0


def loops(path):
    """A kit whose pads are loops that follow the tempo."""
    pads = []
    for params, samples in looped(path):
        one = samples[0]
        pad = {
            "pad": int(params["celldisppos"]) + 1,
            **part(one, False),
            "mode": "stretch",
            **sound(params),
        }
        if count := beats(path.parent / file_name(one), int(one["samlen"])):
            pad["beats"] = count
        pads.append(pad)
    pads.sort(key=lambda pad: pad["pad"])
    return {"shokado": "drumkit", "version": 1, "pads": pads}


def looped(path):
    """Stock's loops, each followed by the sample it plays."""
    found = []
    for kind, cell in all_cells(path):
        params = cell.find("params").attrib
        if kind == "loopinst":
            found.append((params, []))
        elif kind == "samasst":
            found[-1][1].append(params)
    return [(params, samples) for params, samples in found if samples]


def listed_in(preset):
    return next(name for name in LISTS if name in preset)


def full_paths(preset, folder):
    """The preset with its samples named from the top of the card."""
    for one in preset[listed_in(preset)]:
        one["sample"] = f"{folder}/{one['sample']}"
        if len(one["sample"].encode()) > LONGEST_PATH:
            raise ValueError(f"{one['sample']} is too long")
    return preset


def text(preset):
    """JSON with one pad or zone to a line."""
    listed = listed_in(preset)
    head = [
        f"  {json.dumps(name)}: {json.dumps(value)},"
        for name, value in preset.items()
        if name != listed
    ]
    body = ",\n".join(
        f"    {json.dumps(one, ensure_ascii=False)}" for one in preset[listed]
    )
    return "\n".join(["{", *head, f'  "{listed}": [', body, "  ]", "}", ""])


KINDS = (
    ("OneShots", "Drum kits", drumkit),
    ("SampInst", "Multisamples", multisample),
    ("Granular", "Granular", granular),
    ("Wavetable", "Wavetables", wavetable),
    ("Slicer", "Slices", slicer),
    ("Loops", "Loops", loops),
)
# Stock's own, and those of a card's user.
TOPS = (("Patches", ""), ("UserPatches", "My "))


def port_one(path, convert, to, sample_folder):
    try:
        preset = full_paths(convert(path), sample_folder)
    except (ValueError, KeyError, IndexError) as why:
        sys.exit(f"{path}: {why!r}")
    to.parent.mkdir(parents=True, exist_ok=True)
    to.write_text(text(preset), encoding="utf-8")


def port(stock, out):
    done = {}
    for (top, whose), (group, kind, convert) in itertools.product(TOPS, KINDS):
        folder = f"{whose}{kind.lower()}" if whose else kind
        for path in sorted(stock.glob(f"{top}/{group}/*/patch.xml")):
            name = path.parent.name
            to = out / "Presets" / folder / f"{name}.json"
            port_one(path, convert, to, f"/{top}/{group}/{name}")
            done[folder] = done.get(folder, 0) + 1
    return done


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    print(port(Path(sys.argv[1]), Path(sys.argv[2])))
