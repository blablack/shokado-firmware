# Shokado: buttons and screens

A first version was proposed by Claude and accepted by the user on 2026-12-23. After trying it
on a PC, the user chose design A on 2026-12-24: "Eight columns", one of three proposed. This is
that design. Its screens run on the bento with the [groovebox](groovebox.md), loaded over USB,
though not every page has been looked at there. Not all that is described here is built:
[groovebox.md](groovebox.md) says what is missing.

| | |
|---|---|
| This page | what was decided, in words |
| [canvas/](canvas/README.md) | every screen drawn, with made up names and values |
| [prototype.md](prototype.md) | the screens running on a PC |

`ux/` and `tools/mockups.py` are the pictures of the first version.

## How the music is organised

- A project has 8 tracks. Each is an instrument or a drum kit.
- Each track has several patterns.
- A scene picks one pattern for each track.
- A song is a list of scenes in order.

## Principles

Agreed with the user on 2026-12-24.

A button says where you are, a menu says what you can do there.

| | Press the button again | Menu (three lines) |
|---|---|---|
| For | another view of the same page | actions: save, rename, load |
| Seen by | the tabs in the bottom bar | the three lines in the corner |
| Never holds | actions | views |

- Wherever a second press does something, the tabs are on screen.
- Menus are touch only, so nothing used often is only in a menu.

Knobs:

- Turning a knob shows what all eight do. It doesn't have to be visible beforehand, only easy to
  find out. Where it's a drawer, it has eight slots in knob order, unused ones left empty.
- If knobs act on what is in the screen's columns, knob n acts on column n. Knobs for global
  things, as on Tracks, are fine. A knob never sits over something it seems to change but doesn't.

## The same on every page

