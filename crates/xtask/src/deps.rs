//! `cargo xtask check-deps`: the dependency rules of ADR 0013.

use std::path::Path;

use crate::{Result, cargo_output};

/// Crates that do no I/O: no threads, files, sockets, clock or printing.
const PURE: &[&str] = &[
    "ic-codes",
    "ic-model",
    "ic-definitions",
    "ic-core",
    "ic-ipc",
    "ic-helper-proto",
];

/// Crates a pure crate's tree must not contain: device, OS and async libraries.
const IO_CRATES: &[&str] = &[
    "udev",
    "evdev",
    "libc",
    "nix",
    "rustix",
    "mio",
    "polling",
    "async-io",
    "tokio",
    "zbus",
    "ksni",
    "crossbeam-channel",
];

/// Prefixes of GUI crates the service's tree must not contain.
const GUI_CRATES: &[&str] = &[
    "slint",
    "i-slint-",
    "winit",
    "wayland-",
    "fontique",
    "femtovg",
    "skia",
    "accesskit",
    "smithay-client-toolkit",
    "glutin",
    "xkbcommon",
    "rfd",
];

/// Everything the helper's tree may contain (its own crates, `rustix`, `minisign-verify` and
/// their dependencies; ADR 0013 and its amendment of 2026-12-10).
const HELPER_ALLOWED: &[&str] = &[
    "input-configurator-helper",
    "ic-helper-proto",
    "rustix",
    "minisign-verify",
    "bitflags",
    "linux-raw-sys",
    "libc",
    "errno",
];

/// Words that mean I/O in a pure crate's source. `fs::` etc. also catch grouped imports
/// (`use std::{fs, thread}` then `fs::read`).
const IO_WORDS: &[&str] = &[
    "fs::",
    "net::",
    "thread::",
    "process::",
    "env::",
    "io::stdin",
    "io::stdout",
    "io::stderr",
    "Instant",
    "SystemTime",
    "File",
    "UnixStream",
    "UnixListener",
    "TcpStream",
    "print!",
    "println!",
    "eprint!",
    "eprintln!",
];

pub fn check(root: &Path) -> Result {
    let mut errors = Vec::new();

    let service = tree("input-configurator-service", &["--all-features"])?;
    for p in &service {
        if GUI_CRATES.iter().any(|g| p.starts_with(g)) {
            errors.push(format!("service depends on GUI crate {p}"));
        }
    }

    let helper = tree(
        "input-configurator-helper",
        &["--all-features", "--target", "x86_64-unknown-linux-musl"],
    )?;
    for p in &helper {
        if !HELPER_ALLOWED.contains(&p.as_str()) {
            errors.push(format!(
                "helper depends on {p}, outside helper-proto, rustix and minisign-verify"
            ));
        }
    }

    for krate in PURE {
        for p in tree(krate, &["--all-features"])? {
            if IO_CRATES.contains(&p.as_str()) {
                errors.push(format!("{krate} (no I/O) depends on {p}"));
            }
        }
        let dir = root
            .join("crates")
            .join(krate.trim_start_matches("ic-"))
            .join("src");
        scan_for_io(krate, &dir, &mut errors)?;
    }

    if errors.is_empty() {
        eprintln!(
            "check-deps: service ({} crates), helper ({}), {} pure crates: ok",
            service.len(),
            helper.len(),
            PURE.len()
        );
        Ok(())
    } else {
        Err(format!(
            "dependency rules broken (ADR 0013):\n  {}",
            errors.join("\n  ")
        ))
    }
}

/// Package names in a crate's normal dependency tree (itself included).
fn tree(package: &str, extra: &[&str]) -> Result<Vec<String>> {
    let mut args = vec![
        "tree", "-p", package, "-e", "normal", "--prefix", "none", "--format", "{p}",
    ];
    args.extend_from_slice(extra);
    let out = cargo_output(&args)?;
    let mut names: Vec<String> = out
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn scan_for_io(krate: &str, dir: &Path, errors: &mut Vec<String>) -> Result {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            scan_for_io(krate, &path, errors)?;
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for word in IO_WORDS {
                if contains_word(code, word) {
                    errors.push(format!(
                        "{krate} (no I/O) uses `{word}` at {}:{}",
                        path.display(),
                        n + 1
                    ));
                }
            }
        }
    }
    Ok(())
}

/// `word` in `line`, not preceded by an identifier character (so `Profile` doesn't match `File`).
fn contains_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(i, _)| {
        let before = line[..i].chars().next_back();
        let after = line[i + word.len()..].chars().next();
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        !before.is_some_and(ident) && (word.ends_with(['!', ':']) || !after.is_some_and(ident))
    })
}

#[cfg(test)]
mod tests {
    use super::contains_word;

    #[test]
    fn words() {
        assert!(contains_word("use std::fs::read;", "fs::"));
        assert!(contains_word("let f = File::open(p);", "File"));
        assert!(!contains_word("struct ProfileFile;", "File"));
        assert!(!contains_word("let files = 1;", "File"));
        assert!(contains_word("    println!(\"x\")", "println!"));
        assert!(!contains_word("    eprintln!(\"x\")", "println!"));
    }
}
