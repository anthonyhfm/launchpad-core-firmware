// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

mod onboarding;
use coreemu_runtime::machine::{Machine, Model};
mod m0;
mod parity;
mod sweep;
struct Pad {
    m: Machine,
    model: Model,
    stock: bool,
    image: Vec<u8>,
}
impl Pad {
    fn new(model: Model, path: &str, stock: bool) -> Self {
        Self::from_image(model, std::fs::read(path).unwrap(), stock, 14000)
    }
    fn from_image(model: Model, image: Vec<u8>, stock: bool, boot_ms: u64) -> Self {
        let mut m = Machine::load_for(model, &image).unwrap();
        if model == Model::ProMk3 && !stock {
            onboarding::install(&mut m);
        }
        let mut pad = Self {
            m,
            model,
            stock,
            image,
        };
        pad.boot(boot_ms);
        pad
    }
    fn boot(&mut self, boot_ms: u64) {
        if self.model == Model::ProMk3 && !self.stock {
            m0::configure(&mut self.m);
        }
        self.wait(boot_ms);
        assert!(self.m.configured());
        if !self.stock {
            let key = if matches!(self.model, Model::Pro | Model::ProMk3) {
                100
            } else {
                95
            };
            self.press(key, true);
            if key == 95 {
                self.wait(2300);
            }
            self.press(key, false);
            self.tap(match self.model {
                Model::ProMk3 => 12,
                Model::X => 22,
                _ => 31,
            });
            self.tap(key);
        }
        if self.model == Model::ProMk3 {
            self.tap(97);
        }
    }
    fn reboot(&mut self) {
        let flash = self.m.system().memory.flash.clone();
        self.m
            .power_on(
                &self.image,
                &[],
                false,
                self.model.is_f1().then_some(&flash),
            )
            .unwrap();
        self.boot(14000);
    }
    fn wait(&mut self, ms: u64) -> Vec<[u8; 3]> {
        self.m.run_until_us(self.m.time_us() + ms * 1000).unwrap();
        self.m
            .drain()
            .into_iter()
            .filter(|p| matches!(p[0] & 15, 8 | 9))
            .map(|[h, s, n, v]| {
                assert_eq!(h >> 4, u8::from(!self.stock));
                [s, n, v]
            })
            .collect()
    }
    fn press(&mut self, p: usize, down: bool) -> Vec<[u8; 3]> {
        self.m.button(p, if down { 1. } else { 0. });
        self.wait(if self.model == Model::ProMk3 { 55 } else { 140 })
    }
    fn tap(&mut self, p: usize) -> Vec<[u8; 3]> {
        let mut v = self.press(p, true);
        v.extend(self.press(p, false));
        v
    }
    fn chord(&mut self, a: usize, b: usize) {
        self.press(a, true);
        self.tap(b);
        self.press(a, false);
    }
    // Follow the sector links in an emulated 483 save only. No stock code
    // or flash contents are checked into the repository.
    fn stock_projects(&mut self) -> Vec<Vec<u8>> {
        let nor = self.m.storage().bytes();
        let mut files = vec![];
        for entry in nor[8..4096].chunks_exact(8) {
            let mut link = u16::from_le_bytes([entry[0], entry[1]]);
            if !(0x4001..0x4ffe).contains(&link) {
                continue;
            }
            let mut data = Vec::new();
            for _ in 0..13 {
                let pos = usize::from(link & 0xfff) * 4096;
                data.extend_from_slice(&nor[pos + 2..pos + 4096]);
                link = u16::from_le_bytes([nor[pos], nor[pos + 1]]);
                if link == 0x7fff {
                    break;
                }
            }
            if data.starts_with(b"USER") {
                assert_eq!(link, 0x7fff);
                assert_eq!(data.len(), 13 * 4094);
                assert_eq!(u16::from_le_bytes([data[4], data[5]]), 49136);
                files.push(data);
            }
        }
        files
    }
    fn stock_file(&mut self) {
        let files = self.stock_projects();
        let file = files.iter().find(|f| f[12] == 1).expect("orange USER file");
        assert_eq!(&file[64..67], &[120, 0, 50]);
        for track in 0..4 {
            let base = 0x54 + track * 0x2d24;
            assert_eq!(file[base], 1);
            let note = if track == 0 { 49 } else { 50 };
            let v = if track == 0 { 127 } else { 96 };
            assert_eq!(&file[base + 12..base + 16], &[note, v, 6, 0]);
        }
    }
    fn layout(&mut self, layout: u8, page: u8, tail: u8, expected: [u8; 3]) {
        let prefix = [[4, 240, 0, 32], [4, 41, 2, 14]];
        let set = [
            prefix[0],
            prefix[1],
            [4, 0, layout, page],
            [6, tail, 247, 0],
        ];
        assert_eq!(self.m.send(&set), 4);
        self.wait(40);
        self.expect_layout(expected);
    }
    fn expect_layout(&mut self, expected: [u8; 3]) {
        let c = if self.stock { 0x20 } else { 0 };
        let prefix = [[c | 4, 240, 0, 32], [c | 4, 41, 2, 14]];
        assert_eq!(self.m.send(&[prefix[0], prefix[1], [c | 6, 0, 247, 0]]), 3);
        self.m.run_until_us(self.m.time_us() + 40000).unwrap();
        let reply: Vec<_> = self
            .m
            .drain()
            .into_iter()
            .filter(|p| p[0] & 0xf0 == c)
            .collect();
        assert_eq!(
            reply,
            [
                prefix[0],
                prefix[1],
                [c | 4, 0, expected[0], expected[1]],
                [c | 6, expected[2], 247, 0]
            ]
        );
    }
    fn compact(&self) -> bool {
        !matches!(self.model, Model::ProMk3 | Model::Pro)
    }
    fn shift(&self) -> usize {
        match self.model {
            Model::ProMk3 => 90,
            Model::Pro => 80,
            _ => 96,
        }
    }
    fn projects(&self) -> usize {
        match self.model {
            Model::X | Model::Mk2 => 97,
            _ => 98,
        }
    }
    fn track(&mut self, n: usize) {
        match self.model {
            Model::ProMk3 => {
                self.tap(101 + n * 2);
            }
            Model::Pro => {
                self.tap(5 + n);
            }
            _ => self.chord(96, 91 + n),
        }
    }
    fn steps(&mut self) {
        self.tap(if self.compact() { 95 } else { 79 });
    }
    fn scene(&mut self, pad: usize, duration: u64) {
        // The general 140 ms input delay lies right on the physical
        // tap/preview boundary. Use explicit contact times for scenes.
        self.m.button(pad, 1.);
        self.wait(duration);
        self.press(pad, false);
    }
    fn edit(&mut self, duplicate: bool, pads: &[usize]) {
        let button = match (self.model, duplicate) {
            (Model::ProMk3, true) => 50,
            (Model::ProMk3, false) => 60,
            (Model::Pro, true) => 30,
            (Model::Pro, false) => 50,
            (_, true) => 29,
            (_, false) => 39,
        };
        if self.compact() {
            self.press(96, true);
        }
        self.press(button, true);
        // Keep editing when the user lifts Shift before the edit key.
        if self.compact() {
            self.press(96, false);
        }
        for &pad in pads {
            self.tap(pad);
        }
        self.press(button, false);
    }
    fn details(&mut self) {
        let pro = self.model == Model::ProMk3;
        let shift = self.shift();
        let projects = self.projects();
        let patterns = if self.compact() { 95 } else { 89 };
        self.edit(true, &[81, 58]);
        assert_eq!(self.tap(58), [[144, 37, 127], [128, 37, 0]]);
        if pro {
            self.tap(patterns);
            self.tap(82);
            self.steps();
            assert!(self.tap(81).is_empty());
            self.chord(81, 11);
            assert_eq!(self.tap(81), [[144, 36, 96], [128, 36, 0]]);
            self.tap(patterns);
            self.tap(81);
            self.edit(true, &[82, 71]);
            self.steps();
            assert_eq!(
                self.tap(81),
                [[144, 36, 96], [128, 36, 0]],
                "edit pasted pattern"
            );
            self.tap(patterns);
            self.edit(false, &[71]);
            self.steps();
            assert!(self.tap(81).is_empty(), "edit cleared pattern");
            self.tap(patterns);
            // Hold one pattern on each of two tracks before assigning a scene.
            self.press(82, true);
            self.press(84, true);
            self.scene(23, 110);
            self.press(84, false);
            self.press(82, false);
            self.scene(21, 110);
            self.scene(23, 110);
            self.scene(21, 200);
            self.steps();
            assert_eq!(self.tap(81), [[144, 36, 96], [128, 36, 0]]);
            self.track(1);
            assert!(
                self.tap(81).is_empty(),
                "second track assigned with the first"
            );
            self.track(0);
            self.tap(patterns);
            self.scene(21, 110);
            self.steps();
            assert_eq!(self.tap(58), [[144, 37, 127], [128, 37, 0]]);
        }
        match self.model {
            Model::ProMk3 => self.chord(90, 97),
            Model::Pro | Model::MiniMk3 => {
                self.tap(97);
            }
            Model::Mk2 => {
                self.tap(98);
            }
            _ => self.chord(96, 69),
        }
        self.tap(88);
        self.tap(18);
        if pro {
            self.tap(97);
        } else {
            self.steps();
        }
        assert_eq!(self.tap(18), [[159, 48, 127], [143, 48, 0]]);
        // Verify the exact external-clock step boundary and channel.
        let mut events = vec![];
        for status in [250, 248, 248, 248, 248, 248, 248, 248, 252] {
            assert_eq!(self.m.send(&[[31, status, 0, 0]]), 1);
            events.push(self.wait(20));
        }
        assert!(events[0].is_empty(), "Start waits for F8");
        assert!(events[1].contains(&[159, 37, 127]), "{events:?}");
        assert!(events[2..7].iter().all(Vec::is_empty));
        assert!(events[7].contains(&[143, 37, 0]), "{events:?}");
        if pro {
            self.tap(projects);
            self.edit(false, &[82]);
            self.wait(500);
            self.steps();
            assert!(self.tap(81).is_empty(), "cleared project");
            // Record into the first slot and quick-save without opening Projects.
            self.tap(projects);
            self.tap(81);
            self.wait(350);
            self.steps();
        } else {
            // The MIDI Stop saved the channel and pattern on single-project models.
            self.wait(500);
            self.reboot();
            assert_eq!(
                self.tap(18),
                [[159, 48, 127], [143, 48, 0]],
                "saved MIDI channel"
            );
            assert_eq!(self.tap(58), [[159, 37, 127], [143, 37, 0]], "saved edits");
            self.m = Machine::load_for(self.model, &self.image).unwrap();
            self.boot(14000);
        }
        self.tap(match self.model {
            Model::Pro | Model::ProMk3 => 10,
            Model::X => 98,
            Model::MiniMk3 => 49,
            _ => 19,
        });
        for packet in [
            [31, 250, 0, 0],
            [25, 144, 64, 87],
            [24, 128, 64, 0],
            [31, 252, 0, 0],
        ] {
            assert_eq!(self.m.send(&[packet]), 1);
            self.wait(25);
        }
        let recorded = [[144, 64, 87], [128, 64, 0]];
        assert_eq!(self.tap(81), recorded, "external recording");
        if pro {
            self.chord(shift, projects);
            self.tap(projects);
        }
        self.wait(1800);
        self.reboot();
        assert_eq!(self.tap(81), recorded, "automatic recall");

        self.chord(
            shift,
            match self.model {
                Model::ProMk3 | Model::Pro => 40,
                Model::MiniMk3 => 49,
                _ => 19,
            },
        );
        self.tap(match self.model {
            Model::ProMk3 => 10,
            Model::Pro => 1,
            Model::MiniMk3 => 49,
            _ => 19,
        });
        // At the default 1/16 rate, three incoming clocks land on microstep 4.
        for packet in [
            [31, 250, 0, 0],
            [31, 248, 0, 0],
            [31, 248, 0, 0],
            [31, 248, 0, 0],
            [25, 144, 69, 82],
            [24, 128, 69, 0],
            [31, 252, 0, 0],
        ] {
            assert_eq!(self.m.send(&[packet]), 1);
            self.wait(25);
        }
        if self.compact() {
            self.chord(96, 59);
        } else {
            self.tap(if pro { 29 } else { 40 });
        }
        self.tap(81);
        assert_eq!(self.tap(41), recorded, "original note on microstep 1");
        assert_eq!(
            self.tap(44),
            [[144, 69, 82], [128, 69, 0]],
            "unquantized recording"
        );
        if pro {
            self.layout(6, 0, 0, [6, 0, 0]);
            self.layout(6, 2, 0, [6, 0, 0]);
            for layout in 7..=16 {
                for page in [0, 3] {
                    self.layout(layout, page, 0, [layout, page, 0]);
                }
                self.layout(layout, 4, 0, [layout, 3, 0]);
                self.layout(layout, 0, 1, [layout, 0, 1]);
                self.layout(layout, 0, 0, [layout, 0, 0]);
            }
        }
    }
    fn message(&mut self, status: u8, key: u8, value: u8) -> Vec<[u8; 3]> {
        let cin = if status >= 0xf8 { 15 } else { status >> 4 };
        let cable = if self.stock { 0 } else { 16 };
        assert_eq!(self.m.send(&[[cable | cin, status, key, value]]), 1);
        self.wait(20)
    }
    fn enter_setup(&mut self) {
        let button = if self.compact() { 95 } else { 100 };
        self.press(button, true);
        self.wait(if self.compact() { 2300 } else { 550 });
        if self.compact() {
            self.press(button, false);
        }
    }
    fn leave_setup(&mut self) {
        if self.compact() {
            self.tap(95);
        } else {
            self.press(100, false);
        }
        self.wait(180);
    }
    fn flash(&mut self) -> Vec<u8> {
        if self.model.is_f1() {
            self.m.system().memory.flash.to_vec()
        } else {
            self.m.storage().bytes().to_vec()
        }
    }
    // Rotation affects the 8x8 area on the four independent ports.
    // The Pro MK3 Live layouts and all printed keys stay physical.
    fn rotation(&mut self) {
        self.chord(11, 81);
        for (selector, grid) in [
            (93, [81, 88, 11]),
            (94, [18, 11, 88]),
            (92, [88, 18, 81]),
            (91, [11, 81, 18]),
        ] {
            self.enter_setup();
            self.tap(79);
            let mk3 = self.model == Model::ProMk3;
            let button = if mk3 {
                [80, 70, 91, 92][selector - 91]
            } else {
                selector
            };
            self.tap(button);
            self.leave_setup();
            let [drum, step, silent] = if mk3 { [11, 81, 18] } else { grid };
            let lit = |pad: usize| self.m.leds()[pad * 3..pad * 3 + 3] != [0; 3];
            assert!(lit(drum) && lit(step) && !lit(silent), "rotation {button}");
            assert_eq!(self.tap(drum), [[144, 36, 127], [128, 36, 0]]);
            assert_eq!(self.tap(step), [[144, 36, 96], [128, 36, 0]]);
            assert!(self.tap(silent).is_empty());
            self.track(1);
            assert_eq!(self.tap(drum), [[145, 36, 127], [129, 36, 0]]);
            self.track(0);
        }
    }
    fn autosave(&mut self) {
        let free = self.projects();
        let play = if matches!(self.model, Model::Pro | Model::MiniMk3) {
            19
        } else {
            49
        };
        let off = |p: &Pad| {
            assert_eq!(
                p.m.leds()[free * 3..free * 3 + 3],
                [0; 3],
                "reserved key {free} must be dark"
            )
        };
        off(self);
        self.press(self.shift(), true);
        off(self);
        self.tap(free);
        off(self);
        self.press(self.shift(), false);
        assert_eq!(self.tap(41), [[144, 48, 127], [128, 48, 0]]);
        self.wait(900);
        let fresh = self.flash();
        self.tap(play);
        self.tap(play);
        self.wait(600);
        assert!(
            self.flash() == fresh,
            "playing an empty project wrote to flash"
        );
        self.chord(11, 81);
        self.tap(free);
        self.chord(self.shift(), free);
        assert!(self.flash() == fresh, "edits and free key must not save");
        assert!(self.tap(play).contains(&[144, 36, 96]));
        assert!(self.flash() == fresh, "start must not save");
        self.tap(play);
        self.wait(600);
        let saved = self.flash();
        assert!(saved != fresh, "physical Stop must save");
        self.tap(play);
        self.tap(play);
        self.wait(600);
        assert!(self.flash() == saved, "clean Stop rewrote flash");
        self.reboot();
        assert_eq!(
            self.tap(81),
            [[144, 36, 96], [128, 36, 0]],
            "physical Stop persisted"
        );
        let saved = self.flash();
        self.chord(12, 82);
        self.enter_setup();
        self.leave_setup();
        assert!(
            self.flash() != saved,
            "Setup exits the one-project sequencer"
        );
        let saved = self.flash();
        self.enter_setup();
        self.leave_setup();
        assert!(self.flash() == saved, "clean exit rewrote the project");
        self.enter_setup();
        self.tap(89);
        self.tap(11);
        self.leave_setup();

        self.reboot();
        assert_eq!(self.tap(81), [[144, 36, 96], [128, 36, 0]]);
        assert_eq!(
            self.tap(82),
            [[144, 37, 96], [128, 37, 0]],
            "stopped exit persisted"
        );
        self.chord(13, 83);
        self.tap(play);
        self.enter_setup();
        self.tap(89);
        self.tap(11);
        self.leave_setup();
        self.reboot();
        assert_eq!(
            self.tap(83),
            [[144, 38, 96], [128, 38, 0]],
            "running exit persisted"
        );
    }
    // Program the same phrase using the actual legends of each device.
    // The test covers the parameter combinations that differ most on the
    // compact devices, and checks their saved values against the 483 file.
    fn portable_phrase(&mut self) {
        let mk3 = self.model == Model::ProMk3;
        let old_pro = self.model == Model::Pro;
        let shift = self.shift();
        if mk3 {
            self.chord(shift, 97);
        } else if old_pro {
            self.tap(97);
        } else {
            self.chord(shift, 69);
        }
        // Chromatic, G, Major, MIDI channel 8.
        for key in [88, 55, 42, 28] {
            self.tap(key);
        }
        if mk3 {
            self.tap(97);
        } else {
            self.steps();
        }
        assert_eq!(self.tap(11), [[0x97, 43, 127], [0x87, 43, 0]]);
        self.chord(11, 81);
        self.chord(12, 82);
        if self.compact() {
            self.chord(shift, 59);
        } else {
            self.tap(if old_pro { 40 } else { 29 });
        }
        self.tap(81);
        self.chord(43, 13);
        self.steps();
        self.press(81, true);
        self.wait(350);
        self.tap(83);
        self.press(81, false);
        // Velocity 16, probability 2/8, mutation 5.
        let controls = if self.compact() {
            [89, 69, 59, 79]
        } else {
            [59, 49, 39, 69]
        };
        for (page, value) in controls
            .into_iter()
            .zip([42, 42, 46])
            .take(if mk3 { 3 } else { 1 })
        {
            self.tap(page);
            self.tap(81);
            self.tap(value);
        }
        if mk3 {
            self.tap(controls[3]);
            self.chord(shift, 82);
            for key in [86, 42, 37] {
                self.tap(key);
            }
        }
        self.steps();
        if old_pro {
            self.tap(70);
        } else {
            self.chord(shift, if mk3 { 7 } else { 89 });
        }
        self.tap(if mk3 { 80 } else { 91 });
        self.chord(
            shift,
            if mk3 {
                8
            } else if old_pro {
                70
            } else {
                79
            },
        );
        self.tap(if mk3 { 70 } else { 92 });
        self.steps();
        if mk3 {
            self.chord(shift, 98);
            self.tap(98);
        } else {
            self.message(0xfa, 0, 0);
            self.message(0xf8, 0, 0);
            self.message(0xfc, 0, 0);
        }
        self.wait(1000);
        if self.stock {
            let files = self.stock_projects();
            let f = files.iter().find(|d| d[64] == 121).expect("edited USER");
            assert_eq!(f[66], 49);
            assert_eq!(&f[76..78], &[7, 1]);
            assert_eq!(&f[0x2cf8..0x2cfa], &[7, 2]);
            assert_eq!(&f[0x5d4..0x5d8], &[5, 1, 6, 2]);
            assert_eq!(&f[0x54..0x57], &[3, 1, 5]);
            assert_eq!(&f[0x60..0x68], &[48, 16, 18, 0, 52, 16, 18, 2]);
            assert_eq!(&f[0x8c..0x90], &[50, 96, 6, 0]);
        } else {
            // This fresh volume contains one 251-byte project. On X and
            // Mini MK3 skip the 16 reserved bytes on each 256-byte page
            // before reading the inline catalog record.
            let flash = match self.model {
                Model::X | Model::MiniMk3 => self.flash()[0x17000..0x20000]
                    .chunks_exact(256)
                    .flat_map(|page| page[16..].iter().copied())
                    .collect(),
                // Exclude the application, which may contain the same magic.
                Model::Pro => self.flash()[0x1bc00..0x1fc00].to_vec(),
                Model::Mk2 => self.flash()[0x1c000..0x20000].to_vec(),
                _ => self.flash(),
            };
            let file = flash
                .windows(251)
                .find(|d| d.starts_with(b"SEQ\x02"))
                .expect("saved CoreFW phrase");
            assert_eq!(&file[5..12], &[121, 49, 7, 1, 7, 2, 36]);
            assert_eq!(
                &file[89..93],
                if mk3 { &[1, 5, 1, 2] } else { &[0, 31, 4, 0] }
            );
            let fx = if mk3 { 5 << 3 | 1 } else { 7 };
            assert_eq!(
                &file[233..],
                &[
                    0, 0, 48, 16, 18, fx, 32, 64, 52, 16, 18, fx, 0, 1, 50, 96, 6, 7
                ]
            );
            self.reboot();
            assert_eq!(
                self.tap(81),
                [[0x97, 43, 16], [0x97, 47, 16], [0x87, 43, 0], [0x87, 47, 0]]
            );
            assert_eq!(self.tap(82), [[0x97, 45, 96], [0x87, 45, 0]]);
        }
    }
    fn fixed_loop(&mut self) {
        self.chord(11, 81);
        self.chord(12, 58);
        self.message(0xfa, 0, 0);
        self.message(0xf8, 0, 0);
        self.message(0xfc, 0, 0);
        self.wait(600);
        let saved = self.flash();
        self.message(0xfa, 0, 0);
        assert_eq!(self.message(0xf8, 0, 0), [[144, 36, 96]]);
        for tick in 1..=192 {
            let notes = self.message(0xf8, 0, 0);
            match tick {
                6 => assert_eq!(notes, [[128, 36, 0]]),
                186 => assert_eq!(notes, [[144, 37, 96]]),
                192 => assert_eq!(notes, [[128, 37, 0], [144, 36, 96]]),
                _ => assert!(notes.is_empty(), "tick {tick}: {notes:?}"),
            }
        }
        self.message(0xfc, 0, 0);
        self.wait(600);
        assert!(self.flash() == saved, "clean loop wrote to flash");
        self.reboot();
        assert_eq!(
            self.tap(81),
            [[144, 36, 96], [128, 36, 0]],
            "first step after reboot"
        );
    }
    // The full-project write is still in progress when Start arrives.
    // Measure the actual USB timestamps, including the first chord, rather
    // than accepting a burst of delayed clocks after a blocking erase.
    fn restart_during_autosave(&mut self) {
        self.message(0xfa, 0, 0);
        assert_eq!(
            self.message(0xf8, 0, 0).len(),
            if self.model.is_f1() { 8 } else { 32 }
        );
        let start = self.m.time_us();
        let mut clocks = Vec::new();
        let mut notes = Vec::new();
        let mut resumed = None;
        let record = if self.model == Model::X { 98 } else { 49 };
        for ms in 0..160 {
            let packet = match ms {
                0 | 156 => Some([31, 0xfc, 0, 0]),
                9 => Some([31, 0xfa, 0, 0]),
                13..=133 if (ms - 13) % 20 == 0 => Some([31, 0xf8, 0, 0]),
                // X and Mini keep scanning the Record button on external
                // NOR. Overdub a different velocity on the first step.
                5 | 56 if !self.model.is_f1() => {
                    self.m.button(record, if ms == 5 { 1. } else { 0. });
                    None
                }
                61 if !self.model.is_f1() => Some([25, 0x95, 36, 73]),
                81 if !self.model.is_f1() => Some([24, 0x85, 36, 0]),
                _ => None,
            };
            if let Some(packet) = packet {
                assert_eq!(self.m.send(&[packet]), 1);
            }
            self.m.run_until_us(start + (ms + 1) * 1000).unwrap();
            let mut packets = [[0; 4]; 64];
            let mut times = [0; 64];
            let count = self.m.receive_timed(&mut packets, Some(&mut times));
            for (&[_, status, pitch, velocity], &time) in packets[..count].iter().zip(&times) {
                let at = time - start;
                match status {
                    0xfa => assert!(resumed.replace(at).is_none()),
                    0xf8 if resumed.is_some() && at < 156_000 => clocks.push(at),
                    0x90 => notes.push((pitch, velocity, at)),
                    _ => {}
                }
            }
        }
        assert!((9_000..13_000).contains(&resumed.unwrap()));
        assert_eq!(clocks.len(), 7, "{clocks:?}");
        for (i, &clock) in clocks.iter().enumerate() {
            let due = 13_000 + i as u64 * 20_000;
            assert!((due..due + 4_000).contains(&clock), "{clocks:?}");
        }
        assert_eq!(notes.len(), if self.model.is_f1() { 16 } else { 17 });
        for (i, &(pitch, velocity, time)) in notes[..8].iter().enumerate() {
            assert_eq!((pitch, velocity), (36 + ((i as u8 + 4) & 7), 96));
            assert!((13_000..18_000).contains(&time), "{notes:?}");
        }
        if !self.model.is_f1() {
            assert_eq!((notes[8].0, notes[8].1), (36, 73));
            assert!((61_000..66_000).contains(&notes[8].2));
        }
        self.wait(600);
    }