- The screen is 1280x480. The 8 knobs sit in a row above it, the buttons and the pads below.
- A button opens its page and its light goes bright. Pressing it again goes to the next tab.
- Holding a button shows its page until you let go.
- The bottom bar, see below.
- The pads are two rows of eight, column n belonging to track n.
- Up and Down choose the track, Left and Right move through steps, bars or lists, except where
  the table says otherwise (and on Seq, see [Notes](#notes)).
- Rec, Stop and Play work everywhere. Holding Stop and Play for 3 s restarts the bento.
- **Rec with Left undoes, Rec with Right redoes** (#61, decided on 2026-12-27). So Rec on its
  own acts when it is let go. See [Undo](#undo).

## The bottom bar

Decided on 2026-12-27 (#80), as it had become too crowded. Built, and part of a build tried on a bento on 2026-12-27, without a word on the bar itself.

From left to right:

- **The track**, in its colour: number and name. Only on pages about one track.
- **The pattern's** letter, on Tracks, Launch and Seq. Not on Inst.
- **The tabs**, as one row of connected parts. Only the chosen one shows its name, the others
  are icons, so that 10 tabs still fit. A green dot on a tab says something on it is on: the
  arpeggiator, on Play.
- **The play position**, red while recording.
- **The battery**, only at 15 % or less and not charging.
- **The menu**, in the right corner, where there is one.

Gone from it: the page's name (the lit button says it), the tempo, the project's name, the dot
for unsaved changes (Proj says whether the project is saved), the battery's percentage (Proj,
Bento has it) and the words about what is chosen.

## Knobs and the drawer

The knobs are endless and only report their angle, so nothing can happen on a touch without
turning. Turning one opens a drawer over the top of the screen with what all eight do, and it
closes again by itself. The first nudge only opens it, so that nothing changes by surprise.
Scene and Proj show their values on the screen itself and have no drawer.
Launch doesn't use the knobs.

On Seq, knobs 5 to 7 change the selected note (below).

## Start

A splash screen: the name, the version and eight small bars in the track colours. It is the first
thing the bento shows at power on. While the last project or the template loads it stays, and says
what it is loading. Without anything to load it goes after 2 s, or when anything is pressed. If
the ready screen is what it starts with, there is no splash.

Decided on 2026-12-28 (#56): the bento opens the groovebox at power on. It shows the ready screen
instead (`Ready` in the canvas) when any button but Stop and Play is held while it turns on, after
a crash, so that it can't crash again and again, and in the USB dev mode. With USB power it waits
2 s, so that a computer finds it first. A command from the computer in that time keeps the ready
screen too. Play opens the groovebox from there.

**USB dev mode**: the command `tools/shokado.py devmode` from a computer. It keeps unsaved work
like turning off does, and restarts into the ready screen, where a computer can load builds. It
lasts over restarts, until Play is pressed or the bento is turned off. It had a button on Proj,
System until 2026-12-31 (#183): the user wanted the mode kept and the button gone. The command is
Claude's choice, and the build that runs has to know it.

## On and off

Decided on 2026-12-26: like a phone. Holding power for 2 s turns it off, plugged in or not.
Plugged in, it charges while off. Plugging it in while off doesn't turn it on: a battery,
filled as far as it is charged, shows for 4 s on a black screen (`Charging` in the canvas),
then the screen goes dark, and so do the button lights. While it is off and plugged in, a
short press of power shows the battery again for 4 s. Holding power for 1 s turns it on.
Without a computer it turns itself off
after 10 minutes with nothing pressed or playing. Pads, buttons, knobs, the screen and notes
over MIDI all count as pressed, and as long as a sound rings, it stays on.

Holding power for 2 s turns it off, once it is let go. From then on the splash says "Powering
down", until the screen goes dark (#125, asked for on 2026-12-29). The same when it turns itself
off. For the USB dev mode it says "Restarting".

Unsaved work is kept (#46, decided on 2026-12-27; on the bento since 2026-12-28). Before
turning off, by the button or by itself, the bento saves it into a recovery file. The project
file isn't touched. If saving fails it stays on and says so. The next time the groovebox
starts it asks "Bring it back" or "Throw it away", and keeps the file until the brought back
work is saved or thrown away. Only turning off and the USB dev mode do this: Stop and Play, loading a build
and `screen` still drop unsaved work.

Asking the charger to disconnect the battery while still plugged in (#37, decided by the user on
2026-12-28, built on 2026-12-29, not tried on the bento): while off with USB power, the bento
asks for ship mode, which the charger carries out when USB power goes. So an almost empty
battery can't leave it on in the dark. Turning it on takes the request back, and so does every
start.

## The battery

#39, built on 2026-12-30, not tried on a bento. The percentage comes from the voltage until the
bento has learned what its battery holds. It learns that from a run from full down to nearly
empty (3.5 V while running, taken as 10 % left), by counting the current that goes out and in.
From then on the percentage is counted from the last time it was full: when the charger is
done, or at a start on battery with 4.04 V or more. The count and what was learned are kept in
`system.json`, saved with the volumes, and at once when something is learned. A full battery is
also saved as soon as it is seen, while off too, and once nothing sounds (#194). A battery saved
as full still counts as full if it reads up to 0.15 V less at the next start. A start with a
voltage that doesn't fit what was saved (charged or used without us) goes back to the voltage
until it is full again. Proj, Bento shows the current and what was learned next to "Battery".
The levels for full and empty, and the rules above, were Claude's choice.

## Screensaver and screen off

#158, built on 2026-12-30, not tried on a bento.

- With nothing touched for 2 minutes the screensaver shows, after 5 the screen goes dark. Both
  are set on Proj, Setup (Never, 1, 2, 5, 10 or 30 minutes) and kept in
  `system.json`.
- Only pads, buttons, knobs and the screen count, not a playing song or MIDI. Any of them brings
  the page back and also does its own job, a tap where the button was before included.
- The screensaver is eight boxes in the tracks' colours, one lighting up as its track plays.
  With nothing playing, one after another glows. The boxes and the glow are Claude's.
- The pad lights stay as they are.

## Pages

| Button | What it does | Tabs | Screen and touch | Knobs | Pads |
|---|---|---|---|---|---|
| Tracks | Choose tracks and play them | | 8 columns: an icon for the type, name, type or "Empty", meter, effects, preset. Touch one to choose it | 1 to 4: headphones and Out 1 to 3. 7: tempo. 8: playhead | Play the chosen track. Up and Down: octave. Left and Right: track |
| Inst | Edit the track's sound, one page per instrument type: drum kit, multisample, sampler, granular, wavetable | The type's own, Envelope, Filter, Play (not for a kit or a sampler), Mod, LFO, and Presets last | Waveform, key zones or kit slots | The tab's settings. Presets: 1 the folder, 2 what is in it | Play the sound |
| Seq | Edit the pattern | | A piano roll for every track, below. A drum kit's rows are its sounds | 1 and 2: scroll in time and pitch. 3 and 4: zoom time and pitch. 5 to 7: the selected note's velocity, length and chance. 8: grid | Play the track |
| Launch | Play patterns live, track by track | | Every pattern: tracks across, A to H down. Tap one. The current one is filled in the track's colour, or has an outline in it if it is empty | None | Patterns of the chosen track. Up, Down, Left and Right: track |
| Scene | Whole scenes: how they sound and come in | | 16 tiles laid out as the pads, and under them the chosen scene's settings. Save what is playing, in the menu | 1: when it comes in. 2: with what. 4 to 6: bring back mutes, levels, effects | Start a scene. Up, Down, Left and Right: choose |
| Song | Arrange scenes | | Timeline: add, move, repeat. A line under the parts that loop, if that isn't all of them | Position, repeats, loop from, loop to ("End" is the song's end, also when parts are added) | Add a scene to the end |
| Mixer | Balance the mix | Tracks, EQ, Sends, Master | The 8 tracks: their faders, or what they send. Or the levels of the two sends and the master | Tracks: one per track, volume or pan, whichever was tapped. EQ: one per track, high, mid or low. Sends: one per track, reverb, delay or fault, whichever row was tapped. Master: 1 reverb level, 4 delay level, 7 master | Mute and solo |
| FX | 2 inserts per track, the sends, master chain | Track, Sends, Master | Effect slots, or the reverb's and delay's cards, tap to choose | The effect's settings. Sends: 1 to 4 reverb (size, tone, Cloud's shimmer), 5 to 8 delay (time, feedback, Tape's flutter and tone) | Play the chosen track |
| Proj | Project and device | Song, Projects, Setup, Bento | See [Proj](#proj) | Song: tempo, swing, root, scale. Projects: 1 the list. Setup: one of its two rows. Bento: none | Not used |

## Notes

Decided on 2026-12-27: a piano roll like Bitwig's on every track, in place of the step
sequencer. Drawn in the canvas as `NotesKeys` and `NotesDrums`. Built, and tried on the bento on 2026-12-27.

- The pads only play the track: drum sounds, or keys. They aren't steps.
- A drum kit has the same roll, with each row named after its sound.
- Tap empty space: add a note, one grid step long.
- Tap a note: select it. Knobs 5 to 7 change it.
- Drag a note: move it in time and pitch.
- Drag its right end: make it longer or shorter.
- Double tap a note: delete it.
- Drag empty space: scroll, both ways.
- Two fingers (#192, built on 2026-12-31, not tried on the bento): move them together to
  scroll, spread or pinch them to zoom, sideways for time and up and down for pitch. What is
  between them stays there. They work over notes and with Select on, and in the automation view
  for time only. Claude's choices: they count once the second finger moves, so one resting on
  the screen leaves the first to its note; a note, pattern end or drawing that the first had
  already changed goes back; each zoom step is half as far apart again, as for the waveform.
- The grid is 1/4, 1/8, 1/16 or 1/32. Half a bar to 4 bars and 8 to 14 rows are on the screen.
- Turning knob 3 or 4 right zooms in, in time and in pitch.
- The view doesn't follow the playhead.
- Room is to be left for a lane under the notes, for drawing velocity and automation later.
- The pattern's length is set by dragging the end marker in the ruler. While it is dragged, the
  length is shown in words, such as "3 bars 3 beats" (#100).
  Since 2026-12-29 (#109), as the marker was easy to miss: it is a handle in the track's
  colour with grip lines, a line in that colour goes down the roll at the end, and the length
  is always written beside it, or at the right edge of the ruler when the end is off the
  screen. Claude's choice of those proposed, not tried on the bento.
- A pattern is up to 32 bars and holds 512 notes (#100, decided by the user on 2026-12-28,
  built on 2026-12-29, not tried on the bento). Knob 3 zooms out to 8 and 16 bars. While a
  finger holds the end's handle, knob 6 sets the length, by as much as the grid: Claude's
  choice, as all eight knobs of Seq are taken. A project with longer patterns or more notes
  opens in an older build cut short, or not at all.
- Left and Right step through the bars. Up and Down jump an octave, or on a kit a page of
  sounds.
- Swing is only on Proj, Song.
- **Select**, in the corner left of the ruler, chooses several notes (#75, decided on
  2026-12-27). While it is on, a tap chooses a note or lets it go, dragging draws a box, and a
  row's name chooses the whole row. Nothing is added or moved. Copy, Paste, Duplicate and
  Delete are over the top right of the roll while it is on. Paste puts the first copied note on
  the first grid line on the screen, also in another pattern or track. Duplicate puts the copy
  right after what is chosen. A whole pattern is copied and pasted from the menu of Launch,
  which asks before replacing notes. One clipboard holds what was copied last. On the bento
  since 2026-12-28. Where the buttons are was Claude's choice.
- **Clear notes** in the menu of the notes view takes every note of the pattern away, also those
  off the screen (#190, built on 2026-12-31, not tried on the bento). Rec and Left bring them
  back. Claude's choices: the bends and pressure recorded with them go too, the length, lanes,
  play direction and glitches stay, nothing is asked first, and a long menu has its rows closer
  together so that it fits.
- The menu has **Quantize** and **Humanize**, for every note of the pattern (#65, decided on
  2026-12-27). Each asks how strongly: Quantize 100, 50 or 25 % of the way to the grid,
  Humanize a little, some or a lot. On the bento since 2026-12-28. That they are in the menu,
  and these three steps, were Claude's choice.

## New instrument

#175, built on 2026-12-30, not tried on a bento. "New instrument" in Inst's menu asks for the
kind (drum kit, multisample, sampler, granular or wavetable) and puts an empty one on the chosen
track. Claude's choices:

- The question itself says if the track has sounds that would go. They go only when a kind is
  tapped, and undo brings them back. Cancel changes nothing.
- The track's patterns, levels, sends, effects, modulation and chord and arpeggiator settings
  stay.
- An empty drum kit is what an untouched track is, so Tracks calls it "Empty". The other kinds
  show their name there.
- Filling it: a kit, a multisample, a sampler and a granular track have "Load sample". A
  wavetable has "Random". "Load" over each table chooses it by hand (see [Single samples](#single-samples)).
- A sample goes into a multisample at the note that its file or name says, or C3. A sample at
  the root of a zone takes that zone's place, so for files that name no note, turn the root of
  the first before loading the next.

## Multisample zones

A multisample has a zone for each sample: the notes it plays and, with layers, how hard the
hits are. The screen shows 16 of them at a time, those around the chosen one, and its title
says which one that is of how many. Playing a note, or touching it under the zones, chooses
the zone that plays it, so that is also how to get to the other 16s.

Knobs 5 to 7 set the chosen zone's root (the note its sample was made at) and the lowest and
highest note it plays (#175). The zones next to it stay as they are: where two cover a note,
the first one in the list plays. These knobs were Attack, Release and Cutoff, which have tabs of
their own. Claude's choice.

Loop crossfade (#67, decided by the user on 2026-12-27, built on 2026-12-29, not tried on the
bento). Every loop is blended over at least 2 ms, which takes a click away without doing
anything else. While the chosen sound loops, a knob sets "Loop fade", in percent of the loop: on
a kit the eighth, on a multisample the eighth (which is empty otherwise: resonance is on the Filter tab),
on a sampler the fifth in place of Pan. Which knob, and the 2 ms, were Claude's choice.

A loop that starts at the very start of its file has nothing before it to blend with (the user,
2026-12-29, after hearing it tick). Its end fades out over "Loop fade", at least 2 ms and at
most half of the loop, and each round fades in over 2 ms.
## Alternatives (round-robin)

The other half of #67, decided on 2026-12-27, built on 2026-12-29, not tried on the bento.
Several sounds for one pad or zone take turns, at random and never the same twice in a row.

- On the bento: "Load sample" onto a kit's pad that has a sound asks "Replace" or "Add as
  alternative". The pad shows how many it has.
- In a preset file: a kit names the pad again, a multisample has zones with the same notes and
  velocities ([formats.md](formats.md)).

Claude's choices:

- A pad's knobs and its mode set all of its sounds together. Start, end and loop points are
  those of the first only.
- "Replace" takes away all of the pad's alternatives.
- There is no way yet to take one alternative away, or to add one to a zone of a multisample on
  the bento.

## Zooming the waveform

Two fingers (#182, built on 2026-12-31, not tried on the bento): move them apart or together over
the waveform of a kit's or a sampler's Sample tab to zoom in and out, and drag one finger to
move along a zoomed one. Claude's choices: what is between the two fingers stays there, a step
is taken when they are 1.5 times as far apart or two thirds, a finger must move 12 pixels before
it scrolls, the buttons stay, and tapping a slice of a zoomed sampler no longer moves the view.
With two fingers on a sampler the first still taps a slice. The simulator has one finger only.

Asked for by the user on 2026-12-29, built the same day, not tried on the bento (#127). The
Sample tab of a kit and of a sampler has "Zoom -" and "Zoom +". Claude's choices:

- Each step shows half as much, up to 128 times closer.
- Zoomed in, the point that was last turned is in the middle: start, end, or the loop's from or
  to. So there is no knob or gesture to move along the sample.
- The knobs of those points turn finer by as much as it is zoomed.
- Another sample or track is shown whole. A sampler's slices share one sample, and its zoom.
- Of a long sample only the start is in memory, and only that has a shape, zoomed or not.

## Envelope and Filter

A screen each since 2026-12-28 (#120, #121), as the user asked. Before, these tabs of Inst showed
the Sample screen and only had their own knobs. The values are tiles under their knobs, so the
drawer doesn't open. A kit shows and changes the chosen sound, any other track all its sounds.
Claude's choices, to be changed if they are in the way:

- **Envelope:** below the tiles its shape is drawn, how long each part takes and how loud it is.
  It says when a setting does nothing: the release of a one shot, the sustain without a decay.
- **Filter:** Off, Low pass, High pass and Band pass are buttons too, the cutoff is also in Hz,
  and below is the filter's curve from 20 Hz to 20 kHz.

**Choke groups** (#126, asked for on 2026-12-29, built the same day, not tried on the bento):
sounds of a kit with the same group cut each other off, as a closed and an open hi-hat do.
Knob 7 of a kit's Sample tab sets the chosen sound's group: off, or 1 to 8. Each pad's button
shows its group in the corner, in white for those in the chosen sound's group. The sounds
of a group also cut themselves off when hit again. That 8 is enough, and how the pads show
it, were Claude's choice.

## Sampler, granular and wavetable

Built on 2026-12-28 (#51, #19, #105). Until one sample can be loaded from the card on the
screens (#55), a track becomes one of these from Inst's menu: "Slice this sound" and "Granulate
this sound" use the chosen sound of the track, and "New instrument" makes an empty one of any
kind. The menu has only these three (#180, 2026-12-31): "Random wavetable" and "New resonator"
were the same as New instrument. Since the review of the menus the same day, each instrument
only has those that make sense for it: a sampler has no "Slice this sound" (it has its own
"Cut evenly" and "Cut at hits"), a granular no "Granulate this sound", and a wavetable and
a resonator only "New instrument". What is below is
Claude's choice unless it says otherwise, to be changed after trying it.

**Sampler:** one sample cut into slices, one per pad.

- "Cut evenly" and "Cut at hits" cut it again, and Slices (knob 6) says into how many, up to 64.
  Left and Right choose a slice, and the pads play the 16 around it. A new one is cut at its
  hits, into up to 16.
- Knobs: start, end, pitch, gain and pan of the chosen slice, and its loop on 7 and 8.
- One shot, Gate or Loop is one button for all slices, and so are the envelope and the filter.
- Slices cut each other off, and play at their own speed, not the project's.

**Granular:** a note is a cloud of short pieces of the sample. The grains are Mutable
Instruments Clouds', as decided on 2026-12-23.

- Knobs: position, grain size, density, window (how soft a grain's edges are), jitter, pitch,
  spread, gain.
- "Position: stays" or "moves": then it goes through the sample at its own speed while a note
  sounds.
- 48 grains for all notes together. When they run out the clouds get thinner.
- The user decided on one granular track per project, as stock has. That isn't built in: several
  work and share the grains.

**Wavetable:** two oscillators, A and B, each with a table of waves. Asked for by the user:
press Random, play on the pads, press Random again.

- Random picks two tables from the card and all the settings, within limits that are never
  silent or far too loud. It keeps the voice mode and the glide.
- "Step back" goes back through the last 8 sounds. Keeping one is "Save here" on Presets.
- Knobs: where A and B are in their tables, how far they move from there and how fast, the mix,
  B's detune, the octave, the spread. "Moves" is back and forth, or once.
- The tables are the WAVs in `/Wavetables` and those of stock's wavetable presets
  (`/Patches/Wavetable`). Of a table with more than 64 waves, 64 are taken evenly. All are made
  equally loud.

## Resonator

Built on 2026-12-30 (#173): the resonator of Mutable Instruments Rings. A track becomes one
from Inst's menu, "New instrument", and needs no sample. All of this is Claude's choice, to be
changed after trying it.

- Three of Rings' models, on knob 1 and on three buttons: **Plate** (modes, as of a plate or a
  tube), **Sympathetic** (a plucked string and a second one that rings along) and **String** (a
  stiff string, or one with a buzzing bridge). Left out: the FM voice, the chords and the
  string with a reverb, as the send reverb is there already.
- Knobs: model, Structure, Brightness, Ring (Rings' damping: how long it sounds, for good at
  the top), Position (where it is struck), pitch, gain, pan.
- Structure: in Plate how far apart the modes are, in Sympathetic the second string's interval,
  in String below a quarter a buzzing bridge and above it a stiffer string.
- It strikes itself at each note. Nothing else can excite it: not other tracks, and not the
  inputs (#57), for now.
- Four notes ring at once, over all resonator tracks, as on Rings. A fifth takes the one
  struck longest ago, which goes on ringing into it. A mono track strikes its own again.
- A note rings until it is let go, then fades over its release, 2 s to start with. Envelope,
  Filter, Play, Mod and LFO work as for the other kinds. Modulation of "Start" and a drawn lane
  move Position.
- Each note is the same on the left and right: Rings' two outputs are mixed as it mixes them
  when it plays several notes. Pan places the track.
- Plate has 32 modes a note (Rings: 60 for one note, 12 for each of four).
- Sounds can't be saved as a preset yet. The project keeps them.

## Chords and arpeggiator

Built on 2026-12-28 (#14, #13), on the "Play" tab of Inst, for each track that isn't a kit or a
sampler. Decided by the user: chords come from the project's root and scale, and a pattern
records the pads pressed, so the chord and the arpeggio can still be changed afterwards.
Claude's choices, to be changed if they are in the way:

- **Chords:** triad, 7th, sus2, sus4 and power, in three inversions. Every pad is the chord on
  its step of the scale, also where that makes it a diminished one.
- The scales of five notes take their chords from Minor and Major. With "All" every pad is a
  major chord. A note that isn't in the scale gets the chord of the step below, moved.
- The notes of a chord share their loudness: three together are 1.7 times one, not 3 times.
- **Strum** (up to 100 ms): the notes start one after the other, the lowest first.
- In mono and legato there is one chord at a time, without glide.
- **Arpeggiator:** up, down, up down, random (never the same note twice in a row), or as
  played. 1/4 to 1/32, with 1/8 and 1/16 triplets, over 1 to 4 octaves. With chords on it runs
  through their notes.
- While the sequencer plays, a pad joins its beat: a little late still sounds at once, otherwise
  at the next step. Stopped, it starts at once. It follows the swing, except in triplets.
- Notes of a pattern start their own arpeggio where they are.
- A gate of 100 % ties the notes, so legato and glide work.
- **Hold** keeps it running until other pads are pressed, Hold is turned off or Stop is pressed.
  It is for the pads, a pattern's notes end where they end.
- The settings belong to the track in the project. Loading another preset keeps them.
- The Play tab has a green dot while one of them is on, and Tracks says ARP or CHORD.

## Monitor

Decided on 2026-12-27 (#42). Since 2026-12-31 (#183) six boxes on Proj, Bento, each with a bar,
green, and orange from half way. It shows how busy the bento is, as it is now and the highest
since "Reset highs":

- **Sound:** how much of its time the first core spends mixing. The rest of what it does isn't
  counted.
- **Slowest piece:** the longest one piece of sound took to mix. At 100 % it is late.
- **Voices**, of 24.
- **Screen core** and **Picture:** how much of its time the second core draws, and how long one
  picture takes.
- **Late / dropped:** the pieces of sound that were late and the voices dropped. Beside it,
  **card behind**: how often a long sample went on without a piece that the card hadn't brought
  yet. Each time is a hole of 0.7 ms in one voice.

The memory for samples is in the "Samples" box of Proj, Song. Claude's choices: that, "card
behind" and the highest values in the corner of a box, none of which the drawn design had; a
picture's bar is full at 100 ms; the last box is orange as soon as anything was counted.

It is nowhere else on the screens. The tab's icon is drawn by the program, not taken from the
font, so that adding it needed no flashing (Claude's choice).

## Pad settings

Decided on 2026-12-26, for pads that ghost or stick. Proj, Setup, ☰, Pad settings shows the
16 pads in two rows of 8 with what each reads now, the most it read since the screen was
opened, and its two levels: where it goes down, and below which it is let go. Hit or tap a pad
to choose it, knobs 1 and 2 set the levels. ☰ has Reset all pads. Leaving the screen keeps
changes in `/Shokado/system.json` on the card, which is read when the groovebox starts. Drawn
in the canvas as `SystemMenu`, `Pads` and `PadsMenu`.

## Sound to a computer

Plugged into a computer, the bento is a USB sound card next to its serial port (#76). Claude's
choices, to be changed where the user dislikes them:

- Eight channels, as the jacks have them: 1 and 2 the headphones (the master mix), 3 and 4
  Out 1, 5 and 6 Out 2, 7 and 8 Out 3. So a track sent to Out 2 or 3 is recorded by itself.
  16 channels of tracks would be a later step.
- Only from the bento to the computer. It doesn't play the computer's sound.
- 48 kHz, 24 bit, on the bento's clock: the computer follows.
- At full level, whatever the loudness of the headphones is. The volume knobs count, and the
  click is in the channels it goes to.
- Headphones and jacks go on playing. There is no setting: it is there when plugged in.
- While the sound stops, such as during a save, the computer gets silence too.

## MIDI in

A keyboard or pad controller plays the bento (#58): a USB one plugged into the bento, or one on
the MIDI in. Claude's choices, to be changed where the user dislikes them:

- All channels play the chosen track, with velocity, and record like the pads do.
- A kit's sounds are keys 36 and up (36 is the first), as most controllers' pads send them.
- The sustain pedal works. So do pitch bend (2 semitones), pressure and the mod wheel (#159).
  Other controllers do nothing.
- A USB controller is powered while the groovebox is open. One at a time, plugged in
  directly: hubs don't work, nor controllers that need their own driver.

Left out for good (the user, 2026-12-31): a channel for each track, controller knobs, MIDI out
on the jack and recording from the inputs.

**Bend, pressure and slide** (#159, built on 2026-12-30, not tried with a controller):

- **MPE** is switched on on Proj, Setup, off by default and kept in `system.json`.
  With it, each note has its own bend (48 semitones), pressure and slide, and channel 1 bends
  all of them (2). A controller can change both ranges (RPN 0), and its configuration message
  puts them back.
- **Pressure** and **Slide** in ☰ on Tracks choose what each changes on the chosen track:
  nothing, Volume, Pan, Cutoff, Resonance or Shape. Usually Volume and Cutoff. Cutoff needs the
  filter on.
- While recording, the movements go into the pattern with their notes and play back with them.
  "Clear expression" in Seq's menu takes out those of the pattern. They aren't shown.

Claude's choices: the list of targets and their menu; the mod wheel pushes where an upward slide
does; 4096 movements in a project, at most one for each 64th, note and kind; a note that is
taken off or moved on the piano roll loses its movements; a key that is let go keeps the last
shape for its tail; arpeggiator notes aren't shaped by hand; keeping what was played (#89)
keeps the notes only.

## MIDI clock

Keeping time with other gear (#73). Claude's choices, to be changed where the user dislikes them:

- A clock that comes in, from the USB controller's port or the MIDI in, is followed: the
  song's tempo becomes its tempo (40 to 240, and the project counts as changed), and its
  Start, Continue and Stop do what Play and Stop do. No count-in then.
- Start plays from the beginning, Continue from the playhead, which isn't where Stop stopped.
- It takes a beat to learn the tempo, then the sequencer is sped up or slowed by at most 5
  until it is in step.
- While none comes in, ours goes to the USB controller's port: Start, 24 clocks a beat and
  Stop, while the song plays. After a count-in, not during it. Nothing while stopped.
- Nothing to set up. Nothing goes to the MIDI out jack.

Sent from the main loop, so each clock can be a few milliseconds early or late. Not tried
with any gear.

## microSD mode

The card as a USB drive on the computer (#103). **microSD mode** in the ☰
menu of Proj, Bento. Unsaved changes are asked about first, as when opening another project. Then the
groovebox closes and the screen says that the card is with the computer. The computer may read
and write all of it, so eject it there before anything else: that also ends the mode. So does
the Left button. The groovebox then opens again and reads the card anew, with the last project.

Claude's choices, to be changed where the user dislikes them:

- The drive is always on USB, next to the serial port and the sound, and has no card in it
  outside of the mode. So nothing has to reconnect, but a computer always lists an empty drive.
- Left leaves, and not Stop, which with Play for 3 s goes back to the bootloader. It does
  nothing within 2 s of the computer's last write.
- Unplugging the cable doesn't leave the mode: press Left.
- While it lasts, a PC can't load builds or send files over the serial port.
- A plain "stop" from the computer counts as ejecting, as Linux's "safely remove" sends that.
  It also drops everything else on USB until the cable is plugged in again.

Tried on a real card with a Linux computer.

## Pad lights

"Pad lights" goes from 5 to 100 %. Below 25 % a lit pad used to go dark (#144), as the second
chip shows 16 steps of each colour. Since 2026-12-29 (not tried on the bento) a lit pad keeps at
least one step there, and a bright one two. So the lowest settings look much alike, and colours
are coarser. Claude's choice.

## Pad velocity

How hard a pad is hit sets how loud its note is. "Velocity" on Setup says how (#185, built on
2026-12-31, not tried on a bento): **Soft** (a light hit is already loud), **Medium** (the usual
one, as before), **Hard** (a loud note needs a hard hit), **Full** (every hit as loud as it gets).
Screen brightness, pad lights and the curve are kept in `system.json` (#184), which is also
written when the bento turns off from the settings page.

Claude's choices: the four names and curves, and no "Touch" setting: where a pad counts as down is
set per pad on Pad settings, and how hard a hit has to be is the curve's. Controllers on MIDI and
USB keep their own velocity.

## Voices

Decided on 2026-12-27. A multisample is played in one of three ways, chosen on Inst's Play tab,
and kept with the project:

- **Poly**: every note its own sound.
- **Mono**: one note at a time, each starting the sound again. Letting go goes back to a note
  that is still held.
- **Legato**: one note at a time, and moving on while the first is held changes the pitch without
  starting again.

**Glide** (knob 4) is the time the pitch takes from note to note in mono and legato, only from a
note that is still held. In the sequencer that is a note that runs into the next one. Kits have
choke groups for this.

## Voice priority

Decided on 2026-12-27 (#63). Each track is High, Normal or Low, Normal unless set. When there
are too many voices, those of the lowest priority are faded out first: of those, the ones
already let go, then the oldest. It is kept in the project, not in presets. A change counts for
notes played after it.

A voice also goes when the card can't keep up: when holes in long samples go on for a second, one
of the voices that had them is faded out, in the same order, and one more every half second for
as long as it goes on (#116, Claude's choice, 2027-01-01). It counts as dropped.

It is set from the menu of Tracks, for the chosen track. On the bento since 2026-12-28. That
it is set there was Claude's choice.

## Typing names

#54, decided on 2026-12-27. On the bento since 2026-12-28. A keyboard over the whole
screen, with the name above it: digits, `-`, `_`, the letters, space, Shift, Delete, Clear,
Cancel and Save. A word starts with a capital, and Shift turns the next letter around. It
asks at a project's first save, at "Save as a copy" and at "Save here" of a preset, with a
name filled in. A name that another project has asks "Replace" or "Other name".

Since 2026-12-30, not tried on a bento: "Rename" on Proj, "Rename track" on Tracks and "Rename
scene" on Scene. Claude's choices: renaming a project saves it under the new name, unsaved
changes included, and deletes the old file; a name that another project has is refused. A
track or scene name is kept in the project, and an empty one gives the made up name back. Not
built, and dropped by the user on 2026-12-31: renaming, moving and deleting presets, and new
folders.
So the Presets tab has no ☰: its four entries (Rename, Move to folder, New folder, Delete)
only said that they weren't designed, and were taken out on 2026-12-31.

## Seq's menu

Each tab has its own (the user's OK, 2026-12-31). Fill is last on all three.

| Tab | ☰ |
|---|---|
| Notes | Quantize, Humanize, Clear expression, Play direction |
| Automation | Clear expression, Play direction |
| Glitch | Keep faults, Play direction |

## Root and scale

The scales, in the order the knobs go through them: Minor, Major, Dorian, Phrygian, Lydian,
Mixolydian, Locrian, Harm. minor, Mel. minor, Phryg. dom., Minor 5, Major 5 and All.

#53, decided on 2026-12-27. Built, not yet tried on a bento. On a track of keys the pads are
locked to the scale: the bottom left pad is the root, the pads go up the scale's notes, and
the root pads are lit in the track's colour. With the scale "All" they are chromatic. The
piano roll shows every note, with the scale's rows lighter and the root rows standing out.
Changing the root or scale leaves the notes that are there. New projects start in C Minor,
or what Setup says: "New key" is one of the twelve notes or "Random", and "New mode" is one
of the scales or "Random", which never picks "All".

## Meters

#102 and #101, decided by the user on 2026-12-28, built on 2026-12-29, not tried on the
bento. Every meter shows what is heard: a track after its inserts and volume, left and right,
on Tracks and next to its volume on the Mixer. On the Master tab, beside what each level is set
to, are what comes back from the reverb and the delay, and the master mix. Each send names its
type, and a tap there opens FX's Sends tab. Above the master's meters its two effects (FX 1
and FX 2, dimmed when off) are listed, and a tap there opens them on FX.

**By touch** (#176, built on 2026-12-30, not tried by hand): drag a finger up or down on a track's
fader or on an EQ knob. It moves from where it was, so a touch alone only chooses the row.

On FX (#177) the bottom bar has no track name, and the Master tab has no tracks to choose: the
pads don't play there.

**Peaks** (#170, called Loud until 2027-01-02), the third row of the master on the Master tab,
saved in the project: Limit or Clip. With
Clip, peaks are cut off softly and the mix is no longer turned down when it gets loud, so drums
stay up. The clipper is a port of ClipOnly3 from Airwindows (Chris Johnson, MIT). It works on all
four outputs, and on what is resampled from the mix.

**EQ** (#169), the Mixer's second tab (#176): each track a channel strip with knobs for High, Mid
and Low. Knobs 1 to 8 turn the row that was tapped. Each goes from -100 (the band is gone) through
0 to 100 (twice as loud, 6 dB), in steps of 4. The bands split at 200 Hz and 4 kHz. The master has
none for now (#176). It takes no
effect slot, costs nothing while all three are 0, sits after the inserts and before the sends, and
is saved in the project. A port of SmoothEQ3 from Airwindows (Chris Johnson, MIT).

Claude's choices: the meters go from -48 dB to full and fall by 40 dB a second. "OVER" (the
user's choice over "CLIP", 2027-01-02, as Clip is now a setting of Peaks) shows
for a second when the master mix was over full scale before the limiter turned it down, so it
says that the mix is too loud, not that anything was cut off.

## Progress bar

While a project opens, also at the start, a bar along the bottom edge fills as its samples
load, one step a sample (#106, asked for on 2026-12-28, built on 2026-12-29, not tried on
the bento). Claude's choices: the bottom edge, over the bottom bar, as nothing there can be
used meanwhile, and only for projects, not yet for big presets.

## Mute and solo

A project keeps both (#117, decided by the user on 2026-12-28, built on 2026-12-29, not tried
on the bento): a track that was soloed when saving is soloed again when the project is opened,
and taking the solo off brings back the mutes made by hand. Claude's choices: the template
and kept unsaved work keep a solo too, scenes don't, and Tracks says "SOLO" on a soloed track,
so that it can be seen why the others are silent.

## Sends and Master

The Sends tab draws each track's sends as what they do (#181, design "B. Echoes" chosen by the
user, built on 2026-12-31, not tried on a bento): a room that grows round a dot for the reverb,
repeats that die away for the delay, and pieces that come apart for Fault. Drag up or down in a
row to set it, or tap it and turn the knobs. On the Master tab the three levels look like a
track's volume and can be dragged (#178). Claude's choices: 250 pixels of drag for all of a
send, a frame round the row the knobs turn, and handles on the reverb's and delay's levels as
well as on the master.

## The sends as effects

The user's design of 2027-01-02: the reverb and the delay are set up on FX's **Sends** tab, each
on a card with its type's name, four settings and **Change effect**, which opens a list. The
reverb is a Room or a Cloud, the delay **Digital** or **Tape**. Freeze (Cloud only), Ping-pong
and Notes/ms are on the cards. More types can be added, each with its own settings.

**Tape** is TapeDelay2 from Airwindows (Chris Johnson, MIT): a head that goes round a loop of
sound. A changed time bends the pitch of the echoes, and Flutter speeds the head up and down,
the more the louder the sound is. Tone is the middle of the filter that every repeat goes
through. The user chose Flutter and Tone for its two knobs; the plugin's Reso has no knob and
is Claude's 0.3. Its shortest time is 77 ms: shorter settings sound as that. Flutter does very
little below about 50 %, as in the plugin, so it starts there. Feedback follows the plugin's
curve, so it repeats less than Digital's at the same number.

## Outputs

#50, decided on 2026-12-27. On the bento since 2026-12-28. Each track goes to Main, Out 1,
Out 2 or Out 3, set from the Tracks menu, "Output", and saved with the project. Main is the
master mix, on the headphones and Out 1. A track sent to Out 1, 2 or 3 leaves the master
mix and is alone on that jack: its inserts apply, the sends and the master's effects don't.
The headphones hear everything. On the Tracks page, knob 1 turns everything down and knobs 2
to 4 are Out 1 to 3 on top of that. All four are the bento's own, not the project's, and are kept
in `system.json` (#128, built on 2026-12-29, not tried on the bento). Since 2026-12-30 (#162,
the user) they are only saved when the groovebox is left: before turning off, before microSD
mode and before a restart into the USB dev mode, as writing the card stops the sound and the
screen for a moment. A crash or a flat battery loses the last change. Changing a setting under
System saves them too.

"Out 1" is there since 2026-12-29 (#118), not tried on the bento yet: for recording three
tracks into a computer, one on each output. That the master mix leaves Out 1 as soon as any
track is set to it, also while that track is silent, was Claude's choice. The metronome only
goes where "Click on" says, so it stays off Out 1 unless chosen.

The questions that show a setting, Output and Voice priority, have the button in white that
is set now (#119). Quantize and Humanize set nothing, so none of their buttons is white:
Claude's choice, not tried on the bento yet.

## Metronome and count-in

Decided on 2026-12-27 (#64). On the bento since 2026-12-28. Set on Proj and kept in
`system.json`:

- **Click**: on or off with the button on Song, above knob 8, and how loud on Setup, 5 to
  100 % (#183: apart since 2026-12-31, not tried on the bento). It clicks on every beat while playing or recording, higher on the
  first of a bar. Its loudness follows the headphone volume.
- **Count-in**: off, one or two bars, when Play starts recording from stopped. The bottom bar
  counts the beats that are left. A pad hit a little before the end is recorded as the first
  note. With the click off, the count-in still clicks.
- **Click on**: the headphones, or Out 1, 2 or 3 alone.

Switching it on or off works at once, also while playing, and is saved with the volumes, so
that nothing is written to the card meanwhile (Claude's choice).

## Recording

Asked for on 2026-12-28 (#114), built on 2026-12-29. Proj, Setup, "Notes land" says where a recorded
note goes, and it is kept in `system.json`:

- **On 1/16**, the usual one: start and length go to the nearest 1/16, whatever grid Seq shows.
- **As played**: both stay as they were, to the tick (96 a beat). Quantize can still tidy them up
  afterwards. Swing doesn't move them. The same note again within half a 1/16 takes the place of
  the one before, so a faster roll on one pad loses notes. A hit just before the end of a round
  stays there. In a count-in it becomes the first note, as on the grid.

A note that was just recorded isn't played again in the same round. What is usual, 1/16 as the
grid and the half 1/16 were Claude's choice.

## Undo

Decided on 2026-12-27 (#61). On the bento since 2026-12-28.

- Everything that changes the project can be undone: notes, recording, sound settings, loading
  a preset or kit, scenes and the song, tempo and the key. Mixer moves and mutes are left out,
  and so are the effects that a scene brings back by itself.
- When a step changes what a knob of the open page sets, the knobs' drawer opens on it (#111,
  built on 2026-12-29, not tried on the bento). A change elsewhere only says "Undone" or
  "Redone": going to the other page or track was left out, Claude's choice.
- One step is one tap or drag, one turn of a knob, or one time round the pattern while
  recording. A knob counts as turning until it has rested for 0.7 s, so two knobs turned right
  after each other are one step.
- Up to 256 steps. They start empty when a project is opened or a new one begun.
- Undoing a preset or kit reads its old samples from the card again, which takes a moment.

## Effects

Each insert shows a small picture of its effect left of the name (the user asked, 2026-12-31).
None has no picture. Claude drew them, out of boxes, so that the fonts in the flashed build stay
as they are: `proto/src/ui/effect_icons.rs`.

"Change effect" opens the list of them (#179, built on 2026-12-31, not tried on a bento), the
same kind of box as New instrument's. Claude's choices: four in a row, the one that is in the
slot in white, picking it again keeps its knobs, and Cancel.

Decided on 2026-12-27 (#48, #49). Each track has 2 inserts, and the whole mix has 2 more. An
effect has four knobs:

| Effect | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| Filter | Type, see below | Cutoff | Resonance | Mix |
| Drive | Amount | Tone | Level | Mix |
| Delay | Time | Feedback | Tone | Mix |
| Compressor | Threshold | Ratio | Release | Attack |
| Crusher | Bits | Sample rate | Tone | Mix |
| Chorus | Rate | Depth | Tone | Mix |
| Tape | Drive | Tone | Wobble | Mix |
| Drum | Punch | Drive | Sub | Mix |

- The filter's type is a clean low, high or band pass, or one of three in the style of an old
  sampler (#168): Sampler low, high and band. These are steeper (four stages), clip inside and have
  their own colour. Ported from ZLowpass2, ZHighpass2 and ZBandpass2 of Airwindows (Chris Johnson,
  MIT). Cutoff, Resonance and Mix work as for the clean ones; the originals have no resonance,
  ours raises the sharpness of the stages.
- **Tape** (#166): a tape's saturation and the wobble of its speed, which is fixed. From TapeHack2
  and Flutter2 of Airwindows; the tone is ours. With Mix below 100 the wobbled sound, which is a
  few milliseconds late, meets the dry one.
- **Drum** (#167): Punch raises the start of each hit (Point of Airwindows), Drive saturates, Sub
  adds a low tone under each hit (OrbitKick), which keeps sounding for a moment after it. How the
  three go together is ours.
- A delay's time goes through note values (1/32 to 1/2) and then on into milliseconds, up to
  2 s. Ping-pong is a button on its card.
- There is no reverb insert. Reverb is a send, from a small room to nearly endless. It is dark on
  purpose: it runs at half the sound's rate, and the user likes it so.
- The reverb has a second type, **Cloud** (#99, built on 2026-12-30, not listened to yet),
  picked with Change effect on its card. A Cloud rings three times as long and
  sways more. Knob 3 of FX's Sends tab is its **Shimmer**, how much of the tail comes back an octave up.
  **Freeze** holds what rings: nothing new goes in until it is tapped again. Claude's choices:
  shimmer on the third knob, the same Size and Tone as
  the room, and Freeze not saved in the project.
- The two sends are shared by all tracks, after a track's inserts and volume, and come back
  ahead of the master's inserts. Each has a level. The reverb has size and tone, the delay
  time and feedback, and on its card ping-pong and a switch between note values and
  milliseconds, see [The sends as effects](#the-sends-as-effects). With nothing sent and nothing left ringing they stop running.
- An effect that might not fit is refused when it is added. The ones that are on always run,
  and voices fade out if it gets tight.
- How that is judged (built on 2026-12-30, not tried on a bento). Each insert that is on counts
  for about what it takes of the 5333 us of a piece of sound, and together they may take 1500.
  In the list of effects what doesn't fit is dim, and tapping it says "No time left for Tape". Switching one
  on, or turning a filter's type to a sampler's, is refused the same way. A project or scene
  that has more already stays as it is. Claude's choices, to be adjusted once measured:

  | Effect | us | Effect | us |
  |---|---|---|---|
  | Tape | 190 | Chorus | 70 |
  | Filter, sampler's types | 180 | Compressor | 40 |
  | Drum | 100 | Filter | 30 |
  | Delay | 80 | Crusher, Drive | 25, 20 |

  Tape and Drum were timed on a bento, and Filter, Drive and Delay only together. The others are
  in proportion to them, from a PC. So 7 Tapes fit, or all 18 places with Delay.
- Each effect's card has a picture of what it does (#193, built on 2026-12-31, not tried on a
  bento). The compressor: what comes out for what goes in, a dot where the sound is, and how
  many dB it takes off now. The filter: how loud each pitch comes out. Drive and Tape: what
  comes out for what goes in, Tape also its wobble. Delay: the echoes over 4 s. Crusher: a
  wave in steps. Chorus: how late its copies are over the next 4 s, running while it plays.
  Drum: one hit with its punch and sub. They are pictures to set by, not measurements, and
  the dim ones are of effects that are off. Claude's choices: all of the looks, the name at
  the top, Ping-pong in the card's corner, the compressor's key buttons beside its curve, and
  no dot with a key.
- All of them sound. A reverb insert from an older project says "Makes no sound yet".
- The compressor goes from -60 to 0 dB threshold, 1:1 to 20:1, 20 ms to 1 s release and 0.1
  to 100 ms attack. It makes up for half of what it takes off a sound at full scale. The
  crusher goes down to 2 bits and 500 values a
  second, the chorus sways 0.05 to 5 times a second.

### Sidechain

Decided on 2026-12-27 (#72): the compressor has a fifth setting, "Key": off, or what to listen
to. With a key it turns down its own track, or the whole mix on the master, when the key is
loud, so that for example the kick makes room.

- "Key" is a button on the compressor's card: off, then tracks 1 to 8, tap by tap. For a kit a
  second button goes through all of it and each pad that has a sound.
- The key is heard before its track's inserts. A muted track plays nothing, so it keys nothing.
- With a key nothing is made up for: what is ducked comes back to as loud as it was.
- Attack took the place of the gain knob. A project from before reads its old gain as attack.

## Keep what was just played

Decided on 2026-12-28 (#89), with the details left to Claude: what is played on the pads is
remembered also without Rec, and one press turns it into a pattern.

- Hold Rec and press Play. It asks how much: the last 1, 2 or 4 bars.
- Only what was played while the sequencer ran is remembered, the newest 256 notes, and not
  what the sequencer played by itself. Starting to play again forgets the run before, and so
  does the song going back. It can be kept after Stop too.
- One track is kept: the chosen one, if it was played in that time, or else the one played
  last.
- It goes into the next empty pattern of that track, so nothing is written over, and takes
  over when the playing one ends.
- Notes keep their place in the bars, on the grid or as played as for recording.
- Not built: guessing the tempo of what is played while the sequencer is stopped.

## Record a jam into Song

Decided on 2026-12-28 (#90), with the details left to Claude: patterns and scenes are launched
live, and the bento writes down what was done and lays it out in Song.

- "Record jam" in the menu of Launch, Scene or Song. Rec stays what it is everywhere: it records
  the pads.
- While the sequencer plays, each bar is noted: the pattern that every track plays in the
  middle of it. You can change pages and play meanwhile.
- It ends with Stop or "End jam", and then takes the place of the song. Undo brings the old one
  back.
- Bars that sound the same make one part. A combination that is a scene already uses it, any
  other becomes a new scene, without a mix of its own.
- A muted track is noted as playing an empty pattern, the last one from H back, and is then
  unmuted so that the song can bring it back. With no empty pattern its mute isn't noted.
- A part lasts a whole number of its longest pattern, so a change in the middle of a long one is
  rounded.
- With no room for more scenes or parts, the song ends there.
- Not noted: the mixer's levels, effects and fills.

## Split the pads

Decided on 2026-12-28 (#95), with the details left to Claude: the left eight pads play one
track, the right eight another.

- "Split pads" in the menu of Tracks, then tap the track for the right half. "One track" in the
  menu, or choosing a track there, puts all pads back on one.
- A half is four columns. A kit has sounds 1 to 4 on top and 5 to 8 below, a track of keys
  eight notes of the scale, the low ones below.
- Up and Down on Tracks move the half played last: an octave, or a kit's sounds 9 to 16.
- Each half is lit in its track's color, and Tracks marks "Left pads" and "Right pads".
- The screen stays on the left track: pages about one track don't switch by themselves.
- Rec records each half into its own track.
- It isn't kept with the project. The preset browser has all pads for the preset on trial.

## Resample

Decided on 2026-12-28 (#69): record what the bento plays, the whole mix or one track, with
effects, from the next bar, for 1, 2 or 4 bars or until a press. A WAV in `/record`, which can
then be loaded onto a pad or a sampler track.

- "Resample" in the menu of Proj, Song. It asks what (the whole mix or a track) and how long
  (1, 2 or 4 bars, or until Stop), then "Start".
- It records from the next bar, or from Play if the sequencer is stopped. Stop ends it early.
  The position on the bottom bar is red while it records.
- The take is then saved as `/record/Take 1.wav`, 2 and so on: 48 kHz, 16 bit, stereo. The
  screen says "Saving the take..." and stands still meanwhile. At most 30 seconds.
- A track is heard after its inserts and volume, without the sends and the master's effects.
  The mix is what the headphones get at full volume, without the metronome.

## Stems

(#70) Each track that plays, as a WAV of its own, to carry into another program. Built on
2026-12-29, not tried on the bento.

- "Export stems" in the menu of Proj, Song or on the Resample screen, with the sequencer stopped.
- A file for each track that isn't muted (or, with a solo, that is soloed) and has notes in
  the pattern that Play would play. All are as long as the longest of these patterns, once
  round, at most 30 seconds.
- In `/record/Stems 1`, 2 and so on: `Track 1.wav` for track 1, 48 kHz, 16 bit, stereo.
- The bento makes them one by one, faster than they would play, and saves each: most of the
  time goes into writing the card, about as long as each file is. Play, pressed between two
  of them, stops the export.

Claude's choices: the current patterns and not scenes or the whole song, as the card is too
slow to write for long songs. Like Resample on a track: after its inserts, volume and pan,
without the sends and the master's effects, with no tail after the end. Faster than real
time and silent.

## Fault

(#97) How broken the machine is, per track: a fourth row under each track on the Mixer, 0 to
100 %. Built on 2026-12-29, not tried on the bento.

- At 0 nothing happens. As it goes up, more of the pattern's notes have an accident: they are
  struck 2 to 8 times, start from the middle of their sound, play backwards, fall an octave,
  are cut off dead after a quarter of their length, or play the wrong sound (another pad of a
  kit, an octave up or down on a track of keys).
- Each time round the pattern has other accidents. Playing from the start again has the same
  ones.
- "Keep faults" in the menu of Seq's Glitch tab writes those of this time round (or of the last, when
  stopped) into the current track's pattern, as ordinary glitched notes and other keys, and
  turns Fault off. Undo takes the notes back, not the knob.

Claude's choices: the percentage is the chance that a note has an accident, all kinds alike
and no choosing between them. Pads played by hand and tracks with the arpeggiator have none,
nor does a note that has a glitch of its own. "Cut off" is also a glitch that can be set by
hand: the Repeats knob turned down below 1. An export to Bitwig (#1) isn't built, so nothing
is decided for it.

## Random idea

(#88) One press makes a new groove, to start from or to play over. Built on 2026-12-29, not
tried on the bento.

- "Random idea" on the Song tab of Proj, between Scale and Click. It asks about unsaved
  changes like "New project". Pressed again before anything is done to the idea, it makes
  another without asking.
- Drums on track 1, bass on 2, chords on 3, a lead on 4, from presets on the card. Then Play.
- It is an ordinary project: edit it, play over it, save it.

Claude's choices:

- **Presets.** Any in `/Presets`: a drum kit for the drums, multisamples for the rest. A
  preset whose path says what it is for (kit, drum, perc; bass, 808; pad, chord, string,
  piano, organ, keys; lead, pluck, synth, bell, mallet, guitar) goes to that part first.
  Files over 24 KB, so with very many zones, are left out, as they take long to load. A
  part without a preset stays empty.
- **Music.** 78 to 132 BPM, sometimes with swing. Any root; Minor, Major, Dorian, Minor 5 or Major 5. Four bars
  with a chord in each, the bass under them in an even rhythm of 3 to 7 hits. Kick in an
  even rhythm of 3 to 5, snare on 2 and 4, hats of 6 to 12, a fourth sound here and there.
  The lead's pattern is 1 to 3 bars long, so that it drifts against the rest, and some of its
  notes only play sometimes. Kit sounds are told apart by their files' names.
- **Keeping parts, and going back** (the user asked, 2026-12-31). On a project that began as
  an idea, "Random idea" opens a box: tap Drums, Bass, Chords or Lead to keep them, then
  "New idea", "Last one" or Cancel. With parts kept, tempo, key and chords stay, the other
  tracks among the four get new presets and patterns without asking, and the project is
  unnamed, so a saved one is left as it was. "Last one" swaps back to the idea before, rebuilt
  from its presets: edits made to it since are not brought back.
- **Not built:** drones and jingles, and a seed number.

## Variation in patterns

(#71) A pattern doesn't have to be the same every time round.

- **Times round.** On Seq, turning the Chance knob down from 100 % is chance as before.
  Turning it up from 100 % makes the note play only some times round: 1 of 2, 2 of 2, 1 of 3 to
  3 of 3, 1 of 4 to 4 of 4, 1 of 8, 8 of 8, then "In fills" and "No fills". The note shows it.
  A note has either a chance or one of these. The count starts when the pattern starts, and
  again at every part of the song.
- **Fills.** Notes "In fills" play while a fill is on, and "No fills" notes then don't. A fill
  is on in the last bar before a change of scene or of the song's part, during the "Drum fill"
  transition, and from "Fill" in the menu of Seq or Launch until "End fill" or Stop.
- **Fill effects** (#189, built on 2027-01-01, not tried on a bento or listened to). "Fill
  effect" in the menu of Tracks chooses what the chosen track does while a fill is on, and in the
  menu of the Mixer's Master tab what the whole mix does. Claude's choices, one for each:
  - **Kill**: silence, faded in 4 ms. What rings in the reverb and delay sends goes on.
  - **Kill lows**: everything below about 300 Hz.
  - **Gate**: on for half of each 1/16, off for the other half.
  - **Stutter**: the first 1/16 of sound in the fill, again and again.
  - **Filter**: a low pass that closes over each bar.
  - **Echo throw**: the track goes into the delay as well. Not for the whole mix.
  They come after the inserts and EQ, before the sends. A muted track does nothing. Saved with
  the project, not with a scene, and not undone, like the mixer. No new button: "Fill" and the
  last bar before a change are how they are played. One effect at a time for each track.
- **Play direction.** Seq menu, "Play direction": forwards, backwards, or both ways, every
  other time round backwards. Backwards is the steps in the other order. Notes keep their
  length. Recording into a pattern that goes backwards puts notes where they were heard.
- **Lengths.** Each track's pattern has a length of its own already. A length for each row
  of a pattern was dropped by the user (2026-12-31).

## Glitch

(#96) One note can glitch, for glitch and industrial music. Seq has two tabs, "Notes" and
"Glitch": press Seq again, or tap them in the bottom bar. The roll is the same on both. On
"Glitch", knobs 3 to 8 change the selected note:

- **Repeats:** struck 1 to 16 times within its length. Each strike cuts off the one before.
- **Timing:** even, speeding up or slowing down.
- **Loudness:** the repeats the same, getting louder, or softer.
- **Start at:** how far into its sound it starts.
- **Direction:** forwards or backwards.
- **Pitch drop:** up to 24 semitones down or up while each strike sounds.

In the roll, lines show where a note is struck again, and a white stripe along its top that
its start, direction or pitch is changed. The lines are left out where the note is too narrow
for them, as they would cover it (found on the bento on 2026-12-29, zoomed out to 16 bars).

- New notes don't take over the glitch of the last one.
- One pattern holds 15 different glitches. Notes can share them.
- A long sample that streams from the card starts no further in than what is in memory, and
  only plays forwards. Granular and wavetable sounds have repeats and pitch drop only.
- Notes of a track with the arpeggiator don't glitch.
- Repeats turned down below 1 is "Cut off": the note is cut dead after a quarter of its
  length (#97).

## Modulation

(#59) Every track has a matrix of its own: eight sources, eight destinations, and an amount
from -100 to 100 for every pair. It is on two more tabs of Inst, after the others.

| Source | What it gives |
|---|---|
| LFO 1, LFO 2 | Sine, triangle, saw, square, steps (a new value each round) or drift. In time with the tempo, 8 bars to 1/32, or 0.1 to 20 Hz. Runs by itself, or starts with each note |
| Envelope | A second one, attack and decay only. With no decay it stays up |
| Velocity | How hard the note was hit |
| Note | How high it is, from two octaves either side of the middle C |
| Random | A value for each note |
| Lane A, Lane B | Drawn or recorded, one pair in every pattern |

| Destination | |
|---|---|
| Pitch | Up to two octaves. Fine at the start of the knob, for a vibrato |
| Volume, Pan, Cutoff, Resonance | Added to what the sound is set to. Cutoff needs the filter on |
| Shape | Where a sample starts (from where the note starts), or where a wavetable or grain cloud is |
| Reverb, Delay | The track's sends. Sources of a note go by the last one |

- **Mod:** the matrix. Tap a row, and knobs 1 to 8 set how much of it goes to each column.
- **LFO:** knobs 1 to 6 are the two LFOs (shape, rate, free or with the note), 7 and 8 the
  envelope. Below are the chosen pattern's lanes: draw on them with a finger. The middle is 0.
  A lane with something in it has a **Clear** button under its name (the user asked,
  2026-12-29). It empties the chosen pattern's lane, and the lane's row of the matrix too once
  no pattern of the track draws in it, so that a knob can be recorded into it again.
- **Recording a knob:** while recording and playing, turning cutoff, resonance, pan, volume,
  pitch, a send, the sample start or the wave or grain position writes into a free lane and
  sends it there at 100. The knob's own setting stays. For a moment after the last turn it
  goes on writing. A row that goes elsewhere, or a lane already drawn, is left alone.
- A lane has one point for each sixteenth of its pattern (#145; 128 over the whole pattern
  before 2026-12-30, and projects from then are read as they were).
- The matrix is kept in the project, not in presets. Copying a pattern copies its lanes.

**On Seq** (#145, decided on 2026-12-30, built the same day, not tried by hand). The
"Automation" tab, between Notes and Glitch, shows one lane over the whole height in place of the
piano roll, with the notes faint behind. It was in Seq's menu until the user asked for a tab on
2026-12-31.

- On the left: Lane A, Lane B and Velocity. A lane shows what it changes under its name, and a
  tap on the chosen lane's name chooses it. That fills in the lane's row of the matrix, at 100.
- A finger draws. Velocity is a bar at each note's start, and drawing over it sets it.
- The ruler scrolls and sets the pattern's length, and the knobs zoom, as on the piano roll.

Claude's choices: a lane with nothing to change asks what, before
it draws; choosing another destination takes the old one out of the lane's row.

## Loops that follow the tempo

Built for #68. A sample sound's Mode has two more settings after Loop:

| Mode | A slower or faster tempo |
|---|---|
| Stretch | the loop plays longer or shorter at the same pitch |
| Repitch | the loop plays slower or faster, lower or higher, like a tape |

In both, a loop goes round in a whole number of beats, and a Length setting takes the place
of Loop fade: Auto, 1 beat, 2 beats, 1 bar, 2, 4, 8 or 16 bars. Auto takes the one closest
to the loop's own length at the project's tempo, so a loop that is far from that tempo needs
its Length set. Other notes than the sample's root still change the pitch.

Stretch cuts the sound into grains of 21 ms and looks for the place where each joins best.
Drum hits can smear or double when the tempo is far from the loop's own. It costs more time
than other voices; how much on the bento isn't measured.

Choices made here, to be changed if they are wrong:

- They are modes of a sound, not settings of their own, so every sample sound has them.
- Loop from, Loop to and the crossfade don't apply to them: the whole of start to end goes round.
- Long samples that are read from the card while they play work too. Not tried on a bento.

## Scenes

Decided on 2026-12-25, so that Scene does more than Launch. Launch is what plays, Scene is how
it sounds and how you get there, Song is in what order.

- A scene picks a pattern for each track, and remembers the mix: mutes, volumes and pans, sends
  and effects. Each of the three can be switched off for a scene.
- The mix changes when the scene's patterns have started, also when the song plays.
- A scene comes in when the patterns end, or at the next bar.
- On the way in there can be a filter sweep, a drum fill or an echo tail.
- Saving what is playing as a scene, in the menu, also saves the mix.

The transitions, decided by the user on 2026-12-27 (#52), built on 2026-12-29, not tried on the
bento:

- They lead up to the new scene, in the last 1/2, 1, 2 or 4 bars before it starts, as the scene
  says. With less time left, they use what there is.
- A drum fill is a pattern of the drum track that you write. The scene names which.
- On the Scene page, knob 1 is "Comes in", knob 2 "With" (nothing, filter sweep, echo tail, fill
  A to H) and knob 3 "Over".
- They also happen in the song, before a part whose scene asks for one.

Claude's choices:

- The sweep is a high pass on the master mix that takes the low end away more and more, so that
  the new scene comes in with all of it. Tracks sent to Out 2 or 3 alone don't get it.
- The echo tail throws every track of the master mix into the send delay, more and more. It
  uses the delay's time, feedback and level.
- The fill is played by the first drum track that has notes in that pattern, and ends where
  the new scene begins.
- A new scene has "Nothing", over 1 bar.
- A pattern picked on the Launch page is not a change of scene, and calls off the transition.

## Presets

Presets are browsed by the folders on the SD card, without categories or tags. While nothing
else plays, the pads play the highlighted preset, with no preview file. This needs samples to
stream from the card.

A track has no fixed type. The browser lists presets of all types together, and loading
or trying one gives the track its type. The notes stay, and may sound different: a drum
pattern on a multisample plays as low notes, and notes outside a kit's sounds are silent.

- A preset is a preset file ([formats.md](formats.md)), or a folder with one of its own name
  in it. All of them are in `/Presets`, and the browser doesn't leave it ([The card](#the-card)).
- Folders next to the open one are on the left, what is in it on the right.
- Left and Right go out of and into folders, Up and Down move in the list.
- Leaving the page without loading puts the track's own sound and type back.
- "Save here" keeps the track's sounds in the open folder. For a name that is taken it asks:
  replace, keep both or cancel.

On the bento, browsing, loading, playing the highlighted preset from the pads and "Save here" work
(2026-12-27, #41):

- The preset is loaded once the highlight has rested for 0.3 s. Of a multisample only the zones
  that the pads reach, until it is loaded.
- Opening the browser stops the song, and Play does nothing there (#81, decided by the user on
  2026-12-28, built on 2026-12-29, not tried on the bento).
- It loads a sample or so at a time, with the screen, the knobs and the pads served in between,
  and stops when the highlight moves on (#107, built on 2026-12-29). Pads whose samples are there
  already play. The rest waits until they are silent, at most 2 s.
- A long folder is read in slices too, with the screen and the knobs served in between (#107,
  built on 2026-12-29, not tried on the bento). Claude's choice: its list is empty and says
  "Reading the folder" until all of it is read, so that nothing moves under the finger.
- The line under the path says "Loading preview", then "Preview ready". No messages pop up (#108).
- The pads stay quiet from the moment a preset is highlighted until "Preview ready" (#164). While
  the song plays nothing is tried, and they play the track as before.
- While the sequencer plays, the tracks keep their own sounds.
- What is tried is heard even if its track is muted, or another track is soloed (#142).
- Before a trial is taken off, what sounds is faded out, as taking it off blocks for a while
  (#143, built on 2026-12-29, not tried on the bento).
- "Save here" asks for a name and suggests "Track 1 sound", after its track.

## Single samples

#55, decided by the user on 2026-12-27, built on 2026-12-29, not tried on the bento.

"Load sample" on a kit, a multisample, a sampler or a granular track opens the browser above,
on the card's samples: all of the card but `/Presets`, `/Projects` and `/Shokado`. Knob 1 goes
through the folders, knob 2 through the files. Rest on a file and the pads play it, "Load" keeps
it.

- A kit: the pad that was chosen gets the sample. It keeps its settings, but not where the sound
  starts, ends and loops.
- A multisample: one more zone, at the note that the file or its name says, or C3. It takes the
  keys nearest to it from the zones next to it. While it is only tried, every key plays it.
- A sampler or granular track: its sample is replaced, and a sampler cuts it into slices again.

Claude's choices:

- A sample at a note that a zone already has takes that zone's place, with its settings.
- The browser for samples and the one for presets each remember their folder.
- It shows 384 entries of a folder at most, and 64 folders side by side, like the preset browser.
- **A wavetable's tables** (the user asked, 2026-12-31): "Load" over table A or B opens the
  same browser for that table. The table keeps its settings. Random still picks both.
- **Load folder** on a multisample (the same day): the same browser, with "Load folder" in
  place of "Load". It makes a multisample of the files of the open folder, each at the note
  that the file or its name says, as `keys` does over USB.

## The card

Decided on 2026-12-28 (#104), and used on the bento the same day.

| Folder | What is in it |
|---|---|
| `/Projects` | the projects |
| `/Presets` | the presets, in folders of your own choice. They are never read or written anywhere else |
| `/Shokado` | the bento's settings, the template, and the work kept when it turns off |
| `/record` | what the bento records of itself (#69). Nothing makes it yet |
| `/Wavetables` | wavetables for Random (#105), if there are any |
| anywhere else | samples |

Capitals don't matter. Claude's choices, to be changed if they are in the way:

- The browser starts in `/Presets`, and "Up a folder" stops there. A card without that folder
  shows an empty list, and the first save makes it.
- A preset that lies next to its samples in `/Presets` still finds them. Nothing of ours puts
  samples there.
- A plain folder of WAVs isn't a preset. `kit` and `keys` still load one over USB, from
  anywhere, but refuse a preset file from outside `/Presets`.
- Stock's presets, once ported, are in `/Presets/Drum kits` and `/Presets/Multisamples`. Their
  samples stay in stock's `/Patches`, so stock's own presets go on working.
- Projects that are still in `/Shokado` aren't listed. They have to be copied, as we can't move
  files.

## Proj

Reorganised on 2026-12-31 (#183, design "A, revised" chosen by the user), not tried on a bento.
Four tabs, and the Proj button again goes to the next one. Each value or group has one of the
tracks' colours.

- **Song**, the open project: its name and whether it is saved; tempo, swing, root and scale
  (knobs 1 to 4); Random idea; Click on or off; the scale's notes; scenes, song length, samples
  and file. ☰: Save, Save as a copy, Rename, Save as template, Resample, Export stems.
- **Projects**: the saved ones, six at a time, the open one marked "Open now". Delete, New and
  Open along the bottom, knob 1 and Up and Down choose. No menu. After New or Open it goes to
  Song.
- **Setup**: two rows of groups. The white frame shows the row that the knobs turn, a tap on the
  other row (or Up and Down) moves it. Top: Screen (1 brightness, 2 screensaver, 3 screen off),
  Pads (4 pad lights, 5 velocity curve), Controller (6 MPE). Bottom: Recording (1 click
  volume, 2 count-in, 3 click on, 4 notes land), Starting up (5 start with, 6 new key, 7 new mode). ☰:
  Pad settings.
- **Bento**: battery, SD card, version and turning off, and the [monitor](#monitor). ☰: microSD
  mode.

Gone from Proj: the volume (it is on the Mixer's Master tab), "Back to stock" and the USB dev
mode button (the mode is still there, see [Start](#start)). How to go back to stock is on the
website's install page.

Claude's choices: Up and Down on Setup, the small bars on Random idea, and "Samples" saying how
much of the memory it is, where the bento has measured it.

## Projects

**Delete**, on the Projects tab, takes the highlighted project off the card (#110), after asking
with its name. Only projects, and only from `/Projects`: their samples stay. It can't be undone.
The open project can be deleted too: it stays open and counts as never saved, and the next start
doesn't look for it. A project whose records a computer split over two blocks of the card is left
alone, with a note to delete it on a computer.

What the groovebox opens with (#74, decided on 2026-12-27; on the bento since 2026-12-28)
is chosen on Proj, Setup, "Start with": Empty, Last (the last project, the usual one) or
Template. "Save as template" in the menu of Proj, Song makes the template, which opens as a new
project without a name. If it can't be opened, or the bento restarted while opening it the
last time, the groovebox starts empty and says why.

## Sample streaming

Decided by the user on 2026-12-24: samples stream from the SD card, the start of each stays in
memory. Without it the preset browser can't play a preset at once.

## Open

- How long a transition lasts, and whether there are more kinds.
- Turning a knob to slide from one scene's mix to another's. Could come later.
- Whether the send reverb could run on the second chip (#79).
- What the root and scale do to the notes.
- Typing names, needed to rename a project, preset, track or scene.
