#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
dir=target/sequencer-coreemu
mkdir -p "$dir/src"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "sequencer-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/sequencer/coreemu.rs "$dir/src/main.rs"
cp tests/sequencer/m0.rs "$dir/src/m0.rs"
cp tests/sequencer/parity.rs "$dir/src/parity.rs"
cp tests/sequencer/sweep.rs "$dir/src/sweep.rs"
python3 tools/syxtool.py --to-bin "${1:-$HOME/Downloads/launchpadpromk3-firmware-483.syx}" "$dir/483.bin"
if [ "${SKIP_BUILD:-0}" != 1 ]; then sh tests/sequencer-build.sh; fi
cargo run --release --manifest-path "$dir/Cargo.toml" -- "$dir/483.bin"
