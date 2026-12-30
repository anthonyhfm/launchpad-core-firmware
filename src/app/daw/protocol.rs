// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::profile;
use crate::sys::midi::MidiPort;
use crate::utils::device::Model;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Performance,
    Enable(bool),
    #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
    PrintEnabled(bool),
    Query(u8),
    Layout(u8, u8, bool),
    Live(bool),
    LegacyChallenge([u8; 4]),
    LegacyQuit,
    ProLiveMode(bool),
    LegacyLiveLayout(u8),
    Faders(u8, bool, &'a [u8]),
    LegacyFaders(&'a [u8]),
    Clear(bool, bool),
    SessionColours(u8, u8),
    Stop(u8),
    Lights(&'a [u8]),
    #[cfg(feature = "launchpad-mk2")]
    Scroll(&'a [u8]),
    LegacyLights(u8, &'a [u8]),
}

pub fn decode(model: Model, data: &[u8]) -> Option<Command<'_>> {
    decode_for_port(model, data, MidiPort::Midi, false)
}

pub(super) fn decode_for_port(
    model: Model,
    data: &[u8],
    port: MidiPort,
    legacy_live: bool,
) -> Option<Command<'_>> {
    if data.len() < 8
        || data[..5] != [0xf0, 0, 0x20, 0x29, 2]
        || Some(data[5]) != model.product()
        || data.last() != Some(&0xf7)
        || data[6..data.len() - 1].iter().any(|b| *b > 127)
    {
        return None;
    }
    let cmd = data[6];
    let p = &data[7..data.len() - 1];
    if profile::modern(model) {
        match (cmd, p) {
            (0x00, [0x14, 0, 0]) if model == Model::ProMk3 => Some(Command::Performance),
            (0x00, [0x7e]) if matches!(model, Model::X | Model::MiniMk3) => {
                Some(Command::Performance)
            }
            #[cfg(all(corefs, feature = "launchpad-pro-mk3"))]
            (0x18, [v]) if model == Model::ProMk3 && port == MidiPort::Daw && *v <= 1 => {
                Some(Command::PrintEnabled(*v != 0))
            }
            (0x10, [v]) if *v <= 1 => Some(Command::Enable(*v != 0)),
            (0x00, []) => Some(Command::Query(cmd)),
            (0x01 | 0x10 | 0x14 | 0x0e, []) if model != Model::ProMk3 => Some(Command::Query(cmd)),
            (0x0e, [v]) if *v <= 1 => Some(Command::Live(*v == 0)),
            (0x00, [layout, page, layer])
                if model == Model::ProMk3
                    && valid_layout(model, *layout, *page)
                    && (*layer == 0 || (6..=16).contains(layout)) =>
            {
                // Only bit 0 selects the Mute layer. Settings ignores it.
                Some(Command::Layout(*layout, *page, *layer & 1 != 0))
            }
            #[cfg(all(feature = "launchpad-pro-mk3", feature = "components"))]
            (0x00, [19, 0, _]) => Some(Command::Layout(19, 0, false)),
            (0x00, [6..=16 | 19, _, _]) if model == Model::ProMk3 => {
                // Out-of-range sequencer pages leave the layout unchanged.
                Some(Command::Query(0))
            }
            (0x00, [layout]) if model != Model::ProMk3 && valid_layout(model, *layout, 0) => {
                Some(Command::Layout(*layout, 0, false))
            }
            (0x01, [bank, orientation, entries @ ..])
                if (*bank as usize) < profile::banks(model)
                    && *orientation <= 1
                    && faders_valid(entries) =>
            {
                Some(Command::Faders(*bank, *orientation != 0, entries))
            }
            (0x12, [session, drum, cc])
                if model != Model::ProMk3
                    && *session <= 1
                    && *drum <= 1
                    && *cc <= 1
                    && (model != Model::MiniMk3 || *drum == 0) =>
            {
                Some(Command::Clear(*session != 0, *cc != 0))
            }
            (0x14, [active, inactive]) if model != Model::ProMk3 => {
                Some(Command::SessionColours(*active, *inactive))
            }
            (0x19, [bank]) if model == Model::ProMk3 && *bank < 4 => Some(Command::Stop(*bank)),
            (0x03, entries)
                if lights_valid(entries, if model == Model::ProMk3 { 108 } else { 81 }) =>
            {
                Some(Command::Lights(entries))
            }
            _ => None,
        }
    } else {
        let daw_port = port == MidiPort::Daw;
        match (model, cmd, p) {
            // Ableton Live's Launchpad_MK2 and Launchpad_Pro Remote Scripts.
            (Model::Mk2 | Model::Pro, 0x40, &[a, b, c, d]) if daw_port => {
                Some(Command::LegacyChallenge([a, b, c, d]))
            }
            (Model::Mk2 | Model::Pro, 0x40, []) if daw_port => Some(Command::LegacyQuit),
            // Launchpad Pro Programmer's Reference Guide v1.01, pp. 26–27.
            (Model::Pro, 0x21, [mode @ (0 | 1)]) if daw_port => {
                Some(Command::ProLiveMode(*mode == 0))
            }
            (Model::Mk2, 0x22, [layout @ 0..=7]) if daw_port || *layout < 6 => {
                Some(Command::LegacyLiveLayout(*layout))
            }
            (Model::Pro, 0x22, [layout @ 0..=0x0d]) if daw_port && legacy_live => {
                Some(Command::LegacyLiveLayout(*layout))
            }
            (Model::Pro, 0x22, [3]) => Some(Command::Performance),
            (Model::Pro, 0x22, [0]) => Some(Command::Layout(0, 0, false)),
            (Model::Pro, 0x2c, [layout @ (2 | 3)]) => Some(Command::Layout(*layout, 0, false)),
            #[cfg(feature = "launchpad-mk2")]
            (Model::Mk2, 0x14, [] | [_, 0..=1, _, ..]) if p.len() <= 252 => {
                Some(Command::Scroll(p))
            }
            // MK2 v1.03 pp. 11–16. FW 171 consumes (mode, address, colour)
            // triples for effects, and (axis, colour) pairs for rows/columns.
            (Model::Mk2, 0x0a | 0x0b | 0x0c | 0x0d | 0x23 | 0x28, _) => {
                let (size, limit) = match cmd {
                    0x0a => (2, 80),
                    0x0b => (4, 80),
                    0x0c | 0x0d => (2, 9),
                    _ => (3, 80),
                };
                if p.is_empty() || p.len() > size * limit || p.len() % size != 0 {
                    return None;
                }
                for entry in p.chunks_exact(size) {
                    if matches!(cmd, 12 | 13) {
                        if entry[0] > 8 {
                            return None;
                        }
                        continue;
                    }
                    if size == 3 && entry[0] != 0 || size == 4 && entry[1..].iter().any(|&v| v > 63)
                    {
                        return None;
                    }
                    let addr = entry[(size == 3) as usize];
                    if !((11..=89).contains(&addr) && addr % 10 != 0 || (104..=111).contains(&addr))
                    {
                        return None;
                    }
                }
                Some(Command::LegacyLights(cmd, p))
            }
            (Model::Mk2 | Model::Pro, 0x2b, entries) if faders_valid(entries) => {
                Some(Command::LegacyFaders(entries))
            }
            (_, 0x0a, entries)
                if !entries.is_empty() && entries.len() <= 194 && entries.len() % 2 == 0 =>
            {
                Some(Command::LegacyLights(cmd, entries))
            }
            (Model::Pro, 0x23 | 0x28, entries)
                if !entries.is_empty() && entries.len() <= 194 && entries.len() % 2 == 0 =>
            {
                Some(Command::LegacyLights(cmd, entries))
            }
            (_, 0x0b, entries)
                if !entries.is_empty()
                    && entries.len() % 4 == 0
                    && entries
                        .chunks_exact(4)
                        .all(|e| e[1..].iter().all(|v| *v <= 63)) =>
            {
                Some(Command::LegacyLights(cmd, entries))
            }
            (_, 0x0c | 0x0d, [axis, entries @ ..])
                if *axis <= 9 && !entries.is_empty() && entries.len() <= 10 =>
            {
                Some(Command::LegacyLights(cmd, p))
            }
            (_, 0x0e, [_]) => Some(Command::LegacyLights(cmd, p)),
            (_, 0x0f, [grid, entries @ ..])
                if *grid <= 1
                    && !entries.is_empty()
                    && entries.len() % 3 == 0
                    && entries.len()
                        <= if *grid == 1 {
                            192
                        } else if model == Model::Mk2 {
                            243
                        } else {
                            300
                        }
                    && entries.iter().all(|v| *v <= 63) =>
            {
                Some(Command::LegacyLights(cmd, p))
            }
            _ => None,
        }
    }
}

// The two legacy Live scripts use Application.encrypt_challenge2. Its response
// is a 32-step polynomial calculation over a little-endian challenge word.
pub(super) fn legacy_challenge_reply(bytes: [u8; 4]) -> [u8; 2] {
    let mut challenge = u32::from_le_bytes(bytes);
    let mut polynomial = 0xe397u16;
    let mut response = 0u16;
    for _ in 0..32 {
        if challenge & 0x8000_0000 != 0 {
            response ^= polynomial;
        }
        let feedback = polynomial & 0x8000 != 0;
        polynomial <<= 1;
        challenge <<= 1;
        if feedback {
            polynomial ^= 0x1b;
            challenge ^= 0x36;
        }
    }
    (response & 0x7f7f).to_le_bytes()
}

fn faders_valid(entries: &[u8]) -> bool {
    if entries.is_empty() || entries.len() > 32 || entries.len() % 4 != 0 {
        return false;
    }
    let mut seen = 0u8;
    for e in entries.chunks_exact(4) {
        if e[0] > 7 || e[1] > 1 || seen & (1 << e[0]) != 0 {
            return false;
        }
        seen |= 1 << e[0];
    }
    true
}

fn lights_valid(mut p: &[u8], max: usize) -> bool {
    let mut count = 0;
    while !p.is_empty() {
        let len = match p[0] {
            0 | 2 => 3,
            1 => 4,
            3 => 5,
            _ => return false,
        };
        if p.len() < len {
            return false;
        }
        p = &p[len..];
        count += 1;
    }
    count > 0 && count <= max
}

fn valid_layout(model: Model, layout: u8, page: u8) -> bool {
    match model {
        Model::ProMk3 => match layout {
            0 | 2 | 4 | 5 | 6 | 0x11 => page == 0,
            1 | 7..=0x10 => page < 4, // Pro MK3 Programmer’s Reference, p. 7
            3 => page < 8,
            _ => false,
        },
        Model::X => matches!(layout, 0 | 1 | 4..=11 | 0x0d | 0x7f),
        Model::MiniMk3 => matches!(layout, 0 | 4..=6 | 0x0d | 0x7f),
        _ => false,
    }
}
