// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub use crate::sys::driver::common::usb::*;

pub const USB_CONFIG: UsbDeviceConfig = UsbDeviceConfig {
    vendor_id: 0x1235,
    product_id: 0x0113,
    bcd_device: 0x0200,
    ep0_max_packet_size: 64,
    max_power_ma: 500,
    manufacturer: "Focusrite - Novation",
    product: "Launchpad Mini MK3",
    serial_number: "COREFW-MINIMK3",
    port1_name: "MINI MK3 (DAW)",
    // Components identifies the standalone port by its MIDI jack name.
    port2_name: "LPMiniMK3 MIDI",
    use_ep2_for_out: false,
};

pub fn init() {
    crate::sys::driver::common::usb::init(&USB_CONFIG);
}
