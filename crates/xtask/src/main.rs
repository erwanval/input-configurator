//! `cargo xtask <command>`: the one entry point for tests and checks (ADR 0012, 0020).

mod codes;
mod deps;
mod release;
mod vm;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const HELP: &str = "\
cargo xtask <command>

  test <layer>     run one test layer (ADR 0012):
                     1  engine and pure crates, no devices
                     2  simulated devices, in the test VMs (below)
                     3  headless GUI (Slint testing backend)
                     5  system tests, in the test VMs (below)
  check-deps       the dependency rules of ADR 0013
  ci               everything CI runs: fmt, clippy, test 1, test 3, check-deps, deny
  gen-codes [hdr]  regenerate crates/codes/src/generated.rs from the kernel's
                   input-event-codes.h (default /usr/include/linux/input-event-codes.h)
";

/// The GUI package: excluded from layer 1, alone in layer 3.
const GUI: &str = "input-configurator";

type Result<T = ()> = std::result::Result<T, String>;

fn help() -> String {
    format!(
        "{HELP}\nReleases (ADR 0020, 0023):\n{}\nTest VMs (ADR 0012, the test-vm skill):\n{}",
        release::HELP,
        vm::HELP
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["test", "2", rest @ ..] => vm::test(2, rest),
        ["test", "5", rest @ ..] => vm::test(5, rest),
        ["test", layer] => test(layer),
        ["vm", rest @ ..] => vm::command(rest),
        ["check-deps"] => deps::check(&root()),
        ["ci"] => ci(),
        ["release-key"] => release::key(),
        ["release", version] => release::release(version),
        ["publish", version] => release::publish(version),
        ["release-test", rest @ ..] => release::release_test(rest),
        ["gen-codes"] => codes::generate(&root(), Path::new(codes::DEFAULT_HEADER)),
        ["gen-codes", header] => codes::generate(&root(), Path::new(header)),
        [] | ["help"] | ["--help"] | ["-h"] => {
            print!("{}", help());
            Ok(())
        }
        _ => Err(format!("unknown command: {}\n\n{}", args.join(" "), help())),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn test(layer: &str) -> Result {
    match layer {
        // The drawings feature is the GUI's: tested here too, as a pure crate.
        "1" => cargo(&["test", "--workspace", "--exclude", GUI])
            .and_then(|()| cargo(&["test", "-p", "ic-definitions", "--features", "drawings"])),
        "3" => cargo(&["test", "-p", GUI]),
        "4" => Err("layer 4 (a virtual KWin) isn't built yet (ADR 0012)".into()),
        _ => Err(format!("no test layer {layer}; layers are 1 to 5")),
    }
}

fn ci() -> Result {
    let steps: &[(&str, &dyn Fn() -> Result)] = &[
        ("fmt", &|| cargo(&["fmt", "--all", "--check"])),
        ("clippy", &|| {
            cargo(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])
        }),
        ("clippy drawings", &|| {
            cargo(&[
                "clippy",
                "-p",
                "ic-definitions",
                "--features",
                "drawings",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])
        }),
        ("test 1", &|| test("1")),
        ("test 3", &|| test("3")),
        ("check-deps", &|| deps::check(&root())),
        ("deny", &|| cargo(&["deny", "--all-features", "check"])),
    ];
    for (name, step) in steps {
        eprintln!("xtask ci: {name}");
        step().map_err(|e| format!("{name}: {e}"))?;
    }
    eprintln!("xtask ci: all passed");
    Ok(())
}

/// The workspace root (xtask lives in `crates/xtask`).
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/xtask has two parents")
        .to_path_buf()
}

/// Runs the same cargo that runs xtask, from the workspace root.
fn cargo(args: &[&str]) -> Result {
    let status = Command::new(cargo_bin())
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status})", args.join(" ")))
    }
}

fn cargo_output(args: &[&str]) -> Result<String> {
    let out = Command::new(cargo_bin())
        .args(args)
        .current_dir(root())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`cargo {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn cargo_bin() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}
