#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2025-2026 Anthony Hofmeister

set -eu
cd "$(dirname "$0")/.."
out=target/note-tests
mkdir -p "$out"
check() {
    model=$1
    shift
    features="melodic launchpad-$model $*"
    set --
    for feature in $features; do
        set -- "$@" --cfg "feature=\"$feature\""
    done
    echo "Testing Launchpad $model"
    rustc --edition 2024 --test "$@" tests/note.rs -o "$out/$model"
    "$out/$model" --quiet
}
check pro-mk3 pressure-sensitive rgb-color pad-trigger-threshold
check pro pressure-sensitive rgb-color pad-trigger-threshold app-config
check x pressure-sensitive rgb-color pad-trigger-threshold no-setup-btn
check mini-mk3 compact-note rgb-color no-setup-btn
check mk2 compact-note rgb-color no-setup-btn mk2-live-config
check s compact-note no-setup-btn launchpad-s-and-mini-common
check mini-mk1 compact-note no-setup-btn launchpad-s-and-mini-common
