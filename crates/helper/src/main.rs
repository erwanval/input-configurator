//! `input-configurator-helper`: the root helper (ADR 0001). Built in ROADMAP M2.
//!
//! Its whole dependency tree is `helper-proto` and `rustix`, so it can be reviewed in full
//! (ADR 0013; checked by `cargo xtask check-deps`).

use std::process::ExitCode;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("--version") => {
            println!("input-configurator-helper {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("input-configurator-helper: not built yet (ROADMAP M2)");
            ExitCode::from(2)
        }
    }
}
