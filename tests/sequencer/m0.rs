// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Select the surface controller protocol on a CoreFW Pro MK3,
//! including after a power cycle. Firmware 483 always uses Original.
use coreemu_runtime::machine::{M0Protocol, Machine};

pub(super) fn configure(m: &mut Machine) {
    let protocol = match std::env::var("SEQUENCER_M0").as_deref() {
        Err(_) | Ok("roadrunner") => M0Protocol::Roadrunner,
        Ok("original") => M0Protocol::Original,
        _ => panic!("SEQUENCER_M0 must be original or roadrunner"),
    };
    m.set_m0_protocol(protocol).unwrap();
}
