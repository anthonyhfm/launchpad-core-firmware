// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister
use super::abi::{CAP_SYSEX, Entry, HostV1};
use crate::{
    driver,
    storage::{self, Error, Reader, Result},
    sys::{driver::common::usb, led},
};

const BIG: bool = cfg!(feature = "launchpad-pro-mk3");
pub const MAX: usize = if BIG { 32768 } else { 8192 };
pub const CAPS: u8 = CAP_SYSEX
    | if cfg!(any(feature = "launchpad-pro", feature = "launchpad-x")) {
        15
    } else {
        11
    };
const MODEL: u8 = if BIG {
    1
} else if cfg!(feature = "launchpad-x") {
    2
} else if cfg!(feature = "launchpad-mini-mk3") {
    4
} else if cfg!(feature = "launchpad-pro") {
    8
} else {
    16
};

// No heap. Only the active image owns the space between __euninit and
// the stack guard. No Rust borrow of app memory survives a dispatch.
unsafe extern "C" {
    static __euninit: u8;
    static _stack_start: u8;
}
fn base() -> usize {
    let low = (&raw const __euninit as usize + 31) & !31;
    if BIG { low.max(0x20010000) } else { low }
}
// One bit per note, channel and USB cable. The normal firmware stack is
// shared with callbacks. Leave space for USB, coreFS and interrupt frames.
const NOTES: usize = 2 * 16 * 16;
const STACK_RESERVE: usize = if storage::INTERNAL { 5120 } else { 16384 };
pub fn ram_limit() -> usize {
    if storage::INTERNAL {
        (&raw const _stack_start as usize)
            .saturating_sub(base() + NOTES + STACK_RESERVE)
            .min(4096)
            & !7
    } else if BIG {
        16384
    } else {
        8192
    }
}
pub fn id_valid(id: &[u8]) -> bool {
    (1..=32).contains(&id.len())
        && id
            .iter()
            .all(|c| matches!(c,b'a'..=b'z'|b'0'..=b'9'|b'-'|b'_'))
}

pub struct Instance {
    entry: Entry,
    state: usize,
    notes: usize,
    brightness: u8,
    // Zero disables addressed delivery for packages without CAP_SYSEX.
    id_len: u8,
    id: [u8; 32],
}

struct Input<'a, 'b> {
    reader: &'a mut Reader<'b>,
    crc: u32,
}
impl Input<'_, '_> {
    fn take(&mut self, out: &mut [u8]) -> Result<()> {
        self.reader.exact(out)?;
        self.crc = storage::update_crc(self.crc, out);
        Ok(())
    }
    fn skip(&mut self, mut n: usize) -> Result<()> {
        let mut buf = [0; 64];
        while n > 0 {
            let part = n.min(buf.len());
            self.take(&mut buf[..part])?;
            n -= part;
        }
        Ok(())
    }
}

#[inline(never)]
pub(super) fn load(id: &[u8], reader: &mut Reader<'_>) -> Result<Instance> {
    if reader.remaining() > MAX {
        return Err(Error::Incompatible);
    }
    let xip = reader.xip();
    if storage::INTERNAL != xip.is_some() {
        return Err(Error::Incompatible);
    }
    let len = reader.remaining();
    if len < 32 {
        return Err(Error::Corrupt);
    }
    // SAFETY: XIP extents are contiguous, checked by coreFS and immutable for
    // this transaction. Read directly instead of streaming through RAM.
    let mapped = xip.map(|addr| unsafe { core::slice::from_raw_parts(addr as *const u8, len) });
    let mut header = [0; 32];
    let h: &[u8; 32] = if let Some(bytes) = mapped {
        bytes[..32].try_into().unwrap()
    } else {
        reader.exact(&mut header)?;
        &header
    };
    if &h[..6] != b"CAPP\x01\x01"
        || h[6] & MODEL == 0
        || h[6] & !31 != 0
        || h[7] & !CAPS != 0
        || h[20] as usize != id.len()
        || h[21..24].contains(&0)
    {
        return Err(Error::Incompatible);
    }
    let half = |i: usize| u16::from_le_bytes(h[i..i + 2].try_into().unwrap()) as usize;
    let (image, text, data, bss, entry, fixes) =
        (half(8), half(10), half(12), half(14), half(16), half(18));
    let meta = (id.len() + h[21] as usize + h[22] as usize + h[23] as usize + 7) & !7;
    if data + bss > ram_limit()
        || data % 4 != 0
        || entry % 2 != 0
        || entry + 2 > text
        || text > image
        || len - 32 != meta + image + data + 2 * fixes
    {
        return Err(Error::Incompatible);
    }
    let code = xip.map_or_else(base, |addr| addr + 32 + meta);
    let state = if storage::INTERNAL {
        base()
    } else {
        (code + image + 7) & !7
    };
    let notes = state + data + bss;
    if notes + NOTES + STACK_RESERVE > &raw const _stack_start as usize {
        return Err(Error::TooLarge);
    }

    let mut input = Input {
        reader,
        crc: storage::update_crc(!0, &h[..28]),
    };
    // SAFETY: the checks above bound both segments below the stack and
    // above static storage. No transfer can run with a live guest.
    let ram = unsafe { core::slice::from_raw_parts_mut(state as *mut u8, data + bss + NOTES) };
    let mut relocations = &[][..];
    let mut got = [0; 32];
    if let Some(bytes) = mapped {
        let body = &bytes[32..];
        got[..id.len()].copy_from_slice(&body[..id.len()]);
        input.crc = storage::update_crc(input.crc, body);
        let init = &body[meta + image..];
        ram[..data].copy_from_slice(&init[..data]);
        relocations = &init[data..];
    } else {
        input.take(&mut got[..id.len()])?;
        input.skip(meta - id.len())?;
        input.take(unsafe { core::slice::from_raw_parts_mut(code as *mut u8, image) })?;
        input.take(&mut ram[..data])?;
    }
    if &got[..id.len()] != id {
        return Err(Error::InvalidPath);
    }
    ram[data..].fill(0);
    // SAFETY: .data starts at an aligned state address and has whole words.
    let words =
        unsafe { core::slice::from_raw_parts_mut(ram.as_mut_ptr().cast::<u32>(), data / 4) };
    let mut next = 0;
    for i in 0..fixes {
        let mut pair = [0; 2];
        if storage::INTERNAL {
            pair.copy_from_slice(&relocations[2 * i..2 * i + 2]);
        } else {
            input.take(&mut pair)?;
        }
        let fix = u16::from_le_bytes(pair) as usize;
        let off = fix & 0x7fff;
        if off < next || off % 4 != 0 {
            return Err(Error::Corrupt);
        }
        next = off + 4;
        let word = words.get_mut(off / 4).ok_or(Error::Corrupt)?;
        let value = u32::from_le(*word) as usize;
        let (origin, size) = if fix & 0x8000 != 0 {
            (state, data + bss)
        } else {
            (code, image)
        };
        if value >= size {
            return Err(Error::Corrupt);
        }
        *word = ((origin + value) as u32).to_le();
    }
    if !input.crc != u32::from_le_bytes(h[28..].try_into().unwrap()) {
        return Err(Error::Corrupt);
    }
    #[cfg(feature = "launchpad-pro-mk3")]
    unsafe {
        let mut scb = cortex_m::Peripherals::steal().SCB;
        scb.clean_dcache_by_address(code, image);
        scb.invalidate_icache();
    }
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
    // Trusted native code only. The Thumb entry is within the text span.
    Ok(Instance {
        entry: unsafe { core::mem::transmute::<usize, Entry>((code + entry) | 1) },
        state,
        notes,
        brightness: driver::brightness(),
        id: got,
        id_len: if (h[7] | h[24]) & CAP_SYSEX != 0 {
            h[20]
        } else {
            0
        },
    })
}

