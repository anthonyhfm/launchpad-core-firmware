#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2025-2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
stock=${1:-"$HOME/Downloads"}
sh tests/storage.sh
dir=target/storage-tests/emu
mkdir -p "$dir/src/bin"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "storage-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/storage/coreemu.rs "$dir/src/main.rs"
cargo build --manifest-path "$dir/Cargo.toml" --release --bin storage-coreemu
run() {
    python3 tools/syxtool.py --to-bin "$stock/$2.syx" "$dir/$1.bin"
    "$dir/target/release/storage-coreemu" "$1" "$dir/$1.bin" "$3"
}
package() {
    cargo "$1"
    if [ "${MIDI_BENCH:-0}" = 1 ]; then
        cp target/thumbv7em-none-eabihf/release/core "$dir/$1.elf"
    fi
}
cargo lpp
cp tests/storage/pro_coreemu.rs "$dir/src/bin/pro.rs"
if [ -f "$stock/LPPro-182.bin" ]; then
    cargo run --manifest-path "$dir/Cargo.toml" --release --bin pro -- "$stock/LPPro-182.bin"
else
    cargo run --manifest-path "$dir/Cargo.toml" --release --bin pro
fi

package lpx
package mini
package lppmk3
run x launchpadx-firmware-422 build/lpx/fw.bin
run mini-mk3 launchpadminimk3-firmware-467 build/mini/fw.bin
# Keep the 483 flash fixture for the MSD reader tests.
if [ -f "$stock/LPProMK3-465.bin" ]; then
    "$dir/target/release/storage-coreemu" pro-mk3 "$stock/LPProMK3-465.bin" build/lppmk3/fw.bin
fi
run pro-mk3 launchpadpromk3-firmware-483 build/lppmk3/fw.bin

if [ "${MIDI_BENCH:-0}" = 1 ]; then
    cp tests/storage/traffic.rs "$dir/src/bin/traffic.rs"
    cargo run --manifest-path "$dir/Cargo.toml" --release --features coreemu-runtime/profile --bin traffic
fi
