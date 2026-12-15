// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub use crate::sys::driver::common::usb::*;

pub const USB_CONFIG: UsbDeviceConfig = UsbDeviceConfig {
    vendor_id: 0x1235,
    product_id: 0x0051,
    bcd_device: 0x0200,
    ep0_max_packet_size: 8,
    max_power_ma: 500,
    manufacturer: "Focusrite A.E. Ltd",
    product: "Launchpad Pro",
    serial_number: "COREFW-KAS",
    port1_name: "PRO (DAW)",
    port2_name: "PRO (MIDI)",
    use_ep2_for_out: false,
};

pub fn init() {
    crate::sys::driver::common::usb::init(&USB_CONFIG);
}
