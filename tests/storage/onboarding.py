# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

"""Run original Pro MK3 MSD readers against the storage-coreemu full fixture.

Run sh tests/storage-coreemu.sh /path/to/firmware first, then
python3 tests/storage/onboarding.py [LPProMK3-385.bin LPProMK3-465.bin]
with Unicorn 2.x installed. Always tests 483.
Uses only synthetic in-memory flash, with the real
firmware's NAFFS, visibility, UPN and mass-storage read routines.
"""

import sys
from dataclasses import dataclass, replace
from hashlib import sha256
from pathlib import Path
from struct import pack, unpack

import unicorn as uc
from unicorn import arm_const as arm

BASE = 0x08010000
REGS = (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2)
TEST = Path("target/storage-tests")


@dataclass(frozen=True)
class Firmware:
    # Code offsets relative to BASE. Only the callback table and MSD state
    # are absolute RAM addresses. Pin every profile to the exact binary.
    digest: str
    init: int
    noop: tuple
    read: int
    erase: int
    semaphore: int
    mount: int
    callbacks: int
    cleanup: int
    settings: int
    visibility: int
    msd: int
    ready: int
    state: int
    wait: int
    request: int
    submit: int


V483 = Firmware(
    digest="a72c589cb6b2b66bfb7e1039e31fa131ea8b9802cd500fd6f04a843960c0422f",
    init=0x69EEC, noop=(0xA2C8, 0x42F34, 0x42F7A, 0x5A84, 0x6134A, 0x61350),
    read=0xA43A, erase=0xA504, semaphore=0x5AE6, mount=0xB748,
    callbacks=0x2000CF20, cleanup=0xC7FC, settings=0x159EC, visibility=0x15BEC,
    msd=0x61060, ready=0x61122, state=0x200496F4, wait=0x58E2,
    request=0x611B4, submit=0x611B0,
)
V465 = replace(
    V483, digest="aa503a087fff7467166b8c011f2aa7e681a892e5e8af2fde94f025c23e695364",
    init=0x69E44, noop=(0xA2C8, 0x42E8C, 0x42ED2, 0x5A84, 0x612A2, 0x612A8),
    settings=0x15984, visibility=0x15B84, msd=0x60FB8, ready=0x6107A,
    state=0x200496E8, request=0x6110C, submit=0x61108,
)
V385 = Firmware(
    digest="b74cebd86abf5cef0491f14b57516a5a9f4e63b2d4478cf1d42c9583d4edbf53",
    init=0x62328, noop=(0x9E14, 0x1AD94, 0x1ADD8, 0x5558, 0x595B2, 0x595B8),
    read=0x9F86, erase=0xA050, semaphore=0x55BA, mount=0xB2E8,
    callbacks=0x2000CAB0, cleanup=0, settings=0x1609C, visibility=0x16260,
    msd=0x592C8, ready=0x5938A, state=0x2004C280, wait=0x53B6,
    request=0x5941C, submit=0x59418,
)


def relocated(source):
    # Fresh NAFFS volume with different directory slots and a chain that
    # reaches both extremes of the pool. Keep the synthetic UPN in place.
    nor = bytearray(b"\xff") * len(source)
    nor[:8] = source[:8]
    nor[0xFFE000:] = source[0xFFE000:]
    for old, new in zip((123, 4092, 91, 92, 93), (1, 4093, 37, 85, 86)):
        nor[new * 4096 : (new + 1) * 4096] = source[old * 4096 : (old + 1) * 4096]
    for sector, link in ((1, 4093), (4093, 37)):
        nor[sector * 4096 : sector * 4096 + 2] = pack("<H", 0x4000 | link)
    for i, first in enumerate((1, 85, 86)):
        src, dst = (500 + i) * 8, (1 + i) * 8
        nor[dst : dst + 2] = pack("<H", 0x4000 | first)
        nor[dst + 2 : dst + 8] = source[src + 2 : src + 8]
    return nor


