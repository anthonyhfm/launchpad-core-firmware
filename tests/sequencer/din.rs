// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

//! A virtual keyboard and a cable on each physical MIDI OUT. Observe the
//! USART shift registers independently of the USB MIDI endpoints.
mod onboarding;
use coreemu_runtime::machine::{Machine, Model};
mod m0;

struct Device {
    m: Machine,
    mk3: bool,
    stock: bool,
}

impl Device {
    fn new(model: Model, path: &str, stock: bool) -> Self {
        let mk3 = model == Model::ProMk3;
        let mut m = Machine::load_for(model, &std::fs::read(path).unwrap()).unwrap();
        if mk3 && !stock {
            onboarding::install(&mut m);
            m0::configure(&mut m);
        }
        let mut d = Self { m, mk3, stock };
        d.advance(14_000_000);
        if !stock {
            d.tap(100);
            d.tap(if mk3 { 12 } else { 31 });
            d.tap(100);
        }
        if mk3 {
            d.tap(97);
        }
        d.clear();
        d
    }
    fn advance(&mut self, us: u64) {
        self.m.run_until_us(self.m.time_us() + us).unwrap();
    }
    fn key(&mut self, n: usize, pressed: bool) {
        self.m.button(n, if pressed { 1.0 } else { 0.0 });
        self.advance(if self.mk3 { 55_000 } else { 140_000 });
    }
    fn tap(&mut self, n: usize) {
        self.key(n, true);
        self.key(n, false);
    }
    fn track(&mut self, t: usize) {
        self.tap(if self.mk3 { 101 + t * 2 } else { 5 + t });
    }
    fn clear(&mut self) {
        self.m.drain();
        self.m.midi_wire();
    }
    fn input(&mut self, bytes: &[u8], ms: u64) {
        for &b in bytes {
            self.m.midi_in(b);
            self.advance(330);
        }
        self.advance(ms * 1000);
    }
    fn read(&mut self, timing: bool) -> Vec<[u8; 3]> {
        // The reference exposes a separate USB bridge cable. Compare the
        // standalone MIDI stream, after channel routing and scale mapping.
        let cable = u8::from(!self.stock);
        let usb: Vec<_> = self
            .m
            .drain()
            .into_iter()
            .filter(|p| p[0] >> 4 == cable && matches!(p[1], 0x80..=0x9f))
            .map(|[_, s, n, v]| [s, n, v])
            .collect();
        for (port, events) in self.m.midi_wire().iter().enumerate() {
            if port == 1 && !self.mk3 {
                assert!(events.is_empty());
                continue;
            }
            if timing {
                assert!(events.iter().any(|e| e.1 == 0xf8), "missing MIDI clock");
                let i = events.iter().position(|e| e.1 == 0x90).expect("Note On");
                for pair in events[i..i + 3].windows(2) {
                    let dt = pair[1].0 - pair[0].0;
                    assert!(
                        (318..=322).contains(&dt),
                        "OUT {} byte time {dt} us",
                        port + 1
                    );
                }
            }
            let notes: Vec<u8> = events.iter().map(|e| e.1).filter(|b| *b < 0xf8).collect();
            assert_eq!(notes, usb.as_flattened(), "OUT {} vs USB", port + 1);
        }
        usb
    }

