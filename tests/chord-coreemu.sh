#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2025-2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
dir=target/chord-coreemu
mkdir -p "$dir/src"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "chord-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/note/coreemu.rs "$dir/src/main.rs"
python3 tools/syxtool.py --to-bin "${1:-$HOME/Downloads/launchpadpromk3-firmware-483.syx}" "$dir/483.bin"
cargo all
cargo run --release --bin chord-coreemu --manifest-path "$dir/Cargo.toml" -- "$dir/483.bin"
