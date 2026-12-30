// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::{Mode, Pad, index, send};
use crate::utils::device::Model;

const ID: u8 = Model::current().product().unwrap();
const FIRST: u8 = 4;
const CURRENT: u8 = 0x7f;
pub const PRO: bool = cfg!(feature = "launchpad-pro-mk3");

pub enum Request<'a> {
    Read(u8),
    Write(u8, &'a [u8]),
}

// Components uses universal templates on X 422 / Mini MK3 467, but the
// versioned binary format on Pro MK3 483. Slot numbers 4..11 mean Custom 1..8.
pub fn request(data: &[u8], current: u8) -> Option<Request<'_>> {
    let [0xf0, 0, 0x20, 0x29, 2, ID, body @ .., 0xf7] = data else {
        return None;
    };
    let (address, payload) = match body {
        [0x20, 0, 0x40, 0x40, slot] if !PRO => (*slot, None),
        [0x20, 0, 0x45, 0x40, slot, rest @ ..] if !PRO => (*slot, Some(rest)),
        [5, slot] if PRO => (*slot, None),
        [5, 1, slot, rest @ ..] if PRO => (*slot, Some(rest)),
        _ => return None,
    };
    if body.iter().any(|b| *b > 127) {
        return None;
    }
    let slot = match address {
        FIRST..=11 => address - FIRST,
        CURRENT => current,
        _ => return None,
    };
    Some(match payload {
        Some(p) => Request::Write(slot, p),
        None => Request::Read(slot),
    })
}

// X and Mini acknowledge writes with 15h and return data with 10h.
// Pro 483 only responds to reads. Never acknowledge before coreFS commits.
pub fn acknowledge(slot: u8) {
    if !PRO {
        let address = FIRST + slot;
        send(&[
            0xf0, 0, 0x20, 0x29, 2, ID, 0x20, 0, 0x15, 0x40, address, 0xf7,
        ]);
    }
}

pub fn reply(slot: u8, frame: &mut [u8]) {
    let address = FIRST + slot;
    if frame == [0xf7] {
        // Components waits for a complete template even on an unused slot.
        if PRO {
            send(&[
                0xf0, 0, 0x20, 0x29, 2, ID, 5, 1, address, 0, 0, 127, 0, 0, 21, 0xf7,
            ]);
        } else {
            const EMPTY: [u8; 176] = {
                let mut frame = [0; 176];
                frame.first_chunk_mut::<15>().unwrap().copy_from_slice(&[
                    0xf0, 0, 0x20, 0x29, 2, ID, 0x20, 0, 0x10, 0x40, 0, 0x20, 0, 0x21, 0,
                ]);
                let mut i = 0;
                while i < 72 {
                    frame[15 + 2 * i] = 0x40;
                    frame[16 + 2 * i] = i as u8;
                    i += 1;
                }
                frame
                    .last_chunk_mut::<17>()
                    .unwrap()
                    .copy_from_slice(&[0, 0, 1, 0, 2, 0, 6, 0, 7, 0, 8, 0, 5, 0, 4, 0x40, 0xf7]);
                frame
            };
            let mut empty = EMPTY;
            empty[10] = address;
            send(&empty);
        }
    } else if let Some(Request::Write(id, _)) = request(frame, slot)
        && id == slot
    {
        if PRO {
            frame[8] = address;
        } else {
            frame[8] = 0x10;
            frame[10] = address;
        }
        send(frame);
    }
}

#[cold]
pub fn decode(body: &[u8], mode: &mut Mode) -> Option<()> {
    if PRO {
        binary(body, mode)?;
    } else {
        universal(body, mode)?;
    }
    // A fader occupies a complete row or column.
    for (i, pad) in mode.pads.iter().enumerate() {
        if pad.status != 0 && mode.fader(i).is_some() {
            return None;
        }
    }
    Some(())
}

fn container(data: &mut &[u8], tag: u8, max: u8) -> Option<()> {
    let [id, len, rest @ ..] = *data else {
        return None;
    };
    if *id != tag || *len > max {
        return None;
    }
    *data = rest.get(*len as usize..)?;
    Some(())
}