    fn maximum_project(&mut self) {
        let count = if self.model.is_f1() { 16 } else { 32 };
        let last = if count == 16 { 78 } else { 58 };
        for t in 0..if count == 16 { 1 } else { 4 } {
            self.track(t);
            let keys = if t == 0 {
                [11, 12, 13, 14, 21, 22, 23, 24]
            } else {
                [11, 12, 13, 14, 15, 16, 17, 18]
            };
            for k in keys {
                self.press(k, true);
            }
            for s in 0..count {
                self.tap(81 - 10 * (s / 8) + s % 8);
            }
            for k in keys {
                self.press(k, false);
            }
            assert_eq!(self.tap(last).len(), 16, "full chord on track {t}");
        }
        self.track(0);
        let chord = self.tap(last);
        self.restart_during_autosave();
        self.reboot();
        let first = if self.model.is_f1() { 96 } else { 73 };
        assert!(
            self.tap(81).contains(&[144, 36, first]),
            "second Stop persisted"
        );
        assert_eq!(self.tap(last), chord, "last full step");
        if count == 32 {
            self.track(3);
            assert_eq!(self.tap(last).len(), 16, "last full track");
            self.track(0);
        }
        self.full_loop_with_leds();
    }
    // At 240 BPM a clock arrives every 10.42 ms. Keep an eight-note step
    // held so that every redraw has to match its notes against the grid.
    fn full_loop_with_leds(&mut self) {
        self.press(81, true);
        self.message(0xfa, 0, 0);
        let start = self.m.time_us();
        let (mut on, mut off) = (0, 0);
        for tick in 1..=192 {
            assert_eq!(self.m.send(&[[31, 0xf8, 0, 0]]), 1);
            self.m.run_until_us(start + tick * 1_000_000 / 96).unwrap();
            let mut clocks = 0;
            for [_, status, _, velocity] in self.m.drain() {
                match status {
                    0xf8 => clocks += 1,
                    0x90..=0x9f if velocity != 0 => on += 1,
                    0x80..=0x9f => off += 1,
                    _ => {}
                }
            }
            assert_eq!(clocks, 1, "clock {tick} at 240 BPM");
        }
        self.expect_rgb(81, 0xff0000);
        self.expect_rgb(11, 0xff0000);
        off += self
            .message(0xfc, 0, 0)
            .iter()
            .filter(|e| e[0] & 0xf0 == 0x80)
            .count();
        let events = if self.model.is_f1() { 128 } else { 1024 };
        assert_eq!((on, off), (events, events), "full loop at 240 BPM");
        self.press(81, false);
    }
    // The F1 and F4 LED scans scale the Pro MK3 palette differently. The MK2
    // also samples a different PWM phase on each row.
    fn expect_rgb(&self, pad: usize, color: u32) {
        let (peak, tolerance) = if self.model == Model::Mk2 {
            (160, 26)
        } else {
            (200, 12)
        };
        let rgb = &self.m.leds()[pad * 3..pad * 3 + 3];
        for (&value, &component) in rgb.iter().zip(&color.to_be_bytes()[1..]) {
            let expected = (component as i32 * peak + 127) / 255;
            assert!(
                if component == 0 {
                    value == 0
                } else {
                    (value as i32 - expected).abs() <= tolerance
                },
                "{:?} pad {pad}, RGB {rgb:?}, expected {color:06x} at brightness {peak}",
                self.model
            );
        }
    }
    fn lite_colors(&mut self) {
        let (track, mute, play, record, alt) = match self.model {
            Model::Pro => (5, 3, 19, 10, 1),
            Model::X => (91, 39, 49, 19, 98),
            Model::MiniMk3 => (91, 39, 19, 49, 49),
            Model::Mk2 => (91, 39, 49, 19, 19),
            _ => unreachable!(),
        };
        self.expect_rgb(81, 0xffffff);
        self.expect_rgb(82, 0x003d4d);
        self.expect_rgb(18, 0);
        self.expect_rgb(play, 0x003d4d);
        self.expect_rgb(record, 0x003d4d);
        for (t, (color, root)) in [
            (0xff4500, 0xff4500),
            (0x6128ce, 0x9e7596),
            (0x55c620, 0xbeff96),
            (0xd2553d, 0xffaa86),
        ]
        .into_iter()
        .enumerate()
        {
            self.track(t);
            self.expect_rgb(track + t, color);
            self.expect_rgb(12, color);
            self.expect_rgb(11, root);
            if t != 0 {
                self.expect_rgb(18, root);
                self.expect_rgb(track, 0x4d1400);
            }
        }
        self.track(0);
        self.press(11, true);
        self.expect_rgb(11, 0xffffff);
        self.tap(81);
        self.press(11, false);
        self.expect_rgb(81, 0x55ffff);
        self.tap(82);
        self.expect_rgb(81, 0x00ceff);
        self.press(81, true);
        self.expect_rgb(81, 0xff0000);
        self.expect_rgb(11, 0xff0000);
        self.expect_rgb(12, 0xff4500);
        self.press(81, false);
        self.message(0x95, 37, 85);
        self.wait(40);
        self.expect_rgb(12, 0xffffff);
        self.message(0x85, 37, 0);
        self.wait(40);
        self.expect_rgb(12, 0xff4500);
        self.press(mute, true);
        self.tap(track);
        self.expect_rgb(mute, 0x00ceff);
        self.expect_rgb(track, 0x4d4d4d);
        self.expect_rgb(track + 1, 0x00ceff);
        self.tap(track);
        self.press(mute, false);
        self.press(self.shift(), true);
        self.expect_rgb(self.shift(), 0xffae2d);
        self.expect_rgb(play, 0xffae2d);
        self.expect_rgb(record, 0x00ff5d);
        self.tap(record);
        self.expect_rgb(alt, 0x3d0000);
        let clear = if self.model == Model::Pro { 50 } else { mute };
        self.press(clear, true);
        self.expect_rgb(clear, 0xff0000);
        self.press(clear, false);
        self.press(self.shift(), false);
        self.tap(alt);
        self.expect_rgb(record, 0xff0000);
        self.expect_rgb(alt, 0xff0000);
        // Record a one-clock note between steps. Its note LED must follow
        // both edges even while the white playhead stays on step 1.
        self.message(0xfa, 0, 0);
        for _ in 0..3 {
            self.message(0xf8, 0, 0);
        }
        self.message(0x90, 37, 82);
        self.message(0x80, 37, 0);
        self.message(0xfc, 0, 0);
        self.wait(120);
        self.expect_rgb(play, 0x00ff00);
        self.wait(500);
        self.expect_rgb(play, 0x003d4d);
        self.message(0xfa, 0, 0);
        for _ in 0..3 {
            self.message(0xf8, 0, 0);
        }
        self.expect_rgb(81, 0xffffff);
        self.expect_rgb(11, 0xffffff);
        self.expect_rgb(12, 0xff4500);
        self.expect_rgb(play, 0x55ffff);
        assert!(self.message(0xf8, 0, 0).contains(&[144, 37, 82]));
        self.wait(40);
        self.expect_rgb(12, 0xffffff);
        assert!(self.message(0xf8, 0, 0).contains(&[128, 37, 0]));
        self.wait(40);
        self.expect_rgb(12, 0xff4500);
        self.expect_rgb(81, 0xffffff);
        self.message(0xf8, 0, 0);
        self.message(0xf8, 0, 0);
        self.wait(40);
        self.expect_rgb(81, 0x00ceff);
        self.expect_rgb(82, 0xffffff);
        self.expect_rgb(11, 0xff4500);
        self.message(0xfc, 0, 0);
    }
    fn lite(&mut self) {
        let pro = self.model == Model::Pro;
        let shift = self.shift();
        let rec = if pro {
            10
        } else if self.model == Model::MiniMk3 {
            49
        } else {
            19
        };
        // Both directions of entry, toggle, velocity, and extended gate.
        self.chord(11, 81);
        self.chord(81, 12);
        assert_eq!(self.tap(81).len(), 4);
        self.chord(81, 12);
        self.chord(81, 89);
        self.press(81, true);
        self.chord(shift, 82);
        self.press(81, false);
        assert_eq!(self.tap(81), [[144, 36, 104], [128, 36, 0]]);
        self.message(0xfa, 0, 0);
        assert_eq!(self.message(0xf8, 0, 0), [[144, 36, 104]]);
        for _ in 1..12 {
            assert!(self.message(0xf8, 0, 0).is_empty());
        }
        assert_eq!(self.message(0xf8, 0, 0), [[128, 36, 0]]);
        self.message(0xfc, 0, 0);
        self.wait(500);
        let mute = if pro { 3 } else { 39 };
        let track = if pro { 5 } else { 91 };
        self.chord(mute, track);
        self.message(0xfa, 0, 0);
        assert!(self.message(0xf8, 0, 0).is_empty());
        self.message(0xfc, 0, 0);
        self.wait(500);
        self.chord(mute, track);
        self.edit(false, &[81]);
        assert!(self.tap(81).is_empty());
        self.tap(rec);
        self.message(0xfa, 0, 0);
        self.message(0xf8, 0, 0);
        assert_eq!(self.message(0x95, 64, 87), [[144, 64, 87]]);
        assert_eq!(self.message(0x85, 64, 0), [[128, 64, 0]]);
        self.message(0xfc, 0, 0);
        self.wait(600);
        self.reboot();
        assert_eq!(self.tap(81), [[144, 64, 87], [128, 64, 0]]);
        self.chord(shift, rec);
        self.tap(rec);
        self.message(0xfa, 0, 0);
        for _ in 0..3 {
            self.message(0xf8, 0, 0);
        }
        self.message(0x90, 69, 82);
        self.message(0x80, 69, 0);
        self.message(0xfc, 0, 0);
        self.wait(600);
        self.message(0xfa, 0, 0);
        for _ in 0..3 {
            assert!(!self.message(0xf8, 0, 0).contains(&[144, 69, 82]));
        }
        assert!(self.message(0xf8, 0, 0).contains(&[144, 69, 82]));
        self.message(0xfc, 0, 0);
    }
    fn velocity_preference(&mut self) {
        let strike = |pad: &mut Pad| {
            pad.m.button(11, 0.6);
            let value = pad.wait(140);
            assert_eq!(pad.press(11, false), [[128, 36, 0]]);
            value[0][2]
        };
        assert_eq!(strike(self), 127);
        if matches!(self.model, Model::X | Model::Pro) {
            let mut last = 0;
            for k in 21..=23 {
                self.enter_setup();
                self.tap(69);
                if k == 21 {
                    self.tap(31);
                }
                self.tap(k);
                self.leave_setup();
                let v = strike(self);
                assert!(last < v && v < 127, "velocity {k} gives {v} after {last}");
                last = v;
            }
            self.enter_setup();
            self.tap(69);
            self.tap(31);
            self.leave_setup();
            assert_eq!(strike(self), 127);
        }
    }
    // Only the Pro MK3 Live instrument may play while another app is active.
    fn standalone_transport(&mut self) {
        self.chord(11, 81);
        self.message(0xfa, 0, 0);
        assert_eq!(self.message(0xf8, 0, 0), [[144, 36, 96]]);
        assert_eq!(self.message(0x97, 60, 78), [[144, 60, 78]]);
        let mut off = self.press(if self.compact() { 95 } else { 100 }, true);
        off.extend(self.wait(if self.compact() { 2300 } else { 550 }));
        if self.compact() {
            off.extend(self.press(95, false));
        }
        off.sort();
        assert_eq!(
            off,
            [[128, 36, 0], [128, 60, 0]],
            "release gate and keyboard on exit"
        );
        let silent = |p: &mut Pad| {
            for s in [0xfa, 0xf8, 0xf8, 0xfb, 0xf8, 0xfc] {
                assert_eq!(p.m.send(&[[31, s, 0, 0]]), 1);
                p.m.run_until_us(p.m.time_us() + 20_000).unwrap();
                assert!(
                    !p.m.drain()
                        .iter()
                        .any(|e| matches!(e[1],0x80..=0x9f|0xf8|0xfa..=0xfc)),
                    "inactive sequencer responded to {s:x}"
                );
            }
        };
        silent(self);
        self.tap(89);
        self.tap(11);
        self.leave_setup();
        silent(self);
        // Select Sequencer again and confirm that it needs a fresh Start.
        self.enter_setup();
        self.tap(89);
        self.tap(if self.model == Model::X { 22 } else { 31 });
        self.leave_setup();
        assert!(self.message(0xf8, 0, 0).is_empty());
        assert_eq!(self.tap(81), [[144, 36, 96], [128, 36, 0]]);
        let play = if matches!(self.model, Model::Pro | Model::MiniMk3) {
            19
        } else {
            49
        };
        assert!(self.tap(play).contains(&[144, 36, 96]));
        self.enter_setup();
        self.m.run_until_us(self.m.time_us() + 250_000).unwrap();
        assert!(
            !self.m.drain().iter().any(|e| e[1] == 0xf8),
            "internal clock leaked into Setup"
        );
        self.leave_setup();
        assert_eq!(self.tap(81), [[144, 36, 96], [128, 36, 0]]);
    }
    fn setup_playback(&mut self) {
        self.chord(11, 81);
        self.chord(12, 82);
        self.tap(match self.model {
            Model::Pro | Model::ProMk3 => 10,
            Model::X => 98,
            Model::MiniMk3 => 49,
            _ => 19,
        });
        self.message(0xfa, 0, 0);
        assert_eq!(self.message(0xf8, 0, 0), [[144, 36, 96]]);
        assert_eq!(self.message(0x97, 60, 78), [[144, 60, 78]]);
        self.enter_setup();
        assert_eq!(self.message(0x87, 60, 0), [[128, 60, 0]]);
        for _ in 0..5 {
            assert!(self.message(0xf8, 0, 0).is_empty());
        }
        assert_eq!(self.message(0xf8, 0, 0), [[128, 36, 0], [144, 37, 96]]);
        assert_eq!(self.message(0x92, 64, 92), [[144, 64, 92]]);
        self.leave_setup();
        assert_eq!(self.message(0x82, 64, 0), [[128, 64, 0]]);
        assert_eq!(self.message(0xfc, 0, 0), [[128, 37, 0]]);
        assert_eq!(
            self.tap(81),
            [[144, 36, 96], [144, 60, 78], [128, 36, 0], [128, 60, 0]]
        );
        assert_eq!(
            self.tap(82),
            [[144, 37, 96], [144, 64, 92], [128, 37, 0], [128, 64, 0]]
        );
    }
    fn visits(&mut self) {
        let v = if self.compact() { 89 } else { 59 };
        let nested = if self.model == Model::ProMk3 {
            49
        } else if self.compact() {
            59
        } else {
            29
        };
        let track = match self.model {
            Model::ProMk3 => 103,
            Model::Pro => 6,
            _ => 92,
        };
        // Hold a page and edit it, including a nested visit. Returning
        // to Steps makes the third and fourth rows playable again.
        self.press(v, true);
        if self.compact() {
            self.press(96, true);
        }
        self.press(nested, true);
        if self.compact() {
            self.press(96, false);
        }
        self.tap(82);
        self.press(nested, false);
        assert!(self.tap(41).is_empty());
        self.press(v, false);
        let drum = [[144, 48, 127], [128, 48, 0]];
        assert_eq!(self.tap(41), drum, "return from nested pages");
        self.press(v, true);
        self.wait(400);
        self.press(v, false);
        assert_eq!(self.tap(41), drum, "return from long hold");
        if self.compact() {
            self.press(96, true);
        }
        self.press(track, true);
        if self.compact() {
            self.press(96, false);
        }
        assert_eq!(self.tap(12), [[145, 38, 127], [129, 38, 0]]);
        self.press(track, false);
        assert_eq!(
            self.tap(12),
            [[144, 37, 127], [128, 37, 0]],
            "return to track one"
        );
    }
    fn check(&mut self) {
        let shift = self.shift();
        let projects = self.projects();
        self.track(0);
        self.visits();
        let [up, down, left, right] = if self.model == Model::ProMk3 {
            [80, 70, 91, 92]
        } else {
            [91, 92, 93, 94]
        };
        for (key, n) in [(up, 52), (down, 36), (left, 32), (right, 36)] {
            self.tap(key);
            assert_eq!(self.tap(11), [[144, n, 127], [128, n, 0]], "arrow {key}");
        }
        for t in 0..4 {
            self.track(t);
            let n = if t == 0 { 37 } else { 38 };
            let t = t as u8;
            assert_eq!(
                self.tap(12),
                [[144 + t, n, 127], [128 + t, n, 0]],
                "track {t}"
            );
            assert!(self.tap(81).is_empty());
            self.chord(12, 81);
            assert_eq!(self.tap(81), [[144 + t, n, 96], [128 + t, n, 0]]);
        }
        self.track(0);
        self.tap(if self.compact() { 89 } else { 59 });
        self.tap(81);
        for (pad, v) in [(41, 8), (48, 64), (31, 72), (38, 127)] {
            self.tap(pad);
            assert_eq!(self.tap(81), [[144, 37, v], [128, 37, 0]]);
        }
        self.steps();
        let play = match self.model {
            Model::ProMk3 => 20,
            Model::Pro | Model::MiniMk3 => 19,
            _ => 49,
        };
        let mut notes = self.tap(play);
        notes.extend(self.wait(250));
        notes.extend(self.tap(play));
        for (t, n, v) in [(0, 37, 127), (1, 38, 96), (2, 38, 96), (3, 38, 96)] {
            assert!(
                notes.contains(&[144 + t, n, v]) && notes.contains(&[128 + t, n, 0]),
                "{notes:?}"
            );
        }
        {
            let (mute, solo, first) = match self.model {
                Model::ProMk3 => (2, 0, 101),
                Model::Pro => (3, 4, 5),
                _ => (39, 29, 91),
            };
            self.chord(mute, first);
            let muted = self.tap(play);
            self.tap(play);
            assert!(
                !muted.contains(&[144, 37, 127]) && muted.contains(&[145, 38, 96]),
                "mute {muted:?}"
            );
            self.tap(mute);
            self.tap(first);
            self.tap(mute);
            if solo != 0 {
                self.chord(solo, first);
                let soloed = self.tap(play);
                self.tap(play);
                assert!(
                    soloed.contains(&[144, 37, 127]) && !soloed.contains(&[145, 38, 96]),
                    "solo {soloed:?}"
                );
                self.chord(solo, first);
            }
            if self.compact() {
                // A long Session opens Setup. Returning must keep Steps.
                self.press(95, true);
                self.wait(800);
                self.press(95, false);
                self.tap(95);
                assert_eq!(self.tap(81), [[144, 37, 127], [128, 37, 0]]);
            }
        }
        if self.model != Model::ProMk3 {
            self.tap(projects);
            self.chord(shift, projects);
            assert_eq!(self.tap(81), [[144, 37, 127], [128, 37, 0]], "free key");
            self.reboot();
            assert_eq!(
                self.tap(81),
                [[144, 37, 127], [128, 37, 0]],
                "Stop saved the sole project"
            );
            self.details();
            return;
        }
        self.tap(projects);
        self.chord(shift, projects);
        self.tap(102);
        self.tap(82);
        self.wait(1800);
        if self.stock {
            self.stock_file();
        }
        self.tap(83);
        self.wait(300);
        self.steps();
        assert!(self.tap(81).is_empty(), "empty project");
        self.tap(projects);
        self.tap(82);
        self.wait(350);
        self.steps();
        assert_eq!(self.tap(81), [[144, 37, 127], [128, 37, 0]], "load");
        self.edit(false, &[81]);
        assert!(self.tap(81).is_empty(), "clear");
        if !self.stock {
            self.reboot();
            assert_eq!(
                self.tap(81),
                [[144, 37, 127], [128, 37, 0]],
                "last saved slot on reboot"
            );
            self.tap(projects);
            self.tap(82);
            self.wait(350);
            self.steps();
            assert_eq!(self.tap(81), [[144, 37, 127], [128, 37, 0]], "reboot");
            self.details();
        }
    }
}
fn main() {
    let reference = std::env::args().nth(1).unwrap();
    if std::env::var("SEQUENCER_SWEEP").as_deref() == Ok("1") {
        sweep::check(&reference);
        return;
    }
    Pad::new(Model::ProMk3, &reference, true).portable_phrase();
    Pad::new(Model::ProMk3, "build/lppmk3/fw.bin", false).portable_phrase();
    println!("483 saved phrase across parameter pages passed");
    Pad::new(Model::ProMk3, "build/lppmk3/fw.bin", false).rotation();
    parity::check(&reference);
    Pad::new(Model::ProMk3, &reference, true).setup_playback();
    Pad::new(Model::ProMk3, "build/lppmk3/fw.bin", false).setup_playback();
    println!("483 clocked playback and recording across Setup passed");
    let mut stock = Pad::new(Model::ProMk3, &reference, true);
    let mut core = Pad::new(Model::ProMk3, "build/lppmk3/fw.bin", false);
    for tr in [101, 103, 105, 107] {
        stock.tap(tr);
        core.tap(tr);
        for row in 1..=4 {
            for col in 1..=8 {
                let pad = row * 10 + col;
                assert_eq!(
                    core.tap(pad),
                    stock.tap(pad),
                    "483 track key {tr}, pad {pad}"
                );
            }
        }
    }
    println!("483 matched on all 128 default play-area mappings");
    stock.check();
    println!("483 steps, velocity, playback and projects passed");
    core.check();
    println!("Pro MK3 passed including reboot");
    for (model, name) in [
        (Model::Pro, "lpp"),
        (Model::Mk2, "mk2"),
        (Model::X, "lpx"),
        (Model::MiniMk3, "mini"),
    ] {
        println!("Checking {name}");
        let image = format!("build/{name}/fw.bin");
        let mut p = Pad::new(model, &image, false);
        Pad::new(model, &image, false).lite_colors();
        println!("{name} Steps colours and note LEDs passed");
        Pad::new(model, &image, false).lite();
        Pad::new(model, &image, false).rotation();
        p.velocity_preference();
        Pad::new(model, &image, false).standalone_transport();
        Pad::new(model, &image, false).autosave();
        Pad::new(model, &image, false).fixed_loop();
        Pad::new(model, &image, false).maximum_project();
        println!("{name} free key, dirty Stop, exit, 32-step wrap and full project passed");
        println!("{name} passed including reboot");
    }
}
