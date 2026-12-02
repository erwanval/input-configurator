//! The build hash in the helper's hello (ADR 0021): FNV-1a over its own source and
//! `helper-proto`'s, so two builds of the same source say the same thing.

use std::fs;
use std::path::Path;

fn main() {
    let mut files = Vec::new();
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
    files.push(Path::new("Cargo.toml").to_path_buf());
    println!("cargo:rerun-if-changed=Cargo.toml");
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    // A test build (simulated pads) never says the same as a release build.
    if std::env::var_os("CARGO_FEATURE_SIMULATED_DEVICES").is_some() {
        h ^= 1;
    }
    for f in files {
        let name = f.to_string_lossy().into_owned();
        let data = fs::read(&f).expect("source file");
        for b in name.bytes().chain([0]).chain(data).chain([0]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    println!("cargo:rustc-env=IC_HELPER_BUILD={h:016x}");
}
