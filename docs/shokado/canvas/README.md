# Design A, drawn

Every screen of the design in [../ux.md](../ux.md), at the bento's size with the knobs, buttons
and pads around it. All names and values are made up.

## Looking at them

Each `.dc.html` file is one screen. Open it in a browser. The fonts come from Google Fonts, so
without a network it looks a bit different. Some buttons and knobs link to other screens.

`canvas.json` is the layout of the claude.ai canvas these files make up. It isn't needed to
look at them.

## The screens

A name ending in `Knobs` is the same screen with the knob drawer open.

| Files | Screen |
|---|---|
| `Main` | how the design works, in short |
| `Splash`, `Ready` | start, and the ready screen of the USB dev mode |
| `Charging` | plugged in while off, and a short press of power while off |
| `Tracks`, `Launch` | choosing and playing tracks and patterns |
| `Scene*`, `Song*` | whole scenes, and putting them in order |
| `NotesDrums`, `NotesKeys` | Seq, for a drum kit and a multisample |
| `Drums`, `Multisample`, `Sampler`, `Granular`, `Wavetable`, `Resonator` | Inst, one per type of instrument |
| `Envelope`, `Filter`, `InstMenu`, `NewInstrument` | Inst's Envelope and Filter tabs, its menu, and the question for a new instrument |
| `Lfo` | Inst's LFO tab, with the lanes. The Mod tab isn't drawn yet |
| `Play*` | Inst's Play tab: chords, voices and glide, and the arpeggiator |
| `Presets*` | browsing, playing, saving and the menu |
| `Pads*`, `SystemMenu` | the pads' levels, and the menu that opens them |
| `Proj*`, `System*`, `Monitor`, `BentoMenu` | Proj's tabs: the song (`Proj`), the projects (`ProjLoad`), unsaved changes, setup (`System`) and the bento with its monitor |
| `Mix`, `Mix2`, `MixMaster*` | the tracks, what they send, and the levels of the sends and the master |
| `Fx*` | the effects of a track, of the two sends and of the whole mix, and the lists to pick one from |

## Where the code differs

The screens in `proto/src/ui/`, which both the bento and the [prototype](../prototype.md) show,
follow the canvas. Where the engine or the card can't give what it shows:

- `FxSends*`, `FxSendList` and `MixMaster*` aren't built yet: the sends are still set on the
  Mixer's Master tab, "Peaks" is the "Loud" switch there, and there is no tape delay.
- "Load sample" doesn't work yet (#55). A sampler or granular track is made from the chosen
  sound, in Inst's menu.
- Scene transitions make no sound.
- A multisample's blocks each say which notes they play. Velocity layers are only named in the
  title, not drawn as "soft" and "hard" blocks.
- Presets have no sizes.
- The bar shows the battery when it is almost empty, and the play position in red while
  recording, which the canvas doesn't draw.
