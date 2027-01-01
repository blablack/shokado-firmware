# The main chip

STM32H747. Pins are written like PA5: port A, pin 5. AF is the number of the alternate function.
See the [README](README.md) for what **Seen**, **Read**, **Others** and **Guess** mean.

## Clocks

The crystal is 6.144 MHz. Stock runs the M7 at 479.232 MHz (crystal / 3 * 468 / 2), the buses at
half and a quarter of that. PLL1's Q output is 192 MHz, for the memory and the SD card. **Seen**

## Power

| Pin | |
|---|---|
| PJ4, PG3, PJ8 | high: power for parts of the board. Stock switches them on in this order, 20 ms apart, and off in its sleep mode |
| PD4 | low: the second chip runs. High: it is held in reset |
| PI8 | the power button |
| PB15 | high switches on the 5 V for USB gear, as stock's code uses it. **Read** |

**Read**, except that PJ4, PG3 and PJ8 high with PD4 low works: **Seen**.

USB needs at least one of PG3 and PJ8, or one of the smaller settings we changed at the same
time. We didn't find out which. PWR_CR3's USB voltage detector is on in stock.

The charger is on I2C1 at 0x6B, on the same wires as the sound chip. It looks like a TI BQ25620
or BQ25622. **Guess**, from the address and registers. A wrong write changes how the battery
charges.

The power button reads low while down. **Read**

To turn off, stock sets the low four bits of the charger's register 0x18 to `0010`: ship mode,
which disconnects the battery. With USB power it doesn't, and restarts into a charging state
instead. **Read** On battery it works from our own program too, and the power button then turns
the bento on again. **Seen** Stock takes USB power as there when the charger's USB voltage
(0x2C) reads above 4000, about 4 V. **Read** By the chip's datasheet, USB power or its QON pin end ship mode, and reset
its registers. The power button is probably on that pin. **Guess**

The charger's meter also gives the battery's current (0x2A): positive into the battery,
negative out of it, in steps of 4 mA from bit 2 up, two's complement. It needs nothing more
than the meter being on (0x26). It reads zero while charging is switched off, and while USB
power can't carry the load alone. **Read** (the datasheet) Charging current has been read on the
bento, current going out not yet.

## Charging

What stock sends the charger at every start: **Read**

- 240 mA charge current while running, a voltage limit kept in a backup register (4.1 V unless
  changed, 4.4 V is its other choice), 1.5 A from USB.
- Charging is off while it sets up, and on about a minute later if the voltage meter sees a
  battery. The charger's watchdog is off.
- The battery's temperature sensor is ignored. There seems to be none: the sensor input reads
  85.2 % (**Seen**), which is what the datasheet's resistors, 5.23 and 30.1 kOhm, give without
  one. Unless it is ignored, the charger takes that for too cold and doesn't charge. **Seen**
- The chip says it is a BQ25620 (0x38 reads 02). **Seen**

In ship mode the charger forgets all of it, so when USB power comes it starts with the chip's
defaults: 1040 mA up to 4.2 V, with the temperature sensor counting (from the datasheet). The
bootloader then sends its own settings, with the sensor ignored. **Read** That would explain
the manual saying it charges much faster when off. **Guess**

After USB is plugged in, the charger can change its limit for the USB current by itself: 500 mA
after plugging in while off, 3200 mA after plugging in again while on. **Seen**

## How the bootloader starts the app

It calls the reset vector at 0x08040000 as a function, with its own clocks and peripherals
still set up. Stock's app resets them itself. **Read**

The low byte of RTC backup register 0 is its "start mode". 2, or 0 without the power button,
make it wait for the button. It checks on every start whether the button is held for 5 s,
and then shows its menu. **Read**

It looks only at that low byte. Stock writes 0 there before it turns off, so plugging in USB
doesn't start it. **Read** With 1 left there, USB power starts the app. **Seen** The next three
backup registers hold charger settings. **Read**

## Memory

128 MB at 0xC0000000, 32 bits wide, 96 MHz. All of it tested. **Seen**

Pins, all AF12: PD0 PD1 PD8-10 PD14 PD15, PE0 PE1 PE7-15, PF0-5 PF11-15, PG0-2 PG4 PG5 PG8
PG15, PH2 PH3 PH5-15, PI0-7 PI9 PI10. PG8 is its clock.

## Screen

- ST7703 type controller on DSI, two lanes, 16 bit colour. It gives its ID as 38 21 1F. **Seen**
- 600 x 1280 pixels, but only columns 60 to 539 are visible, and the last row isn't. **Seen**
- It is mounted sideways. Hold the bento normally and the picture is 1280 wide, 480 high: x = 0 is
  the panel's last row, y = 0 its column 60. **Seen**
- 32 pictures a second, with 17 empty rows before the picture and 18 after it. With 4 and 31, as
  in microSD Mode, the last row shows the wrong colour. **Seen**

| Pin | |
|---|---|
| PJ5 | reset, low |
| PJ6 | backlight, TIM8 channel 2, AF3 |
| PJ1 | low during the screen's reset, probably to choose the touch chip's address. **Guess** |

## The second core (M4)

Both cores start at every reset, and the M4 soon goes into a deep sleep (stop mode, waiting for
an event). Without flashing anything, it can be made to run your own code. **Seen** on 2026-12-26
with stock 1.7.7's code for it:

