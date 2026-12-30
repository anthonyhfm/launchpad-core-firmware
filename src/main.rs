// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister
// Copyright (C) 2026 ZephyrCodesStuff

#![no_std]
#![no_main]

use panic_halt as _;

#[cfg(all(
    target_arch = "arm",
    any(
        feature = "launchpad-x",
        feature = "launchpad-mini-mk3",
        feature = "launchpad-pro",
        feature = "launchpad-mk2"
    )
))]
core::arch::global_asm!(include_str!("sys/driver/common/thumb_mem.s"));

pub mod app;
pub mod sys;
pub mod utils;

pub use sys::{driver, storage};
