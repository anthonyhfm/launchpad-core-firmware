// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

// Semitone offsets from the tonic. Each model orders these by selector pad.
#[cfg(feature = "launchpad-pro")]
const WHOLE_HALF: &[u8] = &[0, 2, 3, 5, 6, 8, 9, 11];
#[cfg(feature = "launchpad-pro")]
const LYDIAN: &[u8] = &[0, 2, 4, 6, 7, 9, 11];
#[cfg(feature = "launchpad-pro")]
const LOCRIAN: &[u8] = &[0, 1, 3, 5, 6, 8, 10];
#[cfg(feature = "launchpad-pro")]
const MAJOR_PENTATONIC: &[u8] = &[0, 2, 4, 7, 9];
#[cfg(feature = "launchpad-pro")]
const PHRYGIAN_DOMINANT: &[u8] = &[0, 1, 4, 5, 7, 8, 10];
#[cfg(feature = "launchpad-pro")]
const HALF_WHOLE_DIMINISHED: &[u8] = &[0, 1, 3, 4, 6, 7, 9, 10];
const HIRAJOSHI: &[u8] = &[0, 2, 3, 7, 8];
const BLUES: &[u8] = &[0, 3, 5, 6, 7, 10];
const MINOR_PENTATONIC: &[u8] = &[0, 3, 5, 7, 10];
const HUNGARIAN_MINOR: &[u8] = &[0, 2, 3, 6, 7, 8, 11];
const UKRAINIAN_DORIAN: &[u8] = &[0, 2, 3, 6, 7, 9, 10];
#[cfg(any(feature = "launchpad-pro", feature = "launchpad-pro-mk3"))]
const TODI: &[u8] = &[0, 1, 3, 6, 7, 8, 11];
const MARVA: &[u8] = &[0, 1, 4, 6, 7, 9, 11];
const WHOLE_TONE: &[u8] = &[0, 2, 4, 6, 8, 10];
const MINOR: &[u8] = &[0, 2, 3, 5, 7, 8, 10];
const MAJOR: &[u8] = &[0, 2, 4, 5, 7, 9, 11];
const DORIAN: &[u8] = &[0, 2, 3, 5, 7, 9, 10];
const PHRYGIAN: &[u8] = &[0, 1, 3, 5, 7, 8, 10];
const MIXOLYDIAN: &[u8] = &[0, 2, 4, 5, 7, 9, 10];
const MELODIC_MINOR: &[u8] = &[0, 2, 3, 5, 7, 9, 11];
const HARMONIC_MINOR: &[u8] = &[0, 2, 3, 5, 7, 8, 11];
const BEBOP_DORIAN: &[u8] = &[0, 2, 3, 4, 5, 7, 9, 10];

#[cfg(feature = "launchpad-pro")]
const PRESETS: [&[u8]; 32] = [
    &[0, 1, 5, 7, 10], // In Sen
    &[0, 2, 5, 7, 9],  // Yo scale
    &[0, 1, 5, 6, 10], // Iwato
    WHOLE_HALF,
    &[0, 2, 3, 5, 7, 8, 10, 11], // BeBop Minor
    &[0, 2, 3, 4, 7, 9],         // Major blues
    &[0, 2, 3, 7, 9],            // Kumoi
    &[0, 2, 4, 5, 7, 8, 9, 11],  // BeBop Major
    LYDIAN,
    LOCRIAN,
    MAJOR_PENTATONIC,
    PHRYGIAN_DOMINANT,
    HALF_WHOLE_DIMINISHED,
    &[0, 2, 4, 5, 7, 9, 10, 11], // Mixolydian BeBop
    &[0, 1, 3, 4, 6, 8, 10],     // Super Locrian
    HIRAJOSHI,
    BLUES,
    MINOR_PENTATONIC,
    HUNGARIAN_MINOR,
    UKRAINIAN_DORIAN,
    MARVA,
    TODI,
    WHOLE_TONE,
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], // Chromatic
    MINOR,
    MAJOR,
    DORIAN,
    PHRYGIAN,
    MIXOLYDIAN,
    MELODIC_MINOR,
    HARMONIC_MINOR,
    BEBOP_DORIAN,
];

#[cfg(not(feature = "launchpad-pro"))]
const PRESETS: [&[u8]; 16] = [
    MINOR,
    MAJOR,
    DORIAN,
    PHRYGIAN,
    MIXOLYDIAN,
    MELODIC_MINOR,
    HARMONIC_MINOR,
    BEBOP_DORIAN,
    BLUES,
    MINOR_PENTATONIC,
    HUNGARIAN_MINOR,
    UKRAINIAN_DORIAN,
    MARVA,
    #[cfg(feature = "launchpad-pro-mk3")]
    TODI,
    #[cfg(not(feature = "launchpad-pro-mk3"))]
    &[0, 1, 3, 5, 6, 7, 11], // Todi (LPX 351)
    WHOLE_TONE,
    HIRAJOSHI,
];

pub(super) const MASKS: [u16; PRESETS.len()] = {
    let mut masks = [0; PRESETS.len()];
    let mut i = 0;
    while i < PRESETS.len() {
        let mut j = 0;
        while j < PRESETS[i].len() {
            masks[i] |= 1 << PRESETS[i][j];
            j += 1;
        }
        i += 1;
    }
    masks
};

#[inline(never)]
pub(super) fn intervals(scale: usize) -> &'static [u8] {
    const START: [u8; PRESETS.len() + 1] = {
        let mut start = [0; PRESETS.len() + 1];
        let mut i = 0;
        while i < PRESETS.len() {
            start[i + 1] = start[i] + PRESETS[i].len() as u8;
            i += 1;
        }
        start
    };
    const DATA: [u8; START[PRESETS.len()] as usize] = {
        let mut data = [0; START[PRESETS.len()] as usize];
        let mut i = 0;
        while i < PRESETS.len() {
            let mut j = 0;
            while j < PRESETS[i].len() {
                data[START[i] as usize + j] = PRESETS[i][j];
                j += 1;
            }
            i += 1;
        }
        data
    };
    &DATA[START[scale] as usize..START[scale + 1] as usize]
}
