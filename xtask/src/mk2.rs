// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Anthony Hofmeister

use super::{DeviceCfg, artifact_metadata, run, write_manifest};
use std::{error::Error, fs, path::Path};

const SLOT: usize = 50 * 1024;
const STUB: usize = 2 * 1024;
const CHECK: usize = 0x128;

fn assemble(lower: &mut [u8], upper: &[u8], installer: &mut Vec<u8>) -> Result<(), &'static str> {
    if !(0x144..=SLOT).contains(&lower.len())
        || !(0x144..=STUB).contains(&installer.len())
        || !(4..=SLOT - STUB).contains(&upper.len())
        || upper.len() % 4 != 0
    {
        return Err("invalid MK2 image size");
    }
    let mut crc = !0u32;
    for &byte in upper {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    for image in [lower, installer.as_mut_slice()] {
        if image[CHECK..CHECK + 8] != [0; 8] || &image[0x134..0x138] != b"Main" {
            return Err("unexpected MK2 image header");
        }
        image[CHECK..CHECK + 4].copy_from_slice(&(upper.len() as u32).to_le_bytes());
        image[CHECK + 4..CHECK + 8].copy_from_slice(&(!crc).to_le_bytes());
    }
    installer.resize(STUB, 0xff);
    installer.extend_from_slice(upper);
    Ok(())
}

pub(super) fn package(
    repo: &Path,
    cfg: &DeviceCfg,
    version: &str,
    elf: &Path,
    objcopy: &Path,
) -> Result<(), Box<dyn Error>> {
    let dir = repo.join("build").join(cfg.device);
    let stub = repo.join("target/mk2-installer.elf");
    run(
        "rustc",
        &[
            "--edition",
            "2024",
            "--target",
            cfg.target_triple,
            "-C",
            "opt-level=z",
            "-C",
            "panic=abort",
            "-C",
            "link-arg=-Tsrc/sys/driver/launchpad-mk2/installer.x",
            "src/sys/driver/launchpad-mk2/installer.rs",
            "-o",
            &stub.to_string_lossy(),
        ],
        repo,
    )?;
    let extract = |input: &Path, section: &str, name: &str| -> Result<Vec<u8>, Box<dyn Error>> {
        let path = repo.join("target").join(name);
        run(
            &objcopy.to_string_lossy(),
            &[
                "-O",
                "binary",
                section,
                &input.to_string_lossy(),
                &path.to_string_lossy(),
            ],
            repo,
        )?;
        Ok(fs::read(path)?)
    };
    let mut installer = extract(&stub, "--strip-debug", "mk2-installer.bin")?;
    let mut lower = extract(elf, "--remove-section=.upper", "mk2-lower.bin")?;
    let upper = extract(elf, "--only-section=.upper", "mk2-upper.bin")?;
    assemble(&mut lower, &upper, &mut installer)?;
    fs::write(dir.join("upper.bin"), &upper)?;
    // CoreEMU loads fw.bin at 0x08003400. Only send the two SysEx images to hardware.
    let mut emulator = lower.clone();
    emulator.resize(0x10000 - 0x3400, 0xff);
    emulator.extend_from_slice(&upper);
    let firmware = dir.join("fw.bin");
    fs::write(&firmware, emulator)?;
    let mut artifacts = vec![artifact_metadata(repo, &firmware, "fw.bin".to_owned())?];
    for (name, data, ver) in [
        ("01-install", installer.as_slice(), "998"),
        ("02-core", lower.as_slice(), version),
    ] {
        let bin = dir.join(format!("{name}.bin"));
        let syx = dir.join(format!("{name}.syx"));
        fs::write(&bin, data)?;
        run(
            "python3",
            &[
                "tools/syxtool.py",
                "--to-syx",
                cfg.syx_product,
                ver,
                &bin.to_string_lossy(),
                &syx.to_string_lossy(),
            ],
            repo,
        )?;
        artifacts.push(artifact_metadata(repo, &syx, format!("{name}.syx"))?);
        // Release automation publishes build/*.syx. Preserve the installation order.
        let release_name = format!("{}-{name}.syx", cfg.artifact_stem);
        let release = repo.join("build").join(&release_name);
        fs::copy(&syx, &release)?;
        artifacts.push(artifact_metadata(repo, &release, release_name)?);
    }
    write_manifest(repo, cfg, version, &artifacts)?;
    let lower_free = SLOT - lower.len();
    let upper_free = SLOT - STUB - upper.len();
    println!(
        "MK2 lower {}/{} bytes ({lower_free} free), upper {}/{} bytes ({upper_free} free), {} bytes free in total.",
        lower.len(),
        SLOT,
        upper.len(),
        SLOT - STUB,
        lower_free + upper_free,
    );
    println!(
        "Install 01-install.syx then 02-core.syx from {}.",
        dir.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn header() -> Vec<u8> {
        let mut bytes = vec![0; 0x144];
        bytes[0x134..0x138].copy_from_slice(b"Main");
        bytes
    }

    #[test]
    fn pack_maximum_payload_and_matching_checks() {
        let mut lower = header();
        lower.resize(SLOT, 0);
        let mut installer = header();
        let upper = vec![0x42; SLOT - STUB];
        assemble(&mut lower, &upper, &mut installer).unwrap();
        assert_eq!(installer.len(), SLOT);
        assert_eq!(&installer[STUB..], upper);
        assert_eq!(installer[CHECK..CHECK + 8], lower[CHECK..CHECK + 8]);
        assert_eq!(&lower[CHECK..CHECK + 4], &49152u32.to_le_bytes());
        assert_eq!(&lower[CHECK + 4..CHECK + 8], &0x714a0485u32.to_le_bytes());
    }

    #[test]
    fn reject_invalid_parts() {
        for n in [0, 3, 7, SLOT - STUB + 4] {
            assert!(assemble(&mut header(), &vec![0; n], &mut header()).is_err());
        }
        let mut large = header();
        large.resize(SLOT + 1, 0);
        assert!(assemble(&mut large, &[0; 4], &mut header()).is_err());
        assert!(assemble(&mut header(), &[0; 4], &mut large).is_err());
        assert!(assemble(&mut header(), &[0; 4], &mut vec![0; STUB]).is_err());
    }
}
