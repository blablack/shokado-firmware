#!/usr/bin/env python3
"""Build and check the files for the SD card, and the build to load over USB.

  tools/image.py build     compile Shokado, make bento1.bin and bento2.bin, and check them
                           Also makes memory.bin, see below
  tools/image.py memory    only make and check memory.bin, the same program built
                           to run from memory: tools/shokado.py load
  tools/image.py verify    only check private/builds/shokado-<version>/

None of 1010music's code is in them. If their files are in private/stock, the check makes sure.
"""
import hashlib
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STOCK = ROOT / "private/stock"
STOCK_SHA256 = {
    "bento1.bin": "63b7bd588de586b497d89c67409908477e134cdce9055821b63d7a5f744e9840",
    "bento2.bin": "8100906327093463fb58f531ee28583423a9881ea3a7d5b77874a7700735e99d",
}
FLASH_BASE = 0x08040000  # where bento1.bin goes
# Stock's main app, which we replace, and the place of its disk mode after it (the user, 2026-12-30).
APP_LEN = 0xC0000
SLEEPER = 0x08100000  # where the chip starts the second core
SLEEPER_LEN = 0x400
# As long as stock's files. The rest is empty, and the bootloader installs what it always did.
BENTO1_LEN, BENTO2_LEN = 1_619_276, 85_696
CONTROLLER = 0x90000000  # where bento2.bin runs, on the second chip
MEMORY, MEMORY_LEN = 0x24010000, 0x70000  # where a build loaded over USB runs
FAST_LEN = 0x10000  # the fast memory for code at address 0, which it can also fill
FAST_MARK = b"SHOKFAST"
VERSION_MARK = (0x02110701).to_bytes(4, "little")  # the bootloader looks for the version behind it
FREE = b"\xff"
# The display panel's settings: numbers that it needs, whoever sends them (screen.rs).
PANEL, PANEL_LEN = bytes.fromhex("e9c810070000808112"), 132
VECTORS = 166 * 4
TARGET = "thumbv7em-none-eabihf"
# Writing any flash needs these. They must not be in our code.
UNLOCK_KEYS = [0x45670123, 0xCDEF89AB, 0x08192A3B, 0x4C5D6E7F]


def version():
    text = (ROOT / "Cargo.toml").read_text()
    return re.search(r'^version = "(.+)"', text, re.M).group(1)


def out_dir():
    return ROOT / "private/builds" / f"shokado-{version()}"


# A build loaded over USB must fit in 448 KB, the flashed one has 768 KB. Less inlining than
# the usual 225 makes room in the first, and costs the sound some of its time: with 12 voices, 43% as usual, 45% at 100 and 47% at 75,
# measured on 2026-12-30. At 25 since the effect pictures and fills (#193, #189), not measured.
SMALLER = "-C llvm-args=--inline-threshold=25"


def stock(name):
    data = (STOCK / name).read_bytes()
    if hashlib.sha256(data).hexdigest() != STOCK_SHA256[name]:
        sys.exit(f"private/stock/{name} is not stock 1.7.7, stopping")
    return data


def llvm(tool):
    return next((Path.home() / ".rustup/toolchains").glob(f"*/lib/rustlib/*/bin/llvm-{tool}"))


def section(elf, raw, *options):
    subprocess.run([llvm("objcopy"), "-O", "binary", *options, elf, raw], check=True)
    return raw.read_bytes()


def cargo(*command, **more):
    path = f"{Path.home() / '.cargo/bin'}:{os.environ['PATH']}"
    env = dict(os.environ, PATH=path, **more)
    subprocess.run(["cargo", *command], cwd=ROOT, env=env, check=True)


def compile_to(raw, target_dir, *options, **env):
    cargo("fw", "--locked", "--target-dir", target_dir, *options, **env)
    elf = target_dir / TARGET / "release/shokado"
    return section(elf, raw, "--remove-section=.itcm", "--remove-section=.sleeper"), elf


def controller():
    """Our own program for the second chip."""
    cargo("controller", "--locked")
    raw = ROOT / "target/shokado-controller.bin"
    section(ROOT / "target" / TARGET / "release/shokado-controller", raw)
    return raw


