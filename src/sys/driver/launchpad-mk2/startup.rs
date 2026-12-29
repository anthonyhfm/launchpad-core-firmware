// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

#[path = "image.rs"]
mod image;

#[cortex_m_rt::pre_init]
unsafe fn verify_upper() {
    if image::checked_len(image::UPPER).is_none() {
        image::return_to_updater();
    }
}
