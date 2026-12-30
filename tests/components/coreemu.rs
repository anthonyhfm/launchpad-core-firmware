// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

mod onboarding;
use coreemu_runtime::machine::{M0Protocol, Machine, Model};

struct Device {
    m: Machine,
    id: u8,
    low_sp: u32,
}

include!("fixtures.rs");

// CoreEMU's virtual host polls only the MIDI IN endpoint. Poll EP2 on a
// snapshot to inspect a pending report without touching the live MIDI port.
fn keyboard_report(m: &Machine) -> Vec<u8> {
    let mut usb = m.usb().clone();
    usb.midi.clear();
    let ep = usb.ports.endpoints[1].as_mut().unwrap();
    ep.number = 2;
    ep.max_packet = 8;
    for offset in [0, 50, 100] {
        usb.advance(m.time_us() + offset).unwrap();
    }
    usb.midi.into_iter().flat_map(|(_, data)| data).collect()
}

impl Device {
    fn boot(id: u8, flash: Option<&[u8]>) -> Self {
        let (model, device) = match id {
            12 => (Model::X, "lpx"),
            13 => (Model::MiniMk3, "mini"),
            14 => (Model::ProMk3, "lppmk3"),
            _ => unreachable!(),
        };
        let mut m = Machine::load_for(
            model,
            &std::fs::read(format!("build/{device}/fw.bin")).unwrap(),
        )
        .unwrap();
        if id == 14 {
            m.set_m0_protocol(M0Protocol::Roadrunner).unwrap();
        }
        if let Some(data) = flash {
            m.storage().load(data).unwrap();
        } else if model == Model::ProMk3 {
            onboarding::install(&mut m);
        }
        m.run_until_us(14_000_000).unwrap();
        assert!(m.configured());
        m.drain();
        Self {
            m,
            id,
            low_sp: u32::MAX,
        }
    }
    fn wait(&mut self, ms: u64) {
        let end = self.m.time_us() + ms * 1000;
        while self.m.time_us() < end {
            self.m
                .run_until_us((self.m.time_us() + 25).min(end))
                .unwrap();
            self.low_sp = self.low_sp.min(self.m.cpu.r[13]);
        }
    }
    fn packets(cable: u8, data: &[u8]) -> Vec<[u8; 4]> {
        let mut packets = vec![];
        for chunk in data.chunks(3) {
            let mut packet = [0; 4];
            packet[0] = 16 * cable + 4;
            if chunk.last() == Some(&247) {
                packet[0] += chunk.len() as u8;
            }
            packet[1..1 + chunk.len()].copy_from_slice(chunk);
            packets.push(packet);
        }
        packets
    }
    fn sysex(&mut self, cable: u8, data: &[u8]) -> Vec<u8> {
        let packets = Self::packets(cable, data);
        assert_eq!(self.m.send(&packets), packets.len());
        self.wait(350);
        self.response(cable)
    }
    fn response(&mut self, cable: u8) -> Vec<u8> {
        let mut response = vec![];
        for p in self.m.drain() {
            let cin = p[0] & 15;
            if (4..=7).contains(&cin) {
                assert_eq!(p[0] >> 4, cable);
                let n = if cin == 4 { 3 } else { cin as usize - 4 };
                response.extend_from_slice(&p[1..=n]);
            }
        }
        response
    }
    // Queue all eight writes without pacing them on ACKs or flash latency.
    // Refill the virtual host as it drains its 1024-event buffer.
    fn upload_bank(&mut self) {
        let mut packets = vec![];
        let mut expected = vec![];
        for slot in 4..12 {
            packets.extend(Self::packets(1, &template(self.id, slot)));
            if self.id != 14 {
                expected.extend([240, 0, 32, 41, 2, self.id, 32, 0, 21, 64, slot, 247]);
            }
        }
        let mut sent = 0;
        let deadline = self.m.time_us() + 2_500_000;
        while sent < packets.len() || self.m.usb().pending_midi_out() {
            assert!(
                self.m.time_us() < deadline,
                "USB OUT stalled at event {sent}"
            );
            sent += self.m.send(&packets[sent..]);
            self.m.run_until_us(self.m.time_us() + 25).unwrap();
            self.low_sp = self.low_sp.min(self.m.cpu.r[13]);
        }
        self.wait(500);
        assert_eq!(self.response(1), expected);
        for slot in 4..12 {
            self.check(slot, &template(self.id, slot));
        }
    }
    fn write(&mut self, msg: &[u8], slot: u8) {
        let response = self.sysex(1, msg);
        if self.id == 14 {
            assert!(response.is_empty())
        } else {
            assert_eq!(
                response,
                [240, 0, 32, 41, 2, self.id, 32, 0, 21, 64, slot, 247]
            );
        }
    }
    fn read_request(&self, slot: u8) -> Vec<u8> {
        if self.id == 14 {
            vec![240, 0, 32, 41, 2, 14, 5, slot, 247]
        } else {
            vec![240, 0, 32, 41, 2, self.id, 32, 0, 64, 64, slot, 247]
        }
    }
    fn read(&mut self, slot: u8) -> Vec<u8> {
        self.sysex(1, &self.read_request(slot))
    }
    fn feedback_during_stalled_readback(&mut self) {
        let expected = self.read(4).repeat(8);
        let idle = self.led(82)[0];
        let reads = Self::packets(1, &self.read_request(4)).repeat(8);
        assert_eq!(self.m.send(&reads), reads.len());
        // Stop polling IN until the next 16-event packet cannot fit.
        let deadline = self.m.time_us() + 100_000;
        while self.m.usb().midi.len() <= 1024 - 16 {
            assert!(self.m.time_us() < deadline, "host IN queue did not fill");
            self.m.run_until_us(self.m.time_us() + 100).unwrap();
        }
        // Fill twice the firmware RX capacity. Only the very last CC
        // lights pad 82. Resume IN before the 40 ms dump timeout.
        let mut events = vec![[0x1b, 176, 66, 100]; 2048];
        *events.last_mut().unwrap() = [0x1b, 177, 7, 100];
        let mut sent = 0;
        let mut replies = Vec::new();
        for ms in 0..150 {
            sent += self.m.send(&events[sent..]);
            self.wait(1);
            if ms >= 31 {
                replies.extend(self.response(1));
            }
        }
        assert_eq!(sent, events.len());
        assert!(!self.m.usb().pending_midi_out());
        assert_eq!(replies, expected);
        self.check_feedback(82, idle, true);
    }
    fn check(&mut self, slot: u8, msg: &[u8]) {
        let mut expected = msg.to_vec();
        let reply = self.read(slot);
        if self.id == 14 {
            expected[8] = slot;
        } else {
            expected[8] = 16;
            expected[10] = slot;
        }
        assert_eq!(reply.len(), expected.len(), "id {} slot {slot}", self.id);
        assert_eq!(reply, expected);
    }
    fn press(&mut self, p: usize, down: bool) -> Vec<[u8; 3]> {
        self.m.button(p, if down { 1. } else { 0. });
        self.wait(160);
        self.m
            .drain()
            .into_iter()
            .filter(|p| matches!(p[0] & 15, 8..=12))
            .map(|[h, s, n, v]| {
                assert_eq!(h >> 4, 1);
                [s, n, v]
            })
            .collect()
    }
    fn tap(&mut self, p: usize) -> Vec<[u8; 3]> {
        let mut events = self.press(p, true);
        events.extend(self.press(p, false));
        events
    }
    fn led(&self, p: usize) -> [u8; 3] {
        self.m.leds()[p * 3..p * 3 + 3].try_into().unwrap()
    }
    // CoreEMU integrates PWM exposure and rounds each channel down.
    // The red and green fixture colours can differ by one between scans.
    fn check_feedback(&self, pad: usize, red: u8, active: bool) {
        let [r, g, b] = self.led(pad);
        assert!(red > 1);
        assert_eq!(b, 0);
        let (lit, dark) = if active { (g, r) } else { (r, g) };
        assert_eq!(dark, 0);
        assert!(lit.abs_diff(red) <= 1, "pad {pad} lit {lit} vs idle {red}");
    }
    // While replacing an inactive slot, a 65 ms tap must reach the old
    // mapping. Switching to the new slot mid-write must wait for commit.
    fn play_during_upload(&mut self) {
        let off = if self.id == 14 { 128 } else { 144 };
        let mut msg = template(self.id, 5);
        msg[if self.id == 14 { 19 } else { 26 }] = 60;
        let packets = Self::packets(1, &msg);
        assert_eq!(self.m.send(&packets), packets.len());
        self.wait(10);
        self.m.button(81, 1.);
        self.wait(65);
        self.m.button(81, 0.);
        self.wait(70);
        let notes: Vec<_> = self
            .m
            .drain()
            .into_iter()
            .filter(|p| matches!(p[0], 0x18 | 0x19))
            .map(|p| [p[1], p[2], p[3]])
            .collect();
        assert_eq!(notes, [[144, 40, 127], [off, 40, 0]]);
        self.check(5, &msg);
        assert_eq!(self.press(81, true), [[144, 40, 127]]);
        let packets = Self::packets(1, &template(self.id, 5));
        assert_eq!(self.m.send(&packets), packets.len());
        self.wait(10);
        assert_eq!(self.slot(1), [[off, 40, 0]]);
        assert!(self.press(81, false).is_empty());
        assert_eq!(self.tap(81), [[144, 41, 127], [off, 41, 0]]);
        self.slot(0);
    }

