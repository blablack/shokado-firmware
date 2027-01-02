# File formats

JSON files: a preset for each type of instrument, and a project. Version 1, drafted on
2026-12-27, with the sampler, granular and wavetable since 2026-12-28. Shokado reads the presets, from the screens' preset browser and with `kit`
and `keys`, and writes them with "Save here". Projects are in JSON since 2026-12-29 (#33), not
tried on a bento yet.

## All three

- UTF-8. The first two fields are `"shokado"`, which says what the file is, and `"version"`.
- A field that is left out has its usual value. A field we don't know is skipped, so later
  versions can add some. A version higher than the reader knows is refused.
- A `"sample"` is a WAV on the card. Without a `/` in front it is relative to the file's folder,
  so a folder can be moved or copied as it is. Capitals don't matter.
- A preset is named by its file name. Any `.json` file in `/Presets`, or in a folder in it, with
  `"shokado"` of `"drumkit"`, `"multisample"`, `"sampler"`, `"granular"` or `"wavetable"` is one (a project's tracks can also be `"rings"`, below). Elsewhere on the card it isn't read (#104).

## Sound settings

Used by a pad, and by a multisample as a whole.

| Field | What it is | Usual |
|---|---|---|
| `gain_db` | louder or quieter. -96 or less is silent | 0 |
| `pan` | -100 left to 100 right | 0 |
| `tune_cents` | pitch | 0 |
| `choke` | sounds of the same number cut each other off, 0 is none | 0 |
| `voices` | notes at once, 0 is as many as there are. 1 makes a multisample mono | 0 |
| `velocity` | percent of how much the force of a hit changes the loudness | 100 |
| `envelope` | `attack_ms`, `decay_ms`, `sustain` (percent), `release_ms` | 0, 0, 100, 10 |
| `filter` | `type` (`lowpass`, `highpass`, `bandpass`), `cutoff_hz`, `resonance` (0 to 100) | none |
| `drive` | 0 to 100. Skipped, Shokado has no drive yet | 0 |
| `loop_fade` | 0 to 100: percent of the loop whose end is crossfaded into what leads up to its start. At least 2 ms, or an eighth of a shorter loop, is always blended | 0 |

A part of a file, for pads and zones: `start` and `end` in sample frames (the whole file if
left out), and `loop` as `[first frame, frame behind the last]`.

## Drum kit

Up to 16 pads. `pad` is 1 to 16: 1 to 8 is the top row, 9 to 16 the bottom row. A pad that is
left out is silent. Each has a `sample`, its part of the file, the sound settings and `mode`:
`oneshot` (usual, plays to the end), `gate` (while held) or `loop` (round the loop while held).
A pad that is named again has one more sound: they take turns, at random and never the same
twice in a row. So do the zones of a multisample that have the same `keys` and velocities.

```json
{
  "shokado": "drumkit",
  "version": 1,
  "pads": [
    {"pad": 9, "sample": "kick.wav"},
    {"pad": 13, "sample": "closed hat.wav", "choke": 1, "gain_db": -3},
    {"pad": 14, "sample": "open hat.wav", "choke": 1}
  ]
}
```

## Multisample

Any number of `zones` (the 16 of a drum kit are its pads, not a limit for this). `mode` (usual:
`gate`) and the sound settings are for the whole instrument. So are `voicing` (`poly`, `mono`
or `legato`, usual: `poly`, or `mono` with `"voices": 1`) and `glide_ms`, the time the pitch
takes from one held note to the next in mono and legato (0 to 2000, usual 0). Each zone has a
`sample`, its part of the file, and:

| Field | What it is | Usual |
|---|---|---|
| `root` | the MIDI note at which the sample plays as it is, 60 is middle C | 60 |
| `keys` | `[lowest, highest]` note it answers to | `[0, 127]` |
| `velocities` | `[softest, hardest]` hit it answers to, for layers | `[1, 127]` |

```json
{
  "shokado": "multisample",
  "version": 1,
  "mode": "loop",
  "voices": 8,
  "envelope": {"release_ms": 900},
  "zones": [
    {"sample": "C3 soft.wav", "root": 48, "keys": [0, 53], "velocities": [1, 80], "loop": [2000, 9000]},
    {"sample": "C3 hard.wav", "root": 48, "keys": [0, 53], "velocities": [81, 127], "loop": [2100, 9400]}
  ]
}
```

## Sampler, granular and wavetable

As a multisample, with the list under another name and `settings` for what only this type has.
A setting that is left out has its usual value.

| `shokado` | The list | What is in it |
|---|---|---|
| `sampler` | `slices` | up to 64, in the pads' order. The same `sample` in each, with its `start` and `end` |
| `granular` | `sounds` | one |
| `wavetable` | `oscillators` | two, A and B. The `sample` is a table of waves of 2048 frames each, or as long as its `clm ` chunk says |

| Type | `settings` | What it is | Usual |
|---|---|---|---|
| sampler | `at_hits` | 1: last cut at its hits, 0: evenly | 1 |
| | `count` | into how many slices, up to 64 | 16 |
| granular | `position` | where the grains come from, in thousandths of the sample | 250 |
| | `size`, `density`, `window`, `jitter`, `spread` | 0 to 100 | 50, 60, 70, 15, 50 |
| | `moves` | 1: the position moves through the sample | 0 |
| wavetable | `first`, `second` | where A and B are, in thousandths of their table | 0, 500 |
| | `move`, `speed` | how far and how fast they move, 0 to 100 | 50, 40 |
| | `once` | 1: they move once and stay, 0: back and forth | 0 |
| | `mix` | 0 is only A, 100 only B | 50 |
| | `spread` | how far apart A and B are, 0 to 100 | 40 |

```json
{
  "shokado": "granular",
  "version": 1,
  "settings": {"position": 330, "size": 60, "density": 70},
  "envelope": {"attack_ms": 40, "release_ms": 900},
  "sounds": [{"sample": "/Samples/Choir.wav", "root": 60}]
}
```

## Resonator

A resonator track (#173) has `"type": "rings"` in a project. There are no preset files for it
yet. Its `sound` has at most one slot, without a `sample`, for the envelope, the filter, the
gain, pan and pitch, and these `settings`:

| Name | Meaning | A new one |
|---|---|---|
| `model` | 0 plate, 1 sympathetic strings, 2 string | 0 |
| `structure`, `brightness`, `damping`, `position` | Rings' four knobs, in percent | 30, 50, 40, 30 |

## Project

In `/Projects`, ending in `.shk`. Projects saved before 2026-12-29 were in another format and
don't open any more (the user, 2026-12-27). The template (`/Shokado/template.json`) and the
unsaved work that is kept (`/Shokado/recovery.json`, which also has `kept_name`, the name it
was open under) are projects too.

A track holds its own copy of its sound, so changing a preset doesn't change old songs.
`preset` only says where it came from. Sample paths are full ones, as the sounds of a project
can come from anywhere. Tracks, patterns, scenes and slots count from 1, as on the screens.

`shokado` and `version` come first. In a track, `track` comes first and `type` before
`sound`, and everywhere else the field that says which thing it is (`slot`, `pattern`,
`scene`, `lane`, `source`) comes before the rest.

```json
{
  "shokado": "project",
  "version": 1,
  "tempo": 120.0,
  "swing": 50,
  "key": {"root": 0, "scale": 0},
  "tracks": [
    {
      "track": 1,
      "type": "drumkit",
      "gain_db": 0.000,
      "pan": 0,
      "mute": false,
      "priority": "normal",
      "output": "main",
      "sends": {"reverb": 0, "delay": 0},
      "preset": "/Presets/Mine.json",
      "sound": {
        "voicing": "poly",
        "glide_ms": 0,
        "pads": [{"slot": 9, "pad": 9, "sample": "/Kits/Mine/kick.wav"}]
      },
      "patterns": [{"pattern": 1, "steps": 16, "direction": 0, "notes": [[0, 24, 44, 100, 100]]}]
    }
  ],
  "scenes": [{"scene": 1, "patterns": [1, 1, 1, 1, 1, 1, 1, 1]}],
  "mixes": [],
  "song": [{"scene": 1, "repeats": 4}],
  "loop": [1, 0],
  "inserts": [],
  "returns": {"level": 70, "size": 60, "tone": 45, "echo": 60, "time": 7, "feedback": 35, "ping_pong": false}
}
```

**A track.** `type` is one of the presets' types. `solo` is there if it was soloed.
`fault` is how broken the machine is, 1 to 100, and isn't there at 0.
`priority` is `normal`, `high` or `low`, `output` is `main`, `out1`, `out2` or `out3`.
`play`, where chords or the arpeggiator are set: `chords`, `arp`, `hold`, `chord`,
`inversion`, `mode`, `rate`, `strum`, `octaves`, `gate`.

**Its sound** is what a preset of that type holds (`voicing`, `glide_ms`, `settings` and the
list under its name), with these differences:

- Every sound has all of its own settings, and `slot`, its place among the track's 256. A
  kit's also say which `pad`.
- `start`, `end` and `loop` count moments of the sample as Shokado plays it: the file's frames,
  but at 48 kHz for a file with a higher rate. So they are kept when a sample is missing.

**Modulation**, where there is any: `attack`, `decay`, `lfos` as `[shape, rate, restart]` for
each, and `amounts`, a `source` from 1 with `to`, one number for each of the 8 destinations.

**A pattern** has `steps`, `direction` (0 forwards, 1 backwards, 2 both ways), `notes`, and
where it has them `lanes` (`lane` 1 or 2, with `points`, one for each sixteenth;
files from before 2026-12-30 have 128 `values` over the pattern instead) `moves` (how notes were bent and pressed, each `[start, key, what, value]`: what is 0 for
bend in 256ths of a semitone, 1 pressure, 2 slide with 64 neither way), and `glitches` (`number`,
`repeats` (0 is "cut off"), `spacing`, `level`, `into`, `back`, `drop`). A note is `[start, length, key,
velocity, chance]`, start and length in ticks, 96 to a quarter note. Two more may follow: when
it plays (0 is by its chance), and the number of its glitch. A note's `key` is 36 for pad 1 up
to 51 for pad 16, and on up to 99 for a sampler's slice 64.

In a track's `modulation`, `pressure` and `slide` are what those of a controller change: 0 is
nothing, else the column of the matrix from 1.

**Names.** `track_names` and `scene_names` are the typed ones, empty where there is none. They
are left out when there are none at all.

**Scenes and song.** `mixes` has the mix that a scene remembers: `scene`, `saved`, `muted` (a
bit for each track), `keeps`, `when`, `with`, `over`, `fill`, and `volume` and `pan` for the 8
tracks. A scene that kept the effects has `reverb`, `delay`, `eq` and `inserts` too. `loop` is the first and the last part that the song repeats, a last of 0 being the
song's end.

**Effects.** `inserts` lists them: `track` (9 is the master) and `insert` with `slot` (1 or 2),
`effect` (its name, as on the screen), `on`, four `settings`, `ping_pong` and `sidechain`.
`returns` is what the two sends are set to. With `cloud` true the reverb is a Cloud, and
`shimmer` is its percent. With `delay_type` "Tape" the delay is the tape echo, and `flutter` and
`delay_tone` are its percent. Left out for the Digital delay.
Its `fill` is what each track, then the master, does during a fill, 9 numbers: 0 nothing,
1 kill, 2 kill lows, 3 gate, 4 stutter, 5 filter, 6 echo throw. Left out when all are 0.

Track and scene names aren't saved yet.

## Loading

In the groovebox, `kit`, `keys`, `sampler`, `granular` and `wavetable` take a preset file in place of a folder, for example
`keys 2 /Presets/Multisamples/E Piano.json`. The file says which kind of track it makes,
whatever the command. A sound whose sample can't be read is left out, and the others load.
The preset browser on the bento (Inst, Presets) finds these files too.

## What Shokado can't play yet

| In the format | Today |
|---|---|
| Any number of zones | 256 sounds a track, 1024 samples a project |
| `gain_db` above 6 | 6 dB is the most |
| `voices` above 1, `velocity`, `drive` | skipped |

## Stock's presets

`tools/port_presets.py` turns all of stock's presets into these. The new files go to
`/Presets/Drum kits`, `Multisamples`, `Granular`, `Wavetables`, `Slices` and `Loops`, named
after stock's folders. Presets of one's own in `/UserPatches` go to `My drum kits` and so on. The samples stay where they are, and the files name
them by their full paths. What is lost or guessed is in `docs/bento/presets.md`. The converted
files are made from 1010music's, so they stay on the card and in `private/`.
