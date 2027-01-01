#!/usr/bin/env python3
"""Run the finished image in a CPU emulator, before any real bento sees it.

  .venv/bin/python tests/emulate.py [test name ...]

It starts at stock's M7 reset vector with "boot to disk mode" set, so stock's own
code makes the jump into our slot. A simulated PC then talks to Shokado over a
simulated USB core. The register behaviour is our reading of ST's manual: passing
here does NOT prove it works on the device. It does prove what our code writes.
"""

import concurrent.futures
import contextlib
import functools
import io
import json
import math
import os
import random
import re
import struct
import sys
import time
import traceback
import zlib
from pathlib import Path

from unicorn import UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE
from unicorn import (
    UC_HOOK_MEM_INVALID,
    UC_MEM_READ,
    UC_MODE_MCLASS,
    UC_MODE_THUMB,
    Uc,
    UcError,
)
from unicorn.arm_const import (
    UC_ARM_REG_PC,
    UC_ARM_REG_SP,
    UC_ARM_REG_XPSR,
    UC_CPU_ARM_CORTEX_M7,
)

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
import exfat_image
import image
import shokado
import stock_screen
from second_core import SHARED, SHARED_LEN, SecondCore

FLASH, APP, APP_LEN = (
    0x08000000,
    image.FLASH_BASE,
    image.APP_LEN,
)  # we are stock's main app now
# What the battery charger may be sent, register and bytes. Written out here again, so a
# change in the firmware fails until someone changes this too.
CHARGER_SET_UP = [bytes.fromhex(m) for m in "19c1 1680 151c 1407 174f 1abd".split()]
CHARGER_SET_UP += [
    bytes.fromhex(m) for m in "02c000 04d00c 06b004 08e00b 0e000b 268000".split()
]
USB_LIMIT = bytes.fromhex("b004")  # 1.5 A
CHARGER_ONCE_BATTERY = [bytes.fromhex("08200d"), bytes.fromhex("16a0")]
RCC, USB, FLASH_REGS = 0x58024400, 0x40040000, 0x52002000
# Where a crash leaves its reason (firmware/src/crash.rs), in the RAM of the D3 domain.
CRASH_RECORD, FAULT_MAGIC, ALIVE_MAGIC = 0x38000000, 0x53484B46, 0x53484B41
# There too: stay on the ready screen, which most tests want.
DEV_MODE, DEV_MARK = 0x38000108, 0x53484B44
SYST_CVR, CFSR, AIRCR, BKP0 = 0xE000E018, 0xE000ED28, 0xE000ED0C, 0x58004050
IWDG = 0x58004800
GPIOD, GPIOG, GPIOJ, PWR = 0x58020C00, 0x58021800, 0x58022400, 0x58024800
PWR_CR3, PWR_D3CR = PWR + 0xC, PWR + 0x18
CR3_BEFORE = 0x00010002
# After a cold start: the supply isn't set up. And what our setup makes of it.
CR3_COLD, CR3_SET_UP = 0x00000046, 0x00000042
# Pins we may drive, in the order they go high. PD4 must stay low, except while off.
POWER_PINS = [(GPIOJ, 4), (GPIOG, 3), (GPIOJ, 8)]
LINK_PINS = [(GPIOG, 9), (GPIOG, 11), (GPIOD, 7), (0x58020000, 4)]
# What stock's disk mode writes: divide by, multiply, bus dividers.
STOCK_CLOCK = {
    0x28: 0x32,
    0x2C: 0x70004,
    0x30: 0x010403D3 | 0x200,
    0x18: 0x48,
    0x1C: 0x440,
    0x20: 0x40,
}
MPU_RNR, MPU_RASR = 0xE000ED98, 0xE000EDA0
MPU_CTRL = 0xE000ED94
DSI, LTDC, TIM8 = 0x50000000, 0x50001000, 0x40010400
TIM6 = 0x40001000
# Our only interrupt, TIM6's (allowed on 2026-12-30): the timer's registers that
# start it, and in the processor the interrupt controller's words that turn all others off
# and this one on, and the one that drops a waiting PendSV or SysTick.
# The MIDI inputs (midi.rs, the user's OK of 2026-12-30): four serial ports that only
# listen, their four pins and clocks.
MIDI_PORTS = (0x40004400, 0x40007800, 0x40011000, 0x40011400)
MIDI_PINS = {"A": [10], "B": [3], "C": [7], "D": [6]}
# The controller's USB port (usb_host.rs, #58, the user's OK of 2026-12-30): the chip's
# second USB controller, its clock in AHB1ENR, PA11 and PA12, and PB15, which switches the
# 5 V for what is plugged in. PB15 may only be high while that controller has its clock.
USB2, USB2_ON = 0x40080000, 1 << 27
USB2_PINS = {"A": [11, 12], "B": [15]}
TICK_TIMER = {TIM6, TIM6 + 0x0C, TIM6 + 0x10, TIM6 + 0x2C}
TICK_INTERRUPT = (
    {0xE000E104, 0xE000ED04}
    | {0xE000E180 + 4 * word for word in range(8)}
    | {0xE000E280 + 4 * word for word in range(8)}
)
FMC, SDRAM = 0x52004000, 0xC0000000
ADC3, SYSTEM_MEMORY = 0x58026000, 0x1FF00000
IMAGE_START = 0x24010000  # where a loaded build runs
FAST_NOTE = 0x2400FFF0  # says that its code for the fast memory is there
# Flags, control, sampling time, inputs, what to read next, clock and sensor.
TEMPERATURE = [
    ADC3 + register for register in (0x000, 0x008, 0x018, 0x01C, 0x030, 0x308)
]
SECOND_PICTURE, PICTURE_BYTES = 0xC4800000, 1280 * 480 * 2
I2C1, I2C4 = 0x40005400, 0x58001C00
SPI1 = 0x40013000
SDMMC1, GPIOC = 0x52007000, 0x58020800
GPIOB, GPIOI = 0x58020400, 0x58022000
SAI1, DMA2, DMAMUX = 0x40015800, 0x40020400, 0x40020800
MEMORY_PINS = {
    "D": 0xC703,
    "E": 0xFF83,
    "F": 0xF83F,
    "G": 0x8137,
    "H": 0xFFEC,
    "I": 0x06FF,
}
MEMORY = image.MEMORY  # where a build loaded over USB runs
CHIP_ID = bytes([0x24, 0x04, 0x07, 0x00])

EXTI_C2EMR3, MAILBOX = (
    0x580000E4,
    0x3003FF00,
)  # events for the M4, and what the cores share
M7_EVENT = 1 << 16

GPIO_BASE = 0x58020000
PORTS = "ABCDEFGHIJK"
ULPI = {"A": [3, 5], "B": [0, 1, 5, 10, 11, 12, 13], "C": [0], "H": [4], "I": [11]}


IT_BITS = 0x0600FC00