    // Send an inactive-slot write and play a fader in the middle of
    // the erase. Echo each CC back four milliseconds after reception.
    fn fader_during_upload(&mut self) {
        let mut msg = template(self.id, 9);
        msg[if self.id == 14 { 19 } else { 26 }] = 59;
        let packets = Self::packets(1, &msg);
        assert_eq!(self.m.send(&packets), packets.len());
        self.wait(10);
        self.m.button(81, 1.);
        let mut echoes = std::collections::VecDeque::new();
        let mut changes = vec![];
        for ms in 0..65 {
            while let Some(&(time, packet)) = echoes.front() {
                if time > ms {
                    break;
                }
                assert_eq!(self.m.send(&[packet]), 1);
                echoes.pop_front();
            }
            self.wait(1);
            for packet in self.m.drain() {
                if packet[..3] == [0x1b, 179, 16] {
                    echoes.push_back((ms + 5, packet));
                    changes.push((ms, packet[3]));
                }
            }
        }
        assert_eq!(changes.len(), 10, "{changes:?}");
        assert_eq!(changes[9].1, 127);
        assert!(changes[9].0 - changes[0].0 >= 12, "{changes:?}");
        assert!(changes.windows(2).all(|pair| pair[0].1 < pair[1].1));
        self.press(81, false);
        self.check(9, &msg);
    }

