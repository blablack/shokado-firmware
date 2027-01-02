"""The main chip's M4 for the emulator: our own code in flash or stock's, from its reset until
it sleeps, and whatever the M7 makes of it after that. Both cores see the same memory."""

import struct

from unicorn import (
    UC_ARCH_ARM,
    UC_HOOK_CODE,
    UC_HOOK_MEM_INVALID,
    UC_HOOK_MEM_WRITE,
    UC_MODE_MCLASS,
    UC_MODE_THUMB,
    Uc,
)
from unicorn.arm_const import (
    UC_ARM_REG_C1_C0_2,
    UC_ARM_REG_PC,
    UC_ARM_REG_SP,
    UC_CPU_ARM_CORTEX_M4,
)

FLASH, APP = 0x08000000, 0x08100000
SHARED, SHARED_LEN = 0x30000000, 0x48000
RAM, RAM_LEN = 0x24000000, 0x80000  # where a loaded build is
SCB, CORE_ID = 0xE000ED00, 0x410FC241
WFE = b"\x20\xbf"
SLEEPER_MARK = b"LS4M"  # behind the vectors of our program in flash
JOB = 0x3003FF18  # where the M7 puts a function for it to call
PROGRAM = 0x3003C000  # where our program is copied to
POLLS = 40  # a job is done when the M7 has asked this often: a real one takes a while
# What a job may use of the big memory: the two pictures, the project with the bank behind
# it, and the start of the samples.
PROJECT = (0xC4400000, 0x100000)
PICTURES = [(0xC0000000, 0x12C000), (0xC4800000, 0x12C000)]
POOL = (0xC4E00000, 0x100000)
LETTERS = (0xC0140000, 0xC0000)  # turned, for the blitter
LIST = (0xC4200000, 0x40000)  # a picture written down, before it is painted
DMA2D = 0x52001000
FILL, BLEND = 3 << 16, 2 << 16


def parts(pixel):
    """A 16 bit pixel as red, green and blue of 8 bits."""
    red, green, blue = pixel >> 11, pixel >> 5 & 0x3F, pixel & 0x1F
    return red << 3 | red >> 2, green << 2 | green >> 4, blue << 3 | blue >> 2


class Blitter:
    """The chip's blitter, as the reference manual says it works. Done at once."""

    def __init__(self, uc, regs):
        self.uc, self.regs = uc, regs
        self.jobs, self.picture, self.known = 0, None, {}

    def reg(self, offset):
        return self.regs.get(DMA2D + offset, 0)

    def lines(self, address, skip, size, wide, count):
        """Where each line starts. All of it must be in one part of memory."""
        starts = [address + n * (wide + skip) * size for n in range(count)]
        return starts, starts[-1] + wide * size

    def start(self, control):
        size, out = self.reg(0x44), self.reg(0x3C)
        wide, count = size >> 16, size & 0xFFFF
        assert wide and count, "the blitter has nothing to do"
        assert not out % 2, "the blitter writes to an odd address"
        starts, end = self.lines(out, self.reg(0x40), 2, wide, count)
        base, length = self.picture
        assert base <= out and end <= base + length, f"the blitter writes to {out:08x} - {end:08x}"
        # Lines are columns of the screen, of which 480 are in a row of memory.
        assert (out - base) % 960 + wide * 2 <= 960, "a box goes over the screen's edge"
        assert self.reg(0x34) == 2, "it doesn't write 16 bit pixels"
        self.jobs += 1
        if control & 0x70000 == FILL:
            line = struct.pack("<H", self.reg(0x38)) * wide
            for at in starts:
                self.uc.mem_write(at, line)
            return
        assert control & 0x70000 == BLEND, f"blitter mode {control:x}"
        assert (self.reg(0x14), self.reg(0x18)) == (out, self.reg(0x40)), "blends onto something else"
        assert self.reg(0x24) == 2, "what is there isn't 16 bit pixels"
        kind, color = self.reg(0x1C), self.reg(0x20)
        assert kind & 0xF == 9, "letters are one byte for each pixel"
        front, front_end = self.lines(self.reg(0x0C), self.reg(0x10), 1, wide, count)
        same = kind >> 24 if kind >> 16 & 3 == 1 else None
        if same is None:
            first, length = LETTERS
            assert first <= front[0] and front_end <= first + length, "that is no letter"
        for at, source in zip(starts, front):
            alphas = bytes([same]) * wide if same is not None else self.uc.mem_read(source, wide)
            if any(alphas):
                under = struct.unpack(f"<{wide}H", self.uc.mem_read(at, wide * 2))
                mixed = [self.mix(color, pixel, alpha) for pixel, alpha in zip(under, alphas)]
                self.uc.mem_write(at, struct.pack(f"<{wide}H", *mixed))

    def mix(self, color, pixel, alpha):
        key = (color, pixel, alpha)
        if key not in self.known:
            over = (color >> 16 & 0xFF, color >> 8 & 0xFF, color & 0xFF)
            red, green, blue = (
                (top * alpha + below * (255 - alpha)) // 255
                for top, below in zip(over, parts(pixel))
            )
            self.known[key] = red >> 3 << 11 | green >> 2 << 5 | blue >> 3
        return self.known[key]


