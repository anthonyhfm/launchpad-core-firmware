// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(all(corefs, not(feature = "launchpad-pro")))]
pub mod storage;
pub mod usb;