    fn daw(&mut self, payload: &[u8]) -> Vec<u8> {
        let header = [240, 0, 32, 41, 2, self.id];
        let message = [&header[..], payload, &[247]].concat();
        let reply = self.sysex(0, &message);
        if reply.is_empty() {
            return reply;
        }
        assert!(reply.starts_with(&header));
        assert_eq!(reply.last(), Some(&247));
        reply[6..reply.len() - 1].to_vec()
    }
    fn check_live(&mut self) {
        let session = if self.id == 14 { 93 } else { 95 };
        let off = if self.id == 14 { 128 } else { 144 };
        self.write(&template(self.id, 11), 11);
        self.slot(7);
        let layout: &[u8] = match self.id {
            12 => &[0, 11],
            13 => &[0, 6],
            _ => &[0, 3, 7, 0],
        };
        assert_eq!(self.daw(&[0]), layout);
        assert!(self.daw(&[16, 1]).is_empty());
        assert_eq!(self.press(81, true), [[144, 47, 127]]);
        // The DAW can light Session in the background without clearing
        // the active pad, its release state or the Custom selectors.
        assert!(self.daw(&[3, 0, 81, 5]).is_empty());
        self.check_slot(7);
        let [r, g, _] = self.led(81);
        assert!(g > r);
        assert_eq!(self.page(session), [[off, 47, 0]]);
        let [r, g, _] = self.led(81);
        assert!(r > g);
        assert!(self.press(81, false).is_empty());
        self.page(self.custom_button());
        self.check_slot(7);
        self.slot(0);
        self.page(session);
        self.daw(layout);
        let selected = if self.id == 13 { 0 } else { 7 };
        self.check_slot(selected);
        let note = 40 + selected;
        assert_eq!(self.tap(81), [[144, note, 127], [off, note, 0]]);
    }
    fn custom_button(&self) -> usize {
        match self.id {
            12 => 97,
            13 => 98,
            14 => 96,
            _ => unreachable!(),
        }
    }
    fn page(&mut self, button: usize) -> Vec<[u8; 3]> {
        let mut midi = Vec::new();
        for down in [true, false] {
            self.m.button(button, if down { 1. } else { 0. });
            self.wait(160);
            let packets = self.m.drain();
            assert!(
                packets.contains(&[11, 176, button as u8, if down { 127 } else { 0 }]),
                "{packets:?}"
            );
            for [h, s, n, v] in packets {
                if matches!(h, 0x18..=0x1c) {
                    midi.push([s, n, v]);
                }
            }
        }
        midi
    }
    fn check_slot(&self, slot: u8) {
        let [r, g, _] = self.led(self.custom_button());
        assert!(g > r, "Custom page LED {r} {g}");
        for i in 0..8 {
            let button = slot_button(self.id, i) as usize;
            let [r, g, b] = self.led(button);
            assert!(
                g > 0 && (g > r + 1) == (i == slot),
                "slot {slot} button {button} RGB {r} {g} {b}"
            );
        }
    }
    fn slot(&mut self, slot: u8) -> Vec<[u8; 3]> {
        let events = self.tap(slot_button(self.id, slot) as usize);
        self.check_slot(slot);
        events
    }
    fn enter(&mut self) {
        let setup = if self.id == 14 { 100 } else { 95 };
        self.press(setup, true);
        if setup == 95 {
            self.wait(2000);
        }
        self.press(setup, false);
        // Components templates never add apps to Setup. On Mini MK3
        // the seven built-in modes already reach the third row.
        if self.id == 13 {
            let [r, g, b] = self.led(31);
            assert!(r == 0 && g > 0 && b > g, "Sequencer at 31");
            assert_eq!(self.led(32), [0; 3]);
        } else {
            assert_eq!(self.led(31), [0; 3]);
        }
        assert_ne!(self.led(12), [0; 3]);
        self.tap(12);
        self.tap(setup);
        assert!(self.page(self.custom_button()).is_empty());
        self.check_slot(0);
    }
}

