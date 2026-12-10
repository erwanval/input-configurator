//! Sets `IC_PUBLIC_KEY`: the release key's public half from `data/release/minisign.pub`, or the
//! test key that `IC_TEST_PUBLIC_KEY` holds (ADR 0020, amendment of 2026-12-10). The helper's
//! `build.rs` reads it the same way.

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
    println!("cargo:rerun-if-changed={KEY_FILE}");
    println!("cargo:rerun-if-env-changed=IC_TEST_PUBLIC_KEY");
    let key = match std::env::var("IC_TEST_PUBLIC_KEY") {
        Ok(k) if !k.trim().is_empty() => key_of(&k),
        _ => key_of(&std::fs::read_to_string(KEY_FILE).unwrap_or_default()),
    };
    println!("cargo:rustc-env=IC_PUBLIC_KEY={key}");
}
