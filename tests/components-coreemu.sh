#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister
set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
dir=target/components-coreemu
mkdir -p "$dir/src"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "components-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/components/fixtures.rs "$dir/src/"
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/components/coreemu.rs "$dir/src/main.rs"
cargo lpx
cargo mini
cargo lppmk3
cargo run --release --manifest-path "$dir/Cargo.toml" -- "$@"
