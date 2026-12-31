# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

import io
import json
import subprocess
import sys
from contextlib import nullcontext, redirect_stdout
from struct import pack, pack_into
from unittest.mock import patch
from zlib import crc32

import mido
import send
from capp import CAPS, HEADER, PROFILES, ROOT
from corefw import CAPABILITY, PREFIX, Client, DeviceError

GLOW = (ROOT / "dist/glow.capp").read_bytes()
PROBE = (ROOT / "dist/probe.capp").read_bytes()
assert HEADER.unpack_from(PROBE)[10] == 2


def expect(code, f):
    try:
        f()
    except DeviceError as exc:
        assert exc.code == code, exc
    else:
        raise AssertionError(f"expected {code}")


def legacy_record(model):
    palettes = bytes((i * 13 + i // 128) % 128 for i in range(3 * 384))
    ext = {"mini": b"", "mk2": bytes([6, 14])}.get(model, b"\x02")
    data = bytes([3, 1, 2, 1, 2, 4, 1]) + palettes + ext
    return b"COREFW" + pack("<I", crc32(data)) + data


def run(emu, profile, legacy):
    def command(*args):
        emu.stdin.write(" ".join(map(str, args)) + "\n")
        emu.stdin.flush()
        result = emu.stdout.readline()
        assert result, args[:12]
        return bytes(map(int, result.split()))

    def exchange(data, prefix):
        reply = command("sysex", *data)
        assert reply.startswith(prefix), (data[:20], reply)
        return reply

    def app_status(app_id, payload, status):
        body = bytes([len(app_id)]) + app_id + payload
        reply = command("sysex", *(PREFIX + b"\x06\x01\x7f" + body + b"\xf7"))
        assert reply == PREFIX + bytes([7, 1, 127, status, 247]), reply

    def cli(*opts):
        # Only the OS ports are simulated. Exercise real mido framing, discovery,
        # the CLI and the firmware's SysEx parser together.
        name = {
            "lppmk3": "LPProMK3 MIDI",
            "lpx": "LPX MIDI",
            "mini": "LPMiniMK3 MIDI",
            "lpp": "PRO (MIDI)",
            "mk2": "MK2 (MIDI)",
        }[model]

        class Port:
            def send(self, message):
                self.reply = mido.Message.from_bytes(command("sysex", *message.bytes()))

            def poll(self):
                reply, self.reply = self.reply, None
                return reply

        def open_port(port):
            assert port == name
            return nullcontext(endpoint)

        endpoint = Port()
        output = io.StringIO()
        ports = ["Launchpad DAW", name]
        with (
            patch.object(mido, "get_input_names", return_value=ports),
            patch.object(mido, "get_output_names", return_value=ports),
            patch.object(mido, "open_input", open_port),
            patch.object(mido, "open_output", open_port),
            patch.object(
                sys, "argv", ["send.py", str(ROOT / "dist/glow.capp"), "--json", *opts]
            ),
            redirect_stdout(output),
        ):
            assert send.main() == 0
        return json.loads(output.getvalue())

    def button(i, down, ms=160):
        return command("button", i, int(down), ms)

    def tap(i):
        return button(i, True) + button(i, False)

    def enter_setup():
        button(setup, True, 160 if setup == 100 else 1800)
        button(setup, False)

    def launch(pad):
        tap(pad)
        return tap(setup)

    def catalog_color(pad):
        if model not in ("mk2", "lpx"):
            return command("led", pad)
        # CoreEMU integrates multiplexed LED exposure over time. On X the
        # same pad alternates between 52 and 53 blue, and the MK2 scans
        # have a larger spread. Compare samples from several PWM cycles.
        count = 192 if model == "mk2" else 48
        samples = [command("led", pad, 3)[:3] for _ in range(count)]
        return tuple(sum(channel) / len(samples) for channel in zip(*samples))

    model = profile["model"]
    setup = 100 if model in ("lpp", "lppmk3") else 95
    first, second = {"mk2": (31, 32), "lppmk3": (21, 22), "lpx": (23, 31)}.get(model, (32, 33))
    assert exchange(CAPABILITY, PREFIX + b"\x03")[12] & 32
    client = Client(exchange)
    info = client.info()
    print(model, info, flush=True)
    assert info == dict(profile, mounted=True, abi=1, running=False)
    if legacy:
        assert client.usage()["generation"] == 1
        assert not list(client.list())
        assert client.install(GLOW)["status"] == "INSTALLED"
        command("reboot")
        assert client.read("/apps/glow.capp") == GLOW
        for path in ["/.migrated", "/.legacy", "/settings", "/palettes"]:
            expect("NOT_FOUND", lambda path=path: client.stat(path))
        print(model, "ignored old settings and kept the new app across reboot", flush=True)
        return
    assert cli("--check")["status"] == "OK"
    assert not [e for e in client.list() if e["name"] == "apps"]
    # DAW traffic never reaches the file service, even during Setup.
    assert not command("daw", *(PREFIX + bytes([4, 1, 0, 1, 247])))
    expect(
        "TOO_LARGE", lambda: client.preflight("/apps/glow.capp", profile["package"] + 1)
    )
    # Retry a lost ACK, then explicitly abort and reset a second transfer.
    begin = pack("<II", len(GLOW), crc32(GLOW)) + b"/apps/glow.capp"
    tid = client.request("BEGIN", begin)
    payload = tid + pack("<I", 0) + GLOW
    assert client.request("DATA", payload) == client.request("DATA", payload)
    expect(
        "BOUNDS",
        lambda: client.request("DATA", payload[:-1] + bytes([payload[-1] ^ 1])),
    )
    client.request("ABORT", tid)
    tid = client.request("BEGIN", begin)
    command("reset")
    expect("STALE", lambda: client.request("COMMIT", tid))
    expect("NOT_FOUND", lambda: client.stat("/apps/glow.capp"))
    # Validate that the board itself rejects incompatible metadata.
    for off, value in [(5, 2), (6, 0), (7, 128), (16, 1)]:
        invalid = bytearray(GLOW)
        invalid[off] = value
        pack_into("<I", invalid, 28, crc32(invalid[32:], crc32(invalid[:28])))
        expect(
            "INCOMPATIBLE",
            lambda invalid=invalid: client.write("/apps/glow.capp", invalid),
        )
    enter_setup()
    assert not any(command("led", first))
    assert not any(command("led", 24))
    assert not any(command("led", second))
    assert cli()["status"] == "INSTALLED"
    assert not any(command("led", second))
    tap(setup)
    assert client.install(GLOW)["status"] == "UNCHANGED"
    assert client.read("/apps/glow.capp") == GLOW
    assert client.install(PROBE)["status"] == "INSTALLED"
    assert client.read("/apps/probe.capp") == PROBE
    client.mkdir("/data")
    generation = client.stat("/apps/glow.capp")["generation"]
    client.mkdir("/data/probe")
    expect(
        "STALE", lambda: client.request("LIST", pack("<II", generation, 0) + b"/apps")
    )
    song = bytes(range(256)) * 2 + b"!"
    client.write("/data/probe/song", song)
    assert client.read("/data/probe/song") == song
    usage = client.usage()
    assert (
        sum(usage["allocated"].values()) + usage["reserved"] + usage["available"]
        == usage["capacity"]
    )
    assert usage["logical"]["apps"] == len(GLOW) + len(PROBE)
    if model == "mk2":
        assert usage["capacity"] == 65536
    if model == "lppmk3":
        # Every odd sector belongs to NAFFS. One path spans 17 isolated blocks.
        assert usage["capacity"] == 2046 * 4080
        path = "/data/probe/long"
        data = bytes((i ^ (i >> 8)) & 255 for i in range(65537))
        plan = client.preflight(path, len(data))
        assert plan["blocks"] == 17
        assert plan["spare_blocks"] == usage["available"] // 4080 - 17
        client.write(path, data)
        command("reboot")
        assert client.read(path) == data
        assert client.usage()["available"] == usage["available"] - 17 * 4080
        assert {e["name"] for e in client.list("/data/probe")} == {"long", "song"}
        client.remove(path)
        assert client.read("/data/probe/song") == song
        assert client.usage()["available"] == usage["available"]
        print("Pro MK3 USB file round trip across 17 isolated sectors passed", flush=True)
    expect("INVALID_PATH", lambda: client.remove("/.migrated"))
    expect("INVALID_PATH", lambda: client.mkdir("/settings"))
    command("reboot")
    assert not client.info()["running"]
    assert [f["name"] for f in client.list("/apps")] == ["glow.capp", "probe.capp"]
    app_status(b"glow", bytes([44, 1]), 1)
    enter_setup()
    idle = command("led", first)
    assert idle[1] > idle[2] > idle[0], idle
    tap(first)
    assert command("led", first)[1] > idle[1]
    tap(setup)
    assert client.info()["running"]
    expect("BUSY", lambda: client.remove("/apps/glow.capp"))
    light = bytes([44, 1])
    for wrong in (b"glo", b"glow2", b"glow" + b"x" * 28, b"probe"):
        app_status(wrong, light, 1)
    for invalid in (b"\x00", b"\x05glow", b"\x04Glow", b"\x21" + b"a" * 33):
        assert not command("sysex", *(PREFIX + b"\x06\x01\x00" + invalid + b"\xf7"))
    frame = bytes.fromhex("F0 00 20 29 02 7F 06 01 01 04 67 6C 6F 77 2C 01 F7")
    assert not command("daw", *frame)
    assert not command("sysex", *frame[:7], 2, *frame[8:])
    assert not command("sysex", *frame[:-1], *bytes(601 - len(frame)), 247)
    app_status(b"glow", b"", 2)
    app_status(b"glow", bytes([40, 1]), 2)
    assert not any(command("led", 44))
    client.send_app("glow", light)
    button(11, False)
    assert command("led", 44)[1] > 0
    client.send_app("glow", [44, 0])
    button(11, False)
    assert not any(command("led", 44))
    button(44, True)
    led = command("led", 44)
    assert led[1] > led[2] > led[0], led
    button(44, False)
    assert not any(command("led", 44))
    for _ in range(2):
        enter_setup()
        idle = command("led", second)
        assert idle[0] > idle[2] > idle[1], idle
        tap(second)
        assert command("led", second)[0] > idle[0]
        result = tap(setup)
        assert bytes([176, 41, 1]) in result, result
        assert bytes([144, 60, 99]) in result, result
        assert bytes([176, 54, 93]) in command("midi")
        app_status(b"glow", light, 1)
        client.send_app("probe", bytes(i & 127 for i in range(584)))
        pressure = (
            command("button", 45, 0.6, 250) + button(45, True, 250) + button(45, False)
        )
        assert (bytes([176, 45, 45]) in pressure) == bool(profile["caps"] & 4), pressure
        events = tap(44)
        assert bytes([176, 43, 44]) in events, events
        assert bytes([176, 42, 1]) in events, events
        assert bytes([128, 60, 0]) in events, events
        assert not client.info()["running"]
    bad = bytearray(PROBE)
    bad[-1] ^= 1
    expect("CORRUPT", lambda: client.write("/apps/probe.capp", bad))
    pack_into("<I", bad, 28, crc32(bad[32:], crc32(bad[:28])))
    expect("CORRUPT", lambda: client.write("/apps/probe.capp", bad))
    assert client.read("/apps/probe.capp") == PROBE
    # Replace the live catalog entry while Setup is visible.
    enter_setup()
    updated = bytearray(PROBE)
    # A required capability opts in just like an optional one.
    updated[7] |= CAPS["sysex"]
    updated[24] &= ~CAPS["sysex"]
    updated[37] = ord("T")
    updated[25:28] = bytes.fromhex("2040ff")
    pack_into("<I", updated, 28, crc32(updated[32:], crc32(updated[:28])))
    assert client.install(updated)["status"] == "INSTALLED"
    assert client.read("/apps/probe.capp") == updated
    button(11, False)
    rgb = catalog_color(second)
    assert rgb[2] > rgb[1] > rgb[0], rgb
    assert bytes([176, 41, 1]) in launch(second)
    client.send_app("probe")
    assert not client.info()["running"]
    enter_setup()
    tap(first)
    client.remove("/apps/glow.capp")
    # The second mode has moved forward. Never start it implicitly.
    button(11, False)
    assert not any(command("led", second))
    moved = catalog_color(first)
    tolerance = {"mk2": 1, "lpx": 0.5}.get(model, 0)
    assert all(abs(a - b) <= tolerance for a, b in zip(moved, rgb)), (moved, rgb)
    tap(setup)
    assert not client.info()["running"]
    enter_setup()
    client.remove("/apps/probe.capp")
    assert client.read("/data/probe/song") == song
    client.remove("/data/probe/song")
    button(11, False)
    assert not any(command("led", first))
    if model in ("lpp", "lppmk3"):
        # Fill every available Pro data block, or six full MK3 pages,
        # then select the first app on the partial page.
        count, pages = (6, 1) if model == "lpp" else (57, 6)
        for n in range(count):
            app = bytearray(GLOW)
            app[32:36] = f"a{n:03}".encode()
            pack_into("<I", app, 28, crc32(app[32:], crc32(app[:28])))
            client.write(f"/apps/a{n:03}.capp", app)
        assert len(list(client.list("/apps"))) == count
        for _ in range(pages):
            tap(38)
        assert any(command("led", 35)) and not any(command("led", 38))
        assert any(command("led", first))
        empty = second if model == "lpp" else 31
        assert not any(command("led", empty))
        launch(first)
        assert client.info()["running"]
        enter_setup()
        assert any(command("led", 35))
        tap(35)
        assert any(command("led", 38)) and any(command("led", empty))
        for n in range(count):
            client.remove(f"/apps/a{n:03}.capp")
    # A full image spanning multiple sectors and USB frames.
    full = bytearray(GLOW)
    size = profile["package"]
    extra = size - len(full)
    full.extend(bytes(extra))
    # Legacy apps never opted in and must not receive an unknown event.
    full[24] &= ~CAPS["sysex"]
    pack_into("<H", full, 8, HEADER.unpack_from(GLOW)[5] + extra)
    pack_into("<H", full, 14, profile["ram"])
    pack_into("<I", full, 28, crc32(full[32:], crc32(full[:28])))
    too_big = bytearray(full)
    pack_into("<H", too_big, 14, profile["ram"] + 1)
    pack_into("<I", too_big, 28, crc32(too_big[32:], crc32(too_big[:28])))
    expect("INCOMPATIBLE", lambda: client.write("/apps/glow.capp", too_big))
    client.install(full)
    assert client.read("/apps/glow.capp") == full
    command("reboot")
    enter_setup()
    if model not in ("lppmk3", "mk2"):
        # Switching straight from a dirty sequencer into the largest
        # guest has to leave room for both the save and the app's RAM.
        launch(22 if model == "lpx" else 31)
        button(11, True)
        tap(81)
        button(11, False)
        enter_setup()
    idle = command("led", first)
    assert idle[1] > idle[2] > idle[0], idle
    tap(first)
    assert command("led", first)[1] > idle[1]
    tap(setup)
    assert client.info()["running"]
    if model not in ("lppmk3", "mk2"):
        project = client.read("/seq00")
        assert len(project) == 239 and project[:4] == b"SEQ\x02"
        assert project[-6:] == bytes([0, 0, 48, 96, 6, 7])
    # Exercise the largest catalog stack frames while guest RAM is occupied.
    assert client.stat("/apps/glow.capp")["size"] == len(full)
    app_status(b"glow", light, 1)
    assert len(list(client.list("/apps"))) == 1
    assert client.usage()["logical"]["apps"] == len(full)
    button(44, True)
    assert command("led", 44)[1] > 0
    button(44, False)
    print(
        model,
        "passed, lowest sampled SP",
        hex(int.from_bytes(command("stack"), "little")),
        flush=True,
    )


for profile in PROFILES:
    if sys.argv[1:] and profile["model"] not in sys.argv[1:]:
        continue
    for legacy in (legacy_record(profile["model"]), None):
        args = ["target/apps-coreemu/target/release/apps-coreemu", profile["model"]]
        if legacy:
            args.append(legacy.hex())
        with subprocess.Popen(
            args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        ) as emu:
            run(emu, profile, legacy)
