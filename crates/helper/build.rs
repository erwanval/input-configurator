//! The build hash in the helper's hello (ADR 0021): FNV-1a over its own source,
//! `helper-proto`'s, the units it installs and the public key it checks releases with, so two
//! builds of the same inputs say the same thing.
//!
//! Also sets `IC_PUBLIC_KEY`: the release key's public half from `data/release/minisign.pub`,
//! or the test key that `IC_TEST_PUBLIC_KEY` names (ADR 0020, amendment of 2026-12-10).

use std::fs;
use std::path::{Path, PathBuf};

const KEY_FILE: &str = "../../data/release/minisign.pub";

/// The base64 key line of a minisign `.pub` file; empty when it has none.
fn key_of(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("untrusted comment:"))
        .unwrap_or_default()
        .to_owned()
}

fn main() {
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["src", "../helper-proto/src"] {
        println!("cargo:rerun-if-changed={dir}");
        let mut names: Vec<_> = fs::read_dir(dir)
            .expect("source folder")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        names.sort();
        files.extend(names);
    }
    for f in [
        "Cargo.toml",
        "../../data/systemd/input-configurator-helper.service",
        "../../data/systemd/input-configurator-helper.socket",
    ] {
        println!("cargo:rerun-if-changed={f}");
        files.push(Path::new(f).to_path_buf());
    }
    println!("cargo:rerun-if-changed={KEY_FILE}");
    println!("cargo:rerun-if-env-changed=IC_TEST_PUBLIC_KEY");
    let key = match std::env::var("IC_TEST_PUBLIC_KEY") {
        Ok(k) if !k.trim().is_empty() => key_of(&k),
        _ => key_of(&fs::read_to_string(KEY_FILE).unwrap_or_default()),
    };
    println!("cargo:rustc-env=IC_PUBLIC_KEY={key}");

    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    // A test build (simulated pads) never says the same as a release build.
    if std::env::var_os("CARGO_FEATURE_SIMULATED_DEVICES").is_some() {
        h ^= 1;
    }
    let mut eat = |bytes: &[u8]| {
        for &b in bytes.iter().chain(&[0]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for f in files {
        // Names relative to the crate, so the build folder's path never changes the hash.
        eat(f.to_string_lossy().as_bytes());
        eat(&fs::read(&f).expect("source file"));
    }
    eat(key.as_bytes());
    println!("cargo:rustc-env=IC_HELPER_BUILD={h:016x}");
}