    fn usb(&mut self, s: u8, n: u8, v: u8) {
        let cable = u8::from(!self.stock);
        assert_eq!(self.m.send(&[[(cable << 4) | (s >> 4), s, n, v]]), 1);
        self.advance(20_000);
    }
    fn perform(&mut self) {
        self.key(11, true);
        self.tap(81);
        self.key(11, false);
        assert_eq!(self.read(true), [[0x90, 36, 127], [0x80, 36, 0]]);
        // The channel/key debounce is shared by the USB and physical ports.
        self.usb(0x90, 61, 83);
        self.input(&[0x90, 61, 94, 0xb0, 123, 0], 20);
        assert_eq!(self.read(false), [[0x90, 61, 83]]);
        self.input(&[0x80, 61, 0], 20);
        self.usb(0x80, 61, 0);
        assert_eq!(self.read(false), [[0x80, 61, 0]]);
        self.track(1);
        // Running status on a different channel. The second track
        // quantizes C# and E to D and Eb in C minor.
        self.input(&[0x95, 61, 83, 64, 92], 20);
        self.input(&[0x85, 61, 0, 64, 0], 20);
        assert_eq!(
            self.read(false),
            [[0x91, 62, 83], [0x91, 63, 92], [0x81, 62, 0], [0x81, 63, 0]]
        );
        self.tap(10);
        self.input(&[0xfa], 20);
        assert!(self.read(false).is_empty());
        self.input(&[0xf8], 20);
        assert_eq!(self.read(false), [[0x90, 36, 96]]);
        // Clock inserted in the middle of a note, while recording.
        self.input(&[0x94, 67, 0xf8, 96], 20);
        self.input(&[0xf8], 20);
        self.input(&[0x84, 67, 0], 20);
        for _ in 0..3 {
            self.input(&[0xf8], 20);
        }
        self.input(&[0xfc], 40);
        assert_eq!(
            self.read(false),
            [[0x91, 67, 96], [0x81, 67, 0], [0x80, 36, 0]]
        );
        self.input(&[0xfa, 0xf8], 50);
        self.input(&[0xfc], 50);
        assert_eq!(
            self.read(false),
            [[0x90, 36, 96], [0x91, 67, 96], [0x80, 36, 0], [0x81, 67, 0]]
        );
    }

    fn save_with_keyboard(&mut self) {
        self.key(11, true);
        self.tap(81);
        self.key(11, false);
        if !self.mk3 {
            // Stop starts the original Pro's single-project save.
            self.input(&[0xfa, 0xf8], 20);
            self.clear();
            self.input(&[0xfc], 2);
            self.input(&[0x95, 60, 107], 4);
            assert_eq!(self.read(false), [[0x80, 36, 0], [0x90, 60, 107]]);
            self.input(&[60, 0], 24);
            assert_eq!(self.read(false), [[0x80, 60, 0]]);
            return;
        }
        self.key(90, true);
        self.tap(98);
        self.key(90, false);
        self.m.button(98, 1.);
        self.advance(30_000);
        self.clear();
        self.input(&[0x95, 60, 107, 60, 0], 24);
        assert_eq!(self.read(false), [[0x90, 60, 107], [0x80, 60, 0]]);
        self.input(&[0xfa, 0xf8], 24);
        self.input(&[0xfc], 24);
        assert_eq!(self.read(false), [[0x90, 36, 96], [0x80, 36, 0]]);
        self.advance(500_000);
        self.key(98, false);
    }

    fn settings(&mut self, path: &str) {
        let setup = |d: &mut Self| {
            d.key(100, true);
            d.advance(520_000);
            d.tap(104);
        };
        let buttons = |d: &Self| {
            [31, 32, 37, 38].map(|n| {
                let at = n * 3;
                u32::from_be_bytes([0, d.m.leds()[at], d.m.leds()[at + 1], d.m.leds()[at + 2]])
            })
        };
        self.key(11, true);
        self.tap(81);
        self.key(11, false);
        setup(self);
        assert_eq!(buttons(self), [0x00ff5d, 0x00ff5d, 0xff3dff, 0x3d3d3d]);
        assert!(!self.m.midi_thru());
        self.tap(38);
        assert!(self.m.midi_thru());
        self.tap(37);
        assert!(!self.m.midi_thru());
        self.tap(38);
        self.tap(31);
        self.tap(32);
        let disabled = [0x3d0000, 0x3d0000, 0x3d3d3d, 0xff3dff];
        assert_eq!(buttons(self), disabled);
        self.key(100, false);
        self.advance(300_000);
        self.clear();
        // Both directions disabled. A DIN keyboard still plays. A local
        // sequence still sounds but emits neither clock nor transport.
        self.input(&[0xfa, 0xf8], 30);
        assert!(self.read(false).is_empty());
        self.input(&[0x94, 62, 67, 62, 0], 30);
        assert_eq!(self.read(false), [[0x90, 62, 67], [0x80, 62, 0]]);
        self.tap(20);
        self.advance(200_000);
        self.tap(20);
        let cable = u8::from(!self.stock);
        let usb: Vec<_> = self
            .m
            .drain()
            .into_iter()
            .filter(|p| p[0] >> 4 == cable)
            .map(|[_, s, n, v]| [s, n, v])
            .collect();
        assert_eq!(usb, [[0x90, 36, 96], [0x80, 36, 0]]);
        // The hardware mux selects the electrical input. The UART itself
        // keeps transmitting in both positions, including on firmware 483.
        for events in self.m.midi_wire() {
            let bytes: Vec<_> = events.iter().map(|e| e.1).collect();
            assert_eq!(bytes, usb.as_flattened());
        }
        setup(self);
        self.tap(31);
        self.key(100, false);
        self.advance(200_000);
        self.clear();
        self.input(&[0xfa, 0xf8], 30);
        self.input(&[0xfc], 30);
        assert_eq!(self.read(false), [[0x90, 36, 96], [0x80, 36, 0]]);
        self.advance(500_000);
        self.m
            .power_on(&std::fs::read(path).unwrap(), &[], false, None)
            .unwrap();
        if !self.stock {
            m0::configure(&mut self.m);
        }
        self.advance(14_000_000);
        setup(self);
        assert_eq!(buttons(self), [0x00ff5d, 0x3d0000, 0x3d3d3d, 0xff3dff]);
        assert!(self.m.midi_thru(), "Thru after reboot");
    }