fn main() {
    for id in 12..=14 {
        println!("Testing product {id}");
        let mut d = Device::boot(id, None);
        let empty = d.read(11);
        assert_eq!(empty.len(), if id == 14 { 16 } else { 176 });
        assert_eq!(empty.last(), Some(&247));
        d.upload_bank();
        let old = d.m.storage().generation;
        d.write(&template(id, 4), 4);
        let mut bad = template(id, 4);
        bad.remove(bad.len() - 2);
        assert!(d.sysex(1, &bad).is_empty());
        assert!(d.sysex(1, &template(id, 12)).is_empty());
        assert!(d.sysex(1, &template(id, 3)).is_empty());
        assert!(d.sysex(0, &template(id, 4)).is_empty());
        assert!(
            d.sysex(1, &template(if id == 12 { 13 } else { 12 }, 4))
                .is_empty()
        );
        assert_eq!(d.m.storage().generation, old);
        let low = d.low_sp;
        let mut d = Device::boot(id, Some(d.m.storage().bytes()));
        d.enter();
        let off = if id == 14 { 0x80 } else { 0x90 };
        for slot in 4..12 {
            d.check(slot, &template(id, slot));
            d.slot(slot - 4);
            assert_eq!(d.tap(81), [[144, slot + 36, 127], [off, slot + 36, 0]]);
        }
        if id == 14 {
            assert!(d.tap(79).is_empty());
            d.check_slot(7);
        }
        let other_page = match id {
            12 => 96,
            13 => 97,
            _ => 94,
        };
        assert_eq!(d.press(81, true), [[144, 47, 127]]);
        assert_eq!(d.page(other_page), [[off, 47, 0]]);
        assert!(d.press(81, false).is_empty());
        assert!(d.page(d.custom_button()).is_empty());
        d.check_slot(7);
        assert_eq!(d.tap(81), [[144, 47, 127], [off, 47, 0]]);
        let idle = d.led(82)[0];
        assert_eq!(d.m.send(&[[0x1b, 177, 7, 100]]), 1);
        d.wait(100);
        d.check_feedback(82, idle, true);
        assert_eq!(d.tap(82), [[177, 7, 10]]);
        assert_eq!(d.tap(82), [[177, 7, 100]]);
        assert_eq!(d.m.send(&[[0x1b, 177, 7, 10]]), 1);
        d.wait(100);
        d.check_feedback(82, idle, false);
        assert_eq!(d.tap(82), [[177, 7, 100]]);
        assert_eq!(d.tap(82), [[177, 7, 10]]);
        assert_eq!(d.tap(83), [[194, 44, 0]]);
        assert_eq!(d.tap(84), [[179, 9, 77]]);
        assert_eq!(d.press(81, true), [[144, 47, 127]]);
        assert_eq!(d.slot(0), [[off, 47, 0]]);
        assert!(d.press(81, false).is_empty());
        if id != 14 {
            assert_eq!(d.tap(85), [[150, 40, 80], [150, 40, 0]]);
            d.tap(91);
            assert_eq!(d.tap(81), [[144, 52, 127], [144, 52, 0]]);
            // Only the transposed note should drive feedback. CCs keep
            // their original address even while the octave is shifted.
            let idle = d.led(81)[0];
            assert_eq!(d.m.send(&[[0x19, 144, 40, 127], [0x1b, 177, 7, 100]]), 2);
            d.wait(100);
            d.check_feedback(81, idle, false);
            d.check_feedback(82, idle, true);
            assert_eq!(d.m.send(&[[0x19, 144, 52, 127]]), 1);
            d.wait(100);
            d.check_feedback(81, idle, true);
            assert_eq!(d.m.send(&[[0x18, 128, 52, 0]]), 1);
            d.wait(100);
            d.check_feedback(81, idle, false);
        }
        // An unaddressed export goes to the currently selected slot, including slot 8.
        d.slot(7);
        let mut live = template(id, 6);
        live[if id == 14 { 8 } else { 10 }] = 127;
        d.write(&live, 11);
        d.check_slot(7);
        d.check(11, &live);
        assert_eq!(d.tap(81), [[144, 42, 127], [off, 42, 0]]);
        let fader = fader(id);
        d.write(&fader, 11);
        assert_eq!(d.tap(81).last(), Some(&[179, 16, 127]));
        assert_ne!(d.led(81), [0; 3]);
        assert_eq!(d.m.send(&[[0x1b, 179, 16, 0]]), 1);
        d.wait(100);
        assert_eq!(d.led(81), [0; 3]);
        d.fader_during_upload();
        d.check(10, &template(id, 10));
        d.slot(0);
        for file in std::env::args().skip(1) {
            let mut msg = std::fs::read(&file).unwrap();
            if (id == 14) != (msg[5] == 14) {
                continue;
            }
            // Run X fixtures through the identical Mini codec as well.
            msg[5] = id;
            let address = if id == 14 { 8 } else { 10 };
            msg[address] = 127;
            d.write(&msg, 4);
            d.check(4, &msg);
            d.check(5, &template(id, 5));
            if file.ends_with("Bongo Mode.syx") {
                assert_eq!(d.press(81, true), [[144, 50, 127]]);
                assert_eq!(d.press(82, true), [[144, 50, 0], [144, 50, 127]]);
                assert!(d.press(81, false).is_empty());
                assert_eq!(d.press(82, false), [[144, 50, 0]]);
            }
            if file.ends_with("Bass Performer.syx") {
                assert_eq!(d.tap(18), [[176, 42, 127]]);
                assert_eq!(d.tap(68).last(), Some(&[176, 7, 127]));
            }
            if file.ends_with("Beats Glitcher.syx") {
                assert_eq!(d.tap(85), [[176, 10, 30], [176, 10, 0]]);
                assert_eq!(d.tap(81).last(), Some(&[176, 7, 127]));
            }
            println!("Passed {file}");
        }
        // A Lighting template uses the assigned note (40), not pad XY (81).
        let mut lights = template(id, 4);
        if id == 14 {
            lights[14] = 1;
        } else {
            let option = lights.len() - 2;
            lights[option] |= 1;
        }
        d.write(&lights, 4);
        for (base, number, pad) in [(0x90, 40, 81), (0xb0, 7, 82)] {
            let off = if base == 0x90 { 0x80 } else { base };
            for (status, colour) in [(base, 5), (base + 1, 21), (base + 2, 21), (off, 0)] {
                assert_eq!(
                    d.m.send(&[[0x10 | (status >> 4), status, number, colour]]),
                    1
                );
                let samples: Vec<_> = (0..12)
                    .map(|_| {
                        d.wait(60);
                        d.led(pad)
                    })
                    .collect();
                let red = samples.iter().any(|rgb| rgb[0] > rgb[1]);
                let green = samples.iter().any(|rgb| rgb[1] > rgb[0]);
                match (status & 15, colour) {
                    (_, 0) => assert_eq!(samples.last(), Some(&[0; 3])),
                    (0, _) => assert!(red && !green),
                    (1, _) => assert!(red && green),
                    _ => assert!(!red && green && samples.iter().any(|rgb| *rgb != samples[0])),
                }
            }
        }
        if id != 14 {
            assert_eq!(d.m.usb().config[4], 3);
            let keys = shortcuts(id);
            d.write(&keys, 4);
            d.check(4, &keys);
            assert!(keyboard_report(&d.m).is_empty());
            let mut invalid = keys.clone();
            invalid[24] = 2; // The high part of a usage must be 0 or 1.
            assert!(d.sysex(1, &invalid).is_empty());
            d.check(4, &keys);
            let idle = d.led(81)[0];
            assert!(d.press(81, true).is_empty());
            d.check_feedback(81, idle, true);
            assert_eq!(keyboard_report(&d.m), [3, 0, 6, 0, 0, 0, 0, 0]);
            assert!(d.press(81, false).is_empty());
            d.check_feedback(81, idle, false);
            // MIDI and SysEx must keep working while the HID endpoint is busy.
            assert_eq!(d.tap(83), [[194, 44, 0]]);
            d.check(4, &keys);
            d.m.usb_reset();
            d.wait(1000);
            assert!(d.m.configured());
            assert!(keyboard_report(&d.m).is_empty());
            assert!(d.press(82, true).is_empty());
            assert_eq!(keyboard_report(&d.m), [8, 0, 7, 0, 0, 0, 0, 0]);
            d.slot(1);
            assert!(d.press(82, false).is_empty());
            assert_eq!(keyboard_report(&d.m), [0; 8]);
            // The snapshot above leaves the release queued on the real EP2.
            d.m.usb_reset();
            d.wait(1000);
            d.slot(0);
            d.press(81, true);
            assert_eq!(keyboard_report(&d.m), [3, 0, 6, 0, 0, 0, 0, 0]);
            d.page(other_page);
            assert_eq!(keyboard_report(&d.m), [0; 8]);
            d.press(81, false);
            d.page(d.custom_button());
            // A released tap can still have its press waiting in EP2.
            d.m.usb_reset();
            d.wait(1000);
            d.slot(0);
            d.tap(81);
            assert_eq!(keyboard_report(&d.m), [3, 0, 6, 0, 0, 0, 0, 0]);
            d.write(&template(id, 4), 4);
            assert_eq!(keyboard_report(&d.m), [0; 8]);
        } else {
            assert_eq!(d.m.usb().config[4], 2);
        }
        d.write(&template(id, 4), 4);
        d.play_during_upload();
        d.check_live();
        d.feedback_during_stalled_readback();
        let sp = low.min(d.low_sp);
        let top = if id == 14 { 0x20050000 } else { 0x20010000 };
        println!(
            "Product {id} passed, lowest sampled SP {sp:#x}, {} stack bytes",
            top - sp
        );
    }
}
