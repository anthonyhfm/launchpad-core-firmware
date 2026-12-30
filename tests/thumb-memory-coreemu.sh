#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
dir=target/thumb-memory-coreemu
mkdir -p "$dir/src"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "thumb-memory-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/thumb-memory.rs "$dir/src/main.rs"
for model in lpx mini lpp mk2; do
    case "$model" in
        lpx|mini) triple=thumbv7em-none-eabihf ;;
        *) triple=thumbv7m-none-eabi ;;
    esac
    # The targets share an ELF path. Extract addresses immediately after
    # packaging so they always refer to this variant of fw.bin.
    cargo "$model"
    "${ARM_NM:-arm-none-eabi-nm}" "target/$triple/release/core" >"$dir/symbols"
    cargo run --release --manifest-path "$dir/Cargo.toml" -- "$model" <"$dir/symbols"
done