// The incoming stack is 8-byte aligned. r9 is callee-saved by the ordinary
// firmware ABI and the static base for the entire guest call tree.
#[unsafe(naked)]
unsafe extern "aapcs" fn invoke(
    _host: *const HostV1,
    _kind: u32,
    _payload: u32,
    _state: usize,
    _entry: Entry,
) -> u32 {
    core::arch::naked_asm!(
        "ldr r12,[sp]",
        "push {{r9,lr}}",
        "mov r9,r3",
        "blx r12",
        "pop {{r9,pc}}"
    );
}

extern "aapcs" fn set(index: u32, color: u32) {
    led::set(index as u8, color);
}
extern "aapcs" fn op(kind: u32, index: u32, value: u32) -> u32 {
    let pad = index as u8;
    match kind {
        0 => return CAPS as u32,
        1 => driver::fill(value),
        2 => driver::set_led(pad, value),
        3 => return driver::brightness() as u32,
        4 => driver::set_brightness(value.min(7) as u8),
        5 => return driver::device_id() as u32,
        6 => return driver::highspeed_leds_enabled() as u32,
        7 => led::set_palette(pad, (value & 127) as u8),
        8 => led::flash(pad, value),
        9 => led::pulse(pad, value),
        10 => led::clear(),
        _ => {}
    }
    0
}

unsafe extern "aapcs" fn midi(context: *mut u8, port: u32, ptr: *const u8, len: u32) -> u32 {
    if port > 1 || !(1..=135).contains(&len) {
        return 0;
    }
    let data = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let status = data[0];
    if status == 0xf0 && (len < 2 || data.last() != Some(&0xf7)) {
        return 0;
    }
    if usb::enqueue_tx_message(port as u8, data).is_err() {
        return 0;
    }
    if matches!(status, 0x80..=0x9f) && len >= 3 && data[1] < 128 {
        let bit = ((port as usize * 16 + (status & 15) as usize) * 128) + data[1] as usize;
        let byte = unsafe { &mut *context.add(bit / 8) };
        let mask = 1 << (bit % 8);
        if status >= 0x90 && data[2] != 0 {
            *byte |= mask;
        } else {
            *byte &= !mask;
        }
    }
    1
}

impl Instance {
    pub fn accepts(&self, id: &[u8]) -> bool {
        self.id_len as usize == id.len() && self.id.starts_with(id)
    }

    #[inline(never)]
    pub fn call(&self, kind: u32, payload: u32) -> u32 {
        let api = HostV1 {
            version: 1,
            size: core::mem::size_of::<HostV1>() as u16,
            context: self.notes as *mut u8,
            set,
            op,
            midi,
        };
        unsafe { invoke(&api, kind, payload, self.state, self.entry) }
    }

    pub fn finish(&self) {
        self.call(1, 0);
        let notes = unsafe { core::slice::from_raw_parts(self.notes as *const u8, NOTES) };
        let start = embassy_time::Instant::now();
        'notes: for (i, &byte) in notes.iter().enumerate() {
            let mut active = byte;
            while active != 0 {
                let note = ((i % 16) * 8 + active.trailing_zeros() as usize) as u8;
                let port = (i / 256) as u8;
                let channel = (i / 16 % 16) as u8;
                while usb::enqueue_tx_message(port, &[0x80 | channel, note, 0]).is_err() {
                    if start.elapsed() >= embassy_time::Duration::from_millis(8) {
                        break 'notes;
                    }
                }
                active &= active - 1;
            }
        }
        driver::set_brightness(self.brightness);
    }
}