def build_memory():
    target = ROOT / "target"
    code, elf = compile_to(
        target / "shokado-memory.bin", target / "ram", "--features", "ram", RUSTFLAGS=SMALLER
    )
    fast = section(elf, target / "shokado-fast.bin", "--only-section=.itcm")
    check_second_core(elf)
    out_dir().mkdir(parents=True, exist_ok=True)
    code += bytes(-len(code) % 8)
    if fast:
        code += fast + len(code).to_bytes(4, "little") + len(fast).to_bytes(4, "little") + FAST_MARK
    (out_dir() / "memory.bin").write_bytes(code)


def functions(elf):
    """Each function of the program: its address, name and the addresses it refers to."""
    command = [llvm("objdump"), "-d", "--no-show-raw-insn", elf]
    listing = subprocess.run(command, capture_output=True, text=True, check=True).stdout
    found, halves = {}, {}
    for line in listing.splitlines():
        if start := re.match(r"([0-9a-f]+) <(.+)>:$", line):
            refers = set()
            found[int(start[1], 16)] = (start[2], refers)
            halves = {}
        elif branch := re.search(r"\tc?b[a-z.]*\t(?:r\d+, )?0x([0-9a-f]+)", line):
            refers.add(int(branch[1], 16))
        elif half := re.search(r"\tmov([wt])\S*\t(\w+), #(0x[0-9a-f]+|\d+)", line):
            if half[1] == "w":
                halves[half[2]] = int(half[3], 0)
            elif half[2] in halves:
                refers.add((int(half[3], 0) << 16 | halves.pop(half[2])) & ~1)
    return found


def check_second_core(elf):
    """The second core can't reach the fast memory: nothing it runs may be there."""
    found = functions(elf)
    todo = [at for at, (name, _) in found.items() if "draw_picture" in name or "second_core5probe" in name]
    if len(todo) < 2:
        sys.exit("can't find what the second core runs")
    seen = set()
    while todo:
        at = todo.pop()
        if at in seen:
            continue
        seen.add(at)
        name, refers = found[at]
        if at < FAST_LEN:
            sys.exit(f"the second core would run {name}, which is in its blind spot (firmware/fast-ram.x)")
        todo.extend(refers & found.keys() - {0})  # no function is at address 0


def compile_app():
    """The program for flash, and the little one that the second core starts with."""
    code, elf = compile_to(ROOT / "target/shokado-flash.bin", ROOT / "target")
    if len(code) > APP_LEN:
        sys.exit(f"{len(code)} bytes don't fit where the main app is")
    return code, section(elf, ROOT / "target/shokado-sleeper.bin", "--only-section=.sleeper")


def build():
    code, sleeper = compile_app()
    image = bytearray(b"\xff" * BENTO1_LEN)  # as empty flash is
    image[: len(code)] = code
    image[SLEEPER - FLASH_BASE : SLEEPER - FLASH_BASE + len(sleeper)] = sleeper
    out = out_dir()
    out.mkdir(parents=True, exist_ok=True)
    (out / "bento1.bin").write_bytes(image)
    (out / "bento2.bin").write_bytes(controller().read_bytes().ljust(BENTO2_LEN, b"\xff"))


def check_keys(check, code):
    """Keys can hide in a literal or in a movw/movt pair. Look for both."""
    halves = {movw_movt(code, i) for i in range(0, len(code) - 4, 2)}
    for key in UNLOCK_KEYS:
        literal = key.to_bytes(4, "little") in code
        pair = (0, key & 0xFFFF) in halves and (1, key >> 16) in halves
        check(not literal and not pair, f"flash unlock key {key:08x} is not in our code")


def check_vectors(check, code, start, stack=0x24004000):
    words = [int.from_bytes(code[i : i + 4], "little") for i in range(0, VECTORS, 4)]
    check(words[0] == stack, f"stack pointer is in RAM ({words[0]:08x})")
    inside = all(w & 1 and start + VECTORS <= w < start + len(code) for w in words[1:])
    check(inside, f"every vector points into our code at {start:08x}")


