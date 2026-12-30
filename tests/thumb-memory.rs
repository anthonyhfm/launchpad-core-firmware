// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Call the Thumb routines in the actual packaged image before reset.
// Only CoreEMU RAM is modified.
use coreemu_runtime::machine::{Machine, Model};
use std::collections::BTreeMap;

fn call(m: &mut Machine, entry: u32, args: [u32; 3], len: usize) {
    let sentinel = 0x0800c080;
    m.cpu.r[..3].copy_from_slice(&args);
    m.cpu.r[14] = sentinel | 1;
    m.cpu.r[15] = entry;
    let before = m.cpu.r;
    for _ in 0..(len * 5 + 32) {
        m.run(1, false).unwrap();
        if m.cpu.r[15] == sentinel {
            assert_eq!(m.cpu.r[4..14], before[4..14]);
            return;
        }
    }
    panic!(
        "0x{entry:x} failed to return at length {len}: {:x?}",
        m.cpu.r
    );
}
fn main() {
    let device = std::env::args().nth(1).unwrap();
    let (model, base) = match device.as_str() {
        "mini" => (Model::MiniMk3, 0x0800c000),
        "lpx" => (Model::X, 0x0800c000),
        "lpp" => (Model::Pro, 0x08006400),
        "mk2" => (Model::Mk2, 0x08003400),
        _ => panic!(),
    };
    let image = std::fs::read(format!("build/{device}/fw.bin")).unwrap();
    let mut m = Machine::load_for(model, &image).unwrap();
    let mut funcs = BTreeMap::new();
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        if let [addr, _, name] = fields.as_slice()
            && name.starts_with("__aeabi_mem")
        {
            funcs.insert(name.to_string(), u32::from_str_radix(addr, 16).unwrap());
        }
    }
    let mut cases = 0;
    for align in ["", "4", "8"] {
        let copy = funcs[&format!("__aeabi_memcpy{align}")];
        let shift = funcs[&format!("__aeabi_memmove{align}")];
        let set = funcs[&format!("__aeabi_memset{align}")];
        let clear = funcs[&format!("__aeabi_memclr{align}")];
        let step = align.parse().unwrap_or(1);
        for dst in (0x100..0x108).step_by(step) {
            for n in (0usize..=33).chain([63, 64, 65, 127, 128, 255, 256, 1023, 4096, 6377]) {
                let to = 0x20000000 + dst as u32;
                let mut expected = m.system().memory.ram.clone();
                for val in [0x1234abcd, 0x55555555, 0xffffffff] {
                    call(&mut m, set, [to, n as u32, val], n);
                    expected[dst..dst + n].fill(val as u8);
                    assert!(m.system().memory.ram == expected, "set {dst} {n} {val}");
                    cases += 1;
                }
                call(&mut m, clear, [to, n as u32, 0xffffffff], n);
                expected[dst..dst + n].fill(0);
                assert!(m.system().memory.ram == expected, "clear {dst} {n}");
                cases += 1;
                // Shift a nonuniform range in both directions and in place.
                for delta in [0, step, 2 * step, 3 * step] {
                    for (src, dest) in [(dst, dst + delta), (dst + delta, dst)] {
                        call(&mut m, copy, [0x20000000 + src as u32, base, n as u32], n);
                        expected[src..src + n].copy_from_slice(&image[..n]);
                        call(
                            &mut m,
                            shift,
                            [0x20000000 + dest as u32, 0x20000000 + src as u32, n as u32],
                            n,
                        );
                        expected.copy_within(src..src + n, dest);
                        assert!(m.system().memory.ram == expected, "move {src} {dest} {n}");
                        cases += 2;
                    }
                }
                for src in (0x400..0x408).step_by(step) {
                    let from = base + src as u32;
                    call(&mut m, copy, [to, from, n as u32], n);
                    expected[dst..dst + n].copy_from_slice(&image[src..src + n]);
                    assert!(m.system().memory.ram == expected, "copy {src} {dst} {n}");
                    call(&mut m, copy, [0x20002000, to, n as u32], n);
                    expected.copy_within(dst..dst + n, 0x2000);
                    assert!(
                        m.system().memory.ram == expected,
                        "RAM copy {src} {dst} {n}"
                    );
                    cases += 2;
                }
            }
        }
    }
    println!("{device} passed {cases} Arm EABI memory calls in CoreEMU");
}