def conditional_ends(code, base):
    """What comes after each conditional block with a load or store. Unicorn doesn't leave
    such a block properly when we handle the access, and then calls a later branch
    invalid. If the block ends in a return, or a conditional jump comes right after it,
    then after it is too late, so then also the rest of the block after the access. Bytes that only look like such a block are harmless:
    nothing runs there. Not too many of these, they make the emulator slow."""
    halves = struct.unpack(f"<{len(code) // 2}H", code[: len(code) // 2 * 2])
    ends = set()
    for start, it in enumerate(halves):
        if it >> 8 != 0xBF or it & 15 == 0:
            continue
        at, rest = start + 1, []
        for _ in range(4 - ((it & -it).bit_length() - 1)):
            if at >= len(halves):
                break
            op = halves[at]
            if rest:
                rest.append(base + at * 2)
            if op >> 11 >= 0x1D:
                access = (
                    op >> 9 in (0x74, 0x76, 0x7C) and op & 15 != 13
                )  # 13: the stack
                leaves = op >> 11 == 0x1E and halves[at + 1] >> 15 or op == 0xE8BD
                at += 2
            else:
                access = 0x5 <= op >> 12 <= 0x8
                leaves = op >> 8 in (0xBD, 0x47) or op >> 11 == 0x1C
                at += 1
            if access and not rest:
                rest = [base + at * 2]
        if rest:
            after = halves[at : at + 2]
            jump = len(after) == 2 and (
                after[0] >> 12 == 13
                or after[0] >> 11 == 30
                and after[1] & 0xD000 == 0x8000
            )
            ends |= set(rest if leaves or jump else [])
            ends.add(base + at * 2)
    return sorted(ends)


class TouchChip:
    """The I2C4 port with a GT911 on it. Complains about everything stock doesn't do."""

    def __init__(self, fail):
        self.fail, self.flags, self.left, self.reading, self.refuses = (
            fail,
            0,
            0,
            False,
            False,
        )
        self.sent, self.pointer, self.stop, self.acks = b"", 0, False, 0
        self.memory = bytearray(0x10000)
        self.memory[0x8140:0x814A] = b"911\0" + struct.pack("<HHH", 0x1060, 480, 1280)

    def touch(self, *points):
        for n, (finger, x, y) in enumerate(points):
            self.memory[0x814F + n * 8 : 0x8156 + n * 8] = struct.pack(
                "<BHHH", finger, x, y, 20
            )
        self.memory[0x814E] = 0x80 | len(points)

    def read(self, reg):
        if reg == 0x18:
            return self.flags
        if reg == 0x24:
            value = self.memory[self.pointer]
            self.pointer, self.left = self.pointer + 1, self.left - 1
            self.update()
            return value
        return None

    def write(self, reg, value):
        if reg == 0 and not value & 1:
            self.flags = 0
        elif reg == 0x04 and value >> 13 & 1:
            if value & 0x3FF != 0x5D << 1:
                self.fail(f"talks to I2C address {value >> 1 & 0x7F:02x}")
            self.reading, self.left = bool(value >> 10 & 1), value >> 16 & 0xFF
            self.stop, self.flags, self.sent = bool(value >> 25 & 1), 0, b""
            if self.refuses:
                self.flags = 1 << 4 | 1 << 5
            else:
                self.update()
        elif reg == 0x28:
            self.sent += bytes([value])
            self.left -= 1
            if not self.left:
                self.pointer = int.from_bytes(self.sent[:2], "big")
                if len(self.sent) > 2:
                    if self.sent != b"\x81\x4e\0":
                        self.fail(f"writes to the touch chip: {self.sent.hex()}")
                    self.memory[0x814E] = 0
                    self.acks += 1
            self.update()
        elif reg == 0x1C:
            self.flags &= ~value

    def update(self):
        if self.left:
            self.flags = 1 << 2 if self.reading else 1 << 1
        else:
            self.flags = 1 << 5 if self.stop else 1 << 6


def link_checksum(data):
    """Like a CRC-32, but the shift keeps the top bit. test_controls compares it with stock."""
    c = 0xFFFFFFFF
    for byte in data:
        c ^= byte
        for _ in range(8):
            c = (c >> 1 | c & 0x80000000) ^ (0xEDB88320 if c & 1 else 0)
    return ~c & 0xFFFFFFFF


def link_speed(regs):
    """Bits per second on SPI1, from the crystal through PLL1's Q or PLL2's P output."""
    source = regs.get(RCC + 0x50, 0) >> 12 & 7
    before, dividers, at = {0: (4, 0x30, 16), 1: (12, 0x38, 9)}[source]
    vco = (
        6.144e6
        / (regs[RCC + 0x28] >> before & 0x3F)
        * ((regs[RCC + dividers] & 0x1FF) + 1)
    )
    return (
        vco
        / ((regs[RCC + dividers] >> at & 0x7F) + 1)
        / (2 << (regs[SPI1 + 8] >> 28 & 7))
    )


@functools.cache
def button_lights():
    return stock_screen.button_lights()


class SecondChip:
    """The SPI1 port with the second chip on it. Takes the message for the lights, and
    answers the question of a patched bento2.bin if `memory` is set: {address: 32 bytes,
    or None to refuse}."""

    def __init__(self, bento):
        self.bento, self.lights, self.count, self.damage = bento, None, 0, 0
        self.silent, self.last, self.fresh = False, -1, 0
        self.sent, self.answer, self.active, self.waited = b"", b"", False, []
        # Read now: an emulator started while ours runs can stop ours.
        self.button_lights = button_lights()
        self.memory, self.peeked = {}, None
        self.version = 15  # stock's
        # Since when it runs, after we held it in reset.
        self.held, self.started = False, None
        self.set()

    def hold(self, high):
        """PD4 changed. When it starts, all link pins high for 250 ms would keep it in its
        own bootloader, so they must be low."""
        if self.held and not high:
            self.started = self.bento.seconds
            for port, pin in LINK_PINS:
                if self.bento.regs[port] >> pin * 2 & 3 != 1 or self.bento.level(
                    port, pin
                ):
                    self.bento.fail("a link pin isn't low when the second chip starts")
        self.held = high

    def set(self, buttons=(), knobs=(0,) * 8, pads=None):
        bits = sum(0x8000 >> n for n in buttons)
        pads = [(pads or {}).get(n, 0) for n in range(16)]
        self.controls = struct.pack("<HHHHH8h16HH", 3, 60, 0, 0, bits, *knobs, *pads, 0)
        self.controls = self.controls.ljust(68, b"\0")

    def read(self, reg):
        b = self.bento
        if reg == 0x14:
            if not self.active or self.silent:
                return 0
            left = len(self.sent) - (72 - len(self.answer))
            return (left > 0) | (len(self.sent) < 72) << 1 | (not self.answer) << 3
        if reg == 0x30:
            if len(self.sent) <= 72 - len(self.answer):
                b.fail("reads a byte that isn't there")
                return 0
            value, self.answer = self.answer[0], self.answer[1:]
            return value
        return None

    def write(self, reg, value, size):
        b = self.bento
        if reg == 0x20:
            if size != 1:
                b.fail("must send single bytes")
            self.sent += bytes([value & 0xFF])
            if len(self.sent) - (72 - len(self.answer)) > 16:
                b.fail("more bytes than the port can hold")
        elif reg == 0:
            if value >> 9 & 1 and not self.active:
                if self.held:
                    b.fail("talks to the second chip while holding it in reset")
                if self.started is not None and b.seconds - self.started < 0.25:
                    b.fail("talks to the second chip while it starts")
                if b.regs.get(SPI1 + 4) != 72 or not value & 1:
                    b.fail("transfer started wrong")
                self.waited.append(b.seconds - self.last)
                if self.waited[-1] > 0.1:
                    self.fresh = 4
                # The real one fills in its counter after the checksum.
                reply = self.peeked or self.controls
                data = reply + struct.pack("<I", link_checksum(reply))
                data = data[:4] + struct.pack("<H", self.version) + data[6:]
                if self.damage:
                    self.damage -= 1
                    data = data[1:] + b"\0"
                elif self.fresh:
                    # It started over: first it only listens, then it has nothing to say.
                    data = bytes(68) + struct.pack("<I", link_checksum(bytes(68)))
                    data = (
                        data
                        if self.fresh < 4
                        else bytes(68) + bytes.fromhex("491e4001")
                    )
                    self.fresh -= 1
                self.sent, self.answer, self.active = b"", data, True
            elif not value & 1 and self.active:
                self.active, self.last = False, b.seconds
                if not self.silent:
                    self.take(self.sent)

    def take(self, m):
        self.peeked = None
        if len(m) == 72 and m[:4] == b"\x01\x5a\x04\0":
            return self.question(m)
        kind, length, _, _, brightness, on = struct.unpack_from("<HHHHII", m)
        if (
            len(m) != 72
            or (kind, length) != (2, 66)
            or brightness > 1000
            or any(m[64:68])
        ):
            self.bento.fail(f"not a message for the lights: {m.hex()}")
        if link_checksum(m[:68]) != struct.unpack_from("<I", m, 68)[0]:
            self.bento.fail("wrong checksum to the second chip")
        colors = [m[16 + n] << 16 | m[32 + n] << 8 | m[48 + n] for n in range(16)]
        on = [n for n in range(32) if on << n & 0x80000000]
        self.lights = (
            sorted(self.button_lights.index(n) for n in on if n < 16),
            {n - 16: colors[n - 16] for n in on if n > 15},
        )
        self.count += 1

    def question(self, m):
        if link_checksum(m[:68]) != struct.unpack_from("<I", m, 68)[0]:
            self.bento.fail("wrong checksum to the second chip")
        address = struct.unpack_from("<I", m, 8)[0]
        if (
            address in self.memory
        ):  # stock's bento2.bin, or a bad address: a normal reply
            data = self.memory[address]
            status = 0x52440002 if data is None else 0x52440001
            self.peeked = (
                self.controls[:26] + (data or bytes(32)) + self.controls[58:60]
            )
            self.peeked += struct.pack("<II", address, status)


class SdCard:
    """The SDMMC1 port with a 32 GB card. Complains about everything but reading, and about
    writing too unless a test makes it writable."""

    SIZE = 0xEE7F
    ADDRESS = 0xAAAA0000

    def __init__(self, bento):
        self.b, self.inserted, self.blocks, self.reads = bento, True, {}, 0
        self.status, self.answer, self.wires, self.special = 0, [0] * 4, 1, False
        self.state, self.tries, self.commands, self.ends = "idle", 0, [], None
        self.pull_after = self.damage = self.differ = None
        self.writable, self.written, self.busy = False, [], 0
        self.card_mode = False  # set by the test of microSD mode
        table, boot = bytearray(512), bytearray(512)
        table[446:462] = struct.pack("<BxxxBxxxII", 0, 7, 2048, 60000000)
        boot[3:11] = b"EXFAT   "
        table[510:] = boot[510:] = b"\x55\xaa"
        self.blocks = {0: bytes(table), 2048: bytes(boot)}

    def content(self, block, count):
        return bytearray(
            b"".join(
                self.blocks.get(n) or struct.pack("<I", n) * 128
                for n in range(block, block + count)
            )
        )

    def read(self, reg):
        if reg == 0x34:
            if self.ends and self.b.seconds >= self.ends[0]:
                self.status |= self.ends[1]
                self.ends = None
            return self.status
        if 0x14 <= reg < 0x24:
            return self.answer[(reg - 0x14) // 4]
        return None

    def write(self, reg, value, size):
        b = self.b
        if reg == 0x38:
            self.status &= ~value
        elif reg == 0x2C and value & 1:
            b.fail("starts data without a command")
        elif reg == 0x80:
            b.fail("writes data to the card")
        elif reg == 0x0C and value >> 12 & 1:
            self.command(value & 0x3F, value)

    def speed(self):
        r = self.b.regs
        vco = 6.144e6 / (r[RCC + 0x28] >> 4 & 0x3F) * ((r[RCC + 0x30] & 0x1FF) + 1)
        return vco / ((r[RCC + 0x30] >> 16 & 0x7F) + 1) / 2 / (r[SDMMC1 + 4] & 0x3FF)

    def command(self, n, value):
        b, argument = self.b, self.b.regs.get(SDMMC1 + 8, 0)
        special, self.special = self.special, False
        self.commands.append(n)
        name = ("A" if special else "") + str(n)
        allowed = ("0", "2", "3", "7", "8", "9", "12", "13", "18", "55", "A6", "A41")
        if name not in allowed + (("24", "25") if self.writable else ()):
            b.fail(f"sends command {name} to the card")
        if self.ends and name != "12":
            b.fail(f"sends command {name} while data is on its way")
        if b.regs.get(SDMMC1) != 3 or self.speed() > (
            400e3 if self.state != "ready" else 25e6
        ):
            b.fail(f"command {name} at {self.speed():.0f} Hz")
        if not self.inserted:
            self.status |= 1 << 2
            return
        want = {"0": 0, "2": 3, "9": 3}.get(name, 1)
        if value >> 8 & 3 != want:
            b.fail(f"expects the wrong answer to command {name}")
        self.status |= 1 << 7 if n == 0 else 1 << 6
        if n == 0:
            self.state, self.wires, self.tries = "idle", 1, 0
        elif n == 8:
            self.answer[0] = argument & 0xFFF
        elif n == 55:
            self.special = True
            if argument != (0 if self.state == "idle" else self.ADDRESS):
                b.fail("wrong card address")
        elif name == "A41":
            if argument != 0x40300000:
                b.fail(f"asks for the wrong voltage: {argument:08x}")
            self.tries += 1
            self.answer[0] = 0xC0FF8000 if self.tries > 3 else 0x00FF8000
            self.status = self.status & ~(1 << 6) | 1  # it has no checksum
        elif n == 2:
            self.answer = [0x03534453, 0x44333247, 0x80123456, 0x7800C700]
        elif n == 3:
            self.answer[0] = self.ADDRESS | 0x500
        elif n == 9:
            self.answer = [0x400E0032, 0x5B590000, self.SIZE << 16 | 0x7F80, 0x0A404000]
        elif n == 7:
            self.state = "ready"
        elif name == "A6":
            self.wires = {0: 1, 2: 4}[argument]
        elif n == 13:
            # After a write it is busy for a while.
            self.answer[0] = 0xE00 if self.busy else 0x900
            self.busy = max(self.busy - 1, 0)
        elif n == 12:
            if not value >> 7 & 1:
                b.fail("stops wrong")
            self.ends = None
        elif n == 18:
            self.start_read(argument, value)
        elif n == 24:
            self.answer[0] = 0x900
            self.start_write(argument, value)
        elif n == 25:
            self.answer[0] = 0x900
            self.start_many(argument, value)

    def start_write(self, block, value):
        r, uc = self.b.regs, self.b.uc
        length, source = r[SDMMC1 + 0x28], r[SDMMC1 + 0x58]
        wires = 4 if r[SDMMC1 + 4] >> 14 & 3 == 1 else 1
        if (
            wires != self.wires
            or r[SDMMC1 + 0x2C] != 0x90
            or r[SDMMC1 + 0x50] != 1
            or not value >> 6 & 1
        ):
            self.b.fail("write set up wrong")
        if length != 512 or source % 4 or not 0x24000000 <= source <= 0x2400F000 - 512:
            self.b.fail(f"writes {length} bytes from {source:08x}")
        if block == 0:
            self.b.fail("writes over the partition table")
        self.blocks[block] = bytes(uc.mem_read(source, 512))
        self.written.append(block)
        self.busy = 2
        self.ends = (self.b.seconds + length * 8 / wires / self.speed(), 1 << 8)

    def start_many(self, block, value):
        """Many blocks at once: saving, and the computer's writes in microSD mode, which
        alone may write block 0."""
        r, uc = self.b.regs, self.b.uc
        length, source = r[SDMMC1 + 0x28], r[SDMMC1 + 0x58]
        wires = 4 if r[SDMMC1 + 4] >> 14 & 3 == 1 else 1
        if (
            wires != self.wires
            or r[SDMMC1 + 0x2C] != 0x90
            or r[SDMMC1 + 0x50] != 1
            or not value >> 6 & 1
        ):
            self.b.fail("write set up wrong")
        internal = 0x24000000 <= source and source + length <= 0x2400F000
        big = 0xC0000000 <= source and source + length <= 0xC8000000
        allowed = internal or (big and not self.card_mode)
        if not length or length % 512 or source % 4 or not allowed:
            self.b.fail(f"writes {length} bytes from {source:08x}")
        if not self.card_mode and (block == 0 or length > 128 * 512):
            self.b.fail(f"saves {length} bytes at block {block}")
        for n in range(length // 512):
            self.blocks[block + n] = bytes(uc.mem_read(source + n * 512, 512))
            self.written.append(block + n)
        self.busy = 2
        self.ends = (self.b.seconds + length * 8 / wires / self.speed(), 1 << 8)

    def start_read(self, block, value):
        r, uc = self.b.regs, self.b.uc
        length, to = r[SDMMC1 + 0x28], r[SDMMC1 + 0x58]
        wires = 4 if r[SDMMC1 + 4] >> 14 & 3 == 1 else 1
        if (
            wires != self.wires
            or r[SDMMC1 + 0x2C] != 0x92
            or r[SDMMC1 + 0x50] != 1
            or not value >> 6 & 1
        ):
            self.b.fail("read set up wrong")
        if (
            length % 512
            or to % 4
            or not (
                0x24000000 <= to
                and to + length <= 0x2400F000
                or 0xC0200000 <= to
                and to + length <= 0xC4200000
                or 0xC4A00000 <= to
                and to + length <= 0xC4A10000
            )
        ):
            self.b.fail(f"{length} bytes to {to:08x}")
        self.reads += 1
        took = length * 8 / wires / self.speed()
        if self.pull_after == self.reads:
            self.inserted, self.ends = False, (self.b.seconds + 0.5, 1 << 3)
            return
        data = self.content(block, length // 512)
        if self.differ == self.reads:
            data[-1] ^= 1
        uc.mem_write(to, bytes(data))
        self.ends = (
            self.b.seconds + took,
            1 << 1 if self.damage == self.reads else 1 << 8,
        )


class AudioChip:
    """The I2C1 port with a PCM3168A on it, and the battery charger, which may only be sent
    what the user allowed. Then the sound port and DMA, which play from memory in the emulator's time."""

    def __init__(self, bento):
        self.b, self.settings, self.flags, self.left, self.sent = bento, [], 0, 0, b""
        self.stuck = self.refuses = False
        self.messages, self.started, self.released = 0, None, None
        self.asleep = None  # since when
        self.half, self.played, self.clear, self.heard = 0, 0, 0, []
        # The charger's register 0x18, and everything written to the charger. The meter
        # reads about 3.8 V, and the status says "charging".
        self.charger, self.charger_writes, self.to_charger = 0x54, [], None
        self.meter, self.status, self.reply, self.register = 0x0F00, 0x08, b"", None
        self.usb_meter, self.charger_silent = 0, False
        self.usb_limit = USB_LIMIT

    def wires(self):
        """PB6 and PB7. Both have a resistor that pulls them up."""
        return 0x40 if self.stuck else 0xC0

    def read(self, reg):
        if reg == 0x24 and self.to_charger == "read":
            value, self.reply = self.reply[0], self.reply[1:]
            self.flags = 1 << 2 if self.reply else 1 << 5
            return value
        return self.flags if reg == 0x18 else None

    def charger_message(self, value):
        length, reads, stops = value >> 16 & 0xFF, value >> 10 & 1, value >> 25 & 1
        registers = {
            0x18: bytes([self.charger]),
            0x1E: bytes([self.status]),
            0x30: struct.pack("<H", self.meter),
        }
        registers[0x2A] = bytes(2)  # the battery's current: none
        registers[0x2C] = struct.pack("<H", self.usb_meter)
        registers[0x06] = self.usb_limit
        # Everything but 0x20 to 0x22, which reading clears.
        registers |= {0x02: bytes(range(0x02, 0x20)), 0x23: bytes(range(0x23, 0x39))}
        if self.charger_silent:
            self.to_charger, self.flags = None, 1 << 4 | 1 << 5
        elif reads:
            reply = registers.get(self.register, b"")
            if not stops or length != len(reply):
                self.b.fail(f"reads {length} bytes of charger register {self.register}")
            self.to_charger, self.reply, self.flags = "read", reply, 1 << 2
        else:
            # A read starts by sending the register, without a stop.
            self.to_charger, self.flags, self.sent, self.left = (
                "write" if stops else "ask",
                1 << 1,
                b"",
                length,
            )

    def charger_byte(self, value):
        self.sent, self.left = self.sent + bytes([value]), self.left - 1
        if self.left:
            self.flags = 1 << 1
        elif self.to_charger == "ask":
            if len(self.sent) != 1:
                self.b.fail(f"asks the charger with {self.sent.hex()}")
            self.register, self.flags = self.sent[0], 1 << 6
        else:
            battery = (self.meter >> 1) * 1.99 >= 1000
            allowed = CHARGER_SET_UP + (CHARGER_ONCE_BATTERY if battery else [])
            allowed.append(bytes([0x18, self.charger & 0xF0 | 2]))
            # Taking the request back, only while there is one.
            if self.charger & 3:
                allowed.append(bytes([0x18, self.charger & 0xF0]))
            if self.sent not in allowed:
                self.b.fail(f"writes {self.sent.hex()} to the charger")
            self.charger_writes.append(self.sent)
            if self.sent[0] == 0x18:
                self.charger = self.sent[1]
            if self.sent[0] == 0x06:
                self.usb_limit = self.sent[1:]
            self.flags = 1 << 5

    def write(self, reg, value):
        b = self.b
        if reg == 0 and not value & 1:
            self.flags = 0
        elif reg == 0x04 and value >> 13 & 1 and value & 0x3FF == 0x6B << 1:
            self.charger_message(value)
        elif reg == 0x28 and self.to_charger in ("write", "ask"):
            self.charger_byte(value)
        elif reg == 0x04 and value >> 13 & 1:
            self.to_charger = None
            self.messages += 1
            if value & 0x7FF != 0x44 << 1:
                b.fail(
                    f"talks to I2C address {value >> 1 & 0x7F:02x} on the charger's bus"
                )
            if value >> 16 & 0xFF != 2 or not value >> 25 & 1:
                b.fail("not a message with one setting")
            if self.stuck:
                b.fail("sends although the wires are busy")
            ready = max(self.released or 1e9, self.started or 1e9) + 3846 / 12.288e6
            if b.seconds < ready:
                b.fail("the audio chip isn't ready yet")
            self.left, self.sent = 2, b""
            self.flags = 1 << 4 | 1 << 5 if self.refuses else 1 << 1
        elif reg == 0x28:
            self.sent, self.left = self.sent + bytes([value]), self.left - 1
            if not self.left:
                self.settings.append(tuple(self.sent))
                if self.sent[0] == 0x42:
                    self.asleep = b.seconds if self.sent[1] else None
                self.flags = 1 << 5
        elif reg == 0x1C:
            self.flags &= ~value

    def reset_pin(self, high):
        self.released = self.b.seconds if high else None
        if not high and self.b.regs.get(USB + 0x804, 2) & 2 == 0:
            self.b.fail("resets the USB chip while the PC is connected")

    def running(self):
        r = self.b.regs
        return r.get(SAI1 + 4, 0) >> 16 & 3 == 3 and r.get(DMA2 + 0x28, 0) & 1

    def update(self):
        """Called often: the time goes on, so pieces of the buffer get played."""
        if not self.running():
            if (
                self.started is not None
                and self.asleep is not None
                and self.b.seconds - self.asleep < 2048 / 48000
            ):
                self.b.fail("stops the audio chip's clocks while it fades out")
            self.started = None
            return
        b = self.b
        words, start = b.regs[DMA2 + 0x2C], b.regs[DMA2 + 0x34]
        if self.started is None:
            self.started, self.half = b.seconds, 0
            self.hear(start, words)
        while b.seconds - self.started >= (self.half + 1) * words / 2 / 8 / 48000:
            self.clear |= 1 << 10 + self.half % 2
            self.half += 1
            self.hear(start, words)

    def hear(self, start, words):
        at = start + self.half % 2 * words * 2
        data = self.b.uc.mem_read(at, words * 2)
        self.heard += struct.iter_unpack("<8i", data)

    def count(self):
        words = self.b.regs.get(DMA2 + 0x2C, 0)
        if self.started is None:
            return words
        return words - int((self.b.seconds - self.started) * 48000 * 8) % words


class Bento:
    def __init__(
        self,
        host=None,
        usb_clock=True,
        tick=6400,
        refuse=None,
        pj4=0,
        chip_from=1,
        stuck_bus=False,
        crystal=True,
        flash_wait=7,
        panel_id=b"\x12\x34\x56",
        cr3=CR3_BEFORE,
        autostart=False,
    ):
        self.regs = {RCC: 0x25, BKP0: 3, 0x5200201C: 0x1BC6AAF0, 0x5C001000: 0x20036450}
        for port in range(11):
            self.regs[GPIO_BASE + port * 0x400] = (
                0xFFFFFFFF  # every pin in its reset state
            )
        self.regs[FLASH_REGS] = 0x30 | flash_wait
        self.regs[PWR_CR3] = cr3
        self.regs[FMC] = 0x30DB
        self.crystal, self.went_high, self.fast, self.seconds = crystal, [], False, 0
        self.stuck_bus, self.noise = stuck_bus, 1
        self.pj4, self.chip_from, self.setup, self.ulpi = pj4, chip_from, 0, {}
        self.panel_id, self.no_dsi, self.screen, self.command_times = (
            panel_id,
            False,
            True,
            [],
        )
        self.memory_on, self.bad_bit, self.touch_chip = (
            False,
            None,
            TouchChip(self.fail),
        )
        self.picture_guard = False
        self.second_core, self.shared_writes = None, set()
        self.second_chip = SecondChip(self)
        self.card = SdCard(self)
        self.audio_chip, self.sound, self.usb_died = AudioChip(self), False, None
        self.power_down = False
        self.usb_clock, self.tick, self.refuse = usb_clock, tick, refuse
        self.host = host(self) if host else None
        self.ep_in = None  # until the PC has connected
        self.ours, self.restarted = True, False
        self.writes, self.cycles, self.fed, self.worst_feed = [], 0, None, 0
        self.irq, self.rx, self.fifo, self.voltage_set = 0, [], [], False
        self.tx = {n: bytearray() for n in range(9)}
        self.done = {n: [] for n in range(9)}
        self.error = self.dumped = None
        self.build = (image.out_dir() / "memory.bin").read_bytes()
        self.earlier_writes = []  # one list for each build that ran before this one

        rng = random.Random(1)
        self.flash = bytearray(rng.randbytes(0x40000) + b"\xff" * 0x1C0000)
        app = (image.out_dir() / "bento1.bin").read_bytes()
        self.flash[0x40000 : 0x40000 + len(app)] = app
        self.flash[0x1E0000:0x1E00E0] = rng.randbytes(224)

        uc = self.uc = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        uc.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M7)
        uc.mem_map(FLASH, 0x200000)
        uc.mem_write(FLASH, bytes(self.flash))
        # The factory's readings of the temperature sensor and of the fixed voltage.
        uc.mem_map(SYSTEM_MEMORY, 0x20000)
        for address, reading in [
            (0x1FF1E820, 12000),
            (0x1FF1E840, 16000),
            (0x1FF1E860, 24000),
        ]:
            uc.mem_write(address, struct.pack("<H", reading))
        for base, size in [
            (0x20000000, 0x20000),
            (0x24000000, 0x80000),
            (0x30000000, 0x48000),
            (CRASH_RECORD, 0x10000),
        ]:
            uc.mem_map(base, size)
        for base, size in [
            (0x40000000, 0x100000),
            (0x50000000, 0x100000),
            (0x51000000, 0x100000),
            (0x52000000, 0x100000),
            (0x58000000, 0x100000),
            (0x5C000000, 0x100000),
            (0xE0000000, 0x100000),
        ]:
            uc.mem_map(base, size)
            uc.hook_add(UC_HOOK_MEM_READ, self.on_read, None, base, base + size - 1)
            uc.hook_add(UC_HOOK_MEM_WRITE, self.on_write, None, base, base + size - 1)
        if not autostart:
            uc.mem_write(DEV_MODE, struct.pack("<II", DEV_MARK, DEV_MARK ^ 0xFFFFFFFF))
        uc.mem_map(0, image.FAST_LEN)  # the fast memory for code, ITCM
        uc.hook_add(UC_HOOK_MEM_WRITE, self.on_fast_write, None, 0, image.FAST_LEN - 1)
        uc.mem_map(SDRAM, 0x8000000)
        uc.hook_add(
            UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE,
            self.on_sdram,
            None,
            SDRAM,
            SDRAM + 0x7FFFFFF,
        )
        uc.hook_add(
            UC_HOOK_MEM_WRITE, self.on_flash_write, None, FLASH, FLASH + 0x1FFFFF
        )
        uc.hook_add(
            UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE,
            self.on_shared,
            None,
            SHARED,
            SHARED + SHARED_LEN - 1,
        )
        uc.hook_add(UC_HOOK_MEM_INVALID, self.on_invalid)
        entry = struct.unpack_from("<I", self.flash, APP + 4 - FLASH)[0] & ~1
        uc.hook_add(UC_HOOK_CODE, self.on_our_reset, None, entry, entry)
        entry = struct.unpack_from("<I", self.build, 4)[0] & ~1
        uc.hook_add(UC_HOOK_CODE, self.on_build_start, None, entry, entry)
        code = bytes(self.flash[APP - FLASH : APP - FLASH + APP_LEN]).rstrip(b"\0")
        self.watch_conditionals(code + bytes(len(code) % 2), APP)
        self.watching_build = False
        if refuse:
            uc.hook_add(
                UC_HOOK_MEM_READ, self.on_refused, None, refuse[0], refuse[1] - 1
            )

    # --- running

    def run(self, limit=900):
        """Until it restarts, or the PC is done. `limit` is in our seconds, not the bento's: it
        only ends a test that hangs. Counting instructions instead makes the emulator five
        times slower."""
        sp, pc = struct.unpack_from("<II", self.flash, 0x40000)
        self.uc.reg_write(UC_ARM_REG_SP, sp)
        try:
            self.uc.emu_start(pc | 1, 0xFFFFFFFE, timeout=limit * 1_000_000)
        except UcError as e:
            pc = self.uc.reg_read(UC_ARM_REG_PC)
            raise AssertionError(f"emulator stopped at {pc:08x}: {e}; {self.error}")
        if self.error:
            raise self.error
        assert self.restarted, f"still running after {self.seconds:.0f} s"
        return self

    def fail(self, text):
        self.error = self.error or AssertionError(text)
        self.uc.emu_stop()

    def level(self, port, pin):
        mode = self.regs[port] >> pin * 2 & 3
        outside = self.pj4 if (port, pin) == (GPIOJ, 4) else 0
        return {0: outside, 1: self.regs.get(port + 0x14, 0) >> pin & 1}.get(mode, 0)

    def on_our_reset(self, *_):
        # Junk, so nothing works only because memory happens to be empty.
        junk = random.Random(3).randbytes(0x80000)
        self.uc.mem_write(0x24000000, junk)
        self.stack_bottom = junk[:4096]

    def on_fast_write(self, uc, access, addr, *_):
        if not 0x2400F000 <= uc.reg_read(UC_ARM_REG_PC) < 0x24010000:
            self.fail(f"write to the code in the fast memory, at {addr:08x}")

    def on_build_start(self, *_):
        """A build loaded over USB runs its first instruction."""
        ram, fast = parts(self.build)
        if bytes(self.uc.mem_read(MEMORY, len(ram))) != ram:
            self.fail("the build in memory is not what the PC sent")
        if bytes(self.uc.mem_read(0, len(fast))) != fast:
            self.fail("the code in the fast memory is not what the PC sent")
        if self.regs.get(MPU_CTRL, 0) & 1:
            self.fail("memory protection is on, so locking the flash would fault")
        if self.regs.get(USB + 0x804, 0) & 2 == 0 and self.regs.get(USB + 0x18):
            self.fail("still on USB")
        if self.regs.get(LTDC + 0x84, 0) & 1:
            self.fail("the screen still reads the picture")
        if self.audio_chip.running():
            self.fail("the sound still plays from memory")
        if not self.watching_build:
            self.watching_build = True
            self.watch_conditionals(ram, MEMORY)
            self.watch_conditionals(fast, 0)
        self.earlier_writes.append(self.writes)
        self.writes, self.setup, self.build_started = [], 0, self.seconds

    def on_flash_write(self, uc, access, addr, *_):
        self.fail(f"write to flash at {addr:08x}")

    def watch_conditionals(self, code, base):
        for end in conditional_ends(code, base):
            self.uc.hook_add(UC_HOOK_CODE, self.on_conditional_end, None, end, end)

    def on_conditional_end(self, uc, *_):
        state = uc.reg_read(UC_ARM_REG_XPSR)
        if state & IT_BITS:
            uc.reg_write(UC_ARM_REG_XPSR, state & ~IT_BITS)

    def on_sdram(self, uc, access, addr, size, *_):
        if not self.memory_on or self.regs.get(("mpu", 5), 0) >> 24 & 7 != 1:
            self.fail(f"access to {addr:08x} before the memory is ready")
        if self.picture_guard and access != UC_MEM_READ:
            # Nothing is drawn into a picture that the panel may be showing: the one the
            # layer points at, and until the swap has happened the other one too.
            shown = self.regs.get(LTDC + 0x84 + 0x28, 0)
            waiting = self.regs.get(LTDC + 0x24, 0) & 2
            for picture in (SDRAM, SECOND_PICTURE):
                if picture <= addr < picture + PICTURE_BYTES and (
                    waiting or picture == shown
                ):
                    self.fail(f"drawn into the picture on the screen, at {addr:08x}")
        if self.bad_bit and addr == self.bad_bit[0] and access == UC_MEM_READ:
            word = struct.unpack("<I", uc.mem_read(addr, 4))[0]
            uc.mem_write(addr, struct.pack("<I", word | self.bad_bit[1]))

    def start_second_core(self, stock=False):
        """What is in flash for the M4 runs from the reset on, and is asleep long before we
        start. With `stock` that is 1010music's, as under a base from before we had our own."""
        if stock:
            theirs = image.stock("bento1.bin")[image.SLEEPER - image.FLASH_BASE :]
            self.flash[image.SLEEPER - FLASH : image.SLEEPER - FLASH + len(theirs)] = (
                theirs
            )
            self.uc.mem_write(FLASH, bytes(self.flash))
        self.second_core = SecondCore(self.flash)
        self.uc.mem_write(
            SHARED, bytes(self.second_core.uc.mem_read(SHARED, SHARED_LEN))
        )

        # Wherever the base or the loaded build sends an event: dsb, then sev.
        send = b"\xbf\xf3\x4f\x8f\x40\xbf"
        for code, base in [
            (bytes(self.flash[APP - FLASH :][:APP_LEN]), APP),
            (self.build, IMAGE_START),
        ]:
            places = [
                found.start() + base + 4 for found in re.finditer(re.escape(send), code)
            ]
            assert places, f"nothing at {base:08x} sends an event"
            for event in places:
                self.uc.hook_add(UC_HOOK_CODE, self.on_event, None, event, event)

    def on_event(self, uc, *_):
        """As on the real one, 2026-12-26: it only wakes up if this line is open."""
        if self.second_core.awake:
            self.second_core.event = True  # it goes on when the M7 next looks
        elif self.regs.get(EXTI_C2EMR3, 0) & M7_EVENT:
            if self.second_core.misses:
                self.second_core.misses -= 1
            else:
                self.second_core.run(uc)

    def on_shared(self, uc, access, addr, *_):
        if not self.regs.get(RCC + 0xDC, 0) & 1 << 30:
            self.fail(f"access to the M4's memory at {addr:08x}")
        elif self.second_core is None:
            # Nothing known of the M4: the groovebox may look, and must leave it alone.
            if access != UC_MEM_READ:
                self.fail(f"write to an unknown M4's memory at {addr:08x}")
        elif access != UC_MEM_READ:
            self.shared_writes.add(addr)
        elif addr >= MAILBOX and self.second_core.awake:
            waiting = self.regs.get(LTDC + 0x24, 0) & 2
            self.second_core.shown = (
                None if waiting else self.regs.get(LTDC + 0x84 + 0x28, 0)
            )
            self.second_core.run(uc)

    def on_invalid(self, uc, access, addr, *_):
        self.error = AssertionError(f"access to unmapped {addr:08x}")
        return False

    def on_refused(self, *_):
        self.regs[CFSR] = 0x8200

    # --- registers

    def on_read(self, uc, access, addr, size, _value, _):
        base = addr & ~3
        if USB <= base < USB + 0x40000:
            value = self.usb_read(base - USB)
        elif base == USB2 + 0x10:
            value = 1 << 31  # idle, and resets and flushes are over at once
        elif base == SYST_CVR:
            # The same time per read at any speed, so tick is in 64 MHz cycles.
            self.cycles += self.tick * 479_232 // 64_000 if self.fast else self.tick
            self.seconds += self.tick / 64e6
            self.audio_chip.update()
            value = -self.cycles & 0xFFFFFF
        elif base == RCC:
            # Internal clock ready and undivided, M4 asleep.
            value = (self.regs[base] | 0x24) & ~0x2A028000
            value |= (value & 0x15001000) << 1
            if self.crystal:
                value |= (value & 0x10000) << 1
        elif base == RCC + 0x10:
            value = self.regs.get(base, 0) & ~0x38
            value |= (value & 7) << 3
        elif base == IWDG + 0xC:
            value = 0
        elif base in (GPIOJ + 0x10, GPIOG + 0x10, GPIOD + 0x10):
            value = sum(self.level(base - 0x10, pin) << pin for pin in range(16))
        elif base == GPIOI + 0x10:
            value = 0 if self.card.inserted else 1 << 12
            value |= 0 if self.power_down else 1 << 8  # the power button
        elif SDMMC1 <= base < SDMMC1 + 0x400:
            value = self.card.read(base - SDMMC1)
            value = self.regs.get(base, 0) if value is None else value
        elif base == GPIOB + 0x10:
            value = self.audio_chip.wires()
        elif I2C1 <= base < I2C1 + 0x400:
            value = self.audio_chip.read(base - I2C1)
            value = self.regs.get(base, 0) if value is None else value
        elif base == DMA2:
            value = self.audio_chip.clear
        elif base == DMA2 + 0x2C:
            value = self.audio_chip.count()
        elif I2C4 <= base < I2C4 + 0x400:
            value = self.touch_chip.read(base - I2C4)
            value = self.regs.get(base, 0) if value is None else value
        elif SPI1 <= base < SPI1 + 0x400:
            value = self.second_chip.read(base - SPI1)
            value = self.regs.get(base, 0) if value is None else value
        elif base == DSI + 0x40C:
            value = 0 if self.no_dsi else 0x1100
        elif base == DSI + 0x74:
            value = 1 if self.panel_id else 0x11
        elif base == DSI + 0x70 and self.panel_id:
            value = int.from_bytes(self.panel_id, "little")
        elif base == LTDC + 0x44:
            value = int(self.seconds * 47000) % 1316
        elif base == LTDC + 0x24:
            # A reload at the next blank: still waiting at the first look, then done.
            value = self.regs.get(base, 0)
            self.regs[base] = value & ~2
        elif base == PWR + 4:
            ready = 0 if self.regs[PWR_CR3] & 7 == 6 else 0x2000
            value = self.regs.get(PWR + 0x18, 0) & 0xC000 | ready
        elif base == PWR_CR3:
            value = self.regs[base]
            value |= (value & 1 << 24) << 2
        elif base == ADC3:
            value = 1 | 1 << 2 | 1 << 12  # ready, done, and its regulator is up
        elif base == ADC3 + 0x08:
            value = self.regs.get(base, 0) & ~(
                1 << 31 | 1 << 2
            )  # calibrated and started at once
        elif base == ADC3 + 0x40:
            # 70 degrees: halfway between the factory's readings.
            value = {18: 14000, 19: 24000}[self.regs[ADC3 + 0x30] >> 6]
        else:
            value = self.regs.get(base, 0)
        uc.mem_write(base, struct.pack("<I", value))

    def on_write(self, uc, access, addr, size, value, _):
        value &= (1 << size * 8) - 1
        base = addr & ~3
        old = self.regs.get(base, 0)
        if self.ours:
            self.writes.append((addr, value, old))
            self.check_power(addr, value, old)
        if base == DSI + 0x6C:
            self.command_times.append((self.seconds, value & 0xFFFF))
        if size != 4:
            shift = (addr & 3) * 8
            mask = ((1 << size * 8) - 1) << shift
            value = old & ~mask | value << shift
        # On the real one, found on 2026-12-23: the write never ends and the watchdog fires.
        if LTDC <= base < LTDC + 0x1000 and not self.regs[RCC] & 1 << 28:
            self.fail(
                f"write to the display controller at {addr:08x} without a pixel clock"
            )
        if I2C4 <= base < I2C4 + 0x400:
            self.touch_chip.write(base - I2C4, value)
        if SPI1 <= base < SPI1 + 0x400:
            self.second_chip.write(base - SPI1, value, size)
        if I2C1 <= base < I2C1 + 0x400:
            self.audio_chip.write(base - I2C1, value)
        if SDMMC1 <= base < SDMMC1 + 0x400:
            self.regs[base] = value
            self.card.write(base - SDMMC1, value, size)
        if base == DMA2 + 8:
            self.audio_chip.clear &= ~value
        if base == GPIOI + 0x18 and value & 0x40004000:
            self.audio_chip.reset_pin(value >> 14 & 1)
        if base == IWDG and value in (0xAAAA, 0xCCCC):
            if self.fed is not None:
                self.worst_feed = max(self.worst_feed, self.seconds - self.fed)
            self.fed = self.seconds
        if base == AIRCR and value & 0xFFFF0004 == 0x05FA0004:
            self.restarted = True
            uc.emu_stop()
        elif base == FMC + 0x154 and not self.memory_on:
            sent = [v for a, v, _ in self.writes if a == FMC + 0x150]
            assert sent == [0x11, 0x12, 0xF3, 0x44414], sent
            self.memory_on = True
            self.regs[base] = value
        elif base == RCC + 0x7C:
            if value & 1 << 12 and self.regs.get(LTDC + 0x84, 0) & 1:
                self.fail("memory reset while the screen reads from it")
            self.memory_on = self.memory_on and not value & 1 << 12
            self.regs[base] = value
        elif base == RCC + 0x8C and value & 0b11 << 3:
            # LTDC and DSI forget their settings, as the real ones do.
            self.regs = {
                a: v
                for a, v in self.regs.items()
                if isinstance(a, tuple) or not DSI <= a < LTDC + 0x1000
            }
            self.regs[base] = value
        elif base == CFSR:
            self.regs[base] = old & ~value
        elif base == RCC + 0x80 and value >> 25 & 1 and self.voltage_set:
            self.setup += 1
            self.irq, self.rx, self.fifo = 0, [], []
            for n in range(9):
                self.tx[n].clear()
            self.regs = {
                a: v
                for a, v in self.regs.items()
                if isinstance(a, tuple) or not USB <= a < USB + 0x40000
            }
            self.regs[base] = value
        elif GPIO_BASE <= base < GPIO_BASE + 0x2C00 and base & 0x3FF == 0x18:
            level = self.regs.get(base - 4, 0)
            self.regs[base - 4] = (level | value) & ~(value >> 16) & 0xFFFF
        elif USB <= base < USB + 0x40000:
            self.usb_write(base - USB, value)
        else:
            self.regs[base] = value

    def check_power(self, addr, value, old):
        """Only the power settings the user allowed, and the one that lets us write the start
        mode, all before USB starts."""
        rasr = self.regs.get(("mpu", 2), 0) >> 24 & 7
        if PWR <= addr < PWR + 0x400:
            allowed = {PWR_D3CR: 0xC000, PWR_CR3: 1 << 24, PWR: 1 << 8}.get(addr)
            wanted = None if allowed is None else old | allowed
            if addr == PWR_CR3 and old & 7 == 6 and value == old & ~0x3F | 2:
                wanted = value  # the supply setup of a cold start
            if value != wanted or self.setup:
                self.fail(
                    f"wrong power write {addr:08x} = {value:08x} in setup {self.setup}"
                )
            if rasr != 1:
                self.fail("memory protection would block a power write")
            self.voltage_set |= addr == PWR_D3CR
        elif addr == MPU_RASR:
            self.regs["mpu", self.regs.get(MPU_RNR, 0)] = value
        elif rasr == 1 and addr != MPU_RNR:
            self.fail(f"power controller open during a write to {addr:08x}")
        elif addr == RCC + 0x10:
            self.fast = value & 7 == 3
            if value & 7 not in (0, 3):
                self.fail(f"unknown clock source {value & 7}")
            if self.fast:
                pll1 = {0x28: 0x3F3, 0x2C: 0x7000F}  # the rest is for the other PLLs
                got = {
                    reg: self.regs.get(RCC + reg, 0) & pll1.get(reg, ~0)
                    for reg in STOCK_CLOCK
                }
                if (
                    got != STOCK_CLOCK
                    or not self.voltage_set
                    or self.regs[RCC] & 0x1010000 != 0x1010000
                ):
                    self.fail(f"not ready for full speed: {got}")
                if self.regs[FLASH_REGS] & 15 < 2:
                    self.fail("flash is too slow for full speed")
        elif addr & 0x3FF == 0x18 and GPIO_BASE <= addr < GPIO_BASE + 0x2C00:
            port, high = addr - 0x18, value & 0xFFFF
            if port == GPIOD and (value >> 4 | value >> 20) & 1:
                self.second_chip.hold(bool(value >> 4 & 1))
                high &= ~(1 << 4)
            if port == GPIOB and high == 1 << 15:
                if self.regs.get(RCC + 0xD8, 0) & USB2_ON:
                    high = 0
            pins = [p for p in POWER_PINS if p[0] == port and high >> p[1] & 1]
            if self.screen and port == GPIOJ and high == 1 << 5:
                high = 0  # the panel's reset
            if self.sound and port == GPIOI and high == 1 << 14:
                high = 0  # the audio chip's reset
            if high and (len(pins) != 1 or high != 1 << pins[0][1] or self.setup):
                self.fail(
                    f"pins {high:04x} of port {port:08x} driven high in setup {self.setup}"
                )
            self.went_high += [(self.seconds, *p) for p in pins]

    # --- USB core

    def usb_read(self, reg):
        r = self.regs.get(USB + reg, 0)
        if reg == 0x10:
            return 0x80000000 | (0 if self.usb_clock else r & 1)
        if reg == 0x14:
            if self.host:
                try:
                    next(self.host)
                except StopIteration:
                    self.host = None
                    self.uc.emu_stop()
                except AssertionError as e:
                    self.error = e
                    self.uc.emu_stop()
            iep = any(self.regs.get(USB + 0x908 + n * 0x20, 0) & 1 for n in range(9))
            return self.irq | (0x10 if self.rx else 0) | (1 << 18 if iep else 0)
        if reg in (0x1C, 0x20):
            ep, status, data = self.rx[0]
            if reg == 0x20:
                self.rx.pop(0)
                pad = data + bytes(-len(data) % 4)
                self.fifo = list(struct.unpack(f"<{len(pad) // 4}I", pad))
            return ep | len(data) << 4 | status << 17
        if reg == 0x3C:
            return 0x2300
        if reg == 0x34:
            if self.setup < self.chip_from:
                if self.stuck_bus:
                    return 1 << 27 | 0x5A
                self.noise = self.noise * 5 + 3 & 0xFF
                return 1 << 27 | self.noise
            at = r >> 16 & 0x3F
            value = CHIP_ID[at] if at < 4 else self.ulpi.get(at, 0)
            return 1 << 27 | value
        if reg == 0x808:
            # The speed we asked for, and the frame number that the PC sends.
            frame = int((self.usb_died or self.seconds) * 8000) & 0x3FFF
            return (self.regs.get(USB + 0x800, 0) & 3) << 1 | frame << 8
        if 0x900 <= reg < 0xA20 and reg % 0x20 == 0x18:
            return 0x200
        if reg >= 0x1000:
            return self.fifo.pop(0)
        return r

    def usb_write(self, reg, value):
        at = USB + reg
        if reg == 0x14:
            self.irq &= ~value
        elif reg == 0x34:
            self.regs[at] = value
            if value >> 22 & 1:
                assert self.setup >= self.chip_from, "wrote to a USB chip we can't read"
                self.ulpi[value >> 16 & 0x3F] = value & 0xFF
        elif reg >= 0x1000:
            self.tx[(reg - 0x1000) // 0x1000] += struct.pack("<I", value)
        elif 0x900 <= reg < 0xC20 and reg % 0x20 == 8:
            self.regs[at] = self.regs.get(at, 0) & ~value
        else:
            self.regs[at] = value

    def take_in(self, ep):
        """The PC reads one packet, if the device has one ready."""
        ctl = USB + 0x900 + ep * 0x20
        if self.regs.get(ctl, 0) >> 31 == 0:
            return None
        size = self.regs[ctl + 0x10] & 0x7FFFF
        if len(self.tx[ep]) < size:
            return None
        data = bytes(self.tx[ep][:size])
        self.tx[ep].clear()
        self.regs[ctl] &= 0x7FFFFFFF
        self.regs[ctl + 8] = self.regs.get(ctl + 8, 0) | 1
        return data


# --- the simulated PC


def wait_in(b, ep, polls=20000):
    for _ in range(polls):
        if ep == 0 and b.regs.get(USB + 0x900, 0) >> 21 & 1:
            return None  # stalled
        data = b.take_in(ep)
        if data is not None:
            return data
        yield
    raise AssertionError(f"no answer on endpoint {ep}")


def setup(b, *fields):
    b.regs[USB + 0x900] = b.regs.get(USB + 0x900, 0) & ~(1 << 21)
    b.rx += [(0, 6, struct.pack("<BBHHH", *fields)), (0, 4, b"")]
    yield


def control_in(b, kind, request, value, index, length):
    yield from setup(b, kind, request, value, index, length)
    data = b""
    while len(data) < length:
        part = yield from wait_in(b, 0)
        if part is None:
            return None
        data += part
        if len(part) < 64:
            break
    b.rx += [(0, 2, b""), (0, 3, b"")]
    yield
    return data


def control_out(b, kind, request, value, index, data=b""):
    yield from setup(b, kind, request, value, index, len(data))
    if data:
        b.rx += [(0, 2, data), (0, 3, b"")]
    answer = yield from wait_in(b, 0)
    assert answer == b"", f"request {request:#x} refused"


def connect(b):
    for _ in range(20):
        yield
    b.irq |= 1 << 12
    yield
    yield
    b.irq |= 1 << 13
    yield
    yield
    dev = yield from control_in(b, 0x80, 6, 0x0100, 0, 64)
    assert len(dev) == 18 and struct.unpack_from("<HH", dev, 8) == (0x1209, 1), (
        dev.hex()
    )
    yield from control_out(b, 0, 5, 7, 0)
    yield
    assert b.regs[USB + 0x800] >> 4 & 0x7F == 7, "address not set"
    names = []
    for i in dev[14:17]:
        s = yield from control_in(b, 0x80, 6, 0x0300 | i, 0x409, 255)
        names.append(s[2:].decode("utf-16-le"))
    assert names == ["Shokado", "Shokado", image.version()], names
    # A high speed device may refuse this one. Linux asks for it.
    yield from control_in(b, 0x80, 6, 0x0600, 0, 10)
    cfg = yield from control_in(b, 0x80, 6, 0x0200, 0, 9)
    cfg = yield from control_in(
        b, 0x80, 6, 0x0200, 0, struct.unpack_from("<H", cfg, 2)[0]
    )
    eps, i = {}, 0
    while i < len(cfg):
        if cfg[i + 1] == 5:
            eps[cfg[i + 2]] = (cfg[i + 3], struct.unpack_from("<H", cfg, i + 4)[0])
        i += cfg[i]
    b.packet = 512 if b.regs[USB + 0x800] & 3 == 0 else 64
    b.ep_in = next(a & 15 for a, e in eps.items() if a & 0x80 and e == (2, b.packet))
    b.ep_out = next(a for a, e in eps.items() if not a & 0x80 and e == (2, b.packet))
    # The card as a drive (#103) comes after the serial port.
    bulk = [a for a, e in eps.items() if e == (2, b.packet)]
    b.disk_in = [a & 15 for a in bulk if a & 0x80][1]
    b.disk_out = [a for a in bulk if not a & 0x80][1]
    yield from control_out(b, 0, 9, cfg[5], 0)


def open_port(b):
    yield from control_out(b, 0x21, 0x20, 0, 0, struct.pack("<IBBB", 115200, 0, 0, 8))
    yield from control_out(b, 0x21, 0x22, 3, 0)


def send(b, data):
    b.rx += [(b.ep_out, 2, data), (b.ep_out, 3, b"")]
    yield


def receive_text(b, until):
    text = b""
    while until not in text:
        text += yield from wait_in(b, b.ep_in)
    return text.decode()


def greet(b, running="flash"):
    while b.setup < 1 or b.regs.get(USB + 0x804, 2) & 2:
        yield
    yield from connect(b)
    yield from open_port(b)
    text = yield from receive_text(b, b"\r\n")
    want = f"# hello from Shokado {image.version()}, flash is locked, running from {running}\r\n"
    assert text == want, text


def full_session(b, running="flash"):
    yield from greet(b, running)
    # What ModemManager and an echoing terminal would send must do no harm.
    yield from send(b, b"# hello from Shokado\r\nAT\r")
    text = yield from receive_text(b, b"\r\n")
    assert text.startswith("# commands:"), text
    yield from send(b, b"in")
    yield from send(b, b"fo\n")
    b.info = yield from receive_text(b, b"# info ends\r\n")
    yield from send(b, b"dump\n")
    data = bytearray()
    start = b"# dump starts\r\n"
    # The flash holds that text too, so the dump is over only with a short packet after it,
    # which a transfer must end with.
    packet = bytes(b.packet)
    while not (data.endswith(b"# dump ends\r\n") and len(packet) < b.packet):
        packet = yield from wait_in(b, b.ep_in)
        data += packet
    assert data.startswith(start)
    at = len(start)

    def read(n):
        nonlocal at
        at += n
        return bytes(data[at - n : at])

    b.dumped = shokado.parse_dump(read)
    # Close and reopen in the middle of a second dump.
    yield from send(b, b"dump\n")
    for _ in range(5):
        yield from wait_in(b, b.ep_in)
    yield from control_out(b, 0x21, 0x22, 0, 0)
    for _ in range(50):
        b.take_in(b.ep_in)
        yield
    yield from open_port(b)
    text = yield from receive_text(b, b"\r\n")
    assert text.startswith("# hello"), repr(text)
    yield from send(b, b"reboot\n")
    for _ in range(100000):
        b.take_in(b.ep_in)
        yield
    raise AssertionError("reboot did nothing")


# --- checks on everything our code wrote


def check_writes(b, off=False):
    lock = [(0x0C, 1), (0x10C, 1), (0x18, 1), (0x04, 0), (0x104, 0), (0x08, 0)]
    peripherals = [w for w in b.writes if w[0] < 0xE0000000]
    first = [(a - FLASH_REGS, v) for a, v, _ in peripherals[:6]]
    assert first == lock, f"locking the flash is not the first thing we do: {first}"
    rest = [w for w in peripherals[6:] if FLASH_REGS <= w[0] < FLASH_REGS + 0x1000]
    assert not rest, "more writes to the flash controller"
    assert b.uc.mem_read(0x24000000, 4096) == b.stack_bottom, (
        "less than 4 KB of stack to spare"
    )

    rcc = {0x00, 0x10, 0x18, 0x1C, 0x20, 0x28, 0x2C, 0x30, 0x80, 0xD8, 0xE0}
    rcc |= {
        0x4C,
        0x54,
        0x58,
        0x7C,
        0x8C,
        0x90,
        0x9C,
    }  # cleaning up after the bootloader
    if b.second_core or b.sound:  # the groovebox looks for the M4
        rcc |= {0xDC}
    rcc |= {0x50, 0x98, 0xF0}  # the link to the second chip, which is always on
    pins = {"J": [4, 8], "G": [3, 9, 11], "D": [4, 7], "A": [4]}
    if b.screen:
        rcc |= {0x58, 0x9C, 0xF4, 0x4C, 0x7C, 0xD4, 0x40, 0x44, 0x8C, 0xE4}
        pins["J"] += [1, 5, 6]
        pins["B"], pins["D"] = [8], pins["D"] + [13]
        for port, mask in MEMORY_PINS.items():
            pins[port] = (
                pins.get(port, [])
                + ULPI.get(port, [])
                + [p for p in range(16) if mask >> p & 1]
            )
    if b.sound:
        rcc |= {0x38, 0x54, 0x90, 0xE8}
        for port, more in [("B", [2, 6, 7]), ("E", [2, 4, 5]), ("I", [14])]:
            pins[port] = pins.get(port, []) + more
    if b.card.commands:
        pins["C"], pins["D"], pins["I"] = (
            [8, 9, 10, 11, 12],
            pins["D"] + [2],
            pins["I"] + [12],
        )
    pins["I"] = pins.get("I", []) + [8]  # the power button, as an input
    rcc |= {0xE8}  # the charger's wires
    pins["B"] = pins.get("B", []) + [6, 7]
    for port, more in [*MIDI_PINS.items(), *USB2_PINS.items()]:
        pins[port] = pins.get(port, []) + more
    unexpected = set()
    for a, v, old in peripherals[6:]:
        if USB <= a < USB + 0x40000 or IWDG <= a <= IWDG + 8 or SPI1 <= a < SPI1 + 0x54:
            continue
        if b.screen and (
            DSI <= a < DSI + 0x1000
            or LTDC <= a < LTDC + 0x100
            or TIM8 <= a < TIM8 + 0x100
            or FMC <= a < FMC + 0x160
            or I2C4 <= a < I2C4 + 0x30
        ):
            continue
        if b.card.commands and SDMMC1 <= a < SDMMC1 + 0x5C:
            continue
        if I2C1 <= a < I2C1 + 0x2C or a in (BKP0, 0xE000ED84):
            continue
        if b.second_core and a == 0x40024400:  # the M4's instruction cache
            continue
        if b.second_core and (a, v) == (EXTI_C2EMR3, M7_EVENT):
            continue
        # SAI1's first half lends SAI2 its clocks, for the sends on the second chip (#79),
        # allowed by the user on 2026-12-31. Only that value.
        if b.sound and (a, v) == (SAI1, 0x10):
            continue
        if b.sound and (
            SAI1 + 4 <= a < SAI1 + 0x14
            or a in (DMA2 + 8, DMAMUX + 0x24)
            or DMA2 + 0x28 <= a < DMA2 + 0x40
        ):
            continue
        if RCC <= a < RCC + 0x400 and a - RCC in rcc:
            continue
        if GPIO_BASE <= a < GPIO_BASE + 0x2C00:
            port, reg = PORTS[(a - GPIO_BASE) >> 10], a & 0x3FF
            bits = {0x00: 2, 0x04: 1, 0x08: 2, 0x0C: 2, 0x20: 4, 0x24: 4}.get(reg)
            if reg == 0x18:
                continue  # checked in check_power, except for lows
            if bits:
                shift = 8 if reg == 0x24 else 0
                touched = {
                    i + shift
                    for i in range(32 // bits)
                    if (v ^ old) >> i * bits & ((1 << bits) - 1)
                }
                if touched <= set(ULPI.get(port, []) + pins.get(port, [])):
                    continue
        if a in (PWR, PWR_D3CR, PWR_CR3):
            continue  # checked in check_power
        if a in TEMPERATURE:
            continue  # the converter that reads the chip's temperature, allowed on 2026-12-27
        if a in TICK_TIMER or a in TICK_INTERRUPT:
            continue
        if any(port <= a < port + 0x2C for port in MIDI_PORTS):
            continue
        if USB2 <= a < USB2 + 0x40000 and b.regs.get(RCC + 0xD8, 0) != 0:
            continue
        unexpected.add(f"{a:08x}")
    assert not unexpected, (
        f"writes outside USB, clock and watchdog: {sorted(unexpected)}"
    )
    assert [p[1:] for p in b.went_high] == POWER_PINS, f"power pins: {b.went_high}"
    times = [p[0] for p in b.went_high]
    late = 0.005 + 2 * b.tick / 64e6
    assert all(0.0199 < y - x < 0.02 + late for x, y in zip(times, times[1:])), (
        f"not 20 ms apart: {times}"
    )
    assert all(b.level(*p) for p in POWER_PINS), "a power pin is not on"
    assert b.regs[GPIOD] >> 8 & 3 == 1 and b.level(GPIOD, 4) == off, "PD4 is wrong"
    assert b.regs[PWR_CR3] == CR3_BEFORE | 1 << 24 and b.voltage_set
    assert b.regs[BKP0] == 1, "not marked as running, so a hang would not come back"
    core = {a for a, _, _ in b.writes if a >= 0xE0000000}
    allowed = {
        0xE000E010,
        0xE000E014,
        0xE000E018,
        0xE000ED08,
        0xE000ED0C,
        0xE000ED10,
        0xE000ED14,
    }
    allowed |= {
        0xE000ED24,
        0xE000ED28,
        0xE000ED88,
        0xE000ED94,
        0xE000ED98,
        0xE000ED9C,
        0xE000EDA0,
        0xE000EF50,
        0xE000ED84,
        0xE000EF60,
    }
    allowed |= TICK_INTERRUPT
    assert core <= allowed, [hex(a) for a in core - allowed]


def test_cold_start():
    """After a cold start the supply is set up first, or there is no full speed."""
    b = Bento(full_session, cr3=CR3_COLD).run()
    assert b.regs[PWR_CR3] == CR3_SET_UP | 1 << 24 and b.voltage_set and b.fast
    supply = [value for addr, value, _ in b.writes if addr == PWR_CR3]
    assert supply == [CR3_SET_UP, CR3_SET_UP | 1 << 24], [
        hex(value) for value in supply
    ]


def test_session():
    b = Bento(full_session).run()
    assert b.dumped, "restarted before the PC was done"
    assert b.restarted
    flash, refused = b.dumped
    assert flash == bytes(b.flash) and not refused
    assert "read protection byte aa" in b.info
    check_writes(b)
    assert b.worst_feed < 1, "watchdog fed too slowly"
    assert b.fast and "full speed 1, USB 3.3 V seen 1" in b.info
    assert "chip temperature 70 C" in b.info
    print("    " + b.info.replace("\r\n", "\n    ").strip())


def test_which_second_program():
    """`info` says whether the second chip runs our program or stock's."""
    told = []

    def session(b):
        yield from greet(b)
        for version in (15, 1000, 16):
            b.second_chip.version = version
            yield from wait_seconds(b, 0.5)
            yield from send(b, b"info\n")
            told.append((yield from receive_text(b, b"# info ends\r\n")))
        yield from restart_by_reboot(b)

    Bento(session, tick=64_000).run()
    for text, runs in zip(told, ("stock's", "ours", "version 16")):
        assert f"# the second chip runs {runs}\r\n" in text, text


def test_crash_record():
    """What a crash left behind is told after the restart, once."""

    def told(b):
        yield from greet(b)
        yield from send(b, b"info\n")
        b.info = yield from receive_text(b, b"# info ends\r\n")
        yield from send(b, b"reboot\n")
        while True:
            yield

    def after(words):
        b = Bento(told)
        b.uc.mem_write(CRASH_RECORD, struct.pack(f"<{len(words)}I", *words))
        b.run()
        check_writes(b)
        assert bytes(b.uc.mem_read(CRASH_RECORD, 4)) == bytes(4), (
            "a restart that was asked for"
        )
        return b.info

    assert "last restart" not in after([])
    fault = [FAULT_MAGIC, 3, 0x24012345, FAULT_MAGIC ^ 3 ^ 0x24012345]
    assert "# last restart: crashed: fault 3 at 24012345\r\n" in after(fault)
    assert "# last restart: hung\r\n" in after([ALIVE_MAGIC])


def test_autostart():
    """The groovebox opens at power on, but not with a button held, for a PC that wants something
    else, after a crash or in the dev mode. Then Play opens it, and doesn't start the sequencer.
    The splash is the first picture if it is going to open."""

    def splash(b):
        """Is the bar of the first track's colour at the top?"""
        return render(b)[10][80] == 0xFAEB

    def run(
        usb_power=False, held=(), command=None, crashed=False, dev=False, starts=True
    ):
        def session(b):
            b.sound = True
            b.second_chip.set(buttons=held)
            began = None
            while b.setup < 1:
                yield
            assert splash(b) == (not crashed and not dev), "the wrong first picture"
            if command:
                yield from greet(b)
                yield from send(b, command + b"\n")
                yield from wait_seconds(b, 4)
            else:
                began = b.seconds
                while starts and not b.audio_chip.messages:
                    assert b.seconds < began + 5, "it doesn't start"
                    yield
                b.waited = b.seconds - began
                yield from wait_seconds(b, 4)
            assert bool(b.audio_chip.messages) == starts, (
                usb_power,
                held,
                command,
                crashed,
                dev,
            )
            if not starts:
                assert not splash(b), "the ready screen isn't there"
                b.second_chip.set()
                yield from wait_seconds(b, 0.5)
                b.second_chip.set(buttons=[15])
                yield from wait_seconds(b, 3)
                assert b.audio_chip.messages, "Play doesn't open it"
                assert 15 not in b.second_chip.lights[0], (
                    "that press started the sequencer too"
                )
                b.second_chip.set()
                yield from wait_seconds(b, 0.3)
                assert bytes(b.uc.mem_read(DEV_MODE, 8)) == bytes(8), (
                    "still in the dev mode"
                )
            b.second_chip.set(buttons=[14, 15])
            yield from wait_seconds(b, 5)

        b = Bento(session, tick=64_000, autostart=not dev)
        b.audio_chip.usb_meter = 5000 if usb_power else 0
        if crashed:
            b.uc.mem_write(CRASH_RECORD, struct.pack("<I", ALIVE_MAGIC))
        b.run()
        assert b.restarted and b.worst_feed < 1
        check_writes(b)
        return b

    assert run().waited < 1
    assert 1.9 < run(usb_power=True).waited < 3.5
    run(held=[14, 15])
    run(held=[2], starts=False)
    run(usb_power=True, command=b"hello")
    run(usb_power=True, command=b"charger", starts=False)
    run(crashed=True, starts=False)
    run(dev=True, starts=False)


def test_dev_mode():
    """Into the dev mode by the computer's command, and the battery is looked at meanwhile."""

    def session(b):
        audio = b.audio_chip
        b.sound = True
        while not audio.messages:
            yield
        yield from wait_seconds(b, 3)
        # The charger forgets its limit when USB comes back.
        audio.usb_limit = b"\x40\x01"
        yield from wait_seconds(b, 11)
        assert audio.usb_limit == USB_LIMIT, "the limit for USB isn't put back"
        yield from greet(b)
        yield from send(b, b"devmode\n")
        yield from wait_seconds(b, 3)
        raise AssertionError("no restart")

    b = Bento(session, tick=64_000, autostart=True).run()
    check_writes(b)
    assert struct.unpack("<II", b.uc.mem_read(DEV_MODE, 8)) == (
        DEV_MARK,
        DEV_MARK ^ 0xFFFFFFFF,
    )
    assert b.regs[BKP0] == 1, "it would start turned off"


def test_fault_is_written_down():
    """The handler of faults, run on its own: it leaves the exception's number and place."""
    b = Bento()
    handler = struct.unpack_from("<I", b.flash, 0x40000 + 3 * 4)[0] & ~1
    stack = 0x24002000
    b.uc.mem_write(stack + 24, struct.pack("<I", 0x08041234))
    b.uc.reg_write(UC_ARM_REG_SP, stack)
    b.uc.emu_start(handler | 1, 0xFFFFFFFE, timeout=10_000_000)
    magic, number, at, check = struct.unpack("<4I", b.uc.mem_read(CRASH_RECORD, 16))
    assert b.restarted and (magic, at) == (FAULT_MAGIC, 0x08041234)
    assert check == magic ^ number ^ at


def test_refused_reads():
    lo, hi = FLASH + 0x20000, FLASH + 0x20100
    b = Bento(full_session, refuse=(lo, hi)).run()
    assert b.dumped, "restarted before the PC was done"
    flash, refused = b.dumped
    assert refused == list(range(lo, hi, 32))
    assert flash[0x20000:0x20100] == bytes(256)
    assert flash[:0x20000] == b.flash[:0x20000] and flash[0x20100:] == b.flash[0x20100:]


def parts(build):
    """A build's two parts, for where it runs and for the fast memory."""
    if not build.endswith(image.FAST_MARK):
        return build, b""
    ram, fast = struct.unpack_from("<II", build, len(build) - 16)
    return build[:ram], build[ram : ram + fast]


def send_build(b, data, crc=None, packet=512):
    crc = zlib.crc32(data) if crc is None else crc
    yield from send(b, f"load {len(data)} {crc:08x}\n".encode())
    text = yield from receive_text(b, b"\r\n")
    if text != "# takes fast code\r\n# load ready\r\n":
        return text
    for i in range(0, len(data), packet):
        yield from send(b, data[i : i + packet])
        while b.rx:
            yield
    return (yield from receive_text(b, b"\r\n"))


def load_build(b):
    """Send the build and meet it again after it has started."""
    count = len(b.earlier_writes)
    text = yield from send_build(b, b.build)
    assert text == "# loaded, starting it\r\n", text
    while len(b.earlier_writes) == count:
        yield


def test_load():
    """Load a build, then load it again from the loaded build, then use it."""
    running = (
        f"memory, build {zlib.crc32((image.out_dir() / 'memory.bin').read_bytes()):08x}"
    )

    def session(b):
        yield from greet(b)
        yield from load_build(b)
        yield from greet(b, running=running)
        yield from load_build(b)
        yield from full_session(b, running=running)

    b = Bento(session).run()
    assert len(b.earlier_writes) == 2, "both builds should have started"
    assert b.dumped and b.dumped[0] == bytes(b.flash), "flash changed"
    assert b.worst_feed < 1, "watchdog fed too slowly"
    assert "full speed 1" in b.info
    assert "last restart" not in b.info, "a loaded build taking over is no hang"
    last = b.writes
    b.writes = b.earlier_writes[0]
    check_writes(b)
    for b.writes in (b.earlier_writes[1], last):
        check_writes(b)
    assert len(b.went_high) == 3, "the power pins should just stay on"


def test_load_without_fast_code():
    """A build from before the fast memory was used copies none of the code there. The new
    build notices, and restarts instead of running what isn't there."""

    def session(b):
        yield from greet(b)
        note = struct.pack("<I", 0)
        entry = struct.unpack_from("<I", b.build, 4)[0] & ~1
        b.uc.hook_add(
            UC_HOOK_CODE, lambda *_: b.uc.mem_write(FAST_NOTE, note), None, entry, entry
        )
        text = yield from send_build(b, b.build)
        assert text == "# loaded, starting it\r\n", text
        while True:
            b.take_in(b.ep_in)
            yield

    b = Bento(session).run()
    assert b.restarted and len(b.earlier_writes) == 1
    assert parts(b.build)[1], "the build has nothing for the fast memory"


def test_load_with_screen_on():
    """The new build finds everything running, and must start it again itself."""

    def session(b):
        yield from greet(b)
        b.screen = True
        text = yield from ask(b, "screen")
        assert text.startswith("# screen started"), text
        yield from load_build(b)
        yield from greet(b, running=f"memory, build {zlib.crc32(b.build):08x}")
        text = yield from ask(b, "screen")
        assert text.startswith("# screen started"), text
        check_picture(render(b), 0xFC00)
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000).run()
    assert b.restarted and len(b.earlier_writes) == 1 and b.worst_feed < 1
    check_writes(b)


def test_load_with_other_fonts():
    """A loaded build reads the fonts of the flashed one. If they aren't its own, it says
    so and goes on without text."""

    def session(b):
        yield from greet(b)
        b.uc.mem_write(APP + 0x404, bytes(4))  # the sum of the flashed fonts
        yield from load_build(b)
        yield from connect(b)
        yield from open_port(b)
        text = yield from receive_text(b, b"the fonts differ\r\n")
        assert "running from memory" in text, text
        b.screen = True
        text = yield from ask(b, "screen")
        assert text.startswith("# screen started"), text
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000).run()
    assert b.restarted and b.worst_feed < 1


def test_load_refuses():
    """Whatever goes wrong, the running build carries on."""

    def session(b):
        yield from greet(b)
        damaged = bytearray(b.build)
        damaged[9999] ^= 1
        for_flash = bytes(b.flash[APP - FLASH :][: len(b.build)])
        for data, crc, want in [
            (bytes(damaged), zlib.crc32(b.build), "wrong checksum"),
            (for_flash, None, "not a Shokado build for memory"),
            (bytes(1024), None, "not a Shokado build for memory"),
            (b.build[:512], None, "not a Shokado build for memory"),
            (b"", None, "wrong size"),
            (b.build[:1001], None, "wrong size"),
            (bytes(image.MEMORY_LEN + image.FAST_LEN + 20), None, "wrong size"),
        ]:
            text = yield from send_build(b, data, crc)
            assert text == f"# load failed: {want}\r\n", (want, text)
        # Stops halfway.
        yield from send(b, f"load {len(b.build)} 00000000\n".encode())
        yield from receive_text(b, b"ready\r\n")
        yield from send(b, b.build[:512])
        start = b.seconds
        text = yield from receive_text(b, b"\r\n")
        assert text == "# load failed: no data for 3 seconds\r\n", text
        assert 2.9 < b.seconds - start < 3.2, b.seconds - start
        # Closes the port halfway.
        yield from send(b, f"load {len(b.build)} 00000000\n".encode())
        yield from receive_text(b, b"ready\r\n")
        yield from send(b, b.build[:512])
        yield from control_out(b, 0x21, 0x22, 0, 0)
        for _ in range(5):
            yield
        yield from open_port(b)
        yield from receive_text(b, b"flash\r\n")
        assert not b.earlier_writes, "something was started"
        yield from load_build(b)
        yield from send_reboot(b)

    b = Bento(session, tick=64_000).run()
    assert len(b.earlier_writes) == 1 and b.restarted


def send_reboot(b):
    while b.setup < 1 or b.regs.get(USB + 0x804, 2) & 2:
        yield
    yield from connect(b)
    yield from open_port(b)
    yield from receive_text(b, b"\r\n")
    yield from send(b, b"reboot\n")
    for _ in range(100000):
        b.take_in(b.ep_in)
        yield


def ask(b, line):
    yield from send(b, line.encode() + b"\n")
    for _ in range(3000):  # the bento is busy for a while
        yield
    return (yield from receive_text(b, b"\r\n"))


def render(b):
    """What the panel shows, as 480 lines of 1280 colours, the way the bento holds it.
    Which way is up was seen on the real one: the panel's first columns are the top."""

    def reg(r):
        return b.regs.get(LTDC + r, 0)

    layer = 0x84
    skip_x, skip_y = reg(0x0C) >> 16, reg(0x0C) & 0xFFFF
    left, right = (
        (reg(layer + 4) & 0xFFFF) - skip_x - 1,
        (reg(layer + 4) >> 16) - skip_x,
    )
    top, bottom = (
        (reg(layer + 8) & 0xFFFF) - skip_y - 1,
        (reg(layer + 8) >> 16) - skip_y,
    )
    pitch, length = reg(layer + 0x2C) >> 16, (reg(layer + 0x2C) & 0xFFFF) - 7
    assert reg(layer) & 1 and reg(layer + 0x10) == 2 and reg(layer + 0x14) == 0xFF
    assert length == (right - left) * 2 and reg(layer + 0x30) == bottom - top
    # Measured on the real one, stock has other values.
    assert (left, right, top, bottom) == (60, 540, 0, 1280), (
        "the picture is in the wrong place"
    )
    start = reg(layer + 0x28)
    rows = [
        struct.unpack("<480H", b.uc.mem_read(start + n * pitch, 960))
        for n in range(1280)
    ]
    return [[rows[1279 - x][y] for x in range(1280)] for y in range(480)]


def check_picture(picture, color):
    """Every pixel: the name in the middle, a line around the edge, blocks at the bottom."""
    white, blocks = (
        0xFFFF,
        [0xFFFF, 0xFFE0, 0x07FF, 0x07E0, 0xF81F, 0xF800, 0x001F, 0x0000],
    )
    name = [
        ".###..#...........#...............#......",
        "#...#.#...........#...............#......",
        "#.....#.##...###..#..#...###...##.#..###.",
        ".###..##..#.#...#.#.#.......#.#..##.#...#",
        "....#.#...#.#...#.##.....####.#...#.#...#",
        "#...#.#...#.#...#.#.#...#...#.#...#.#...#",
        ".###..#...#..###..#..#...####..####..###.",
    ]
    want = [[color] * 1280 for _ in range(420)]
    want += [[blocks[x // 160] for x in range(1280)] for _ in range(60)]
    for y in range(84):
        for x in range(41 * 12):
            if name[y // 12][x // 12] == "#":
                want[198 + y][394 + x] = white
    want[0] = want[479] = [white] * 1280
    for line in want:
        line[1] = line[1279] = white
    wrong = [
        (x, y) for y in range(480) for x in range(1280) if picture[y][x] != want[y][x]
    ]
    assert not wrong, f"{len(wrong)} wrong pixels, first at {wrong[0]}"


def test_memory_like_stock():
    """The SDRAM is set up like in stock's disk mode, and its test finds a wrong bit."""
    log, regs = stock_screen.record(stock_screen.MEMORY_START)
    answers = []

    def session(b):
        yield from greet(b)
        b.screen = True
        assert b.memory_on, "the screen at the start needs it"
        for bad in (None, (SDRAM + 0x54324, 1 << 17)):
            b.bad_bit = bad
            answers.append((yield from ask(b, "memory 1")))
        b.after = dict(b.regs)
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000).run()
    assert re.fullmatch(r"# memory ok: 1 MB, \d+ ms\r\n", answers[0]), answers
    assert re.fullmatch(
        r"# memory failed: 1 wrong, first at c0054324: \w+ became \w+\r\n", answers[1]
    ), answers
    want, got = (
        int(x, 16) for x in re.findall(r"(\w{8}) became (\w{8})", answers[1])[0]
    )
    assert want ^ got == 1 << 17
    check_writes(b)
    assert b.worst_feed < 1, "watchdog fed too slowly"

    def memory_writes(writes):
        return [
            (hex(a - FMC), hex(new))
            for a, old, new in writes
            if FMC <= a < FMC + 0x160 and old != new
        ]

    stock = memory_writes(w for w in log if w[0] != "pause")
    stock.insert(
        0, ("0x0", "0x30d2")
    )  # stock does this one in its startup, before the recording
    ours = memory_writes((a, old, new) for a, new, old in b.writes)
    assert len(stock) == 9 and ours == stock, f"{ours} is not {stock}"
    assert b.after[RCC + 0x4C] & 3 == regs[RCC + 0x4C] & 3 == 1
    for port, mask in MEMORY_PINS.items():
        base = GPIO_BASE + PORTS.index(port) * 0x400
        for pin in (p for p in range(16) if mask >> p & 1):
            for reg, bits in [
                (0, 2),
                (4, 1),
                (8, 2),
                (12, 2),
                (0x20 + pin // 8 * 4, 4),
            ]:
                shift = pin * bits % 32
                field = [
                    r.get(base + reg, 0) >> shift & (1 << bits) - 1
                    for r in (b.after, regs)
                ]
                assert field[0] == field[1], f"P{port}{pin} register {reg:x}: {field}"
    region = b.regs["mpu", 5]
    assert (
        region & 0x3F == 26 << 1 | 1
        and region >> 24 & 7 == 1
        and region >> 16 & 0x3F == 8
    )


def test_touch():
    """Fingers end up where they are, and the bus is set up like in stock's disk mode."""

    def session(b):
        yield from greet(b)
        b.screen = True
        assert (yield from ask(b, "screen")).startswith("# screen started")
        text = yield from ask(b, "touch")
        assert (
            text == "# touch started, chip 911\\x00 version 1060, size 480 x 1280\r\n"
        ), text
        # One finger near each corner, then two at once, then none. Raw: down, then from
        # the right to the left.
        for points, want in [
            ([(0, 0, 1279)], ["0 at 0 0"]),
            ([(0, 479, 1279)], ["0 at 0 479"]),
            ([(0, 0, 0)], ["0 at 1279 0"]),
            ([(0, 479, 0)], ["0 at 1279 479"]),
            ([(0, 500, 2000)], ["0 at 0 479"]),
            ([(1, 80, 1179), (2, 400, 99)], ["1 at 100 80", "2 at 1180 400"]),
            ([(1, 110, 1119), (2, 400, 99)], ["1 at 160 110", "2 at 1180 400"]),
        ]:
            b.touch_chip.touch(*points)
            text = ""
            while text.count("\n") < len(want):  # both may come in one packet
                text += yield from receive_text(b, b"\r\n")
            if len(want) == 1:  # lift it again
                b.touch_chip.touch()
                assert (yield from receive_text(b, b"\r\n")) == "# touch none\r\n"
            for finger, line in zip(want, text.splitlines(), strict=True):
                assert line.startswith(f"# touch finger {finger}, raw "), (line, finger)
                x, y = map(int, finger.split()[2:])
                assert render(b)[y][x] not in (0x1083, 0xFFFF), "nothing painted there"
        # Finger 1 moved, so there is a line without gaps. Finger 0 was lifted in between,
        # so its corners are not joined.
        picture = render(b)
        assert all(picture[80 + n // 2][100 + n] == picture[80][100] for n in range(61))
        assert picture[240][3] == picture[2][640] == 0x1083
        b.touch_chip.touch()
        assert (yield from receive_text(b, b"\r\n")) == "# touch none\r\n"
        b.touch_chip.touch()  # only say it once
        b.touch_chip.refuses = False
        for _ in range(300):
            yield
        assert b.touch_chip.memory[0x814E] == 0 and b.touch_chip.acks == 15, (
            b.touch_chip.acks
        )
        b.touch_chip.refuses = True
        assert "doesn't answer" in (yield from receive_text(b, b"\r\n"))
        b.touch_chip.refuses = False
        b.after = dict(b.regs)
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1
    log, regs = stock_screen.record(stock_screen.TOUCH_START, stock_screen.TOUCH_HANDLE)
    assert b.after[I2C4 + 0x10] == regs[I2C4 + 0x10] == 0x10C0EBFF
    assert regs[RCC + 0xF4] >> 7 & 1 == b.after[RCC + 0xF4] >> 7 & 1 == 1
    for base, pin in [(GPIO_BASE + 0x400, 8), (GPIOD, 13)]:
        for reg, bits in [(0, 2), (4, 1), (8, 2), (12, 2), (0x24, 4)]:
            shift = pin * bits % 32
            field = [
                r.get(base + reg, 0) >> shift & (1 << bits) - 1 for r in (b.after, regs)
            ]
            assert field[0] == field[1], f"pin {pin} register {reg:x}: {field}"


def test_controls():
    """Pads, knobs and buttons arrive, their lights follow, and trouble on the link passes."""
    IDLE, PUSHED, EMPTY = {n: 0x20 for n in range(16)}, 0xFF8000, 0x3187

    def session(b):
        chip = b.second_chip

        def lines(*want):
            text = ""
            while text.count("\n") < len(want):
                text += yield from receive_text(b, b"\r\n")
            assert text.splitlines() == [f"# controls {w}" for w in want], text
            for _ in range(60):  # until the lights had time to follow
                yield

        yield from greet(b)
        b.screen = True
        assert (yield from ask(b, "screen")).startswith("# screen started")
        chip.set(knobs=(-18000, 0, 17999, 0, 0, 0, 0, 0))
        chip.damage, waits = (
            10,
            len(chip.waited),
        )  # the second chip was in the middle of something
        text = yield from ask(b, "controls")
        knobs = [0, 18000, 1] + [18000] * 5
        assert (
            text
            == f"# controls started, buttons 0000, knobs {knobs}, pads {[0] * 16}\r\n"
        ), text
        assert max(chip.waited[waits:]) > 0.1, (
            "the second chip needs 100 ms of silence to start over"
        )
        for _ in range(60):
            yield
        assert chip.lights == ([], IDLE), chip.lights
        b.after = dict(b.regs)
        same = dict(knobs=(-18000, 0, 17999, 0, 0, 0, 0, 0))

        chip.set(buttons=[0, 13], **same)
        yield from lines("button Left down", "button Rec down")
        assert chip.lights == ([0, 13], IDLE), chip.lights
        picture = render(b)
        assert [n for n in range(16) if picture[420][40 + n * 80] == 0xFFFF] == [0, 13]
        chip.set(**same)
        yield from lines("button Left up", "button Rec up")

        chip.set(pads={2: 30000, 15: 65535}, **same)
        yield from lines("pad 2 down", "pad 15 down")
        assert chip.lights == ([], IDLE | {2: PUSHED, 15: PUSHED}), chip.lights
        picture = render(b)
        heights = [
            sum(picture[y][40 + n * 80] == 0xFC00 for y in range(140, 360))
            for n in range(16)
        ]
        assert heights == [0, 0, 101] + [0] * 12 + [220], heights
        chip.set(pads={2: 40000, 15: 65535}, **same)
        for _ in range(60):
            yield
        chip.set(pads={2: 100}, **same)
        yield from lines("pad 15 up, peak 65535")
        chip.set(**same)
        yield from lines("pad 2 up, peak 40000")
        assert chip.lights == ([], IDLE), chip.lights

        # Knobs 0 and 1 go to the left, 0 over the end, knob 2 too little to tell.
        chip.set(knobs=(-17000, 9000, 17950, 0, 0, 0, 0, 0))
        yield from lines("knob 0 at 350", "knob 1 at 90")
        assert render(b)[60][10 + 160 + 9000 * 130 // 36000 + 5] not in (EMPTY, 0x1083)

        before, waits = chip.count, len(chip.waited)
        chip.damage = 2  # not worth a word, or a wait
        chip.set(buttons=[5], knobs=(-17000, 9000, 17950, 0, 0, 0, 0, 0))
        yield from lines("button Mixer down")
        assert chip.count > before and max(chip.waited[waits:]) < 0.1

        yield from send(b, b"screen\n")
        assert (yield from receive_text(b, b"\r\n")).startswith("# screen started")
        assert chip.lights == ([], {}), "lights still on"
        for _ in range(300):
            yield
        assert chip.lights == ([], {}), "lights on again"

        chip.set()
        assert "started" in (yield from ask(b, "controls"))
        chip.silent = True
        assert (
            yield from receive_text(b, b"\r\n")
        ) == "# controls error: the second chip doesn't answer\r\n"
        assert (
            "failed: the second chip doesn't answer, got 0 bytes, status 0: [00,"
            in (yield from ask(b, "controls"))
        )
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1
    for data in (bytes(68), bytes(range(68)), b"\xff" * 68):
        assert link_checksum(data) == stock_screen.link_checksum(data)
    log, regs = stock_screen.record(stock_screen.LINK_START, stock_screen.LINK_MESSAGE)
    for reg, mask in [(0x04, ~0), (0x08, 0x8FFFFFFF), (0x0C, ~0)]:
        ours, stocks = b.after[SPI1 + reg] & mask, regs[SPI1 + reg] & mask
        assert ours == stocks != 0, f"SPI1 {reg:x}: {ours:x} {stocks:x}"
    ours, stocks = link_speed(b.after), link_speed(regs)
    assert 0.767e6 < stocks < 0.769e6 and stocks * 0.9 < ours <= stocks, (
        f"link speed {ours} {stocks}"
    )
    assert [new for a, _, new in log if a == SPI1][-1] == 0x201, (
        "stock starts differently"
    )
    for port, pin in [("G", 9), ("G", 11), ("D", 7), ("A", 4)]:
        base = GPIO_BASE + PORTS.index(port) * 0x400
        for reg, bits in [(0, 2), (4, 1), (8, 2), (12, 2), (0x20 + pin // 8 * 4, 4)]:
            shift = pin * bits % 32
            field = [
                r.get(base + reg, 0) >> shift & (1 << bits) - 1 for r in (b.after, regs)
            ]
            assert field[0] == field[1], f"pin {port}{pin} register {reg:x}: {field}"


def test_sound():
    """Each of the first eight pads beeps on its own output, set up like in stock's disk
    mode. The only thing that ever goes over the charger's wires is the six settings."""

    def session(b):
        chip, audio = b.second_chip, b.audio_chip

        def hold(*pads):
            chip.set(pads={n: 9000 for n in pads})
            for _ in range(60):
                yield
            start = len(audio.heard)
            while len(audio.heard) < start + 2560:
                b.take_in(b.ep_in)
                yield
            return audio.heard[start:]

        yield from greet(b)
        b.screen = True
        assert (yield from ask(b, "screen")).startswith("# screen started")
        assert not audio.messages
        b.sound = audio.stuck = True
        assert "wires are busy" in (yield from ask(b, "sound"))
        assert not audio.messages and not audio.running()
        audio.stuck, audio.refuses = False, True
        assert "audio chip doesn't answer" in (yield from ask(b, "sound"))
        assert audio.messages == 1 and not audio.running()
        audio.refuses, audio.messages = False, 0
        text = yield from ask(b, "sound 10")
        assert text.startswith("# sound started\r\n# controls started"), text
        assert audio.messages == 6, audio.messages
        assert not any(any(f) for f in audio.heard), "not silent at the start"
        b.after = dict(b.regs)
        # Clicks would be jumps. The first and last pads, then pads without a sound.
        for pads in ([0], [7], [2, 3], [8, 15]):
            heard = yield from hold(*pads)
            for n in range(8):
                peak = max(abs(f[n]) for f in heard) / 2**31
                assert (0.0999 < peak < 0.1001) if n in pads else peak == 0, (
                    pads,
                    n,
                    peak,
                )
                turns = sum(a[n] < 0 <= z[n] for a, z in zip(heard, heard[1:]))
                want = 2560 / 48000 * (1000 if n % 2 else 500)
                assert n not in pads or abs(turns - want) <= 1, (n, turns)
        for n in range(8):
            steps = max(abs(a[n] - z[n]) for a, z in zip(audio.heard, audio.heard[1:]))
            assert steps < 2**31 * 0.1 / 7, f"a click on output {n}"
        assert audio.messages == 6, "more than the six settings"
        yield from hold(4)
        yield from load_build(b)
        yield from greet(b, running=f"memory, build {zlib.crc32(b.build):08x}")
        assert (yield from ask(b, "screen")).startswith("# screen started")
        assert (yield from ask(b, "sound")).startswith("# sound started")
        assert "started" in (yield from ask(b, "touch")) and not audio.running()
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1
    log, regs = stock_screen.record(stock_screen.SOUND_START, stock_screen.SOUND_HANDLE)
    settings = [x[2:] for x in log if x[0] == "chip"]
    assert {x[1] for x in log if x[0] == "chip"} == {0x44 << 1} and len(settings) == 6
    # The last one switches the inputs on in stock, and off in ours (#77, the user's choice).
    assert settings[-1] == (0x52, 0x00), settings
    settings[-1] = (0x52, 0x70)
    # Asleep whenever the sound stops: before the new build, and for "touch".
    assert b.audio_chip.settings == (settings + [(0x42, 0xF0)]) * 2, (
        b.audio_chip.settings
    )
    # Stock's DMA also asks for interrupts, and its buffer is smaller.
    for reg, mask in [
        (SAI1 + 0x04, ~0),
        (SAI1 + 0x08, ~0),
        (SAI1 + 0x0C, ~0),
        (SAI1 + 0x10, ~0),
        (DMA2 + 0x28, ~0x1E),
        (DMA2 + 0x30, ~0),
        (DMA2 + 0x3C, ~0),
        (DMAMUX + 0x24, ~0),
        (I2C1 + 0x10, ~0),
        (RCC + 0x28, 0x3F000),
        (RCC + 0x38, ~0),
        (RCC + 0x2C, 0x800E0),
        (RCC + 0x50, 7),
        (RCC + 0x54, 0x3000),
    ]:
        ours, stocks = b.after.get(reg, 0) & mask, regs.get(reg, 0) & mask
        assert ours == stocks, f"{reg:08x}: {ours:x} {stocks:x}"
    for port, pin in [("E", 2), ("E", 4), ("E", 5), ("B", 2), ("I", 14)]:
        base = GPIO_BASE + PORTS.index(port) * 0x400
        for reg, bits in [(0, 2), (4, 1), (8, 2), (12, 2), (0x20 + pin // 8 * 4, 4)]:
            if pin == 14 and reg >= 0x20:
                continue  # an ordinary output
            shift = pin * bits % 32
            field = [
                r.get(base + reg, 0) >> shift & (1 << bits) - 1 for r in (b.after, regs)
            ]
            assert field[0] == field[1], f"pin {port}{pin} register {reg:x}: {field}"
    assert b.after[GPIOB] >> 12 & 15 == 0, "still holds the charger's wires"


def test_card():
    """Reads the card, on the same pins as stock, and only reads. Trouble is reported."""

    def session(b):
        card = b.card
        yield from greet(b)
        b.screen = True
        assert (yield from ask(b, "screen")).startswith("# screen started")
        assert not card.commands
        text = yield from ask(b, "card 1")
        want = "# card SD32G, 30528 MB, exFAT from block 2048, read 1 MB twice in "
        assert text.startswith(want) and text.endswith(" KB/s, 0 differences\r\n"), text
        speed = int(text.split(" ms, ")[1].split()[0])
        assert 8000 < speed < 12000, speed
        for at in (0xC0200000, 0xC2200000):
            assert b.uc.mem_read(at, 1 << 20) == card.content(0, 2048), "wrong data"
        assert card.speed() < 24e6
        check_picture(render(b), 0xFC00)
        b.after = dict(b.regs)

        for trouble, want in [
            ({"differ": 4}, ", 1 differences"),
            ({"damage": 3}, "failed: the card had trouble while reading"),
            ({"damage": 1}, "failed: the card had trouble while reading"),
            ({"pull_after": 4}, "failed: the card had trouble while reading"),
            ({}, "failed: no card in the slot"),
        ]:
            card.reads = 0
            card.pull_after = card.damage = card.differ = None
            vars(card).update(trouble)
            text = yield from ask(b, "card 1")
            assert want in text, (trouble, text)
        card.inserted = True
        assert "0 differences" in (yield from ask(b, "card 1"))
        assert "commands:" in (yield from ask(b, "card 33"))
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1
    _, regs = stock_screen.record(stock_screen.CARD_START, stock_screen.CARD_MEMORY)
    for port, pin in [("C", 8), ("C", 9), ("C", 10), ("C", 11), ("C", 12), ("D", 2)]:
        base = GPIO_BASE + PORTS.index(port) * 0x400
        for reg, bits in [(0, 2), (4, 1), (8, 2), (12, 2), (0x20 + pin // 8 * 4, 4)]:
            shift = pin * bits % 32
            field = [
                r.get(base + reg, 0) >> shift & (1 << bits) - 1 for r in (b.after, regs)
            ]
            assert field[0] == field[1], f"pin {port}{pin} register {reg:x}: {field}"


def card_with_files():
    """An exFAT card with the things that make reading it harder."""
    disk = exfat_image.Image()
    random_bytes = random.Random(7).randbytes
    samples = [int(20000 * ((n % 96) / 48 - 1)) for n in range(24000)]
    wave = struct.pack(
        f"<{len(samples) * 2}h", *[x for s in samples for x in (s, -s // 2)]
    )
    header = struct.pack(
        "<4sI8sIHHIIHH4sI",
        b"RIFF",
        36 + len(wave),
        b"WAVEfmt ",
        16,
        1,
        2,
        48000,
        192000,
        4,
        16,
        b"data",
        len(wave),
    )
    wav = header + wave

    disk.file(disk.root, "readme.txt", b"hello")
    disk.file(disk.root, "gone.wav", random_bytes(9000), deleted=True)
    disk.file(disk.root, "empty", b"")
    kits = disk.folder(disk.root, "My Kits")
    deep = disk.folder(kits, "Überschall ドラム", apart=False)
    disk.file(deep, "Kick in one piece.wav", wav)
    disk.file(
        deep,
        "A snare with a name that goes well over thirty letters.wav",
        wav,
        apart=True,
    )
    many = disk.folder(disk.root, "many", clusters=3, apart=True)
    for n in range(80):
        disk.file(many, f"{n:02}.txt", b"")
    disk.file(disk.root, "not a wav.wav", random_bytes(3000), apart=True)
    disk.check()
    return disk, wav, samples


def test_files_and_play():
    """Lists folders, and plays a WAV from the card exactly as it is, on the headphones."""
    disk, wav, samples = card_with_files()
    deep = "/my kits/Überschall ドラム"

    def session(b):
        card, audio = b.card, b.audio_chip
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def answer(line, until):
            yield from send(b, line.encode() + b"\n")
            return (yield from receive_text(b, until))

        yield from greet(b)
        for folder, want in [
            (
                "",
                [
                    "file 5 readme.txt",
                    "file 0 empty",
                    "folder My Kits/",
                    "folder many/",
                    "file 3000 not a wav.wav",
                    "files done: 5",
                ],
            ),
            (" /My Kits", ["folder Überschall ドラム/", "files done: 1"]),
            (
                f" {deep}",
                [
                    f"file {len(wav)} Kick in one piece.wav",
                    f"file {len(wav)} A snare with a name that goes well over thirty letters.wav",
                    "files done: 2",
                ],
            ),
            (" many", [f"file 0 {n:02}.txt" for n in range(80)] + ["files done: 80"]),
            (" /nothing", ["files failed: there is no such file or folder"]),
            (" /readme.txt", ["files failed: that is not a folder"]),
        ]:
            text = yield from answer(
                "files" + folder, b"files done" if "done" in want[-1] else b"failed"
            )
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            assert text.splitlines() == [f"# {w}" for w in want], (folder, text)

        b.sound = True
        b.screen = True  # it uses the big memory
        for name in (
            "Kick in one piece.wav",
            "a snare with a name that goes well over THIRTY letters.wav",
        ):
            audio.heard.clear()
            text = yield from answer(f"play 10 {deep}/{name}", b", late 0\r\n")
            want = f"loaded {len(wav)} bytes in "
            assert (
                want in text
                and f"checksum {zlib.crc32(wav):08x}, 48000 Hz, 2 channels, Int16"
                in text
            ), text
            assert "# play done, slowest fill " in text and (
                "# sound started" in text
            ) == (name[0] == "K"), text
            left = [f[0] for f in audio.heard]
            start = left.index(next(x for x in left if x))
            want = [(s << 16) // 10 for s in samples]
            start -= next(n for n, x in enumerate(want) if x)
            got = audio.heard[start : start + len(want)]
            # Full scale 16 bit is the top of our 32, and we asked for 10 percent.
            assert [f[0] for f in got] == [
                int((s << 16) * 10 / 100) for s in samples
            ], "wrong sound on the left"
            assert [f[1] for f in got] == [
                int(((-s // 2) << 16) * 10 / 100) for s in samples
            ], "wrong on the right"
            assert not any(any(f[2:]) for f in audio.heard), (
                "something on other outputs"
            )
            assert not any(f[0] for f in audio.heard[start + len(want) :]), (
                "doesn't end"
            )
            assert audio.running() and audio.messages == 6, "the sound should stay on"
        for line, want in [
            ("play 3 /not a wav.wav", "play failed: not a WAV file"),
            ("play 3 /My Kits", "play failed: that is not a file"),
            ("play 3 /gone.wav", "play failed: there is no such file or folder"),
        ]:
            assert (yield from answer(line, b"\r\n")) == f"# {want}\r\n"
        assert audio.messages == 6
        yield from send(b, f"get {deep}/Kick in one piece.wav\n".encode())
        head = (
            f"# get ok: {len(wav)} bytes, checksum {zlib.crc32(wav):08x}\r\n".encode()
        )
        got = bytearray()
        while len(got) < len(head) + len(wav):
            got += b.take_in(b.ep_in) or b""
            yield
        assert bytes(got) == head + wav, "get sends something else"
        assert (
            yield from answer("get /gone.wav", b"\r\n")
        ) == "# get failed: there is no such file or folder\r\n"
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_streams():
    """Times the card with files read in turns. Also one that is in many pieces, one in too
    many and one that is too short."""
    disk = exfat_image.Image()
    folder = disk.folder(disk.root, "Long")
    random_bytes = random.Random(3).randbytes
    disk.file(folder, "a.wav", random_bytes(200_000))
    disk.file(folder, "short.wav", random_bytes(5000))
    disk.file(folder, "not read.txt", random_bytes(100_000))
    # Files in pieces come last: the image maker can't fill in around them.
    disk.file(folder, "b.wav", random_bytes(100_000), apart=True)
    disk.file(folder, "too many pieces.wav", random_bytes(300_000), apart=True)
    disk.check()

    def session(b):
        card = b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )
        yield from greet(b)
        b.screen = True  # it uses the big memory
        assert "failed: there is no such file or folder" in (
            yield from ask(b, "streams /nothing")
        )
        yield from send(b, b"streams /Long\n")
        text = yield from receive_text(b, b"# streams done\r\n")
        lines = text.splitlines()
        assert (
            lines[0]
            == "# streams reading 2 files, 2 left out, at most 25 pieces in one"
        ), lines[0]
        assert len(lines) == 18 and lines[1].startswith("# streams 1 voices, 8 KB: "), (
            lines
        )
        assert (
            lines[-2].startswith("# streams 24 voices, 64 KB: ")
            and "slowest round " in lines[-2]
        ), lines
        assert not card.written
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_streaming():
    """Long samples are only loaded in part, and the rest is read while they play. What comes
    out must be the file, moment for moment: 16 bit in one piece, and 24 bit in many."""
    disk = exfat_image.Image()
    rng = random.Random(11)
    kit = disk.folder(disk.root, "Long")
    plain = [rng.randrange(-20000, 20000) for _ in range(90_000)]
    deep = [rng.randrange(-20000, 20000) for _ in range(60_000)]
    disk.file(kit, "1 plain.wav", wave_file(plain))
    keys = disk.folder(disk.root, "Keys")
    looped = [rng.randrange(-20000, 20000) for _ in range(70_000)]
    disk.file(
        keys, "Loop C3.wav", wave_file(looped, loop=(40_000, 60_000), loop_behind=True)
    )
    # Files in pieces come last: the image maker can't fill in around them.
    body = b"".join(struct.pack("<i", x * 256)[:3] for x in deep)
    fmt = struct.pack("<4sIHHIIHH", b"fmt ", 16, 1, 1, 48000, 48000 * 3, 3, 24)
    body = b"WAVE" + fmt + struct.pack("<4sI", b"data", len(body)) + body
    disk.file(
        kit, "2 deep.wav", b"RIFF" + struct.pack("<I", len(body)) + body, apart=True
    )
    disk.check()

    def session(b):
        chip, audio, card = b.second_chip, b.audio_chip, b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def answer(line, until=b"# groove ok"):
            yield from send(b, line.encode() + b"\n")
            text = yield from receive_text(b, until)
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        def wait(seconds):
            end = b.seconds + seconds
            told = b""
            while b.seconds < end:
                told += b.take_in(b.ep_in) or b""
                yield
            assert b"card" not in told, told

        def play(pad, seconds, want):
            """Hold a pad, and check that what comes out is `want` from its start."""
            start, reads = len(audio.heard), card.reads
            chip.set(pads={pad: 40000})
            yield from wait(seconds)
            heard = [f[0] / (0.1 * 2147483392) * 32768 for f in audio.heard[start:]]
            chip.set()
            yield from wait(0.1)
            first = next(n for n, x in enumerate(heard) if x)
            got = heard[first : first + len(want)]
            assert len(got) > 40_000, len(got)
            wrong = [n for n, (x, y) in enumerate(zip(got, want)) if abs(x - y) > 1]
            assert not wrong, (
                f"pad {pad}: {len(wrong)} wrong, the first at moment {wrong[0]} of {len(got)}"
            )
            assert card.reads > reads, "nothing was read while playing"

        yield from greet(b)
        b.sound = b.screen = True  # it uses the big memory
        yield from answer("groove 10", b"# sound started")
        text = yield from answer("kit 1 /Long")
        assert "# groove ok: track 1 has 2 sounds" in text, text
        yield from play(0, 2.0, plain)
        yield from play(1, 1.4, deep)

        # Saving uses the card in between, and streaming goes on afterwards.
        card.writable = True
        assert "saved" in (yield from answer("save Long"))
        card.writable = False
        yield from play(0, 1.0, plain)

        # A bar of what is played is recorded and saved as a WAV (#69): Proj, its menu,
        # Resample, Start, then Play.
        yield from answer("press proj", b"# press ok")
        for spot in ("1252 460", "1090 346", "1200 413"):
            yield from wait(0.3)
            yield from answer(f"tap {spot}", b"# tap ok")
        card.writable = True
        yield from answer("press play", b"# press ok")
        chip.set(pads={0: 40000})
        text = yield from receive_text(b, b"# groove take: ")
        while not text.endswith("\r\n"):
            text += yield from receive_text(b, b"\r\n")
        card.writable = False
        chip.set()
        assert "96000 moments saved" in text, text
        yield from answer("press stop", b"# press ok")

        # A note is recorded into track 1, and each track with notes is exported as a
        # file of its own (#70).
        # The pads of Proj play nothing, those of Tracks do. The pad that was held must
        # have been seen to be let go first.
        yield from wait(0.3)
        for button in ("tracks", "rec", "play"):
            yield from answer(f"press {button}", b"# press ok")
        chip.set(pads={0: 40000})
        yield from wait(0.3)
        chip.set()
        yield from answer("press stop", b"# press ok")
        yield from answer("press proj", b"# press ok")
        for spot in ("1252 460", "1090 346"):
            yield from wait(0.3)
            yield from answer(f"tap {spot}", b"# tap ok")
        yield from wait(0.3)
        card.writable = True
        yield from answer("tap 124 413", b"# tap ok")
        text = yield from receive_text(b, b"# groove stem: ")
        while not text.endswith("moments\r\n"):
            text += yield from receive_text(b, b"\r\n")
        yield from wait(0.3)
        card.writable = False
        assert "track 1, 96000 moments" in text, text

        yield from answer("press tracks", b"# press ok")
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        header = b"data" + struct.pack("<I", 96_000 * 4)
        sound = image.data[image.data.index(header) + 8 :][: 96_000 * 4]
        assert any(sound[:20_000]), "nothing was recorded"
        stem = image.data[image.data.rindex(header) + 8 :][: 96_000 * 4]
        assert image.data.count(header) == 2 and any(stem), "no stem was written"

        # A loop whose markers are behind the samples, held longer than the file is.
        assert "track 2 has 1 sounds" in (yield from answer("keys 2 /Keys"))
        # Right to the next track, then an octave up to the sample's note: Up.
        for buttons in ((9,), (1,)):
            chip.set(buttons=buttons)
            yield from wait(0.03)
            chip.set()
            yield from wait(0.03)
        # The end of each time round is blended into what leads up to the loop (#67).
        once = looped[40_000:60_000]
        for n in range(96):
            once[-96 + n] += (looped[39_904 + n] - once[-96 + n]) * (n + 1) / 96
        yield from play(8, 2.0, looped[:40_000] + once * 4)

        # Closed while a sample plays, and with a card that is taken out.
        chip.set(pads={8: 40000})
        yield from wait(1.0)
        card.inserted = False
        yield from send(b, b"")
        text = yield from receive_text(b, b"# groove card: ")
        card.inserted = True
        chip.set()
        assert "# groove closed" in (yield from ask(b, "memory 1"))
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=8_000).run(limit=1800)
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def wave_file(samples, rate=48000, loop=None, loop_behind=False):
    """A mono 16 bit WAV, with a sampler chunk if it has a loop."""
    data = struct.pack(f"<{len(samples)}h", *samples)
    fmt = struct.pack("<4sIHHIIHH", b"fmt ", 16, 1, 1, rate, rate * 2, 2, 16)
    smpl = b""
    if loop:
        smpl = struct.pack(
            "<4sI15I",
            b"smpl",
            60,
            0,
            0,
            0,
            60,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            loop[0],
            loop[1] - 1,
            0,
            0,
        )
    data = struct.pack("<4sI", b"data", len(data)) + data
    body = b"WAVE" + fmt + (data + smpl if loop_behind else smpl + data)
    return b"RIFF" + struct.pack("<I", len(body)) + body


def project_in(card, preset=None):
    """The first project file among the card's bytes, or the first whose track 1 has this
    preset."""
    at = card.find(b'{\n"shokado": "project"')
    while at >= 0:
        text = card[at : at + 200_000].decode(errors="replace")
        project = json.JSONDecoder().raw_decode(text)[0]
        if preset in (None, project["tracks"][0].get("preset")):
            return project
        at = card.find(b'{\n"shokado": "project"', at + 1)
    raise AssertionError("no such project on the card")


def test_groove():
    """Loads a kit and a multisample from the card, plays and records them with the pads,
    saves the project and opens it again. The card must stay a good exFAT filesystem."""
    disk = exfat_image.Image()
    kits = disk.folder(disk.root, "Kits")
    kit = disk.folder(kits, "A")
    levels = {"1 kick.wav": 8000, "2 snare.wav": 4000, "10 hat.wav": 2000}
    for name, level in levels.items():
        disk.file(kit, name, wave_file([level] * 4800))
    disk.file(kit, "._1 kick.wav", b"not a sound")
    disk.file(kit, "notes.txt", b"hello")
    keys = disk.folder(disk.root, "Keys")
    disk.file(keys, "Piano C3.wav", wave_file([3000] * 4410, rate=44100))
    disk.file(keys, "Piano C4.wav", wave_file([5000] * 9000, loop=(100, 8000)))
    # The bento's settings: pad 4 is less sensitive than the others.
    pads = ["[1000, 800]"] * 16
    pads[3] = "[3500, 3500]"
    settings = disk.folder(disk.root, "Shokado")
    disk.file(settings, "system.json", ('{"pads": [' + ", ".join(pads) + "]}").encode())
    # Preset files: a kit with a sound that is missing, and a multisample with two layers
    # whose file is next to it.
    presets = disk.folder(disk.root, "Presets")
    disk.file(presets, "soft.wav", wave_file([1000] * 4800))
    kit_preset = {
        "shokado": "drumkit",
        "version": 1,
        "pads": [
            {"pad": 3, "sample": "/Kits/A/1 kick.wav"},
            {"pad": 4, "sample": "gone.wav"},
        ],
    }
    disk.file(presets, "notes.json", b"{}")
    disk.file(presets, "Kit.json", json.dumps(kit_preset).encode())
    zones = [
        {
            "sample": "soft.wav",
            "root": 60,
            "velocities": [1, 80],
            "end": 4000,
            "loop": [100, 3000],
        },
        {"sample": "/Keys/Piano C4.wav", "root": 60, "velocities": [81, 127]},
    ]
    keys_preset = {
        "shokado": "multisample",
        "version": 1,
        "mode": "loop",
        "voices": 1,
        "zones": zones,
    }
    disk.file(presets, "Two layers.json", json.dumps(keys_preset, indent=1).encode())
    # And one for the preset browser, in a folder of its own.
    mine = disk.folder(presets, "Mine")
    soft = disk.folder(mine, "Soft kit")
    kit_preset["pads"] = [{"pad": 1, "sample": "/Presets/soft.wav"}]
    disk.file(soft, "Soft kit.json", json.dumps(kit_preset).encode())
    disk.check()

    def session(b):
        chip, audio, card = b.second_chip, b.audio_chip, b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def answer(line, until=b"# groove ok"):
            yield from send(b, line.encode() + b"\n")
            text = yield from receive_text(b, until)
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        def press(*buttons):
            chip.set(buttons=buttons)
            yield from wait(0.03)
            chip.set()
            yield from wait(0.03)

        def hit(pad, want):
            """The loudest it got on the left, of full scale of the sample at 10 percent."""
            start = len(audio.heard)
            chip.set(pads={pad: 40000})
            text = yield from receive_text(b, want.encode())
            yield from wait(0.05)
            chip.set()
            yield from wait(0.2)
            heard = audio.heard[start:]
            # Out 1 carries the same as the headphones, and nothing goes to Out 2 and 3.
            assert heard and all(f[2:4] == f[0:2] for f in heard), "Out 1 differs"
            assert not any(any(f[4:]) for f in heard), "something on Out 2 or 3"
            assert all(f[0] == f[1] for f in heard), "not in the middle"
            return max(abs(f[0]) for f in heard) / (0.1 * 2147483392) * 32768, text

        yield from greet(b)
        assert "start it first" in (yield from answer("kit 1 /Kits/A", b"failed"))
        b.sound = b.screen = True  # it uses the big memory
        text = yield from answer("groove 10", b"# sound started")
        assert "# groove started, empty, instruction cache 1, data cache 1" in text, (
            text
        )
        assert audio.messages == 6 and not card.written

        text = yield from answer("kit 1 /Kits/A")
        assert "# groove ok: track 1 has 3 sounds" in text, text
        # Pads in the order of the numbers in the names.
        for pad, level in enumerate((8000, 4000, 2000)):
            peak, text = yield from hit(pad, "velocity 127")
            assert abs(peak - level) < 2, (pad, peak)
        assert chip.lights and sorted(chip.lights[1]) == [0, 1, 2], chip.lights
        # The sound was mixed on its own stack in DTCM, with most of it never touched, and
        # the project and bank are cached: a megabyte at C4400000, written through.
        stack = bytes(b.uc.mem_read(0x2000E000, 0x2000))
        assert any(stack), "the sound wasn't mixed on the fast stack"
        assert not any(stack[:0x800]), "the fast stack is nearly full"
        assert b.regs.get(("mpu", 10)) == 1 << 28 | 1 << 24 | 1 << 17 | 19 << 1 | 1, (
            b.regs.get(("mpu", 10))
        )

        # Record a hit, and hear it come round again.
        yield from press(13)  # Rec
        yield from press(15)  # Play
        yield from wait(0.5)
        yield from hit(1, "velocity 127")
        yield from press(13)
        start = len(audio.heard)
        # One pattern takes 2 s. The emulated processor is far slower than the real one, so
        # the sound is late there while the screens draw, and the pattern takes longer.
        yield from wait(4.0)
        assert max(f[0] for f in audio.heard[start:]) > 0, (
            "the recorded note doesn't come back"
        )
        yield from press(14)  # Stop
        assert chip.lights[0] == [2], chip.lights  # only the Tracks page

        card.writable = True
        text = yield from answer("save My song")
        assert "# groove ok: saved /Projects/My song.shk" in text, text
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        assert card.written and min(card.written) >= 2048
        saved = image.data
        assert b'"shokado": "project"' in saved
        assert b'"sample": "/Kits/A/1 kick.wav"' in saved
        assert re.search(rb"\[\d+,24,37,", saved)
        # What was there before is as it was.
        for name, level in levels.items():
            assert wave_file([level] * 4800) in saved, name
        assert "saved" in (yield from answer("save My song"))
        assert "name doesn't work" in (yield from answer("save a/b", b"failed"))
        card.writable = False

        text = yield from answer("keys 2 /Keys")
        assert "# groove ok: track 2 has 2 sounds" in text, text
        # A sampler and a granular track take one file of the folder.
        for line, track in (
            ("sampler 3 /Keys", 3),
            ("granular 4 /Keys/Piano C4.wav", 4),
        ):
            text = yield from answer(line)
            assert f"# groove ok: track {track} has 1 sounds" in text, text
        yield from press(9)  # Right, to track 2
        # The bottom row starts at C2, an octave below the lower sample.
        peak, text = yield from hit(8, "velocity 127")
        assert " C1 " not in text and " C2 " in text and abs(peak - 3000) < 200, (
            text,
            peak,
        )  # a hard step rings a little

        # Starting again opens the project that was saved last.
        yield from send(b, b"groove 10\n")
        text = yield from receive_text(b, b"# groove ok: opened")
        while not text.endswith("\r\n"):
            text += yield from receive_text(b, b"\r\n")
        assert "opened My song.shk, 3 samples, 0 missing" in text, text
        yield from wait(0.5)
        b.picture_guard = True
        swaps = sum(at == LTDC + 0x84 + 0x28 for at, *_ in b.writes)
        assert "no such project" in (yield from answer("open nothing", b"failed"))
        text = yield from answer("open my SONG")
        assert "# groove ok: opened my SONG.shk, 3 samples, 0 missing" in text, text
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 8000) < 2, peak
        yield from press(15)
        start = len(audio.heard)
        yield from wait(4.2)
        assert max(f[0] for f in audio.heard[start:]) > 0, "the saved note is gone"

        # The same from the screens, with a finger: save, save a copy, a new project and
        # loading one.
        def tap(x, y):
            b.touch_chip.touch((0, y, 1279 - x))
            yield from wait(0.2)
            b.touch_chip.touch()
            yield from wait(0.2)

        def tapped(x, y, want):
            b.touch_chip.touch((0, y, 1279 - x))
            text = yield from receive_text(b, want.encode())
            b.touch_chip.touch()
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            yield from wait(0.3)
            return text

        done = (1150, 433)  # the keyboard's Save

        def menu(row):
            yield from tap(1252, 460)
            yield from tap(1090, 122 + row * 56)

        yield from press(14)  # Stop
        yield from press(7)  # Proj
        yield from wait(0.5)
        card.writable = True
        yield from tap(1252, 460)
        assert "saved /Projects/my SONG.shk" in (
            yield from tapped(1090, 122, "# groove ok: saved")
        )
        yield from tap(1252, 460)
        yield from tap(1090, 178)  # Save as a copy, which asks for a name
        yield from tapped(*done, "my SONG 1.shk")
        yield from wait(0.5)
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        yield from press(7)  # its Projects tab
        yield from wait(0.5)
        yield from tap(1040, 410)  # New
        yield from wait(0.5)
        yield from press(2)  # Tracks
        start = len(audio.heard)
        chip.set(pads={0: 40000})
        yield from wait(0.2)
        chip.set()
        yield from wait(0.2)
        assert not any(f[0] for f in audio.heard[start:]), "the new project isn't empty"
        yield from press(7)  # Proj, which is on Song after New
        yield from press(7)  # Projects
        yield from wait(0.5)
        yield from tap(640, 76)  # the first in the list
        card.writable = True  # it is the last project now, which the settings keep
        assert "3 samples, 0 missing" in (
            yield from tapped(1200, 410, "# groove ok: opened")
        )
        card.writable = False
        yield from press(2)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 8000) < 2, peak

        # Pad settings: Setup's menu, then a step of the first knob on pad 1. Leaving the
        # screen keeps them, with what was read from the card at the start.
        for _ in range(3):  # Proj, then on to its Setup tab
            yield from press(7)
        yield from wait(0.5)
        yield from tap(1252, 460)
        yield from tap(1090, 402)  # Pad settings
        chip.set(knobs=(-300, 0, 0, 0, 0, 0, 0, 0))
        yield from wait(0.05)
        card.writable = True
        chip.set(buttons=[2])  # Tracks
        yield from receive_text(b, b"# groove ok: saved /Shokado/system.json")
        chip.set()
        yield from wait(0.1)
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        kept = b"[\n    [1100, 800],\n    [1000, 800],\n    [1000, 800],\n    [3500, 3500],\n"
        assert kept in image.data

        # All that was drawn went into the hidden picture, which then changed places.
        assert sum(at == LTDC + 0x84 + 0x28 for at, *_ in b.writes) >= swaps + 10
        b.picture_guard = False

        # Other commands close it, and the way out still works from inside.
        assert "# groove closed" in (yield from ask(b, "memory 1"))
        assert not audio.running()
        yield from send(b, b"groove 10\n")
        yield from receive_text(b, b"# sound started")

        # Preset files say what kind of track they make, whatever the command.
        text = yield from answer("keys 1 /Presets/Kit.json")
        assert "# groove gone.wav: there is no such file" in text, text
        assert (
            "1 sounds of the preset didn't load" in text
            and "track 1 has 1 sounds" in text
        ), text
        text = yield from answer("kit 2 /Presets/Two layers.json")
        assert "# groove ok: track 2 has 2 sounds" in text, text
        assert "no such file or folder" in (
            yield from answer("kit 3 /Presets/none.json", b"failed")
        )
        assert "not a preset" in (
            yield from answer("kit 3 /Presets/notes.json", b"failed")
        )
        assert "only read from /Presets" in (
            yield from answer("kit 3 /Shokado/system.json", b"failed")
        )
        card.writable = True
        assert "# groove ok: saved" in (yield from answer("save From presets"))
        card.writable = False
        saved = b"".join(card.blocks[2048 + n] for n in range(len(disk.data) // 512))
        kit, keys = project_in(saved, "/Presets/Kit.json")["tracks"][:2]
        assert kit["type"] == "drumkit", kit
        assert (keys["type"], keys["gain_db"], keys["pan"], keys["mute"]) == (
            "multisample",
            0,
            0,
            False,
        ), keys
        sound = keys["sound"]
        assert (sound["voicing"], sound["glide_ms"]) == ("mono", 0), sound
        pads = [(part["slot"], part["sample"]) for part in kit["sound"]["pads"]]
        assert pads[0][0] == 3 and pads[0][1], "a kit's pad is where the preset says"
        soft, hard = sound["zones"]
        assert (soft["velocities"], soft["mode"]) == ([1, 80], "loop"), soft
        assert (soft["end"], soft["loop"]) == (4000, [100, 3000]), soft
        assert (hard["velocities"], hard["mode"]) == ([81, 127], "loop"), hard

        # The preset browser: Inst, then on through its tabs. Into a folder, out and in
        # again, then choose the kit there and load it. Out of the top one goes nowhere.
        for _ in range(6):
            yield from press(10)
        yield from wait(0.5)
        first_row, up, load = (700, 99), (1050, 33), (1202, 33)
        for spot in (up, first_row, up, first_row, first_row):
            yield from tap(*spot)
            yield from wait(0.3)
        # Once the highlight rests, the pads play the preset. Elsewhere they play the
        # track's own sounds again.
        yield from wait(1.0)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 1000) < 2, peak
        yield from press(2)  # Tracks
        yield from wait(0.3)
        peak, _ = yield from hit(2, "velocity 127")
        assert abs(peak - 8000) < 2, peak
        start = len(audio.heard)
        chip.set(pads={0: 40000})
        yield from wait(0.1)
        chip.set()
        yield from wait(0.1)
        assert not any(f[0] for f in audio.heard[start:]), "the trial stayed"
        yield from press(10)  # Inst, back on the browser
        yield from wait(1.0)
        yield from tap(*load)
        yield from wait(0.5)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 1000) < 2, peak
        yield from press(2)
        yield from wait(0.3)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 1000) < 2, "loading didn't keep the preset"

        # "Load sample": the same browser on the card's samples, from its root. The pad plays
        # the highlighted one, and Load keeps it.
        yield from press(10)
        yield from wait(0.3)
        load_sample, second_row = (1182, 30), (700, 160)
        yield from tap(*load_sample)
        yield from wait(0.5)
        # Kits, then A, then the snare.
        for spot in (second_row, first_row, second_row):
            yield from tap(*spot)
            yield from wait(0.3)
        yield from wait(1.0)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 4000) < 2, ("the sample on trial", peak)
        yield from tap(*load)
        yield from wait(0.5)
        yield from tap(388, 276)  # the pad has a sound: Replace (#67)
        yield from wait(0.5)
        yield from press(2)
        yield from wait(0.3)
        peak, _ = yield from hit(0, "velocity 127")
        assert abs(peak - 4000) < 2, ("the loaded sample", peak)
        yield from answer("kit 1 /Presets/Mine/Soft kit/Soft kit.json")

        # "Save here" makes a preset of the track's sounds, and asks before writing over one.
        # Loading went to the sound's first tab, so on through them again.
        for _ in range(6):
            yield from press(10)
        yield from wait(1.0)
        save, keep_both = (894, 33), (640, 276)
        saved_as = "# groove ok: saved /Presets/Mine/Track 1 sound"
        card.writable = True
        yield from tap(*save)  # asks for a name, with one filled in
        yield from wait(0.5)
        assert saved_as + ".json" in (yield from tapped(*done, saved_as))
        yield from wait(1.0)
        yield from tap(*save)
        yield from wait(0.5)
        yield from tap(*done)
        yield from wait(0.5)
        assert saved_as + " 2.json" in (yield from tapped(*keep_both, saved_as))
        yield from wait(1.0)
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        assert b'"sample": "/Presets/soft.wav"' in image.data
        # What was saved loads again.
        assert "track 2 has 1 sounds" in (
            yield from answer("keys 2 /Presets/Mine/Track 1 sound 2.json")
        )
        chip.set(buttons=[14, 15])
        for _ in range(1_000_000):
            b.take_in(b.ep_in)
            yield

    # Twice the usual limit: it takes ten minutes alone, and longer beside the others.
    b = Bento(session, tick=32_000).run(limit=1800)
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_idea():
    """A random idea (#88): presets from the card are loaded and music is made up for them.
    Another takes its place without a question, as long as nothing was done to it."""
    disk = exfat_image.Image()
    presets = disk.folder(disk.root, "Presets")
    # A path past 64 letters, which was once cut off.
    kits = disk.folder(presets, "Kits of every sort that someone has collected over the years")
    disk.file(disk.root, "Kick.wav", wave_file([9000] * 4000))
    disk.file(disk.root, "Tone C3.wav", wave_file([6000, -6000] * 12000))
    kit = {
        "shokado": "drumkit",
        "version": 1,
        "pads": [{"pad": 1, "sample": "/Kick.wav"}],
    }
    keys = {
        "shokado": "multisample",
        "version": 1,
        "zones": [{"sample": "/Tone C3.wav", "root": 60}],
    }
    disk.file(kits, "Small.json", json.dumps(kit).encode())
    disk.file(presets, "Tone.json", json.dumps(keys).encode())
    disk.check()

    def session(b):
        card = b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def line_with(want):
            text = yield from receive_text(b, want)
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        def answer(line, want=b"# groove ok"):
            yield from send(b, line.encode() + b"\n")
            return (yield from line_with(want))

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        yield from greet(b)
        b.sound = b.screen = True
        yield from answer("groove 10", b"# sound started")
        yield from answer("press proj", b"# press ok")
        yield from wait(0.5)
        text = yield from answer("tap 882 167", b"# groove ok: an idea")
        assert "track 4 has 1 sounds" in text, text
        yield from wait(1.0)
        # On an idea the button opens a box: keep the drums for another one, which then
        # loads the other three, and go back to the one before.
        keep_drums, another, last = "tap 356 230", "tap 388 320", "tap 640 320"
        for spots, loaded in (([another], True), ([keep_drums, another], False), ([last], False)):
            yield from answer("tap 882 167", b"# tap ok")
            yield from wait(0.5)
            for spot in spots[:-1]:
                yield from answer(spot, b"# tap ok")
                yield from wait(0.5)
            text = yield from answer(spots[-1], b"# groove ok: an idea")
            assert "track 4 has 1 sounds" in text, text
            assert ("track 1 has" in text) == loaded or spots == [last], text
            yield from wait(1.0)
        start = len(b.audio_chip.heard)
        yield from answer("press play", b"# press ok")
        yield from wait(2.5)
        assert any(moment[0] for moment in b.audio_chip.heard[start:]), "silence"
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted


def test_engines():
    """A sampler, a granular and a wavetable track: loaded, played, made at random out of the
    card's wavetables, one step back, saved and opened."""
    disk = exfat_image.Image()
    beat = [12000 * (n % 6000 < 3000) for n in range(24000)]
    disk.file(disk.root, "Beat.wav", wave_file(beat))
    wave = [int(12000 * math.sin(math.tau * n / 2048)) for n in range(2048)]
    ours = disk.folder(disk.root, "Wavetables")
    disk.file(ours, "Sine.wav", wave_file(wave * 3))
    stocks = disk.folder(disk.folder(disk.root, "Patches"), "Wavetable")
    for name in ("One", "Two"):
        preset = disk.folder(stocks, name)
        disk.file(preset, "Square.wav", wave_file([9000] * 1024 + [-9000] * 1024))
        disk.file(preset, "preview.wav", wave_file([1] * 4096))
    disk.folder(disk.root, "Projects")
    disk.check()

    def session(b):
        chip, audio, card = b.second_chip, b.audio_chip, b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def line_with(want):
            text = yield from receive_text(b, want)
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        def answer(line, want=b"# groove ok"):
            yield from send(b, line.encode() + b"\n")
            return (yield from line_with(want))

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        def press(button):
            chip.set(buttons=[button])
            yield from wait(0.03)
            chip.set()
            yield from wait(0.03)

        def loudest(pad):
            start = len(audio.heard)
            chip.set(pads={pad: 40000})
            yield from wait(0.15)
            chip.set()
            yield from wait(0.1)
            return max(abs(moment[0]) for moment in audio.heard[start:]) / (
                0.1 * 2147483392
            )

        def tapped(x, y, want):
            b.touch_chip.touch((0, y, 1279 - x))
            text = yield from line_with(want)
            b.touch_chip.touch()
            yield from wait(0.2)
            return text

        yield from greet(b)
        b.sound = b.screen = True
        yield from answer("groove 10", b"# sound started")
        # Cut where it gets loud: a slice for each of the four hits.
        text = yield from answer("sampler 1 /Beat.wav")
        assert "track 1 has 4 sounds" in text, text
        assert abs((yield from loudest(3)) - 12000 / 32768) < 0.01
        assert (yield from loudest(4)) < 0.001, "there is no fifth slice"
        text = yield from answer("granular 2 /Beat.wav")
        assert "track 2 has 1 sounds" in text, text
        text = yield from answer("wavetable 3 /Wavetables")
        assert "track 3 has 1 sounds" in text, text
        for _ in range(2):
            yield from press(9)  # Right: grains, then waves
            assert (yield from loudest(0)) > 0.05
        yield from press(10)  # Inst
        yield from wait(0.5)
        text = yield from tapped(240, 392, b"# groove ok")
        assert "# groove 2 wavetables" in text and "track 3 has 2 sounds" in text, text
        text = yield from tapped(640, 392, b"# groove ok")
        assert "track 3 has 1 sounds" in text, text
        yield from tapped(240, 392, b"# groove ok")

        card.writable = True
        yield from answer("save All")
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        assert project_in(image.data)["tracks"][2]["type"] == "wavetable"
        text = yield from answer("open All")
        assert "opened All.shk, 3 samples, 0 missing" in text, text
        for pad in (0, 7):
            assert (yield from loudest(pad)) > 0.01
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_controller_port():
    """The second USB port and its 5 V are on while the groovebox is open, and only then."""
    seen = []

    def session(b):
        yield from greet(b)

        def ask(line, until):
            yield from send(b, line + b"\n")
            return (yield from receive_text(b, until))

        def port():
            clock = bool(b.regs.get(RCC + 0xD8, 0) & USB2_ON)
            return clock, bool(b.regs.get(GPIOB + 0x14, 0) >> 15 & 1)

        seen.append(port())
        b.sound = b.screen = True
        yield from ask(b"groove", b"# sound started")
        for _ in range(2000):
            b.take_in(b.ep_in)
            yield
        seen.append(port())
        yield from ask(b"screen", b"# screen ")
        for _ in range(2000):
            b.take_in(b.ep_in)
            yield
        seen.append(port())
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert seen == [(False, False), (True, True), (False, False)], seen


def disk_ask(b, command, data=b"", room=0):
    """A SCSI command to the card as a drive: what came back and the status."""

    def packet(sent):
        b.rx += [(b.disk_out, 2, sent), (b.disk_out, 3, b"")]
        while b.rx:
            yield
        for _ in range(20):
            yield

    size = len(data) if data else room
    head = struct.pack("<4sIIBBB", b"USBC", 77, size, 0 if data else 0x80, 0, len(command))
    yield from packet(head + command.ljust(16, b"\0"))
    for at in range(0, len(data), 512):
        yield from packet(data[at : at + 512])
    got = b""
    while True:
        part = yield from wait_in(b, b.disk_in)
        if len(part) == 13 and part.startswith(b"USBS"):
            assert struct.unpack_from("<I", part, 4)[0] == 77
            return got, part[12]
        got += part


def test_card_mode():
    """microSD mode (#103): the computer reads and writes the card, block 0 too, and only
    while the mode is on. Ejecting it or Left brings the groovebox back."""
    disk = exfat_image.Image()

    def session(b):
        card = b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )
        card.writable = True
        card.card_mode = True

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        def ask(line, until):
            yield from send(b, line + b"\n")
            return (yield from receive_text(b, until))

        def transfer(opcode, at, count):
            return struct.pack(">BBIBHB", opcode, 0, at, 0, count, 0)

        def enter():
            yield from wait(0.5)
            yield from ask(b"tap 1252 460", b"# tap ok")  # the menu
            yield from wait(0.3)
            yield from ask(b"tap 1092 402", b"# card mode\r\n")

        yield from greet(b)
        b.sound = b.screen = True
        yield from ask(b"groove 10", b"# sound started")
        yield from wait(1)
        # Not before the mode is on: there is no card for the computer.
        assert (yield from disk_ask(b, b"\0"))[1] == 1
        sense, _ = yield from disk_ask(b, b"\3\0\0\0\x12", room=18)
        assert (sense[2], sense[12]) == (2, 0x3A), sense.hex()
        _, status = yield from disk_ask(b, transfer(0x2A, 0, 1), bytes(512))
        assert status == 1 and not card.written

        for _ in range(4):  # Proj, then on to its Bento tab
            yield from ask(b"press proj", b"# press ok")
            yield from wait(0.3)
        yield from enter()
        assert (yield from disk_ask(b, b"\0"))[1] == 1  # a new card
        assert (yield from disk_ask(b, b"\0"))[1] == 0
        size, _ = yield from disk_ask(b, b"\x25", room=8)
        blocks = struct.unpack(">II", size)
        assert blocks == ((card.SIZE + 1) * 1024 - 1, 512), blocks
        first, status = yield from disk_ask(b, transfer(0x28, 0, 3), room=1536)
        assert status == 0 and first == card.content(0, 3)
        # Block 0 as it was, and new blocks, more than go in one piece.
        new = bytes(n % 251 for n in range(40 * 512))
        _, status = yield from disk_ask(b, transfer(0x2A, 0, 1), first[:512])
        assert status == 0 and card.written == [0]
        _, status = yield from disk_ask(b, transfer(0x2A, 900000, 40), new)
        assert status == 0
        assert card.content(900000, 40) == new
        got, status = yield from disk_ask(b, transfer(0x28, 900000, 40), room=len(new))
        assert status == 0 and got == new
        assert "has the card" in (yield from ask(b"files", b"\r\n"))
        # Left waits while the computer has just written.
        yield from ask(b"press left", b"# press ok")
        assert (yield from disk_ask(b, b"\0"))[1] == 0
        # Ejected: the groovebox comes back, and the card is gone for the computer.
        yield from disk_ask(b, b"\x1b\0\0\0\2")
        yield from receive_text(b, b"# sound started")
        assert (yield from disk_ask(b, b"\0"))[1] == 1
        yield from wait(1)

        for _ in range(4):
            yield from ask(b"press proj", b"# press ok")
            yield from wait(0.3)
        yield from enter()
        yield from wait(0.2)
        yield from send(b, b"press left\n")
        yield from receive_text(b, b"# sound started")
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted
    assert 25 in b.card.commands


def test_picture():
    """The PC pushes buttons and gets what is on the screen, whole, while it plays."""

    def session(b):
        def ask(line, until):
            yield from send(b, line + b"\n")
            return (yield from receive_text(b, until))

        def picture():
            yield from send(b, b"picture\n")
            data = b""
            while b"# picture ends, checksum " not in data or not data.endswith(
                b"\r\n"
            ):
                data += yield from wait_in(b, b.ep_in)
                assert b"# picture failed" not in data
                if b"# picture starts" in data and len(data) < 1500:
                    b.shown = render(b)
            _, _, data = data.partition(b"# picture starts, 1228800 bytes\r\n")
            data, end = data[:1228800], data[1228800:].split(b"\r\n")[0]
            assert end == b"# picture ends, checksum %08x" % zlib.crc32(data), end
            want = b"".join(
                struct.pack("<480H", *(row[x] for row in b.shown))
                for x in reversed(range(1280))
            )
            assert data == want, "not what was on the screen"
            return data

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        yield from greet(b)
        ready = yield from picture()
        assert "press failed" in (yield from ask(b"press inst", b"\r\n"))
        assert "tap failed" in (yield from ask(b"tap 10 10", b"\r\n"))
        b.sound = b.screen = True
        yield from ask(b"groove 10", b"# sound started")
        yield from ask(b"press play", b"# press ok")
        yield from wait(1)
        first = yield from picture()
        assert first != ready
        yield from ask(b"press mixer", b"# press ok")
        yield from wait(1)
        assert (yield from picture()) != first, "the screens stopped"
        # A PC that asks and doesn't listen can't stop the screens.
        yield from send(b, b"picture\n")
        start = b.regs[LTDC + 0x84 + 0x28]
        end = b.seconds + 2
        shown = set()
        while b.seconds < end:
            shown.add(b.regs[LTDC + 0x84 + 0x28])
            yield
        assert len(shown) == 2 and start in shown, "the screens stopped"
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_chords():
    """A track of keys plays chords, then an arpeggio that Hold keeps going until Stop."""
    disk = exfat_image.Image()
    disk.file(disk.root, "Long.wav", wave_file([4000] * 48000))
    disk.check()

    def session(b):
        chip, audio, card = b.second_chip, b.audio_chip, b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        def press(button):
            chip.set(buttons=[button])
            yield from wait(0.03)
            chip.set()
            yield from wait(0.03)

        def tap(x, y):
            b.touch_chip.touch((0, y, 1279 - x))
            yield from wait(0.2)
            b.touch_chip.touch()
            yield from wait(0.4)

        def levels(seconds):
            """How loud it is, in notes of the sample."""
            start = len(audio.heard)
            yield from wait(seconds)
            one = 4000 / 32768 * 0.1 * 2147483392
            return [abs(moment[0]) / one for moment in audio.heard[start:]]

        def hit(seconds):
            chip.set(pads={8: 65535})
            heard = yield from levels(seconds)
            chip.set()
            return max(heard)

        yield from greet(b)
        b.sound = b.screen = True
        yield from send(b, b"groove 10\n")
        yield from receive_text(b, b"# sound started")
        yield from send(b, b"keys 1 /Long.wav\n")
        yield from receive_text(b, b"# groove ok")
        one = yield from hit(0.1)
        yield from wait(0.1)
        for _ in range(4):
            yield from press(10)  # Inst: Sample, Envelope, Filter, Play
        yield from wait(0.5)  # a tap goes by what is drawn
        yield from tap(400, 38)  # Chords
        three = yield from hit(0.1)
        # Three notes, which share their loudness.
        assert abs(three / one - math.sqrt(3)) < 0.05, (one, three)
        yield from wait(0.1)
        yield from tap(400, 38)
        yield from tap(1200, 38)  # Arpeggiator
        yield from tap(800, 390)  # Hold
        yield from hit(0.05)
        heard = yield from levels(0.6)
        # It falls slowly after a note, and is loud again at once when the next one starts.
        peaks = [max(heard[n : n + 240]) for n in range(0, len(heard), 240)]
        starts = sum(
            before < 0.3 * one and now > 0.8 * one
            for before, now in zip(peaks, peaks[1:])
        )
        assert starts in (4, 5), f"{starts} notes in 0.6 s, 8 a second"
        yield from press(14)  # Stop
        yield from wait(0.1)
        assert max((yield from levels(0.3))) < 0.01 * one
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    # A slower processor would draw too long for the sound to keep its time.
    b = Bento(session, tick=8_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_recovery():
    """Turning off with unsaved work keeps it in a file of its own, or stays on if it
    can't. The next groovebox offers it back, and saving it empties that file."""
    disk = exfat_image.Image()
    kit = disk.folder(disk.folder(disk.root, "Kits"), "A")
    disk.file(kit, "1 kick.wav", wave_file([8000] * 4800))
    disk.folder(disk.root, "Shokado")
    disk.check()
    card_blocks = {
        2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
        for n in range(len(disk.data) // 512)
    }

    def contents(card):
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        return image.data

    def wait(b, seconds):
        end = b.seconds + seconds
        while b.seconds < end:
            b.take_in(b.ep_in)
            yield

    def answer(b, line, until=b"# groove ok"):
        yield from send(b, line.encode() + b"\n")
        text = yield from receive_text(b, until)
        while not text.endswith("\r\n"):
            text += yield from receive_text(b, b"\r\n")
        return text

    def start(b):
        yield from greet(b)
        b.card.blocks.update(card_blocks)
        b.sound = b.screen = True  # it uses the big memory
        yield from answer(b, "groove 10", b"# sound started")

    def leave(b):
        b.second_chip.set(buttons=[14, 15])
        for _ in range(1_000_000):
            b.take_in(b.ep_in)
            yield

    def turn_off(b):
        yield from start(b)
        yield from answer(b, "kit 1 /Kits/A")
        card = b.card
        # A card that wasn't removed cleanly isn't written to, so we stay on.
        boot = card.blocks[2048]
        card.blocks[2048] = boot[:106] + bytes([boot[106] | 2]) + boot[107:]
        b.power_down = True
        yield from wait(b, 2.5)
        b.power_down = False
        yield from receive_text(b, b"# groove failed, staying on")
        yield from wait(b, 0.5)
        assert "# hello" in (yield from ask(b, "hello"))
        card.blocks[2048] = boot
        card.writable = True
        b.power_down = True
        yield from wait(b, 2.5)
        b.power_down = False
        text = yield from receive_text(b, b"# off")
        assert "# groove ok: kept unsaved work" in text, text
        card.writable = False
        data = contents(card)
        assert b"/Kits/A/1 kick.wav" in data
        card_blocks.update(card.blocks)
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = Bento(turn_off, tick=32_000).run()
    check_writes(b, off=True)
    assert b.restarted and b.worst_feed < 1

    def bring_back(b):
        yield from start(b)
        yield from wait(b, 2.5)  # past the splash
        card = b.card
        card.writable = False
        b.touch_chip.touch((0, 276, 1279 - 388))  # "Bring it back"
        yield from receive_text(b, b"# groove ok: recovered, 0 missing")
        b.touch_chip.touch()
        yield from wait(b, 0.5)
        card.writable = True
        yield from answer(b, "save Again")
        yield from wait(b, 0.5)
        card.writable = False
        contents(card)
        card_blocks.update(card.blocks)
        yield from leave(b)

    b = Bento(bring_back, tick=32_000).run()
    check_writes(b)
    assert b.restarted

    def nothing_kept(b):
        yield from start(b)
        yield from wait(b, 2.5)
        # Turning off with nothing changed writes nothing: the card can't be written.
        b.power_down = True
        yield from wait(b, 2.5)
        b.power_down = False
        text = yield from receive_text(b, b"# off")
        assert "kept" not in text, text
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = Bento(nothing_kept, tick=32_000).run()
    check_writes(b, off=True)


def test_full_battery_while_off():
    """A battery that gets full while off is written into the settings on the card."""
    disk = exfat_image.Image()
    pads = ", ".join(["[1000, 800]"] * 16)
    old = f'{{"pads": [{pads}], "battery": [4000, 65535, 0], "last": "Song"}}'
    disk.file(disk.folder(disk.root, "Shokado"), "system.json", old.encode())
    disk.check()
    blocks = len(disk.data) // 512
    kept = []

    def session(b):
        yield from greet(b)
        for n in range(blocks):
            b.card.blocks[2048 + n] = bytes(disk.data[n * 512 : n * 512 + 512])
        b.audio_chip.usb_meter = USB_5V
        yield from hold_power(b, 2.5)
        b.card.writable = True
        # 4.08 V, with the charger done.
        b.audio_chip.meter, b.audio_chip.status = 0x1004, 0
        yield from receive_text(b, b"# groove ok: saved /Shokado/system.json")
        yield from wait_seconds(b, 2)
        kept.append(b"".join(b.card.blocks[2048 + n] for n in range(blocks)))
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = Bento(session, tick=640_000).run()
    check_writes(b, off=True)
    assert b.restarted
    assert b'"battery": [4000, 0, 4079]' in kept[0]
    assert b'"last": "Song"' in kept[0]


def test_start_up():
    """The groovebox opens with the last project or the template, as set on the System page,
    and not with what the bento restarted over the last time."""
    disk = exfat_image.Image()
    kit = disk.folder(disk.folder(disk.root, "Kits"), "A")
    disk.file(kit, "1 kick.wav", wave_file([8000] * 4800))
    nonsense = b'{"shokado": "project", "version": 1, "tracks": [nonsense'
    disk.file(disk.folder(disk.root, "Projects"), "Bad.shk", nonsense)
    disk.check()

    def session(b):
        card, chip = b.card, b.second_chip
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def wait(seconds):
            end = b.seconds + seconds
            while b.seconds < end:
                b.take_in(b.ep_in)
                yield

        def answer(line, until=b"# groove ok"):
            yield from send(b, line.encode() + b"\n")
            text = yield from receive_text(b, until)
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        def told(want):
            text = yield from receive_text(b, want.encode())
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            yield from wait(0.3)
            return text

        def press(*buttons):
            chip.set(buttons=buttons)
            yield from wait(0.03)
            chip.set()
            yield from wait(0.03)

        def tap(x, y):
            b.touch_chip.touch((0, y, 1279 - x))
            yield from wait(0.2)
            b.touch_chip.touch()
            yield from wait(0.2)

        def again(want):
            """Close the groovebox and start it again, up to what it says it did."""
            yield from ask(b, "memory 1")
            yield from send(b, b"groove 10\n")
            return (yield from told(want))

        yield from greet(b)
        b.sound = b.screen = True  # it uses the big memory
        yield from answer("groove 10", b"# sound started")
        yield from answer("kit 1 /Kits/A")
        card.writable = True
        yield from answer("save First", b"saved /Shokado/system.json")
        yield from wait(0.5)
        card.writable = False
        assert "1 samples, 0 missing" in (
            yield from again("# groove ok: opened First.shk")
        )

        # As if a restart came while it was being opened.
        mark = zlib.crc32(b"First")
        b.uc.mem_write(0x38000100, struct.pack("<II", mark, mark ^ 0xFFFFFFFF))
        text = yield from again("# groove First: the bento restarted while opening it")
        assert "opened First" not in text, text
        yield from again("# groove ok: opened First.shk")

        # "Save as template" in the Proj menu, then start with it: the Setup tab.
        yield from press(7)  # Proj
        yield from wait(2.5)
        yield from tap(1252, 460)
        card.writable = True
        b.touch_chip.touch((0, 290, 1279 - 1090))
        yield from told("# groove ok: saved /Shokado/template.json")
        b.touch_chip.touch()
        yield from wait(0.5)
        yield from press(7)  # Projects
        yield from press(7)  # Setup
        yield from press(8)  # Down: the knobs turn its bottom row
        yield from wait(0.5)
        chip.set(knobs=(0, 0, 0, 0, -300, 0, 0, 0))  # Start with: Template
        yield from wait(0.5)
        chip.set(buttons=[2])  # Tracks, which keeps the settings
        yield from told("# groove ok: saved /Shokado/system.json")
        chip.set()
        yield from wait(0.5)
        card.writable = False
        assert "0 missing" in (yield from again("# groove ok: opened the template"))

        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        assert b'"start": 2,' in image.data and b'"last": "First"' in image.data

        # A damaged file empties the project. Saving then must not go over the one that
        # was open.
        yield from answer("open First")
        yield from answer("open Bad", b"failed")
        yield from press(7)  # Proj
        yield from wait(0.5)
        card.writable = True
        yield from tap(1252, 460)
        yield from tap(1090, 122)  # Save, which asks for a name
        yield from wait(0.5)
        b.touch_chip.touch((0, 433, 1279 - 1150))  # the keyboard's Save
        text = yield from told(".shk, ")
        b.touch_chip.touch()
        assert "/First.shk" not in text, text
        yield from wait(0.5)
        card.writable = False
        chip.set(buttons=[14, 15])
        for _ in range(1_000_000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted


def test_put():
    """Files from the PC are saved on the card, but not over others unasked, and not damaged
    ones."""
    disk = exfat_image.Image()
    disk.file(disk.root, "old.txt", b"old")
    disk.check()
    data = random.Random(7).randbytes(5000)

    def session(b):
        card = b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )

        def put(path, word="put", crc=None):
            line = f"{word} {len(data)} {zlib.crc32(data) if crc is None else crc:08x} {path}"
            yield from send(b, line.encode() + b"\n")
            text = yield from receive_text(b, b"\r\n")
            assert text == "# put ready\r\n", text
            for at in range(0, len(data), 512):
                yield from send(b, data[at : at + 512])
            text = yield from receive_text(b, b"# put ")
            while not text.endswith("\r\n"):
                text += yield from receive_text(b, b"\r\n")
            return text

        yield from greet(b)
        b.screen = True
        assert (yield from ask(b, "screen")).startswith("# screen started")
        card.writable = True
        assert "put ok: 5000 bytes" in (yield from put("/Kits/New/a.bin"))
        written = len(card.written)
        assert "such a file already" in (yield from put("/old.txt"))
        assert "wrong checksum" in (yield from put("/b.bin", crc=1))
        assert len(card.written) == written, "a refused file was written"
        assert "put ok" in (yield from put("/old.txt", "replace"))
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        assert image.data.count(data[:512]) >= 2
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_put_without_second_chip():
    """If a bento2.bin doesn't work, nothing answers there. Then a good one still gets onto the
    card over USB, for the bootloader to install."""
    disk = exfat_image.Image()
    disk.file(disk.root, "bento2.bin", b"broken" * 900)
    disk.check()
    data = random.Random(8).randbytes(9000)

    def session(b):
        card = b.card
        card.blocks.update(
            {
                2048 + n: bytes(disk.data[n * 512 : n * 512 + 512])
                for n in range(len(disk.data) // 512)
            }
        )
        b.second_chip.silent = True
        yield from greet(b)
        yield from wait_seconds(b, 6)
        assert not b.audio_chip.messages, "the groovebox opened without buttons"
        assert "# the second chip hasn't said what it runs" in (
            yield from ask(b, "info")
        )
        card.writable = True
        yield from send(
            b, f"replace {len(data)} {zlib.crc32(data):08x} /bento2.bin\n".encode()
        )
        assert (yield from receive_text(b, b"\r\n")) == "# put ready\r\n"
        for at in range(0, len(data), 512):
            yield from send(b, data[at : at + 512])
        text = yield from receive_text(b, b"# put ")
        while not text.endswith("\r\n"):
            text += yield from receive_text(b, b"\r\n")
        assert "put ok: 9000 bytes" in text, text
        card.writable = False
        image = exfat_image.Image.__new__(exfat_image.Image)
        image.data = b"".join(
            card.blocks[2048 + n] for n in range(len(disk.data) // 512)
        )
        image.check()
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000, autostart=True)
    b.audio_chip.usb_meter = 5000
    b.run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_screen_like_stock():
    """Every write to the screen hardware is the same as in stock's disk mode, in the
    same order, except that the timing is the main app's."""
    log, regs = stock_screen.record(stock_screen.SCREEN_START)
    timing = stock_screen.main_app_timing()

    def session(b):
        yield from greet(b)
        start = len(b.writes)
        yield from send(b, b"screen\n")
        b.answer = yield from receive_text(b, b"\r\n")
        # The screen already runs, so this stops it first. Compare from the reset on.
        start = max(
            i for i, w in enumerate(b.writes) if i >= start and w[0] == RCC + 0x8C
        )
        b.ours = [w for w in b.writes[start:] if w[0] < 0xE0000000]
        b.after = dict(b.regs)
        check_picture(render(b), 0xFC00)
        text = yield from ask(b, "color 123456")
        assert text == "# ok\r\n", text
        check_picture(render(b), 0x11AA)
        for line, reg, want in [
            ("light 100", TIM8 + 0x38, 8000),
            ("light 0", TIM8 + 0x38, 0),
        ]:
            text = yield from ask(b, line)
            assert text == "# ok\r\n" and b.regs[reg] == want, (line, text)
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000).run()
    assert b.answer.startswith(
        "# screen started, drawing 1, panel id Some([12, 34, 56])"
    ), b.answer
    check_writes(b)
    assert b.worst_feed < 1, "watchdog fed too slowly"
    stock = []
    for address, *values in (w for w in log if w[0] != "pause"):
        if address in timing and values[0] != values[1]:
            half = (
                address == DSI + 0x18 and values[1] & 0xFF == 0
            )  # written in two halves
            values[1] = timing[address] & (0xFF0000 if half else 0xFFFFFFFF)
        stock.append((address, *values))

    def changes(writes, base, length, skip=()):
        return [
            (hex(a - base), hex(new))
            for a, old, new in writes
            if base <= a < base + length and a - base not in skip and old != new
        ]

    # 6C and 70 are the panel commands. 2C is the colour, 24 applies the picture's place.
    for name, base, length, skip in [
        ("DSI", DSI, 0x1000, (0x6C, 0x70)),
        ("LTDC", LTDC, 0x84, (0x24, 0x2C)),
    ]:
        ours = [(a, old, new) for a, new, old in b.ours]
        want, got = (
            changes(stock, base, length, skip),
            changes(ours, base, length, skip),
        )
        assert len(want) > 5 and got == want, (
            f"{name}: {[x for x in zip(want, got) if x[0] != x[1]][:3]}"
        )
    want = stock_screen.panel_commands(stock)
    got = stock_screen.panel_commands([(a, old, new) for a, new, old in b.ours])
    assert len(want) == 23 and got == want, "panel commands differ"
    for reg, mask in [
        (0x28, 0x03F00000),
        (0x2C, 0x01000F00),
        (0x44, 0xFFFFFFFF),
    ]:
        assert (b.after.get(RCC + reg, 0) ^ regs.get(RCC + reg, 0)) & mask == 0, (
            f"pixel clock {reg:x}"
        )
    # Not stock's divider since #58 (the user's OK of 2026-12-30): 3.072 MHz times 250, a
    # 19th of it for the screen and a 16th, 48 MHz, for the controller's USB port.
    divider = b.after[RCC + 0x40]
    times, pixel, usb2 = [
        (divider >> at & most) + 1 for at, most in ((0, 511), (24, 127), (16, 127))
    ]
    vco = 6_144_000 / 2 * times
    assert vco / usb2 == 48_000_000, vco / usb2
    assert abs(vco / pixel / 40_448_000 - 1) < 0.001, vco / pixel
    assert b.after[RCC + 0x2C] >> 23 & 1, "the 48 MHz output is off"
    for reg in (0x2C, 0x28, 0x30):
        assert b.after.get(TIM8 + reg, 0) == regs.get(TIM8 + reg, 0), (
            f"backlight timer {reg:x}"
        )
    for reg, bits in [(0x00, 0x3C0C), (0x20, 0xF << 24)]:
        shared = 0x3C0C if reg == 0 else bits
        assert (b.after[GPIOJ + reg] ^ regs[GPIOJ + reg]) & shared == 0, f"pins {reg:x}"
    times = {command: at for at, command in b.command_times}
    assert times[0x2905] - times[0x1105] > 1, "the panel needs a second to wake up"


def test_screen_trouble():
    """Without a panel, or without a working DSI, we still answer and carry on."""

    def session(b):
        yield from greet(b)
        b.screen = True
        yield from send(b, b"screen\n")
        text = yield from receive_text(b, b"\r\n")
        assert "panel id None" in text, text
        b.no_dsi = True
        yield from send(b, b"screen\n")
        text = yield from receive_text(b, b"\r\n")
        assert text == "# screen failed: no DSI power\r\n", text
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=64_000, panel_id=None).run()
    assert b.restarted and b.worst_feed < 1


def one_session(fast, **options):
    b = Bento(full_session, **options).run()
    assert b.dumped and b.dumped[0] == bytes(b.flash) and b.fast == fast
    check_writes(b)
    return b


def test_no_crystal():
    """Stays at 64 MHz and carries on."""
    b = one_session(False, crystal=False)
    assert "core voltage 1, full speed 0" in b.info, b.info


def test_flash_wait_states():
    b = one_session(False, flash_wait=1)
    assert "core voltage 1, full speed 0" in b.info, b.info


def test_no_usb_chip():
    """Nothing to do without it, so start over."""
    b = Bento(usb_clock=False, tick=640_000).run()
    assert b.restarted and 30 < b.seconds < 40 and b.worst_feed < 1, b.seconds
    check_writes(b)


def restart_by_reboot(b):
    yield from send(b, b"reboot\n")
    for _ in range(100000):
        b.take_in(b.ep_in)
        yield


def wait_seconds(b, seconds):
    since = b.seconds
    while b.seconds < since + seconds:
        if b.ep_in is not None:
            b.take_in(b.ep_in)
        yield


def test_charger():
    """Set up once, with charging switched on only when there is a battery."""

    def session(b):
        yield from greet(b)
        yield from wait_seconds(b, 12)
        yield from restart_by_reboot(b)

    for meter, more in [(0x0F00, CHARGER_ONCE_BATTERY), (0, [])]:
        b = Bento(session, tick=64_000)
        b.audio_chip.meter = meter  # before it starts, which is when it first looks
        b.run()
        assert b.audio_chip.charger_writes == CHARGER_SET_UP + more, (
            b.audio_chip.charger_writes
        )
        check_writes(b)


def test_second_core():
    """It sleeps, is given an address and runs our program."""
    core = start_and_load(stock=False)
    # Its first program sets nothing but its sleep, and leaves the memory alone.
    assert core.writes[0] == (0xE000ED10, 0), core.writes


def test_stock_second_core():
    """The same with stock's code in flash, where we change what it goes back to."""
    core = start_and_load(stock=True)
    assert core.writes[0][0] == 0xE000ED10, "not the end of stock's sleep"


def start_and_load(stock):
    """Start our program on the M4. It keeps running while another build is loaded."""
    answers, below = [], []

    def session(b):
        yield from greet(b)
        # What was below our stack and mailbox: nothing of ours goes there.
        below.append(bytes(b.second_core.uc.mem_read(SHARED, 0x1C000)))
        for line in ("m4", "m4 start", "m4", "m4 start"):
            answers.append((yield from ask(b, line)))
        b.shared_writes = set()
        yield from load_build(b)
        yield from greet(b, f"memory, build {zlib.crc32(b.build):08x}")
        assert not b.shared_writes, "loading a build touches the M4"
        answers.append((yield from ask(b, "m4")))
        yield from restart_by_reboot(b)

    b = Bento(session, tick=64_000)
    b.start_second_core(stock)
    b.run()
    core = b.second_core
    assert not core.error, core.error
    assert answers[0] == "# m4 asleep\r\n", answers
    counts = [
        int(
            re.fullmatch(
                r"# m4 runs our program, core 410fc241, count (\d+), same result as the m7\r\n",
                answers[n],
            )[1]
        )
        for n in (1, 2, 4)
    ]
    assert counts == sorted(set(counts)), counts
    assert answers[3] == "# m4 failed: it already runs\r\n", answers
    # All that our program changes of its own core: settings, then its memory protection.
    settings = [
        (at, value)
        for at, value in core.writes[1:]
        if at not in (0xE000ED9C, 0xE000EDA0)
    ]
    assert settings == [
        (0xE000ED08, 0x3003C000),
        (0xE000ED10, 0),
        (0xE000ED94, 0),
        (0xE000ED88, 0xF00000),
        (0xE000ED94, 5),
    ], core.writes
    bases = [value & ~0x1F for at, value in core.writes if at == 0xE000ED9C]
    assert bases == [FLASH, FLASH_REGS, PWR, 0x58004000, I2C1, SDRAM], [
        hex(b) for b in bases
    ]
    assert bytes(core.uc.mem_read(SHARED, 0x1C000)) == below[0], "it writes elsewhere"
    check_writes(b)
    return core


def test_second_core_sleeps_on():
    """It doesn't wake up at first. Starting it once more is safe and works."""
    answers = []

    def session(b):
        yield from greet(b)
        for line in ("m4 start", "m4", "m4 start"):
            answers.append((yield from ask(b, line)))
        yield from restart_by_reboot(b)

    b = Bento(session, tick=64_000)
    b.start_second_core()
    b.second_core.misses = 1
    b.run()
    assert answers[0] == "# m4 failed: it was woken, but our program doesn't run\r\n", (
        answers
    )
    assert answers[1].startswith("# m4 unknown, 3003c041 "), answers
    assert answers[2].startswith("# m4 runs our program, core 410fc241, "), answers
    check_writes(b)


def close(ours, theirs):
    """Whether two 16 bit pixels are at most one step of red, green and blue apart."""
    steps = [(11, 0x1F), (5, 0x3F), (0, 0x1F)]
    return ours == theirs or all(
        abs((ours >> at & top) - (theirs >> at & top)) <= 1 for at, top in steps
    )


def test_second_core_draws():
    """The groovebox's screens, drawn by the M4 with the blitter, look as the M7 draws them
    alone. Only the edges of letters may differ, by one step: the blitter rounds its way."""
    seen = {}

    def drawn_by(second):
        def session(b):
            chip = b.second_chip

            def wait(seconds):
                end = b.seconds + seconds
                while b.seconds < end:
                    b.take_in(b.ep_in)
                    yield

            yield from greet(b)
            b.sound = b.screen = True  # it uses the big memory
            yield from send(b, b"groove 10\n")
            said = yield from receive_text(b, b"# sound started")
            assert ("# groove screens: the m4 draws" in said) == second, said
            b.picture_guard = True
            pictures = seen.setdefault(second, [])
            for button in (None, 5):  # the Tracks page, then the Mixer
                if button is not None:
                    chip.set(buttons=(button,))
                    yield from wait(0.05)
                    chip.set()
                yield from wait(3)
                pictures.append(render(b))
            b.picture_guard = False
            yield from send(b, b"screen\n")
            yield from wait(0.5)
            yield from restart_by_reboot(b)

        b = Bento(session, tick=64_000)
        if second:
            b.start_second_core()
        b.run()
        return b

    drawn_by(False)
    b = drawn_by(True)
    assert not b.second_core.error, b.second_core.error
    assert b.second_core.jobs > 4, f"the M4 only drew {b.second_core.jobs} times"
    assert seen[True][0] != seen[True][1], "the page didn't change"
    assert b.second_core.blitter.jobs > 100 * b.second_core.jobs, (
        "the blitter doesn't draw"
    )
    for number, (ours, theirs) in enumerate(zip(seen[True], seen[False])):
        for y, (row, expected) in enumerate(zip(ours, theirs)):
            for x, pair in enumerate(zip(row, expected)):
                assert close(*pair), f"screen {number}: {pair} at {x} {y}"


def test_second_core_elsewhere():
    """With stock's code in flash: if the M4 isn't exactly where we expect it, nothing of it is touched."""
    for at, value in [
        (0x3003BCDC, 0x081171CD),
        (0x3003BCDC, 0),
        (0x3003A928, 0xDEADBEEF),
    ]:
        answers = []

        def session(b, answers=answers):
            yield from greet(b)
            for line in ("m4", "m4 start"):
                answers.append((yield from ask(b, line)))
            b.sound = b.screen = True
            yield from send(b, b"groove 10\n")
            answers.append((yield from receive_text(b, b"# sound started")))
            yield from send(b, b"screen\n")
            yield from wait_seconds(b, 0.5)
            yield from restart_by_reboot(b)

        b = Bento(session, tick=64_000)
        b.start_second_core(stock=True)
        b.uc.mem_write(at, struct.pack("<I", value))
        b.run()
        assert re.match("# m4 unknown, ", answers[0]), answers
        assert answers[1] == "# m4 failed: it isn't asleep where it should be\r\n", (
            answers
        )
        assert (
            "# groove screens: the m7 draws, m4: it isn't asleep where it should be"
            in answers[2]
        ), answers
        assert not b.shared_writes and not b.second_core.awake
        assert not any(a == EXTI_C2EMR3 for a, *_ in b.writes)
        check_writes(b)


def test_idle_off():
    """Ten minutes without a PC and without a press, and it turns off."""

    def session(b):
        yield from greet(b)
        b.usb_died = b.seconds
        disconnect = bytes([0x18, 0x52])
        while disconnect not in b.audio_chip.charger_writes:
            yield
        b.took = b.seconds - b.usb_died
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = Bento(session, tick=640_000).run()
    assert 599 < b.took < 610 and b.worst_feed < 1, b.took
    check_writes(b, off=True)


def hold_power(b, seconds):
    for down, length in [(False, 0.2), (True, seconds), (False, 0.2)]:
        b.power_down, since = down, b.seconds
        while b.seconds < since + length:
            b.take_in(b.ep_in)
            yield


def test_power_off():
    """Holding the power button turns off. The battery is only disconnected without a PC.
    Holding it for a second while off restarts."""

    def session(unplugged_first):
        def run(b):
            audio = b.audio_chip
            yield from greet(b)
            yield from hold_power(b, 1)
            assert (yield from ask(b, "hello")).startswith("# hello"), (
                "a short press turned off"
            )
            disconnect = bytes([0x18, 0x52])
            if unplugged_first:
                b.usb_died = b.seconds
                since = b.seconds
                while b.seconds < since + 2:
                    yield
                assert disconnect not in audio.charger_writes, "off without the button"
                yield from hold_power(b, 2.5)
            else:
                audio.usb_meter = USB_5V
                yield from hold_power(b, 2.5)
                assert "# off" in (yield from ask(b, "sound"))
                yield from wait_seconds(b, 1)
                # Asked for already, and it waits for USB power to go.
                assert audio.charger_writes.count(disconnect) == 1, audio.charger_writes
                b.usb_died, audio.usb_meter = b.seconds, 0
            since = b.seconds
            while b.seconds < since + 2:
                yield
            asked = 1 if unplugged_first else 2
            assert audio.charger_writes.count(disconnect) == asked, audio.charger_writes
            yield from hold_power(b, 1.2)
            raise AssertionError("the press did not restart")

        return run

    for unplugged_first in (False, True):
        b = Bento(session(unplugged_first), tick=64_000).run()
        check_writes(b, off=True)
        # Turning on takes the request back.
        assert (
            b.restarted
            and b.audio_chip.charger_writes[-1] == bytes([0x18, 0x50])
            and b.worst_feed < 1
        )


SWITCHED_OFF, USB_5V = 0x4F460001, 5036
SHIP_MODE = bytes([0x18, 0x52])


def woken_bento(session, left=SWITCHED_OFF, meter=0x0F00):
    """Off, and just plugged in."""
    b = Bento(session, tick=64_000)
    b.regs[BKP0], b.audio_chip.usb_meter, b.audio_chip.meter = left, USB_5V, meter
    return b


def test_button_wakes():
    """Turned off and then started with the button, on battery: a normal start."""

    def session(b):
        yield from greet(b)
        assert b.regs[BKP0] == 1 and b.regs[TIM8 + 0x38] == 4000
        yield from restart_by_reboot(b)

    b = woken_bento(session)
    b.audio_chip.usb_meter = 0
    check_writes(b.run())


def test_off_and_charging():
    """Plugged in while off: it shows the battery, stays off and charges until USB power goes.
    A short press shows the battery again, and the second chip stays in reset. A charger that doesn't answer isn't USB power gone."""

    def session(b):
        audio, light = b.audio_chip, TIM8 + 0x38
        yield from greet(b)
        assert "# off" in (yield from ask(b, "sound"))
        b.usb_died = b.seconds
        yield from wait_seconds(b, 6)
        assert b.regs[BKP0] == SWITCHED_OFF, hex(b.regs[BKP0])
        assert b.regs[light] == 0, "the picture stayed"
        assert b.second_chip.held, "the button lights are still on"
        yield from hold_power(b, 0.3)
        yield from wait_seconds(b, 1)
        assert b.regs[light] == 4000, "the power button did not show the battery"
        yield from wait_seconds(b, 5)
        assert b.regs[light] == 0, "the picture stayed"
        audio.charger_silent = True
        yield from wait_seconds(b, 3)
        audio.charger_silent = False
        yield from wait_seconds(b, 15)
        # Asked for while plugged in, once, so it happens at unplugging even if the meter
        # keeps its old value from then on (#37).
        asked = CHARGER_SET_UP + CHARGER_ONCE_BATTERY + [SHIP_MODE]
        assert audio.charger_writes == asked, audio.charger_writes
        assert audio.charger & 3 == 2, "nothing waits for unplugging"
        assert b.regs[light] == 0, "something lit the screen"
        audio.usb_meter = 0
        yield from wait_seconds(b, 2)
        assert audio.charger_writes.count(SHIP_MODE) == 2, "not off after unplugging"
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = woken_bento(session).run()
    check_writes(b, off=True)
    assert b.restarted and b.worst_feed < 1
    assert b.audio_chip.charger & 3 == 0, "turning on didn't take the request back"


def test_usb_limit():
    """The charger changes its limit for USB by itself, and gets ours back: soon while the
    battery shows, else within seconds. Nothing is sent while the limit is right."""

    def changed(b, limit, within):
        audio = b.audio_chip
        audio.usb_limit, count = bytes.fromhex(limit), len(audio.charger_writes)
        yield from wait_seconds(b, within)
        assert audio.charger_writes[count:] == [bytes([0x06]) + USB_LIMIT], (
            audio.charger_writes[count:]
        )

    def session(b):
        yield from greet(b)
        if b.woken:
            yield from hold_power(b, 0.3)
            yield from changed(b, "9001", 1)
            yield from wait_seconds(b, 5)
            yield from changed(b, "9001", 6)
            yield from hold_power(b, 1.2)
        else:
            yield from changed(b, "000a", 6)
            yield from restart_by_reboot(b)

    for woken in (True, False):
        b = woken_bento(session, left=SWITCHED_OFF if woken else 1)
        b.woken = woken
        check_writes(b.run(), off=woken)
        assert b.restarted and b.worst_feed < 1


def test_load_while_off():
    """Woken by USB power it takes a build, which starts as if it had been on. The charger's
    registers can be read, before and after."""

    def registers(b):
        text = yield from ask(b, "charger")
        want = [("settings", range(0x02, 0x20)), ("meters", range(0x23, 0x39))]
        assert text == "".join(
            f"# charger {name} {bytes(part).hex()}\r\n" for name, part in want
        ), text

    def session(b):
        yield from greet(b)
        yield from registers(b)
        assert b.second_chip.held and "# off" in (yield from ask(b, "sound"))
        assert "off" in (yield from ask(b, "put 4 00000000 /a"))
        yield from load_build(b)
        assert not b.second_chip.held
        yield from greet(b, running=f"memory, build {zlib.crc32(b.build):08x}")
        assert "# commands" in (yield from ask(b, "what")), "the build stayed off"
        yield from registers(b)
        yield from wait_seconds(b, 1)
        assert b.regs[BKP0] == 1 and b.second_chip.count, (
            "the second chip doesn't answer"
        )
        yield from restart_by_reboot(b)

    b = woken_bento(session).run()
    assert b.restarted and len(b.earlier_writes) == 1 and b.worst_feed < 1
    check_writes(b)


def test_charging_with_late_meter():
    """The battery is seen late, and it still charges while off."""

    def session(b):
        yield from greet(b)
        assert "# off" in (yield from ask(b, "sound"))
        assert CHARGER_ONCE_BATTERY[1] not in b.audio_chip.charger_writes
        b.audio_chip.meter = 0x0F00
        yield from wait_seconds(b, 12)
        assert CHARGER_ONCE_BATTERY[1] in b.audio_chip.charger_writes, (
            "it does not charge"
        )
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = woken_bento(session, meter=0).run()
    check_writes(b, off=True)


def test_off_on_wall_charger():
    """Turned off on a charger: the battery stays connected."""

    def session(b):
        yield from greet(b)
        b.usb_died = b.seconds
        yield from wait_seconds(b, 1)
        yield from hold_power(b, 2.5)
        yield from wait_seconds(b, 12)
        assert b.regs[TIM8 + 0x38] == 0 and b.regs[BKP0] == SWITCHED_OFF
        assert b.audio_chip.charger_writes.count(SHIP_MODE) == 1, "not asked for"
        yield from hold_power(b, 1.2)
        raise AssertionError("the press did not restart")

    b = woken_bento(session, left=1).run()
    check_writes(b, off=True)
    assert b.audio_chip.charger & 3 == 0, "turning on didn't take the request back"


def test_way_out():
    """Stop and Play for 3 seconds restart, also without USB or the screen. Only
    one of them, or not long enough, doesn't. Play alone opens the groovebox, and the way out
    works there too."""

    def session(b):
        yield from greet(b)
        b.usb_died, b.sound = b.seconds, True
        for buttons, seconds in [
            ([], 1),
            ([14], 4),
            ([15], 4),
            ([14, 15], 2.5),
            ([15], 0.5),
            ([14, 15], 9),
        ]:
            b.second_chip.set(buttons=buttons)
            b.pressed = b.seconds
            while b.seconds < b.pressed + seconds:
                b.take_in(b.ep_in)
                yield
        raise AssertionError("no way out")

    b = Bento(session, tick=64_000).run()
    assert b.restarted and 2.95 < b.seconds - b.pressed < 3.2, b.seconds - b.pressed
    assert b.audio_chip.messages, "Play didn't open the groovebox"
    check_writes(b)


def test_peek():
    """The question to a patched second chip, and what stock's answers to it."""

    def session(b):
        chip = b.second_chip
        chip.memory = {0x08000000: bytes(range(32)), 0x08000020: None}
        yield from greet(b)
        text = yield from ask(b, "peek 08000000")
        assert text == f"# peek 08000000 {bytes(range(32)).hex()}\r\n", text
        assert (yield from ask(b, "peek 08000020")) == "# peek 08000020 refused\r\n"
        chip.damage = 12  # out of step: it needs a silence
        text = yield from ask(b, "peek 08000000")
        assert text.startswith("# peek 08000000 00010203"), text
        chip.memory = {}
        text = yield from ask(b, "peek 08000000")
        assert text.startswith("# peek failed: no answer"), text
        assert (yield from ask(b, "peek 08000001")).startswith("# commands:")
        yield from send(b, b"reboot\n")
        for _ in range(100000):
            b.take_in(b.ep_in)
            yield

    b = Bento(session, tick=32_000).run()
    check_writes(b)
    assert b.restarted and b.worst_feed < 1


def test_unlocked_flash_is_refused():
    b = Bento()
    entry_write = b.on_write

    def drop_lock(uc, access, addr, size, value, user):
        entry_write(uc, access, addr, size, value, user)
        if addr == FLASH_REGS + 0x10C:
            b.regs[addr] = 0

    b.uc.hook_add(UC_HOOK_MEM_WRITE, drop_lock, None, FLASH_REGS, FLASH_REGS + 0xFFF)
    b.run()
    assert not b.went_high and not b.voltage_set
    assert b.restarted and not any(w[0] == IWDG for w in b.writes)


# Started first, so the whole run isn't longer than it has to be.
SLOW = (
    "test_picture",
    "test_idle_off",
    "test_sound",
    "test_controls",
    "test_streaming",
    "test_groove",
    "test_engines",
    "test_chords",
    "test_load",
    "test_recovery",
    "test_start_up",
)


def run_test(name):
    """In its own process: whether it passed, and what it printed."""
    output = io.StringIO()
    started = time.monotonic()
    passed = True
    with contextlib.redirect_stdout(output):
        try:
            globals()[name]()
        except AssertionError as e:
            passed = False
            print(f"FAIL  {name}: {e}")
        except Exception:
            passed = False
            print(f"FAIL  {name}:\n{traceback.format_exc()}")
    if passed:
        print(f"ok    {name} ({time.monotonic() - started:.0f} s)")
    return passed, output.getvalue()


def main(wanted):
    """Run the tests side by side, one for each processor."""
    names = [n for n in globals() if n.startswith("test_")]
    unknown = sorted(set(wanted) - set(names))
    if unknown:
        sys.exit(f"no such test: {', '.join(unknown)}")
    names = [n for n in names if not wanted or n in wanted]
    failed = 0
    with concurrent.futures.ProcessPoolExecutor(os.process_cpu_count()) as pool:
        # The long ones first, so none of them starts when the others are nearly done.
        order = sorted(names, key=lambda n: n not in SLOW)
        for done in concurrent.futures.as_completed(
            [pool.submit(run_test, n) for n in order]
        ):
            passed, output = done.result()
            failed += not passed
            print(output, end="", flush=True)
    print(f"{len(names) - failed} passed, {failed} failed")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