    fn instrument(&mut self) {
        self.key(11, true);
        self.tap(81);
        self.key(11, false);
        self.tap(94);
        self.clear();
        self.input(&[0xfa, 0xf8], 30);
        self.tap(11);
        self.input(&[0xfc], 40);
        let usb: Vec<_> = self
            .m
            .drain()
            .into_iter()
            .filter(|p| p[0] >> 4 == u8::from(!self.stock) && (0x80..=0xef).contains(&p[1]))
            .collect();
        let notes: Vec<_> = usb
            .iter()
            .filter(|p| p[1] < 0xa0)
            .map(|p| [p[1], p[2], p[3]])
            .collect();
        assert_eq!(
            notes,
            [
                [0x90, 36, 96],
                [0x80, 36, 0],
                [0x90, 36, 127],
                [0x80, 36, 0]
            ]
        );
        let bytes: Vec<_> = usb
            .iter()
            .flat_map(|p| {
                let end = if matches!(p[1], 0xc0..=0xdf) { 3 } else { 4 };
                p[1..end].iter().copied()
            })
            .collect();
        for port in &self.m.midi_wire() {
            let wire: Vec<_> = port.iter().map(|e| e.1).filter(|b| *b < 0xf8).collect();
            assert_eq!(wire, bytes);
        }
    }

    fn dense(&mut self) {
        for t in 0..4 {
            self.track(t);
            let keys = if t == 0 {
                [11, 12, 13, 14, 21, 22, 23, 24]
            } else {
                [11, 12, 13, 14, 15, 16, 17, 18]
            };
            for k in keys {
                self.key(k, true);
            }
            self.tap(81);
            self.tap(82);
            for k in keys {
                self.key(k, false);
            }
        }
        self.clear();
        self.input(&[0xfa], 20);
        for _ in 0..7 {
            self.input(&[0xf8], 20);
        }
        self.advance(80_000);
        self.input(&[0xfc], 80);
        let notes = self.read(false);
        for t in 0..4 {
            for s in [0x90 + t, 0x80 + t] {
                assert_eq!(
                    notes.iter().filter(|n| n[0] == s).count(),
                    16,
                    "status {s:02x}"
                );
            }
        }
    }
}

fn main() {
    let reference = std::env::args().nth(1).unwrap();
    for (model, path, stock) in [
        (Model::ProMk3, reference.as_str(), true),
        (Model::ProMk3, "build/lppmk3/fw.bin", false),
        (Model::Pro, "build/lpp/fw.bin", false),
    ] {
        println!("Checking {path}");
        Device::new(model, path, stock).save_with_keyboard();
        if model == Model::ProMk3 {
            Device::new(model, path, stock).settings(path);
            Device::new(model, path, stock).instrument();
        }
        Device::new(model, path, stock).perform();
        Device::new(model, path, stock).dense();
    }
    println!(
        "TRS MIDI timing, routing, running status, transport, recording and 32-note bursts passed"
    );
}