def check(binary, fw, switch, missing=None, move=False):
    version = binary[-7:-4].decode()
    nor = bytearray((TEST / "pro-mk3.nor").read_bytes())
    assert len(nor) == 1 << 24
    marked = sum(
        nor[i + 8 : i + 16] == b"coreFS01" for i in range(4096, 0xFFE000, 4096)
    )
    assert marked == 4086
    assert nor[93 * 4096 + 2] == 1
    if switch is None:
        missing = 4
    else:
        nor[93 * 4096 + 2] = switch

    if missing:
        slot, sectors = {2: (500, [123, 4092, 91]), 3: (501, [92]), 4: (502, [93])}[missing]
        nor[slot * 8 : slot * 8 + 8] = bytes(8)
        for sector in sectors:
            nor[sector * 4096 : (sector + 1) * 4096] = b"\xff" * 4096

    if move:
        nor = relocated(nor)
    cpu = uc.Uc(uc.UC_ARCH_ARM, uc.UC_MODE_THUMB | uc.UC_MODE_MCLASS)
    cpu.mem_map(BASE, 0x80000)
    cpu.mem_write(BASE, binary)
    cpu.mem_map(0x20000000, 0x80000)
    cpu.reg_write(arm.UC_ARM_REG_SP, 0x2007FFF0)

    def call(start, *args, stop=0x7FFF0):
        for reg, value in zip(REGS, args):
            cpu.reg_write(reg, value)
        cpu.reg_write(arm.UC_ARM_REG_LR, BASE + stop + 1)
        cpu.emu_start(BASE + start + 1, BASE + stop, count=3_000_000)
        assert cpu.reg_read(arm.UC_ARM_REG_PC) == BASE + stop
        return cpu.reg_read(REGS[0])

    def stub(offset, callback):
        def hook(mu, *_):
            result = callback(*(mu.reg_read(reg) for reg in REGS))
            mu.reg_write(REGS[0], result or 0)
            mu.reg_write(arm.UC_ARM_REG_PC, mu.reg_read(arm.UC_ARM_REG_LR))

        addr = BASE + offset
        cpu.hook_add(uc.UC_HOOK_CODE, hook, begin=addr, end=addr)

    def read(dst, addr, size):
        cpu.mem_write(dst, bytes(nor[addr : addr + size]))

    def erase(addr, *_):
        assert nor[addr + 8 : addr + 16] == b"coreFS01"
        nor[addr : addr + 4096] = b"\xff" * 4096

    call(fw.init)
    for offset in fw.noop:
        stub(offset, lambda *_: 0)
    stub(fw.read, read)
    stub(fw.erase, erase)
    stub(fw.semaphore, lambda *_: 1)
    assert call(fw.mount, fw.callbacks) == 0
    # 385 did not reclaim orphan sectors on normal boot in CoreEMU.
    if fw.cleanup:
        assert call(fw.cleanup, 0) == 0
    call(fw.settings)
    assert call(fw.visibility) == (1 if switch is None else switch)
    call(fw.msd, stop=fw.ready)
    size = unpack("<I", cpu.mem_read(fw.state, 4))[0]
    if missing in (2, 3):
        assert size == 0
        print(f"{version} reported no drive without file (0x90, {missing})")
        return
    assert size == 8192
    # Deliver one LBA at a time and intercept the buffer at USB submission.
    stub(fw.wait, lambda dst, *_: cpu.mem_write(dst, pack("<II", 8, 1)))
    actual = bytearray()
    for lba in range(size // 512):
        cpu.mem_write(fw.state + 4, pack("<I", lba))
        buf = call(fw.request, stop=fw.submit)
        actual += cpu.mem_read(buf, 512)
    expected = bytearray(i % 251 for i in range(size))
    for pos in (128, 4224):
        expected[pos : pos + 14] = b"TESTUPN1234567"
    assert actual == expected
    print(f"{version} MSD read passed, {size} bytes with UPN, switch {switch}, relocated {move}")


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run with Python assertions enabled")
    profiles = {fw.digest: fw for fw in (V385, V465, V483)}
    for path in [TEST / "emu/pro-mk3.bin", *map(Path, sys.argv[1:])]:
        binary = path.read_bytes()
        fw = profiles.get(sha256(binary).hexdigest())
        if fw is None:
            sys.exit(f"Unknown firmware hash for {path}")
        for state in (1, 0, None):
            check(binary, fw, state)
        for key in (2, 3):
            check(binary, fw, 1, missing=key)
        check(binary, fw, 1, move=True)
