// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[cfg(any(feature = "launchpad-pro", feature = "launchpad-pro-mk3"))]
pub(crate) mod din;
#[cfg(all(corefs, not(any(feature = "launchpad-pro", feature = "launchpad-mk2"))))]
pub mod storage;
pub mod usb;
