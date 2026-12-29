// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Shared by the standalone installer and the application's pre-init check.
// Neither may depend on initialized RAM or on code/data from the upper image.
pub const UPPER: usize = 0x0801_0000;
const CAPACITY: usize = 48 * 1024;
const CHECK: usize = 0x0800_3528;

#[cfg_attr(feature = "launchpad-mk2", unsafe(link_section = ".mk2_start.check"))]
pub fn checked_len(base: usize) -> Option<usize> {
    let len = unsafe { (CHECK as *const u32).read_volatile() } as usize;
    if unsafe { (0x1fff_f7e0 as *const u16).read_volatile() } != 128
        || !(4..=CAPACITY).contains(&len)
        || len % 4 != 0
    {
        return None;
    }
    let mut crc = !0u32;
    for offset in 0..len {
        crc ^= unsafe { ((base + offset) as *const u8).read_volatile() } as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    let expected = unsafe { ((CHECK + 4) as *const u32).read_volatile() };
    (!crc == expected).then_some(len)
}

// Request the factory updater using the same backup bit as enter_bootloader().
// Neither the installer nor pre-init has brought USB up yet.
#[cfg_attr(feature = "launchpad-mk2", unsafe(link_section = ".mk2_start.updater"))]
pub fn return_to_updater() -> ! {
    unsafe {
        let apb1 = 0x4002_101c as *mut u32;
        let pwr = 0x4000_7000 as *mut u32;
        let dr1 = 0x4000_6c04 as *mut u32;
        apb1.write_volatile(apb1.read_volatile() | (3 << 27));
        pwr.write_volatile(pwr.read_volatile() | (1 << 8));
        dr1.write_volatile(dr1.read_volatile() | 1);
        core::arch::asm!("dsb");
        (0xe000_ed0c as *mut u32).write_volatile(0x05fa_0004);
        core::arch::asm!("dsb");
    }
    loop {
        core::hint::spin_loop();
    }
}
