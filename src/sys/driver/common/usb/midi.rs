// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::app::{MidiEvent, MidiPort};

pub const STANDARD_SYSEX: usize = 600;
pub const SYSEX_MAX_LEN: usize = if cfg!(feature = "components") {
    960
} else {
    STANDARD_SYSEX
};
pub const MIDI_TX_MAX_PACKET_COUNT: usize = if cfg!(corefs) { 45 } else { 32 };

#[derive(Copy, Clone)]
#[repr(C)]
pub struct UsbMidiPacket {
    pub data: [u8; 4],
}

impl UsbMidiPacket {
    pub const fn empty() -> Self {
        Self { data: [0; 4] }
    }
}

#[derive(Copy, Clone)]
pub struct SysexMessage {
    pub port: MidiPort,
    pub len: usize,
    pub data: [u8; SYSEX_MAX_LEN],
}

impl SysexMessage {
    pub const fn empty() -> Self {
        Self {
            port: MidiPort::Daw,
            len: 0,
            data: [0; SYSEX_MAX_LEN],
        }
    }
}

// Both F103 RGB descriptors expose exactly two embedded jacks (DAW and
// MIDI). Do not allocate a third SysEx buffer for an unadvertised cable.
const OTHER_PORTS: usize = if cfg!(any(feature = "launchpad-pro", feature = "launchpad-mk2")) {
    1
} else {
    2
};

pub struct SysexReceiver {
    // Only the standalone MIDI port receives Components templates.
    midi: [u8; SYSEX_MAX_LEN],
    other: [[u8; STANDARD_SYSEX]; OTHER_PORTS],
    len: [usize; 3],
}

impl SysexReceiver {
    pub const fn new() -> Self {
        Self {
            midi: [0; SYSEX_MAX_LEN],
            other: [[0; STANDARD_SYSEX]; OTHER_PORTS],
            len: [0; 3],
        }
    }

    pub fn reset(&mut self) {
        self.len = [0; 3];
    }

    #[cfg(feature = "components")]
    pub fn pending_bytes(&self) -> usize {
        self.len.iter().sum()
    }

    fn receive(&mut self, port: MidiPort, bytes: &[u8]) -> Option<&[u8]> {
        let cable = port as usize;
        let buf: &mut [u8] = match port {
            MidiPort::Midi => &mut self.midi,
            MidiPort::Daw => &mut self.other[0],
            MidiPort::Din => self.other.get_mut(1)?,
        };
        let mut len = self.len[cable];
        // Most events in a long frame are three data bytes. Keep status
        // bytes, restarts and overflow on the byte-wise path below.
        #[cfg(feature = "pma-raw-rx")]
        if let [a, b, c] = bytes
            && (a | b | c) < 0x80
            && len != 0
            && len <= buf.len() - 3
        {
            buf[len..len + 3].copy_from_slice(bytes);
            self.len[cable] = len + 3;
            return None;
        }
        for &byte in bytes {
            match byte {
                0xf8..=0xff => continue,
                0xf0 => len = 0,
                0x80..=0xf6 => {
                    len = 0;
                    continue;
                }
                _ if len == 0 => continue,
                _ => {}
            }
            if len == buf.len() {
                len = 0;
                continue;
            }
            buf[len] = byte;
            len += 1;
            if byte == 0xf7 {
                self.len[cable] = 0;
                return Some(&buf[..len]);
            }
        }
        self.len[cable] = len;
        None
    }
}

pub fn parse_usb_midi_packet(
    packet: &[u8],
    sysex_rx: &mut SysexReceiver,
    push_midi: &mut impl FnMut(MidiEvent) -> bool,
    push_sysex: &mut impl FnMut(MidiPort, &[u8]) -> bool,
) {
    if packet.len() < 4 {
        return;
    }

    let cin = packet[0] & 0x0f;
    let cable = packet[0] >> 4;
    let port = match cable {
        0 => MidiPort::Daw,
        1 => MidiPort::Midi,
        2 => MidiPort::Din,
        _ => return,
    };

    match cin {
        0x4..=0x7 => {
            let count = match cin {
                0x5 => 1,
                0x6 => 2,
                _ => 3,
            };
            if let Some(msg) = sysex_rx.receive(port, &packet[1..1 + count]) {
                let _ = push_sysex(port, msg);
            }
        }
        0x8 | 0x9 | 0xA | 0xB | 0xC | 0xD | 0xE => {
            let event = MidiEvent {
                port,
                status: packet[1],
                data1: packet[2],
                data2: packet[3],
            };
            let _ = push_midi(event);
        }
        0xF => {
            if packet[1] != 0 {
                let event = MidiEvent {
                    port,
                    status: packet[1],
                    data1: 0,
                    data2: 0,
                };
                let _ = push_midi(event);
            }
        }
        _ => {}
    }
}

// Specialize for the single-event and SysEx buffers at the two call sites.
#[inline(always)]
pub fn encode_usb_midi_packets(
    port: u8,
    data: &[u8],
    out: &mut [UsbMidiPacket],
) -> Result<usize, ()> {
    if data.is_empty() {
        return Err(());
    }

    let cable = (port & 0x0f) << 4;

    if data[0] == 0xf0 {
        if data.len() > out.len() * 3 {
            return Err(());
        }
        return Ok(sysex_batch(cable, data, out));
    }

    let Some((cin, message_len)) = short_message_format(data[0]) else {
        return Err(());
    };

    if data.len() < message_len || out.is_empty() {
        return Err(());
    }

    out[0] = UsbMidiPacket {
        data: [
            cable | cin,
            data[0],
            if message_len > 1 { data[1] } else { 0 },
            if message_len > 2 { data[2] } else { 0 },
        ],
    };
    Ok(1)
}

// The final CIN depends on the whole remaining frame, even when a batch
// ends exactly on a three-byte boundary.
#[inline(never)]
pub(super) fn sysex_batch(cable: u8, mut data: &[u8], out: &mut [UsbMidiPacket]) -> usize {
    let count = out.len().min(data.len().div_ceil(3));
    for packet in &mut out[..count] {
        let n = data.len().min(3);
        let cin = if data.len() > 3 { 4 } else { 4 + n as u8 };
        packet.data = [
            cable | cin,
            data[0],
            if n > 1 { data[1] } else { 0 },
            if n > 2 { data[2] } else { 0 },
        ];
        data = &data[n..];
    }
    count
}

fn short_message_format(status: u8) -> Option<(u8, usize)> {
    match status {
        0x80..=0xef => {
            let cin = status >> 4;
            Some((cin, if matches!(cin, 0xc | 0xd) { 2 } else { 3 }))
        }
        0xf1 | 0xf3 => Some((0x2, 2)),
        0xf2 => Some((0x3, 3)),
        0xf6 => Some((0x5, 1)),
        0xf8..=0xff => Some((0xf, 1)),
        _ => None,
    }
}
