#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister
set -eu
cd "$(dirname "$0")/.."
test -f build/mk2-bootloader.bin || { echo "Provide the MK2 v162 dump in build/mk2-bootloader.bin" >&2; exit 1; }
cargo mk2
dir=target/mk2-test
emu=${COREEMU_DIR:-../launchpad-core-emulator}/Engine
mkdir -p "$dir/src" "$dir/Engine"
python3 tests/storage/mk2_layout.py
cp "$emu/Cargo.toml" "$dir/Engine/"
cp -R "$emu"/coreemu-* "$dir/Engine/"
# Only patch the temporary emulator copy. BKP_DR1 carries the request to
# return to Novation's updater across a software reset.
(cd "$dir/Engine" && patch -s -p1 < ../../../tests/storage/mk2-bkp.patch)
cat > "$dir/Cargo.toml" <<'MANIFEST'
[workspace]
exclude = ["Engine"]
[package]
name = "mk2-test"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "Engine/coreemu-runtime" }
MANIFEST
# Fill the whole upper slot with deterministic data for the boundary test.
python3 - <<'PY'
from pathlib import Path
from struct import pack_into
from zlib import crc32
path = Path("target/mk2-test/full.bin")
image = bytearray(Path("build/mk2/01-install.bin").read_bytes()[:2048])
payload = bytes(range(256)) * 192
pack_into("<II", image, 0x128, len(payload), crc32(payload))
path.write_bytes(image + payload)
PY
python3 tools/syxtool.py --to-syx /mk2 998 "$dir/full.bin" "$dir/full.syx"
cp tests/storage/mk2_coreemu.rs "$dir/src/main.rs"
cargo run --release --manifest-path "$dir/Cargo.toml"
