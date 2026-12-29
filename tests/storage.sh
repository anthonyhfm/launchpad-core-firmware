#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2025-2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
out=target/storage-tests
mkdir -p "$out"
for model in x mini-mk3 pro-mk3; do
    if [ "$model" = mini-mk3 ]; then set --; else set -- --cfg 'feature="pad-trigger-threshold"'; fi
    if [ "$model" != pro-mk3 ]; then set -- "$@" --cfg components_keyboard; fi
    if [ "$model" != mini-mk3 ]; then set -- "$@" --cfg 'feature="pressure-sensitive"'; fi
    rustc --edition 2024 --test -O -C debug-assertions=yes --cfg corefs \
        --cfg 'feature="components"' --cfg "feature=\"launchpad-$model\"" "$@" tests/storage/nor.rs -o "$out/$model"
    "$out/$model" --test-threads=1
done
rustc --edition 2024 --test tests/storage/stub.rs -o "$out/stub"
"$out/stub"
rustc --edition 2024 --test tests/legacy_led.rs -o "$out/legacy-led"
"$out/legacy-led"
rustc --edition 2024 --test -O -C debug-assertions=yes --cfg corefs \
    --cfg 'feature="launchpad-pro"' --cfg 'feature="pad-trigger-threshold"' \
    tests/storage/pro.rs -o "$out/pro"
"$out/pro" --test-threads=1
rustc --edition 2024 --test -O -C debug-assertions=yes --cfg corefs \
    --cfg 'feature="launchpad-mk2"' tests/storage/pro.rs -o "$out/mk2"
"$out/mk2" --test-threads=1
rustc --edition 2024 --test --cfg corefs tests/usb_reenumeration.rs -o "$out/usb"
"$out/usb"
rustc --edition 2024 --test --cfg corefs --cfg 'feature="pma-raw-rx"' tests/usb_reenumeration.rs -o "$out/usb-raw"
"$out/usb-raw"
rustc --edition 2024 --test --cfg corefs --cfg 'feature="components"' tests/usb_reenumeration.rs -o "$out/usb-components"
"$out/usb-components"
rustc --edition 2024 --test --cfg corefs --cfg 'feature="components"' --cfg components_keyboard tests/usb_reenumeration.rs -o "$out/usb-keyboard"
"$out/usb-keyboard"