class SecondCore:
    def __init__(self, flash):
        self.regs, self.writes, self.waits = {SCB: CORE_ID}, [], []
        self.awake, self.error = False, None
        self.jobs, self.in_job = 0, False  # functions of ours it has finished, and in one now
        self.misses = 0  # how many events don't wake it
        self.event = False  # one was sent that it hasn't slept off yet
        self.polls = 0
        self.shown = None  # the picture on the screen, None while they change places
        uc = self.uc = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        uc.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M4)
        uc.mem_map(FLASH, 0x200000)
        uc.mem_write(FLASH, bytes(flash))
        uc.mem_map(SHARED, SHARED_LEN)
        uc.mem_map(RAM, RAM_LEN)
        uc.reg_write(
            UC_ARM_REG_C1_C0_2, 0xF00000
        )  # its own FPU switch is one of the registers here
        for base in (0x40000000, 0x50000000, 0x52000000, 0x58000000, 0xE0000000):
            uc.mmio_map(base, 0x100000, self.read, base, self.write, base)
        sleep_search = uc.hook_add(UC_HOOK_CODE, self.on_code)
        for base, size in [*PICTURES, PROJECT, POOL, LETTERS, LIST]:
            uc.mem_map(base, size)
        self.blitter = Blitter(uc, self.regs)
        # Only this word: the emulator goes wrong when it watches what drawing writes.
        uc.hook_add(UC_HOOK_MEM_WRITE, self.on_job, None, JOB, JOB + 3)
        uc.hook_add(UC_HOOK_MEM_INVALID, self.on_invalid)
        stack, reset = struct.unpack_from("<II", flash, APP - FLASH)
        self.ours = flash[APP - FLASH + 0x40 :][:4] == SLEEPER_MARK
        self.sleeps_at = 1 if self.ours else 2
        uc.reg_write(UC_ARM_REG_SP, stack)
        uc.emu_start(reset | 1, 0xFFFFFFFE, count=20_000_000)
        assert len(self.waits) == self.sleeps_at, f"the M4 doesn't sleep where we think: {self.waits}"
        uc.hook_del(sleep_search)  # it makes drawing take for ever
        self.resume = self.waits[-1] + 2
        self.writes = []

    def read(self, _uc, offset, _size, base):
        return self.regs.get(base + offset, 0)

    def write(self, _uc, offset, _size, value, base):
        at = base + offset
        self.regs[at] = value
        if DMA2D <= at < DMA2D + 0x1000:
            if at == DMA2D and value & 1:
                try:
                    self.blitter.start(value)
                except AssertionError as error:
                    self.error = self.error or str(error)
                self.regs[at] = value & ~1
            return
        self.writes.append((at, value))

    def on_code(self, uc, at, size, _):
        # In stock's the first wait only clears an old event, the second one is the sleep.
        if size == 2 and not self.awake and bytes(uc.mem_read(at, 2)) == WFE:
            self.waits.append(at)
            if len(self.waits) == self.sleeps_at:
                uc.emu_stop()
            else:
                uc.reg_write(UC_ARM_REG_PC, at + 2 | 1)

    def on_job(self, uc, _access, _at, _size, value, _):
        if value == 0 and self.in_job:
            self.jobs += 1
            uc.emu_stop()

    def on_invalid(self, _uc, _access, at, *_):
        self.error = f"the M4 went to {at:08x}"
        return False

    def run(self, m7):
        """Go on with the memory as the M7 left it: to the end of a job if there is one,
        or else for a while."""
        if self.awake and not self.event:
            return  # its program sleeps until the M7 sends an event
        job = struct.unpack("<I", m7.mem_read(JOB, 4))[0] if self.awake else 0
        if job:
            self.polls += 1
            if self.polls < POLLS:
                return
            self.polls = 0
        self.uc.mem_write(SHARED, bytes(m7.mem_read(SHARED, SHARED_LEN)))
        self.uc.mem_write(RAM, bytes(m7.mem_read(RAM, RAM_LEN)))
        if job:
            for base, size in [*PICTURES, PROJECT, POOL, LETTERS, LIST]:
                self.uc.mem_write(base, bytes(m7.mem_read(base, size)))
            # What the job may draw into is what the M7 says, and never what is shown.
            argument = struct.unpack("<I", m7.mem_read(JOB + 4, 4))[0]
            self.blitter.picture = PICTURES[argument & 1]
        self.awake, self.in_job, self.event = True, bool(job), False
        done, drawn = self.jobs, self.blitter.jobs
        # Where our program sleeps. The emulator can't execute that itself, so it stops in
        # front of it, and goes on behind it after the next event.
        sleep = PROGRAM + bytes(self.uc.mem_read(PROGRAM, 0x200)).index(WFE)
        self.uc.emu_start(self.resume | 1, sleep, count=500_000_000 if job else 5000)
        if job and self.jobs > done and self.uc.reg_read(UC_ARM_REG_PC) != sleep:
            self.in_job = False  # it stopped on its way there, at the word that says so
            self.uc.emu_start(self.uc.reg_read(UC_ARM_REG_PC) | 1, sleep, count=5000)
        reached = self.uc.reg_read(UC_ARM_REG_PC)
        assert reached == sleep, f"our program on the M4 doesn't go to sleep: {reached:08x}"
        self.resume = sleep + 2
        m7.mem_write(SHARED, bytes(self.uc.mem_read(SHARED, SHARED_LEN)))
        if job:
            assert self.jobs == done + 1, "the job on the M4 doesn't end"
            if self.blitter.jobs > drawn and self.blitter.picture[0] == self.shown:
                self.error = self.error or "it draws into the picture on the screen"
            if self.blitter.jobs > drawn and self.shown is None:
                self.error = self.error or "it draws while the pictures change places"
            for base, size in PICTURES:
                m7.mem_write(base, bytes(self.uc.mem_read(base, size)))
