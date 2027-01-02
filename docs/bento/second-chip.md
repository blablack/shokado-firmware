# The second chip

STM32H750. In stock it runs `bento2.bin` from a QSPI flash chip. It reads the pads, knobs and
buttons, drives the lights, and makes the reverb. See the [README](README.md) for what **Seen**,
**Read**, **Others** and **Guess** mean, and [start-and-recovery.md](start-and-recovery.md) for its
bootloader.

After a power-on its power supply has to be chosen (PWR_CR3, the chip's own regulator) before the
core voltage can change, as on the main chip. Its bootloader only does that when it stays, not
when it starts `bento2.bin`. **Read**. Our first `bento2.bin` didn't do it and
never ran, with it the next one does. **Seen**

## The link

The main chip is in charge, over SPI. Every transfer is 72 bytes, both ways at once. Stock runs it
at 0.77 MHz. 0.75 MHz works too, at 12 MHz the bits blur into each other. **Seen**

The second chip has new values every 2 ms. If it hears nothing for 100 ms it starts over: then it
only listens to the first message and sends a few empty ones. That is handy when both sides get
out of step. **Seen**

## Messages

Numbers have their lowest byte first. What isn't marked was **Seen**.

| Bytes | |
|---|---|
| 0-1 | kind |
| 2-3 | length, counted from byte 0, without the unused end |
| 4-5 | from the second chip: its version, filled in after the checksum was made |
| 6-67 | the content |
| 68-71 | checksum of bytes 0 to 67. The second chip makes it with 0 in bytes 4 and 5 |

The checksum is a CRC-32 with the usual polynomial EDB88320, starting at -1 and inverted at the
end, but the shift to the right keeps the sign. So ready-made CRC-32 functions give another
result. **Seen**. Stock on the main chip never notices a damaged message, because it compares its
own result with itself. **Read**

| Kind | Direction | |
|---|---|---|
| 2 | to the second chip | lights |
| 3 | from the second chip | pads, knobs and buttons |
| 4, 5 | to the second chip, and its answer. Bootloader only | installing `bento2.bin` |
| 7 | to the second chip | reverb settings. **Read**, and we don't know its content yet |

### Lights, kind 2, length 66

| Bytes | |
|---|---|
| 8-11 | brightness, 0 to 1000 |
| 12-15 | on or off, one bit each. The top bit is light 0. 0 to 15 are the buttons, 16 to 31 the pads. Off is still 2 of 16 steps bright for the buttons, whatever the brightness says (**Read**, and off is only dim: **Seen**) |
| 16-31, 32-47, 48-63 | red, green and blue of the 16 pads |
| 64-65 | how hard a pad must be pushed to count. 0 is the default, the only one we tried |

### Pads, knobs and buttons, kind 3, length 60

| Bytes | |
|---|---|
| 8-9 | buttons, button 0 in the top bit |
| 10-25 | 8 knobs: hundredths of a degree from -18000, lower when turned to the right |
| 26-57 | 16 pads, 0 to 65535. Normal taps reached 1200 to 42000 |

Knobs turn without end and start at 0 wherever they are when the second chip starts. Pads and
knobs are numbered from left to right, top row first. **Seen**

### Buttons and their lights

The lights have other numbers than the buttons. **Seen**

| Button | Number | Light | | Button | Number | Light |
|---|---|---|---|---|---|---|
| Left | 0 | 8 | | Down | 8 | 0 |
| Up | 1 | 9 | | Right | 9 | 1 |
| Tracks | 2 | 10 | | Inst | 10 | 2 |
| Launch | 3 | 11 | | Seq | 11 | 3 |
| Song | 4 | 12 | | Scene | 12 | 4 |
| Mixer | 5 | 14 | | Rec | 13 | 7 |
| FX | 6 | 15 | | Stop | 14 | 5 |
| Proj | 7 | 13 | | Play | 15 | 6 |

### Installing, kinds 4 and 5

Only the second chip's bootloader understands these. All of this is **Read**, we never sent them
ourselves.

Kind 4, to the second chip:

| Bytes | |
|---|---|
| 6-7 | what to do: 1 begin, 2 here is a piece, 3 write it. The main bootloader also sends 4 at the end, which does nothing: comparing is part of 3 |
| 8-11 | size of the file, at most 505,598 |
| 12-15 | size of this piece, at most 44 |
| 16-19 | where in the file the piece goes |
| 20-23 | when beginning: checksum of the whole file, made like that of a message |
| 24-67 | the piece |

Kind 5, the answer. Byte 8 says how it goes:

| | |
|---|---|
| 1 | ready for the file |
| 2 | waiting for more pieces |
| 3 | a message was damaged |
| 4 | has the whole file |
| 5 | written and compared, all good |
| 7 | erasing failed |
| 8 | writing failed |
| 9 | what was written is not the same as the file |
| 11 | the file is too big |
| 12 | the checksum of the file is wrong, nothing was erased |

## What it is wired to

All of this is **Read**. Our own program for this chip (`controller/`) is written from it. In an
emulator it gives the same results as stock's for the same inputs, but it hasn't run on a bento yet.

Its clocks: 400 MHz from the internal 64 MHz oscillator (PLL1: / 16 * 200 / 2), 200 MHz for the
buses, and 32 MHz for the SPI ports (PLL2: / 4 * 32 / 16). The program runs straight from the QSPI
flash chip, which gets its clock from the 200 MHz bus.

| What | Pins |
|---|---|
| Link to the main chip | SPI3, AF6, the main chip is in charge: clock PC10, select PA15, data PC12 and PB4. The two data pins are swapped (IOSWP) |
| Lights | SPI1, AF5, 1 MHz: clock PG11, data PB5. PB8 high shows what was sent. PD5 high is dark |
| Buttons | SPI2, AF5, 1 MHz: clock PI1, data PI2 (and PI3). PI4 low, then high, holds all buttons for reading |
| Pads and knobs | ADC1 inputs 3 (PA6), 4 (PC4), 5 (PB1) and 7 (PA7), each behind a switch with eight ways |
| The switch | PE12, PE11, PE10 |

**Buttons.** Two bytes, the highest bit first. The second byte is buttons 0 to 7, the first one
buttons 8 to 15, with its bits the other way around: 0 is pressed.

**Pads and knobs.** The switch goes through its eight places so that one line changes at a time:
000, 100, 110, 010, 011, 111, 101, 001 (PE12, PE11, PE10). At each place all four inputs are read
twice and the first time is thrown away. That makes 16 readings of the pads (inputs 5 and 7) and 16
of the knobs (3 and 4).

A knob gives two readings that rise and fall as it turns, a quarter turn apart, so it can turn
without end. The one nearer to its middle says how far it moved, the other one which way. Stock counts
144,000 steps of these 16 bit readings as a full turn. It takes the middle one of 16 rounds and ignores
changes of up to 16. Until a knob first moves it reports 0, and then jumps to near -18000.

A push on a pad also shows on the ones around it. Stock takes away 0.33 of each of those that share
a side with it, and 0.2 of those at its corners. A pad counts from 8192 of 65535 on, until it falls
below half of that, for at least 32 ms. What is sent is the square of it, so light pushes get more room.

**Lights.** 32 lights, 16 buttons with one colour and 16 pads with three. They are lit in two
halves, with 16 steps each: one pattern of 5 bytes every 0.25 ms, all 32 in 8 ms. The first byte
chooses the half: BF for buttons 0 to 7 and pads 0 to 7, 7F for the others. The second byte is the
buttons, the last three the pads, where the last bit to go out is the blue of the half's first pad,
then green, red, and the next pad. 0 is lit.

## Sound between the chips

It is how the reverb gets its sound and gives it back. Read from stock's code on both chips, and
**Seen** with our own: a pattern went to the second chip and came back with every bit right, both
chips using the pins below.

The main chip makes the audio clocks, on PE4 (frame) and PE5 (bit clock). The second chip takes
them in on its own PE4 and PE5, so both run in step. Sound goes each way as the main chip's sound
to the audio chip does: 48 kHz, eight samples of 32 bits in one go.

| Way | Main chip | Second chip |
|---|---|---|
| To the second chip | PD11, SAI2 A, sends | PE6, SAI1 A, receives |
| Back | PG10, SAI2 B, receives | PE3, SAI1 B, sends |

On the main chip SAI2 runs in step with SAI1. PD11 leads to PE6 and PG10 to PE3. Both chips move
the sound with DMA2. **Seen**

The main chip has to take in each bit on the other clock edge from the one its sound is sent on
(CKSTR set), or all of it comes back one bit late. In our test what came back was also one sample
later than a whole number of moments, so one channel on. Why isn't known yet. It isn't always so: on 2027-01-02 it came with
none. So don't count on a fixed number: mark a channel and look where it arrives. **Seen**

## How we read its bootloader

The second chip's flash can't be reached from the main chip, but `bento2.bin` can read it. So we
made a copy of `bento2.bin` with a small addition of our own: it answers one new kind of message
with 32 bytes of that flash, and locks the flash before anything else runs. Our firmware on the
main chip asked for all 128 KB, twice, with the same result. **Seen**

The addition is in `tools/controller_patch.rs`, and `tools/patch_controller.py` puts it into your
own copy of the official file. Neither the patched file nor what we read is in this repository.
