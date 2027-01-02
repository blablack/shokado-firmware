#!/usr/bin/env python3
"""Run our own bento2.bin in an emulator, and compare it with stock's.

  .venv/bin/python tests/controller.py [--alone] [name]

What needs stock's bento2.bin is left out with --alone, and without private/stock. Passing here does NOT prove it works on the device.
"""

import contextlib
import io
import os
import random
import struct
import sys
import time
import traceback
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
import image
import second_chip
from second_chip import (
    ADC, BASE, CYCLES_PER_US, FLASH, GPIO, ITS_FLASH, PWR, RCC, SCB, SPI1, SPI2, SPI3, STOP, WATCHDOG, Chip, Stock,
)
from unicorn import UC_HOOK_BLOCK, UC_HOOK_MEM_READ

LOCK = [(FLASH + 0x0C, 1), (FLASH + 0x18, 1), (FLASH + 0x04, 0), (FLASH + 0x08, 0)]
# The bento's pins that are ours, by port. PF10 and others go to the QSPI chip.
OUR_PINS = {
    "A": {6, 7, 15}, "B": {1, 4, 5, 8}, "C": {4, 5, 10, 12}, "D": {5}, "E": {3, 4, 5, 6, 10, 11, 12}, "G": {11}, "I": {1, 2, 3, 4},
}
FIRMWARE = image.ROOT / "target/shokado-controller.bin"
STOCK_FILE = image.STOCK / "bento2.bin"
BYTE_US = 11  # the main chip sends at 0.75 MHz
# The way for sound to the main chip and back (#79), allowed by the user on 2026-12-30: the
# audio port, the second set of streams and what tells them when to move.
SAI1, DMA2, DMAMUX1 = 0x40015800, 0x40020400, 0x40020800
# The timer whose interrupt drives the lights (#79), allowed by the user on 2026-12-31.
TIM6 = 0x40001000


class Ours(Chip):
    """Ours, run from its reset, with what happens around it as time goes by."""

    def __init__(self, ready=True):
        super().__init__(FIRMWARE.read_bytes())
        self.uc.mem_write(ITS_FLASH, random.Random(5).randbytes(0x20000))
        self.flash_reads = []
        self.uc.hook_add(UC_HOOK_MEM_READ, self.on_flash_read, None, ITS_FLASH, ITS_FLASH + 0x1FFFF)
        self.at = self.reset
        if ready:
            self.run(12_000)

    def on_flash_read(self, uc, access, addr, size, value, user):
        self.flash_reads.append(addr)

    def run(self, microseconds):
        """Until the program's clock says so, with the timer's interrupts when they are due."""
        until = self.cycles + microseconds * CYCLES_PER_US
        while self.cycles < until:
            before = self.cycles
            due = self.due()
            # Before the timer runs, look for it every 50 us.
            next_look = before + 50 * CYCLES_PER_US if due is None else max(due, before + 1)
            self.until = min(until, next_look)
            self.uc.emu_start(self.at | 1, 0xFFFFFFFE, count=5_000_000)
            self.at = self.uc.reg_read(second_chip.UC_ARM_REG_PC)
            assert self.cycles > before, f"it hangs at {self.at:08x}"
            due = self.due()
            if due is not None and self.cycles >= due:
                self.interrupt()

    def exchange(self, message):
        """As the main chip does it: 72 bytes both ways, in step."""
        self.selected, got = True, []
        for byte in message:
            self.to_chip.append(byte)
            assert self.from_chip, "nothing to send"
            got.append(self.from_chip.pop(0))
            self.room += 1
            self.run(BYTE_US)
        self.selected = False
        self.run(100)
        return bytes(got)

    def controls(self):
        """What it sends now. The first answer is from before."""
        self.exchange(lights())
        reply = self.exchange(lights())
        assert good(reply), reply.hex()
        assert reply[:4] == struct.pack("<HH", 3, 60) and reply[58:68] == bytes(10), reply.hex()
        return reply[8:58]


def link_checksum(data):
    """A CRC-32 but for its shift, which keeps the sign."""
    crc = -1
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = crc >> 1 ^ (0xEDB88320 - (1 << 32) if crc & 1 else 0)
    return ~crc & 0xFFFFFFFF


def swapped(data):
    """Its numbers of 16 bits the other way around."""
    return b"".join(data[at + 1 : at - 1 if at else None : -1] for at in range(0, len(data), 2))


def with_checksum(body):
    body = body.ljust(68, b"\0")
    return body + struct.pack("<I", link_checksum(body))


