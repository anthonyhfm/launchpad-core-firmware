#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
cd "$(dirname "$0")/.."
sdk=$(cd "${APP_SDK:-../corefw-app-example}" && pwd)
emu=$(cd "${COREEMU_DIR:-../launchpad-core-emulator}/Engine/coreemu-runtime" && pwd)
if [ -z "${VIRTUAL_ENV:-}" ] && [ -x "$sdk/.venv/bin/python3" ]; then
    PATH="$sdk/.venv/bin:$PATH"
    export PATH
fi
dir=target/apps-coreemu
mkdir -p "$dir/src"
cmp src/app/apps/abi.rs "$sdk/framework/src/abi.rs"
cat > "$dir/Cargo.toml" <<MANIFEST
[workspace]
[package]
name = "apps-coreemu"
version = "0.1.0"
edition = "2024"
[dependencies]
coreemu-runtime = { path = "$emu" }
MANIFEST
cp tests/storage/onboarding.rs "$dir/src/"
cp tests/apps/bridge.rs "$dir/src/main.rs"
cargo build --release --manifest-path "$dir/Cargo.toml"
if [ "${SKIP_BUILD:-0}" != 1 ]; then
    cargo all
    (cd "$sdk" && cargo build --locked && python3 package.py --probe && python3 package.py)
fi
PYTHONPATH="$sdk" python3 tests/apps/roundtrip.py "$@"
