# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister
"""Force both spill directions in the actual MK2 firmware, then test overload."""

from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zlib

TARGET = "thumbv7m-none-eabi"
OUT = Path("target/mk2-test")
BUILD = Path("build/mk2")
LOWER = 50 * 1024
UPPER = 48 * 1024
RUSTC_FLAGS = [
    line.strip() for line in Path("xtask/thumbv7m-release.flags").read_text().splitlines()
    if line.strip() and not line.lstrip().startswith("#")
]


def link(work, section, size, *, overflow=False):
    # Pin filler to one region so the linker must move real firmware sections.
    obj = work / f"{section}.o"
    elf = obj.with_suffix(".elf")
    source = f'''#![no_std]
#[unsafe(no_mangle)]
#[unsafe(link_section = "{section}.fixture")]
pub static FILL: [u8; {size}] = [0x55; {size}];
'''
    subprocess.run(
        ["rustc", "--crate-type=lib", "--emit=obj", "--target", TARGET, "-o", obj, "-"],
        input=source, text=True, check=True,
    )
    result = subprocess.run(
        ["cargo", "rustc", "--bin", "core", "--target", TARGET, "--release",
         # Size the fixture against the same image as xtask package mk2.
         "--no-default-features", "--features", "launchpad-mk2",
         "--", *RUSTC_FLAGS,
         "-C", f"link-arg={obj}", "-C", "link-arg=--undefined=FILL",
         f"--emit=link={elf}"],
        text=True, stderr=subprocess.PIPE,
    )
    if overflow:
        assert result.returncode and "overflowed by" in result.stderr, result.stderr
        return
    if result.returncode:
        raise RuntimeError(result.stderr)
    return elf


def extract(elf, option, path):
    objcopy = shutil.which("arm-none-eabi-objcopy")
    if not objcopy:
        lib = subprocess.check_output(["rustc", "--print", "target-libdir"], text=True)
        objcopy = Path(lib.strip()).parent / "bin/llvm-objcopy"
    subprocess.run([objcopy, "-O", "binary", option, elf, path], check=True)
    return path.read_bytes()


def main():
    low = (BUILD / "02-core.bin").stat().st_size
    high = (BUILD / "upper.bin").stat().st_size
    with tempfile.TemporaryDirectory(dir=OUT.resolve()) as tmp:
        work = Path(tmp)
        for name, section, room, other in [
            ("low", ".mk2_start", LOWER - low, UPPER - high),
            ("high", ".upper", UPPER - high, LOWER - low),
        ]:
            extra = min(other // 2, 8192)
            assert extra > 0
            elf = link(work, section, room + extra)
            path = OUT / f"{name}.bin"
            lower = bytearray(extract(elf, "--remove-section=.upper", path))
            upper = extract(elf, "--only-section=.upper", OUT / f"{name}.upper")
            assert len(lower) <= LOWER and len(upper) <= UPPER
            moved = len(upper) - high if name == "low" else len(lower) - low
            assert moved >= extra - 4, (name, moved, extra)
            struct.pack_into("<II", lower, 0x128, len(upper), zlib.crc32(upper))
            path.write_bytes(lower)
            print(f"{name} pressure: {len(lower)} lower, {len(upper)} upper, {moved} bytes shifted")
        link(work, ".text", LOWER + UPPER, overflow=True)
        print("Rejected firmware exceeding both regions")


if __name__ == "__main__":
    main()
