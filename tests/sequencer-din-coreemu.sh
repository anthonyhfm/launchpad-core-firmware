#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine" && pwd)
dir=target/sequencer-din-coreemu
mkdir -p "$dir/src" "$dir/Engine"
for model in pro pro-mk3; do
    rustc --edition 2024 --test --cfg "feature=\"launchpad-$model\"" \
        tests/sequencer/queue.rs -o "$dir/$model-queue"
    "$dir/$model-queue"
done
cp "$emu/Cargo.toml" "$dir/Engine/"
cp -R "$emu"/coreemu-* "$dir/Engine/"
# Attach a peer to the existing USART models only in this test build.
(cd "$dir/Engine" && patch -s -p1 < ../../../tests/sequencer/midi-ports.patch)
cat > "$dir/Cargo.toml" <<'MANIFEST'
[workspace]
exclude = ["Engine"]
[package]
name = "sequencer-din-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "Engine/coreemu-runtime" }
MANIFEST
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/sequencer/din.rs "$dir/src/main.rs"
cp tests/sequencer/m0.rs "$dir/src/m0.rs"
python3 tools/syxtool.py --to-bin "${1:-$HOME/Downloads/launchpadpromk3-firmware-483.syx}" "$dir/483.bin"
if [ "${SKIP_BUILD:-0}" != 1 ]; then
    cargo lpp
    cargo lppmk3
fi
cargo run --release --manifest-path "$dir/Cargo.toml" -- "$dir/483.bin"
