#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."

# Inspect rustc's dependency list before the next device reuses core.d.
# This catches a slot module compiled and later discarded by LTO too.
for model in lpx mini lpp mk2 lppmk3; do
    cargo "$model"
    case "$model" in
        lpp|mk2) triple=thumbv7m-none-eabi ;;
        *) triple=thumbv7em-none-eabihf ;;
    esac
    deps="target/$triple/release/core.d"
    for module in project/single project/slots transfer lite controls render print; do
        case "$model:$module" in
            mk2:*|lppmk3:project/single|lppmk3:lite) expected=absent ;;
            lppmk3:*|*:project/single|*:lite) expected=present ;;
            *) expected=absent ;;
        esac
        actual=absent
        if grep -Fq "app/sequencer/$module.rs" "$deps"; then actual=present; fi
        if [ "$actual" != "$expected" ]; then
            echo "$model expected $module to be $expected in $deps" >&2
            exit 1
        fi
    done
    echo "$model sequencer module selection passed"
done