fn universal(mut data: &[u8], mode: &mut Mode) -> Option<()> {
    container(&mut data, 0x20, 32)?; // name
    container(&mut data, 0x21, 127)?; // editor metadata
    // Eight tag/value settings follow the controls. Read the master channel
    // first so it needn't be tracked separately for each pad.
    let (mut data, settings) = data.split_last_chunk::<16>()?;
    let mut controls = [0; 9];
    let mut seen = 0u16;
    for &[tag, value] in settings.as_chunks::<2>().0 {
        *controls.get_mut(tag as usize)? = value;
        seen |= 1 << tag;
    }
    // All eight distinct settings are required. Tag 3 is unused.
    if seen != 0x1f7 || controls[5] > 1 || controls[6] > 15 {
        return None;
    }
    mode.active = controls[0];
    mode.lightshow = controls[4] & 1 != 0;
    mode.transpose = controls[4] & 2 != 0;
    mode.bank.horizontal = controls[5] == 0;
    let master = controls[6];
    mode.octaves = controls[7];
    // Wire address 0 is the top left (81), 63 the bottom right (18).
    for address in 0..72 {
        let [tag, id, rest @ ..] = data else {
            return None;
        };
        if *id != address || tag & 0x60 != 0x40 {
            return None;
        }
        let (control, tail) = rest.split_at_checked((tag & 31) as usize)?;
        data = tail;
        if control.is_empty() {
            continue;
        }
        let [kind, colour, on_colour, options, flags, payload @ ..] = control else {
            return None;
        };
        let channel = if flags & 64 != 0 {
            master
        } else {
            options & 15
        };
        if address >= 64 {
            let [_, cc, _] = payload else { return None };
            if *kind != 2 || flags & 8 == 0 {
                return None;
            }
            mode.set_fader(
                (address - 64) as usize,
                channel,
                *cc,
                *colour,
                flags & 1 != 0,
            );
            continue;
        }
        let mut pad = Pad {
            colour: *colour,
            on_colour: *on_colour,
            flags: options & (Pad::TOGGLE | Pad::PRESSURE),
            ..Pad::EMPTY
        };
        let status = match (*kind, payload) {
            // Keystrokes use the first payload byte as the high bit of the
            // HID usage. The low nibble carries Ctrl, Shift, Alt and GUI.
            #[cfg(components_keyboard)]
            (Pad::KEY, [high, low]) if *high <= 1 => {
                let usage = high << 7 | low;
                let modifiers = options & 15;
                if !matches!(usage, 4..=0xe7) && !(usage == 0 && modifiers != 0) {
                    return None;
                }
                mode.pads[address as usize] = Pad {
                    status: Pad::KEY,
                    number: usage,
                    on: modifiers,
                    flags: 0,
                    ..pad
                };
                continue;
            }
            (1, [_, velocity, note]) => {
                if flags & 4 != 0 {
                    pad.on = *velocity;
                }
                pad.number = *note;
                0x90
            }
            (2, [_, cc, on, off]) => {
                pad.number = *cc;
                pad.on = *on;
                pad.off = *off;
                0xb0
            }
            (3, [_, _, program, _]) => {
                pad.number = *program;
                0xc0
            }
            _ => return None,
        };
        pad.status = status | channel;
        mode.pads[address as usize] = pad;
    }
    if !data.is_empty() {
        return None;
    }
    Some(())
}

fn binary(data: &[u8], mode: &mut Mode) -> Option<()> {
    let end = data.iter().position(|&b| b == 0)?;
    if end > 32 {
        return None;
    }
    let metadata = &data[end + 1..];
    let end = metadata.iter().position(|&b| b == 127)?;
    let [_, lightshow, active, controls @ ..] = &metadata[end + 1..] else {
        return None;
    };
    if !controls.len().is_multiple_of(8) {
        return None;
    }
    mode.lightshow = *lightshow != 0;
    mode.active = *active;
    let mut seen = 0u64;
    for entry in controls.chunks_exact(8) {
        let &[addr, ch, kind, number, behaviour, on, off, colour] = entry else {
            return None;
        };
        let channel = match ch {
            127 => 0,
            0..=15 => ch,
            _ => return None,
        };
        if addr < 8 {
            let i = addr as usize;
            let horizontal = behaviour & 2 != 0;
            if kind != 0
                || behaviour > 3
                || mode.assigned & (1 << i) != 0
                || (mode.assigned != 0 && mode.bank.horizontal != horizontal)
            {
                return None;
            }
            mode.bank.horizontal = horizontal;
            mode.set_fader(i, channel, number, colour, behaviour & 1 != 0);
            #[cfg(feature = "launchpad-pro-mk3")]
            if ch == 127 {
                mode.master_faders |= 1 << i;
            }
            continue;
        }
        if behaviour > 2 {
            return None;
        }
        let i = index(addr)?;
        if seen & (1 << i) != 0 {
            return None;
        }
        seen |= 1 << i;
        let status = match kind {
            0 => continue,
            1 => 0x90,
            2 => 0xb0,
            3 => 0xc0,
            _ => return None,
        };
        mode.pads[i] = Pad {
            status: status | channel,
            number,
            colour,
            flags: (if behaviour == 1 { Pad::TOGGLE } else { 0 })
                | (if kind == 1 { Pad::PRESSURE } else { 0 }),
            on: if kind == 1 { 0 } else { on },
            off: if behaviour == 2 { on } else { off },
            ..Pad::EMPTY
        };
        #[cfg(feature = "launchpad-pro-mk3")]
        if ch == 127 {
            mode.pads[i].flags |= Pad::MASTER;
        }
    }
    Some(())
}
