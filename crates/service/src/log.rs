//! Logging to the journal (ADR 0019): standard error, each line prefixed with the `<N>` priority
//! systemd reads, only when standard error really is the journal stream; plain lines in a terminal.
//! `IC_LOG=<level>` sets the level (default `info`).
//!
//! Never log input: no codes, values or key names, only devices, nodes, roles, counts and timings.

use std::fmt;
use std::str::FromStr;

use tracing::{Event, Level, Subscriber};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

struct Journal {
    prefix: bool,
}

impl<S, N> FormatEvent<S, N> for Journal
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let priority = match *event.metadata().level() {
            Level::ERROR => 3,
            Level::WARN => 4,
            Level::INFO => 6,
            Level::DEBUG | Level::TRACE => 7,
        };
        let mut text = String::new();
        ctx.field_format()
            .format_fields(Writer::new(&mut text), event)?;
        // Every line keeps the priority: the journal reads each line as its own entry.
        for line in text.lines() {
            if self.prefix {
                write!(writer, "<{priority}>")?;
            }
            writeln!(writer, "{line}")?;
        }
        Ok(())
    }
}

/// systemd sets `JOURNAL_STREAM=<device>:<inode>` for the stream it connects standard error to.
/// Child processes inherit the variable (Plasma passes it to every app it starts, terminals
/// included), so it only counts when it names standard error itself.
fn stderr_is_journal() -> bool {
    let Some(var) = std::env::var_os("JOURNAL_STREAM") else {
        return false;
    };
    // SAFETY: fstat writes into a zeroed stat buffer.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(2, &mut st) } != 0 {
        return false;
    }
    names_stream(&var.to_string_lossy(), st.st_dev, st.st_ino)
}

fn names_stream(var: &str, dev: u64, ino: u64) -> bool {
    var.split_once(':')
        .and_then(|(d, i)| Some((d.parse::<u64>().ok()?, i.parse::<u64>().ok()?)))
        == Some((dev, ino))
}

pub fn init() {
    let level = std::env::var("IC_LOG")
        .ok()
        .and_then(|l| LevelFilter::from_str(&l).ok())
        .unwrap_or(LevelFilter::INFO);
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(level)
        // A failed write (journald restarted, a closed pipe) is dropped. Otherwise the library
        // reports it with `eprintln!` on the same broken stderr, which panics and, with
        // `panic = "abort"`, kills the service.
        .log_internal_errors(false)
        .event_format(Journal {
            prefix: stderr_is_journal(),
        })
        .init();
}

#[cfg(test)]
mod tests {
    #[test]
    fn journal_stream_must_name_stderr() {
        assert!(super::names_stream("12:47418", 12, 47418));
        assert!(!super::names_stream("12:47418", 12, 99));
        assert!(!super::names_stream("garbage", 12, 47418));
    }
}
