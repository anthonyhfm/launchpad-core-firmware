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
test "$(wc -c < build/mk2/fw.bin)" -le 51200
cmp build/mk2/fw.syx build/core-launchpad-mk2.syx
cp "$emu/Cargo.toml" "$dir/Engine/"
cp -R "$emu"/coreemu-* "$dir/Engine/"
# The factory loader reads BKP_DR1 when it starts.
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
cp tests/storage/mk2_coreemu.rs "$dir/src/main.rs"
cargo run --release --manifest-path "$dir/Cargo.toml"
