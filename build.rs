// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use std::env;
use std::fs;
use std::path::PathBuf;

#[path = "animations/pack.rs"]
mod boot;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(components_keyboard)");
    if env::var_os("CARGO_FEATURE_LAUNCHPAD_X").is_some()
        || env::var_os("CARGO_FEATURE_LAUNCHPAD_MINI_MK3").is_some()
    {
        println!("cargo:rustc-cfg=components_keyboard");
    }
    println!("cargo:rustc-check-cfg=cfg(corefs)");
    if [
        "LAUNCHPAD_X",
        "LAUNCHPAD_MINI_MK3",
        "LAUNCHPAD_PRO_MK3",
        "LAUNCHPAD_PRO",
        "LAUNCHPAD_MK2",
    ]
    .iter()
    .any(|name| env::var_os(format!("CARGO_FEATURE_{name}")).is_some())
    {
        println!("cargo:rustc-cfg=corefs");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());

    boot::generate(&out);

    if env::var_os("CARGO_FEATURE_LAUNCHPAD_X").is_some() {
        fs::copy("src/sys/driver/launchpad-x/memory.x", out.join("memory.x")).unwrap();
        fs::copy("src/sys/driver/launchpad-x/version.x", out.join("version.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-x/memory.x");
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-x/version.x");
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tversion.x");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    } else if env::var_os("CARGO_FEATURE_LAUNCHPAD_MINI_MK3").is_some() {
        fs::copy("src/sys/driver/launchpad-mini-mk3/memory.x", out.join("memory.x")).unwrap();
        fs::copy("src/sys/driver/launchpad-mini-mk3/version.x", out.join("version.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-mini-mk3/memory.x");
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-mini-mk3/version.x");
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tversion.x");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    } else if env::var_os("CARGO_FEATURE_LAUNCHPAD_MK2").is_some() {
        let dir = "src/sys/driver/launchpad-mk2";
        for file in ["memory.x", "version.x", "mk2.x"] {
            fs::copy(format!("{dir}/{file}"), out.join(file)).unwrap();
            println!("cargo:rerun-if-changed={dir}/{file}");
        }
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tversion.x");
        println!("cargo:rustc-link-arg-bins=-Tmk2.x");
    } else if env::var_os("CARGO_FEATURE_LAUNCHPAD_PRO").is_some() {
        fs::copy("src/sys/driver/launchpad-pro/memory.x", out.join("memory.x")).unwrap();
        fs::copy("src/sys/driver/launchpad-pro/version.x", out.join("version.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-pro/memory.x");
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-pro/version.x");
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tversion.x");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    } else if env::var_os("CARGO_FEATURE_LAUNCHPAD_PRO_MK3").is_some() {
        fs::copy("src/sys/driver/launchpad-pro-mk3/memory.x", out.join("memory.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-pro-mk3/memory.x");
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    } else if env::var_os("CARGO_FEATURE_LAUNCHPAD_S").is_some()
        || env::var_os("CARGO_FEATURE_LAUNCHPAD_MINI_MK1").is_some()
    {
        fs::copy("src/sys/driver/launchpad-s-and-mini/memory.x", out.join("memory.x")).unwrap();
        fs::copy("src/sys/driver/launchpad-s-and-mini/device.x", out.join("device.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-s-and-mini/memory.x");
        println!("cargo:rerun-if-changed=src/sys/driver/launchpad-s-and-mini/device.x");
        println!("cargo:rustc-link-arg-bins=--nmagic");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    }
}