- Asleep, it has the address it will go back to on its stack: 0x3003BCDC holds 0x081171CF. That
  memory (D2 SRAM, 0x30000000 to 0x30047FFF) is shared, and the M7 can write it after switching
  its clocks on (bits 29 to 31 of RCC AHB2ENR). Write the address of your code there instead.
- Then wake it: set bit 16 of the event mask at 0x580000E4 (EXTI line 80 for the M4, 0 after a
  reset) and execute `sev` on the M7. Without that bit, neither `sev` nor releasing a hardware
  semaphore it had asked to hear of woke it.
- A restart of the chip restarts the M4 too, so it is back in stock's code.
- D2 SRAM keeps its content through restarts, so what stock's running app left there is still there
  afterwards. Only being properly off clears it. **Seen**
- With its instruction cache (ART) on, code in the main memory runs more than twice as fast.
- It can't reach the M7's DTCM. It can drive the blitter (DMA2D) by itself, writing into the
  external memory while the M7 reads from it. A 1280x480 page of boxes and letters, turned for
  the panel, then takes about 21 ms, against 69 ms or more with the M4 writing each pixel.
- Stock's picture is one byte a pixel: 4 bits of brightness and 4 that pick one of 16 colours
  (**Read**, from its screenshot code). So it has 16 steps for smooth edges. Which of its
  drawings use them isn't known.

How the stock main app draws, from reading its code, not tested: the M4 draws the interface,
mostly with the blitter, and changes pictures at a line interrupt of the display controller. It
seems to keep two pictures. The sound is left to the M7.

Neither core of stock 1.7.7 sleeps while it runs, from reading its code, not measured: the M7's
code has no `wfi` or `wfe` at all, and the M4's only has them for the deep sleep at start.

An M4 that only waits in a loop at 240 MHz costs about 0.1 W more than one asleep in stock's code:
715 against 735 mA from USB, on a mostly still screen, measured twice each. **Seen** 2026-12-27.

## Touch

GT911 at 0x5D on I2C4: PB8 clock AF6, PD13 data AF4. Nothing else is on that bus. It reports a
size of 480 x 1280 and up to five fingers. Its first number runs down the picture, its second from
right to left. **Seen**

It keeps settings of its own when the power is off, so better not write to them.

## Sound

PCM3168A at 0x44 on I2C1 (PB6 clock, PB7 data, both AF4). 48 kHz, eight samples of 32 bits for
each moment, 12.288 MHz from PLL2. **Seen**

| Pin | |
|---|---|
| PE2 | master clock. SAI1 A, AF6, like the next three |
| PE4 | start of each moment |
| PE5 | bit clock |
| PB2 | samples to the outputs |
| PE3 | probably the inputs, SAI1 B. **Guess** |
| PD11, PG10 | SAI2 A sends to the second chip, SAI2 B receives from it, see [second-chip.md](second-chip.md#sound-between-the-chips). **Read** |
| PI14 | low resets the sound chip |

It is the biggest single user of power that we found. Measured from USB at about 4.9 V, battery
full, screen at 50%: 534 mA before it is first set up, about 850 with it playing silence as stock
sets it up, about 700 with its six inputs in power save (0x70 in its register 0x52). It stays on
through restarts, until the bento is properly off, or until its outputs are put in power save too
(0xF0 in 0x42, then 43 ms more of its clocks): 544 mA. The backlight takes about 95 mA at 50% and 190
at 100%. **Seen** 2026-12-28

Order of the eight outputs: headphones left and right, then left and right of Out 1, Out 2 and
Out 3. **Seen**

**Pulling PI14 low while USB runs kills USB** within half a second. It seems to reset the USB chip
as well. **Seen**

## SD card

SDMMC1, all AF12: PC8-PC11 data, PC12 clock, PD2 command. PI12 is low when a card is in. Always
3.3 V. At 24 MHz over four wires it reads 7.7 to 9.3 MB/s. **Seen**

## USB

USB1_OTG_HS with an external USB chip on ULPI, which brings the 60 MHz clock. All AF10: PA5 clock,
PI11 direction, PC0 stop, PH4 next, and data 0 to 7 on PA3 PB0 PB1 PB10 PB11 PB12 PB13 PB5. **Seen**

Stock appears on a PC as 368e:000e "bento".

## The second chip

SPI1: PG11 clock, PD7 out, PG9 in, PA4 select, all AF5. See [second-chip.md](second-chip.md).

## MIDI

All **Read**, none tried. Stock does MIDI on the M4.

- Four serial ports at 31250 baud, each with a pin in and a pin out:

  | Serial port | Out | In |
  |---|---|---|
  | USART6 | PG14 (AF7) | PC7 (AF7) |
  | USART2 | PD5 (AF7) | PD6 (AF7) |
  | UART7 | PA15 (AF11) | PB3 (AF11) |
  | USART1 | PB14 (AF4) | PA10 (AF7) |

- Stock's "MIDI type" setting (A or B) switches the outputs in pairs: either PG14 and PA15
  drive and PD5 and PB14 are let go, or the other way round. Which pair is which type, and
  which port is which jack, isn't known.
- A USB controller goes to the chip's second USB controller (USB2, on PA11 and PA12), as a
  host. PB15 seems to switch the 5 V that powers it.