def verify_memory():
    path = out_dir() / "memory.bin"
    code, ok = path.read_bytes(), True

    def check(good, text):
        nonlocal ok
        ok &= good
        print(("  ok    " if good else "  FAIL  ") + text)

    print(path.relative_to(ROOT))
    ram, fast = len(code), 0
    if code.endswith(FAST_MARK):
        ram, fast = (int.from_bytes(code[at : at + 4], "little") for at in (len(code) - 16, len(code) - 12))
        check(ram + fast + 16 == len(code), "the two parts make up the file")
    check(VECTORS < ram <= MEMORY_LEN and len(code) % 4 == 0, f"{ram} bytes fit in memory")
    check(fast <= FAST_LEN and fast % 8 == 0, f"{fast} bytes fit in the fast memory")
    check_vectors(check, code[:ram], MEMORY)
    check_keys(check, code)
    print("PASS" if ok else "FAILED")
    return ok


def verify():
    out = out_dir()
    main, second = (out / "bento1.bin").read_bytes(), (out / "bento2.bin").read_bytes()
    ok = True

    def check(good, text):
        nonlocal ok
        ok &= good
        print(("  ok    " if good else "  FAIL  ") + text)

    print(out.relative_to(ROOT))
    app, sleeper = main[:APP_LEN].rstrip(b"\xff"), main[SLEEPER - FLASH_BASE :]
    between = main[APP_LEN : SLEEPER - FLASH_BASE]
    print("bento1.bin")
    check(len(main) == BENTO1_LEN, f"as long as stock's, {len(main)} bytes, {len(app)} of them the program")
    check_vectors(check, app, FLASH_BASE)
    check_keys(check, main)
    check(set(between + sleeper[SLEEPER_LEN:]) == {0xFF}, "the rest is empty")
    starts = int.from_bytes(sleeper[4:8], "little")
    check(SLEEPER + 0x44 < starts < SLEEPER + SLEEPER_LEN and starts & 1, "the second core has its program")
    named = sleeper.find(VERSION_MARK, 0, SLEEPER_LEN)
    check(sleeper[named + 4 :].startswith(f"Shokado {version()}\0".encode()), "the bootloader finds the version")
    print("bento2.bin")
    check(len(second) == BENTO2_LEN, f"as long as stock's, {len(second)} bytes, {len(second.rstrip(FREE))} of them ours")
    check_vectors(check, second, CONTROLLER, 0x20004000)
    check_keys(check, second)
    if STOCK.exists():
        for name, data in (("bento1.bin", main), ("bento2.bin", second)):
            before, panel, after = data.partition(PANEL)
            data = before + bytes(PANEL_LEN) + after[PANEL_LEN - len(PANEL) :] if panel else data
            shared = sorted(stock_blocks() & blocks(data, 1))
            check(not shared, f"none of stock's code or data is in {name}" + "".join(f" {block.hex()}" for block in shared[:3]))
    for name, data in (("bento1.bin", main), ("bento2.bin", second)):
        print(f"  sha256 {name} {hashlib.sha256(data).hexdigest()}")
    print("PASS" if ok else "FAILED")
    return ok


def blocks(data, step):
    """Pieces of 32 bytes. Those with hardly anything in them are the same everywhere."""
    pieces = {data[at : at + 32] for at in range(0, len(data) - 31, step)}
    return {piece for piece in pieces if len(set(piece)) > 8}


def stock_blocks():
    return blocks(stock("bento1.bin"), 32) | blocks(stock("bento2.bin"), 32)


def movw_movt(code, i):
    """Decode movw/movt at i: (0 or 1, 16-bit value), or None."""
    a = int.from_bytes(code[i : i + 2], "little")
    b = int.from_bytes(code[i + 2 : i + 4], "little")
    if a & 0xFB70 != 0xF240 or b & 0x8000:
        return None
    imm = (a & 0xF) << 12 | (a >> 10 & 1) << 11 | (b >> 12 & 7) << 8 | b & 0xFF
    return (a >> 7 & 1, imm)


if __name__ == "__main__":
    command = sys.argv[1:]
    if command == ["memory"]:
        build_memory()
        sys.exit(not verify_memory())
    if command == ["build"]:
        build()
        build_memory()
    elif command != ["verify"]:
        sys.exit(__doc__)
    results = [verify(), verify_memory()]
    sys.exit(not all(results))
