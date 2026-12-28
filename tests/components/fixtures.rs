// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

fn slot_button(id: u8, slot: u8) -> u8 {
    if id == 14 { 101 + slot } else { 89 - slot * 10 }
}

fn template(id: u8, slot: u8) -> Vec<u8> {
    let mut msg = vec![240, 0, 32, 41, 2, id];
    if id == 14 {
        msg.extend([5, 1, slot, b'T', 0, 0, 127, 0, 0, 21]);
        for i in 0..64 {
            let pad = 81 - 10 * (i / 8) + i % 8;
            msg.extend(match i {
                1 => [pad, 1, 2, 7, 1, 100, 10, 5],
                2 => [pad, 2, 3, 44, 2, 0, 0, 5],
                3 => [pad, 3, 2, 9, 2, 77, 0, 5],
                _ => [pad, 0, 1, slot + 36, 0, 0, 0, 5],
            });
        }
    } else {
        msg.extend([32, 0, 69, 64, slot, 32, 1, b'T', 33, 1, 0]);
        for i in 0..64 {
            match i {
                1 => msg.extend([73, i, 2, 5, 0, 33, 0, 0, 7, 100, 10]),
                2 => msg.extend([73, i, 3, 5, 0, 34, 0, 0, 0, 44, 44]),
                3 => msg.extend([73, i, 2, 5, 0, 35, 0, 0, 9, 77, 77]),
                4 => msg.extend([72, i, 1, 5, 0, 16, 68, 0, 80, 40]),
                _ => msg.extend([72, i, 1, 5, 0, 16, 0, 0, 0, slot + 36]),
            }
        }
        for i in 64..72 {
            msg.extend([64, i]);
        }
        msg.extend([0, 21, 1, 21, 2, 0, 6, 6, 7, 100, 8, 0, 5, 0, 4, 66]);
    }
    msg.push(247);
    msg
}

// Two keyboard pads beside a MIDI control. Ctrl+Shift+C and GUI+D.
fn shortcuts(id: u8) -> Vec<u8> {
    let mut msg = template(id, 4);
    msg.splice(
        17..38,
        [71, 0, 12, 5, 0, 3, 0, 0, 6, 71, 1, 12, 5, 0, 8, 0, 0, 7],
    );
    msg
}

fn fader(id: u8) -> Vec<u8> {
    let mut msg = vec![240, 0, 32, 41, 2, id];
    if id == 14 {
        msg.extend([5, 1, 11, 0, 0, 127, 0, 0, 21, 0, 3, 0, 16, 0, 127, 0, 5]);
    } else {
        msg.extend([32, 0, 69, 64, 11, 32, 0, 33, 1, 0]);
        for i in 0..64 {
            msg.extend([64, i]);
        }
        msg.extend([72, 64, 2, 5, 0, 3, 8, 0, 16, 127]);
        for i in 65..72 {
            msg.extend([64, i]);
        }
        msg.extend([0, 21, 1, 21, 2, 0, 6, 0, 7, 0, 8, 0, 5, 1, 4, 64]);
    }
    msg.push(247);
    msg
}