def lights(brightness=1000, lit=0, colors=bytes(48), press=0):
    return with_checksum(struct.pack("<HHHHII", 2, 66, 0, 0, brightness, lit) + colors + struct.pack("<h", press))


def good(reply):
    """The checksum is made before the version goes into bytes 4 and 5."""
    return struct.unpack("<I", reply[68:])[0] == link_checksum(reply[:4] + b"\0\0" + reply[6:68])


def test_locks_first():
    chip = Ours(ready=False)
    chip.run(12_000)
    outside = [(addr, value) for addr, value in chip.writes if not 0xE0000000 <= addr]
    assert outside[:4] == LOCK, [f"{addr:08x}={value:x}" for addr, value in outside[:6]]
    touched = [addr for addr, _ in outside[4:] if 0x52000000 <= addr < 0x52010000]
    assert not touched, "it wrote to the flash or the QSPI controller"
    assert not chip.flash_reads, "it read the bootloader's flash"
    system = [addr for addr, _ in chip.writes if addr >= 0xE0000000]
    assert SCB + 0x0C not in system, "it restarts the chip itself"


def test_not_locked():
    """If the flash can't be locked it doesn't run."""
    chip = Ours(ready=False)
    write = chip.write

    def unlockable(uc, offset, size, value, base):
        write(uc, offset, size, value, base)
        chip.regs[FLASH + 0x0C] = 0

    chip.write = unlockable
    chip.uc.mem_unmap(0x52000000, 0x10000)
    chip.uc.mmio_map(0x52000000, 0x10000, chip.read, 0x52000000, unlockable, 0x52000000)
    chip.uc.emu_start(chip.reset | 1, 0xFFFFFFFE, count=200_000)
    assert all(addr >= 0x52000000 for addr, _ in chip.writes), "it went on"


def test_touches_only_its_own():
    chip = Ours()
    allowed = [(RCC, 0x100), (ADC, 0x400), (SPI1, 0x60), (SPI2, 0x60), (SPI3, 0x60), (0xE000E000, 0x1000)]
    allowed += [(SAI1, 0x400), (DMA2, 0x400), (DMAMUX1, 0x400), (TIM6, 0x400)]
    allowed += [(GPIO + (ord(port) - 65) * 0x400, 0x28) for port in OUR_PINS]
    for addr, value in chip.writes[4:]:
        if addr == PWR + 0x0C:
            assert value == 0b010, "the wrong power supply"
        elif addr == PWR + 0x18:
            assert value & 0xC000 == 0xC000, "the wrong core voltage"
        elif addr == WATCHDOG:
            assert value in (0xCCCC, 0xAAAA)
        else:
            assert any(base <= addr < base + size for base, size in allowed) or addr in dict(LOCK), f"wrote {addr:08x}"


def test_power_on():
    """After a power-on the supply has to be set up before the core voltage can change, and after
    a restart it still is."""
    cold = Ours()
    assert [value for addr, value in cold.writes if addr == PWR + 0x0C] == [0b010]
    warm = Ours(ready=False)
    warm.regs[PWR + 0x0C], warm.supplied = 0b010, True
    warm.run(12_000)
    assert PWR + 0x0C not in [addr for addr, _ in warm.writes]
    assert good(cold.exchange(lights())) and good(warm.exchange(lights()))


def test_clocked_first():
    """Without its clock a part ignores what is written to it."""
    clocks = {ADC: (0xD8, 5), SPI1: (0xF0, 12), SPI2: (0xE8, 14), SPI3: (0xE8, 15)}
    clocks |= {SAI1: (0xF0, 22), DMA2: (0xD8, 1), DMAMUX1: (0xD8, 1), TIM6: (0xE8, 4)}
    clocks |= {GPIO + port * 0x400: (0xE0, port) for port in range(11)}
    on = {}
    for addr, value in Ours().writes:
        if RCC <= addr < RCC + 0x100:
            on[addr - RCC] = value
        elif addr & ~0x3FF in clocks:
            register, bit = clocks[addr & ~0x3FF]
            assert on.get(register, 0) >> bit & 1, f"wrote {addr:08x} without its clock"


