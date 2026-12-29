// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! Standalone first MK2 image. The stock loader installs it in the application
//! slot. The payload follows the 2 KiB installer and ends before boot settings.
#![no_std]
#![no_main]

mod image;
use image::UPPER;

const SOURCE: usize = 0x0800_3c00;
const PAGE: usize = 1024;
const KEY: *mut u32 = 0x4002_2004 as _;
const STATUS: *mut u32 = 0x4002_200c as _;
const CONTROL: *mut u32 = 0x4002_2010 as _;
const ADDRESS: *mut u32 = 0x4002_2014 as _;

fn wait() -> bool {
    for _ in 0..1_000_000 {
        let status = unsafe { STATUS.read_volatile() };
        if status & 1 == 0 {
            unsafe { STATUS.write_volatile(0x34) };
            return status & 0x34 == 0x20; // EOP without PGERR or WRPRTERR
        }
    }
    false
}

fn halfword(addr: usize) -> u16 {
    unsafe { (addr as *const u16).read_volatile() }
}

fn copy_pages(len: usize) -> bool {
    for offset in (0..len).step_by(PAGE) {
        let end = (offset + PAGE).min(len);
        if (offset..end)
            .step_by(2)
            .all(|i| halfword(SOURCE + i) == halfword(UPPER + i))
        {
            continue;
        }
        unsafe {
            CONTROL.write_volatile(2);
            ADDRESS.write_volatile((UPPER + offset) as u32);
            CONTROL.write_volatile(0x42);
            let _ = CONTROL.read_volatile();
        }
        if !wait() {
            return false;
        }
        unsafe { CONTROL.write_volatile(1) };
        for i in (offset..end).step_by(2) {
            let value = halfword(SOURCE + i);
            if value != 0xffff {
                unsafe {
                    ((UPPER + i) as *mut u16).write_volatile(value);
                    core::arch::asm!("dsb");
                }
                if !wait() {
                    return false;
                }
            }
            if halfword(UPPER + i) != value {
                return false;
            }
        }
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn Reset() -> ! {
    unsafe { core::arch::asm!("cpsid i") };
    if let Some(len) = image::checked_len(SOURCE) {
        unsafe {
            STATUS.write_volatile(0x34);
            if CONTROL.read_volatile() & 0x80 != 0 {
                KEY.write_volatile(0x4567_0123);
                KEY.write_volatile(0xcdef_89ab);
            }
        }
        if unsafe { CONTROL.read_volatile() } & 0x80 == 0 {
            let copied = copy_pages(len);
            unsafe { CONTROL.write_volatile(0x80) };
            if copied && image::checked_len(UPPER).is_some() {
                image::return_to_updater();
            }
        }
    }
    // Never start unverified code. Retry via the factory boot key combination.
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
