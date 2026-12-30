// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Synthetic Pro MK3 data only. Keep the drive fragmented and the directory sparse.
pub const SECTORS: [usize; 6] = [123, 4092, 91, 92, 93, 94];
pub const FIRST: usize = 500 * 8;

pub fn file(nor: &mut [u8], slot: usize, group: u8, index: u16, data: &[u8], sectors: &[usize]) {
    assert_eq!(sectors.len(), data.len().div_ceil(4094));
    let entry = &mut nor[slot * 8..][..8];
    entry[..2].copy_from_slice(&(0x4000 | sectors[0] as u16).to_le_bytes());
    entry[2..5].copy_from_slice(&data.len().to_le_bytes()[..3]);
    entry[5..7].copy_from_slice(&index.to_le_bytes());
    entry[7] = group;
    for (i, chunk) in data.chunks(4094).enumerate() {
        let block = &mut nor[sectors[i] * 4096..][..4096];
        let link = sectors.get(i + 1).map_or(0x7fff, |&n| 0x4000 | n as u16);
        block[..2].copy_from_slice(&link.to_le_bytes());
        block[2..2 + chunk.len()].copy_from_slice(chunk);
    }
}

pub fn seed(nor: &mut [u8]) {
    seed_at(nor, &SECTORS);
}

// The last three sectors hold the UPN offsets, visibility and an unknown file.
// Pick the smallest whole number of USB sectors that reaches the last image block.
pub fn seed_at(nor: &mut [u8], protected: &[usize]) {
    let (drive, metadata) = protected.split_at(protected.len() - 3);
    let len = ((drive.len() - 1) * 4094 + 1).next_multiple_of(512);
    nor[..8].copy_from_slice(&[0xd8, 0xc7, 0xb6, 0xa5, 0x8d, 0x7c, 0x6b, 0x5a]);
    nor[0xffe000..0xffe00e].copy_from_slice(b"TESTUPN1234567");
    let image: Vec<_> = (0..len).map(|i| (i % 251) as u8).collect();
    file(nor, 500, 0x90, 2, &image, drive);
    let mut offsets = [0; 32];
    offsets[..4].copy_from_slice(&128u32.to_le_bytes());
    offsets[4..8].copy_from_slice(&4224u32.to_le_bytes());
    file(nor, 501, 0x90, 3, &offsets, &metadata[..1]);
    file(nor, 502, 0x90, 4, &[1], &metadata[1..2]);
    file(nor, 503, 0x71, 0x1234, b"unknown", &metadata[2..]);
}

#[cfg(not(test))]
pub fn install(m: &mut coreemu_runtime::machine::Machine) {
    let mut nor = m.storage().bytes().to_vec();
    seed(&mut nor);
    m.storage().load(&nor).unwrap();
}

#[allow(dead_code)]
pub fn verify(before: &[u8], after: &[u8]) {
    assert_eq!(before[..8], after[..8]);
    assert_eq!(before[FIRST..FIRST + 32], after[FIRST..FIRST + 32]);
    for n in SECTORS {
        let start = n * 4096;
        assert!(
            before[start..start + 4096] == after[start..start + 4096],
            "sector {n}"
        );
    }
}