def test_pins():
    """Only the modes of our own pins change, whatever the others were."""
    chip = Ours(ready=False)
    for port in range(11):
        chip.regs[GPIO + port * 0x400] = 0xABFFFFFF
        for register in (0x08, 0x20, 0x24):
            chip.regs[GPIO + port * 0x400 + register] = 0x5A5A5A5A
    chip.run(12_000)
    for port in range(11):
        ours = OUR_PINS.get(chr(65 + port), set())
        for register, before, bits in ((0, 0xABFFFFFF, 2), (0x08, 0x5A5A5A5A, 2), (0x20, 0x5A5A5A5A, 4), (0x24, 0x5A5A5A5A, 4)):
            changed = chip.regs[GPIO + port * 0x400 + register] ^ before
            for number in range(32 // bits):
                pin = number + (8 if register == 0x24 else 0)
                if changed >> number * bits & (1 << bits) - 1:
                    assert pin in ours, f"it changed P{chr(65 + port)}{pin}"


def test_bus_never_too_fast():
    """The program comes through the QSPI chip meanwhile: the bus has to be divided first."""
    chip = Ours()
    order = [(addr, value) for addr, value in chip.writes if addr in (RCC + 0x10, RCC + 0x18, PWR + 0x18)]
    fast = next(n for n, (addr, value) in enumerate(order) if addr == RCC + 0x10 and value & 7 == 3)
    assert (RCC + 0x18, 0x48) in order[:fast] and any(addr == PWR + 0x18 for addr, _ in order[:fast])
    assert not [value for addr, value in order[fast + 1 :]], "it changes the clocks again"


def sends_settings(delay_type=0):
    """The main chip asking for the sends (#79): flags, shimmer, then the delay's type, flutter and tone."""
    rest = struct.pack("<H", 1200) + bytes([0x18, 0, delay_type, 50, 50])
    return with_checksum(struct.pack("<HHHH", 0x5A03, 0, 0, 0) + bytes([70, 60, 45, 60, 7, 35]) + rest)


def test_sends():
    """What arrives is run once the settings have come, and comes back marked. The big memory
    holds rubbish until then. Then again with the tape delay."""
    for delay_type in (0, 1):
        runs_the_sends(delay_type)


def runs_the_sends(delay_type):
    chip = Ours()
    chip.uc.mem_write(0x24000000, random.Random(7).randbytes(0x80000))
    chip.exchange(sends_settings(delay_type))
    # Sound in two channels and the main chip's mark, all landed one channel on.
    for place in range(256):
        word = struct.pack("<I", 0x53467FC3) if place % 8 == 5 else struct.pack("<f", 0.3 if place % 8 in (1, 3) else 0.0)
        chip.uc.mem_write(0x30000000 + place * 4, word)
    for piece in range(1, 40):
        chip.regs[DMA2 + 0x14] = 256 - piece % 4 * 64
        chip.run(700)
    marks = struct.unpack("<256I", chip.uc.mem_read(0x30000400, 1024))[4::8]
    assert set(marks) == {0x53467FC2}, marks[:8]
    assert good(chip.exchange(lights())) and chip.controls()


def test_sends_given_up():
    """Two restarts in the sends, and it leaves them alone and says where they were."""
    chip = Ours(ready=False)
    chip.uc.mem_write(0x38000000, struct.pack("<6I", 0x53450001, 1, 2, 0, 0x200, 0x90001234))
    chip.run(12_000)
    chip.exchange(sends_settings())
    chip.run(20_000)
    assert struct.unpack("<6I", chip.uc.mem_read(0x38000000, 24))[1:3] == (2, 0)
    chip.exchange(lights())
    reply = chip.exchange(lights())
    assert good(reply) and reply[58:68] == struct.pack("<BBII", 2, 2, 0x200, 0x90001234), reply.hex()


def test_protection():
    chip = Ours()
    regions, number = {}, None
    for addr, value in chip.writes:
        if addr == SCB + 0x98:
            number = value
        elif addr in (SCB + 0x9C, SCB + 0xA0):
            regions.setdefault(number, {})[addr] = value
    assert chip.regs[SCB + 0x94] == 5, "the protection is off"

    def rules(at):
        """Those of the last region that has this address."""
        found = None
        for _, region in sorted(regions.items()):
            base, rule = region[SCB + 0x9C], region[SCB + 0xA0]
            if rule & 1 and base <= at < base + (2 << (rule >> 1 & 0x1F)):
                found = rule >> 24 & 7
        return found

    for nothing in (ITS_FLASH, ITS_FLASH + 0x1FFFF, FLASH, FLASH + 4, 0x52005000, 0x60000000, 0x80000000, 0x90800000):
        assert rules(nothing) == 0, f"{nothing:08x} is open"
    assert rules(BASE) == 6 and rules(BASE + 0x7FFFFF) == 6, "the program can be written"
    assert all(rules(at) is None for at in (0x20000000, RCC, SPI3, 0x52004000))


def test_link():
    chip = Ours()
    assert good(chip.exchange(bytes(72))), "the very first answer"
    # Cut short, as after a restart of the main chip.
    for length in (1, 17, 71):
        chip.exchange(lights()[:length])
        assert good(chip.exchange(lights())), f"out of step after {length} bytes"
    version = struct.unpack_from("<H", chip.exchange(lights()), 4)[0]
    assert version == 1000, "the main chip can't tell that it is ours"
    # A long silence changes nothing.
    chip.run(300_000)
    assert good(chip.exchange(lights()))


def test_damaged_lights():
    chip = Ours()
    chip.exchange(lights(lit=0xFFFFFFFF, colors=b"\xff" * 48))
    chip.run(10_000)
    before = {pattern for pattern, _ in chip.shown[-32:]}
    damaged = bytearray(lights())
    damaged[30] ^= 4
    chip.exchange(damaged)
    chip.run(10_000)
    assert {pattern for pattern, _ in chip.shown[-32:]} == before


def test_never_long_away():
    """A byte from the main chip waits in the port for 170 us at most. Counted in
    instructions between two looks at the port."""
    chip = Ours()
    worst, since, ran = 0, 0, 0

    def on_block(uc, addr, size, user):
        nonlocal ran
        ran += size // 2  # at most: some instructions are 4 bytes

    chip.uc.hook_add(UC_HOOK_BLOCK, on_block)
    status = chip.read

    def watched(uc, offset, size, base):
        nonlocal worst, since
        if base + offset == SPI3 + 0x14:
            worst, since = max(worst, ran - since), ran
        return status(uc, offset, size, base)

    chip.uc.mem_unmap(0x40000000, 0x40000)
    chip.uc.mmio_map(0x40000000, 0x40000, watched, 0x40000000, chip.write, 0x40000000)
    since = ran
    for _ in range(3):
        chip.exchange(lights(lit=0xFFFFFFFF, colors=bytes(range(48))))
        chip.run(2_000)
    print(f"      at most {worst} instructions without a look at the link")
    assert worst < 25_000, "of 68,000 clocks"
    assert chip.longest < 100_000 * CYCLES_PER_US, "the watchdog waits too long"


def test_stack():
    chip = Ours(ready=False)
    chip.uc.mem_write(STOP, b"\xA5" * (chip.stack - STOP))
    chip.run(12_000)
    chip.exchange(lights())
    memory = bytes(chip.uc.mem_read(STOP, chip.stack - STOP))
    free = len(memory) - len(memory.lstrip(b"\xA5"))
    print(f"      {free} of {len(memory)} bytes of the stack never used")
    assert free > 8192


def test_lights_as_stock(stock):
    chance = random.Random(1)
    chip = Ours()
    for turn in range(6):
        message = lights(
            chance.choice([0, 1, 250, 500, 1000]), chance.getrandbits(32), chance.randbytes(48), chance.choice([0, 3000])
        )
        if turn == 0:
            message = lights(1000, 0xFFFFFFFF, b"\xff" * 48)
        chip.exchange(message)
        chip.run(20_000)
        theirs = stock.patterns(message)
        shown = [pattern for pattern, _ in chip.shown[-64:]]
        first = next(n for n in range(32) if shown[n][0] == 0x7F and shown[n + 1][0] == 0xBF) + 1
        assert shown[first : first + 32] == theirs, f"message {turn}"
        dark = [n for n, (_, dark) in enumerate(chip.shown[-64:]) if dark]
        assert [(n - first) % 16 for n in dark] == [0] * 4, "dark at the wrong time"
        gaps = len(chip.shown)
        chip.run(8_000)
        assert 30 <= len(chip.shown) - gaps <= 33, "not every 0.25 ms"


def test_controls_as_stock(stock):
    compare_controls(stock, 2)


def test_more_controls_as_stock(stock):
    compare_controls(stock, 3)


def compare_controls(stock, seed):
    """The same readings and buttons for both, many times, pads pushed and knobs turned."""
    chance = random.Random(seed)
    chip = Ours(ready=False)
    chip.readings = [chance.randrange(65536) for _ in range(16)] + [0] * 16
    chip.run(12_000)
    stock.readings = list(chip.readings)
    stock.patterns(lights())  # until then a pad needs less of a push
    stock.uc.mem_write(stock.SCAN + 0xC4D, b"\x01")  # where the knobs are is no turn yet
    stock.controls(2)
    pushed = 0
    for turn in range(30):
        readings = list(chip.readings)
        for at in range(16):
            # One of a knob's two at a time: an update may fall between them. 2 apart are a pair.
            if at >> 1 & 1 == turn & 1:
                step = chance.choice([0, 9, -9, 700, -700, 6000, -6000, 20000, -20000])
                readings[at] = max(0, min(65535, readings[at] + step))
        for at in range(16, 32):
            readings[at] = chance.choice([0, 0, 300, 5000, 12000, 40000, 65535])
        chip.pressed = stock.pressed = chance.randbytes(2)
        chip.coming, stock.readings = readings, readings
        chip.run(60_000)
        ours, theirs = (struct.unpack(">H8h16H", got[:2] + swapped(got[2:]))
                        for got in (chip.controls(), stock.controls(24)))
        assert ours[0] == theirs[0], f"turn {turn}: buttons {ours[0]:04x}, stock {theirs[0]:04x}"
        for knob, (mine, its) in enumerate(zip(ours[1:9], theirs[1:9])):
            # Before a knob first moves stock says 0, which is half a turn away.
            assert mine == its or (mine, its) == (-18000, 0), f"turn {turn}, knob {knob}: {mine}, stock {its}"
        for pad, (mine, its) in enumerate(zip(ours[9:], theirs[9:])):
            assert abs(mine - its) <= 1, f"turn {turn}, pad {pad}: {mine}, stock {its}"
        pushed += sum(1 for pad in ours[9:] if pad)
    assert pushed > 50, "hardly a pad was pushed"


def test_set_up_as_stock(stock):
    """The clocks, the converter and the ports, as stock leaves them."""
    chip = Ours()
    same = [RCC + 0x10, RCC + 0x18, RCC + 0x1C, RCC + 0x20, RCC + 0x28, RCC + 0x30, PWR + 0x0C, RCC + 0x38, ADC + 0x14, ADC + 0x1C]
    same += [ADC + 0x30, ADC + 0x308, SPI1 + 0x08, SPI2 + 0x08, SPI2 + 0x0C, SPI3 + 0x08]
    for addr in same:
        used = 0xFFFFF if addr == RCC + 0x28 else 0xFFFFFFFF  # we don't use the third PLL
        assert chip.regs[addr] & used == stock.regs[addr] & used, f"{addr:08x}: {chip.regs[addr]:x}, stock {stock.regs[addr]:x}"
    # Stock listens only until the first message has come.
    assert chip.regs[SPI3 + 0x0C] == stock.regs[SPI3 + 0x0C] & ~(3 << 17)
    for port, pins in OUR_PINS.items():
        base = GPIO + (ord(port) - 65) * 0x400
        for pin in pins:
            for register, bits in ((0, 2), (0x08, 2), (0x20 + pin // 8 * 4, 4)):
                shift = pin % (32 // bits) * bits
                mine, theirs = (one.regs.get(base + register, 0) >> shift & (1 << bits) - 1 for one in (chip, stock))
                assert mine == theirs, f"P{port}{pin} at {register:x}: {mine}, stock {theirs}"


def run(name):
    """One test, on its own: what it printed, and whether it worked."""
    test = globals()[name]
    said, start = io.StringIO(), time.monotonic()
    with contextlib.redirect_stdout(said):
        try:
            test(Stock(STOCK_FILE.read_bytes())) if test.__code__.co_argcount else test()
            print(f"ok    {name}, {time.monotonic() - start:.1f} s")
            good = True
        except Exception:
            print(f"FAIL  {name}\n{traceback.format_exc()}")
            good = False
    return good, said.getvalue()


def main():
    image.controller()
    compare = STOCK_FILE.exists() and "--alone" not in sys.argv
    wanted = [name for name in sys.argv[1:] if name != "--alone"]
    tests = [(n, t) for n, t in globals().items() if n.startswith("test_") and (not wanted or n in wanted)]
    names = [n for n, t in tests if compare or not t.__code__.co_argcount]
    with ProcessPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        results = list(pool.map(run, names))
    print("".join(said for _, said in results), end="")
    failed, skipped = sum(not good for good, _ in results), len(tests) - len(names)
    print(f"{len(names) - failed} passed, {failed} failed" + (f", {skipped} that compare with stock left out" if skipped else ""))
    sys.exit(bool(failed or not results))


if __name__ == "__main__":
    main()
