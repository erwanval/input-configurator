//! `ic-sim`: records device descriptions and plays simulated devices (ADR 0012).

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use ic_sim::description::Description;
use ic_sim::description::unhex;
use ic_sim::live::Live;
use ic_sim::{client, guard, gui_record, gui_request, gui_stream, record, scenario, settle, watch};

const HELP: &str = "\
ic-sim <command>

  record <vid>:<pid> [--phys-prefix <p>] [--out <file>]
      Write a device description of a connected device. Read-only: no event is read and
      the serial isn't recorded. Safe on a desktop.
  play <scenario.toml>
      Create simulated devices and play the scenario's steps.            (test VMs only)
  create <description.toml> [--port <usb port path>] [--seconds <n>]
      Create one simulated device until killed or for n seconds.        (test VMs only)
  watch <phys prefix> [--for-ms <n>] [--times on]
      Print the key events of simulated nodes (ic-sim/…) or of the service's own virtual
      devices (input-configurator/…) for n ms (default 2000); with --times on, each with
      its kernel timestamp (µs, monotonic).                              (test VMs only)
  gui-stream [--for-ms <n>]
      Connect to the service as the GUI and print its keystroke streams (physical inputs and
      what it emits) for n ms (default 2000).                            (test VMs only)
  gui-record [--for-ms <n>] [--focus <from-ms>-<to-ms>] [--close <yes>]
      Connect to the service as the GUI, start its recorder, stop it after n ms (default
      2000) and print the recorded macro; with --focus, the window has focus between those
      times; with --close yes, the GUI goes away instead of pressing Stop. (test VMs only)
  gui-request '<json request>'...
      Connect to the service as the GUI, send each request (the IPC's JSON, e.g.
      '{\"forget-slot\":{\"slot\":\"xbox-one-controller/1\"}}' or '\"all-devices\"') in turn
      and print each answer as one JSON line (errors as `error: {…}`). (test VMs only)
  settle [--count <n>]
      Create a virtual device like the service's n times (default 20) and print how long
      KWin takes to open each one.                                       (test VMs only)
  hid <phys> write <hex> | read | feature <hex> [--read-ms <n>]
      Talk to a simulated hidraw node (phys ic-sim/<port>/input<N>) as the service would:
      write an output report and print the input reports of the next n ms (default 200);
      only print them; or set a feature report and get one of the same length (report
      number first).                                                     (test VMs only)
  rumble <phys> [--ms <n>]
      Upload a rumble effect to a simulated node with force feedback, play it once for n ms
      (default 300) and erase it, as a game would.                       (test VMs only)
  check-vm
      Say whether this machine counts as a test VM.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["record", ids, rest @ ..] => cmd_record(ids, rest),
        ["play", path] => match in_vm().and_then(|()| scenario::Scenario::load(Path::new(path))) {
            Ok(s) => {
                let desktops = scenario::session_desktops();
                match s.desktop.as_deref() {
                    Some(_) if desktops.is_empty() => {
                        Err("the scenario names a desktop, and this session's isn't known".into())
                    }
                    Some(want) if !scenario::runs_on(want, &desktops) => {
                        println!(
                            "skipped: for {want} only, and this session is {}",
                            desktops.join(":")
                        );
                        return ExitCode::from(scenario::SKIPPED);
                    }
                    _ => s.play(&desktops),
                }
            }
            Err(e) => Err(e),
        },
        ["create", path, rest @ ..] => in_vm().and_then(|()| cmd_create(path, rest)),
        ["watch", prefix, rest @ ..] => in_vm().and_then(|()| {
            let ms = option(rest, "--for-ms")?
                .map(|s| s.parse::<u64>().map_err(|_| format!("bad --for-ms {s}")))
                .transpose()?
                .unwrap_or(2000);
            let times = option(rest, "--times")? == Some("on");
            watch::watch(prefix, ms, times)
        }),
        ["gui-stream", rest @ ..] => in_vm().and_then(|()| {
            let ms = option(rest, "--for-ms")?
                .map(|s| s.parse::<u64>().map_err(|_| format!("bad --for-ms {s}")))
                .transpose()?
                .unwrap_or(2000);
            gui_stream::gui_stream(ms)
        }),
        ["gui-record", rest @ ..] => in_vm().and_then(|()| {
            let for_ms = option(rest, "--for-ms")?
                .map(|s| s.parse::<u64>().map_err(|_| format!("bad --for-ms {s}")))
                .transpose()?
                .unwrap_or(2000);
            let focus = option(rest, "--focus")?
                .map(|s| {
                    let (a, b) = s.split_once('-').ok_or(format!("bad --focus {s}"))?;
                    Ok::<_, String>((
                        a.parse().map_err(|_| format!("bad --focus {s}"))?,
                        b.parse().map_err(|_| format!("bad --focus {s}"))?,
                    ))
                })
                .transpose()?;
            let close = option(rest, "--close")?.is_some_and(|v| v == "yes");
            gui_record::gui_record(&gui_record::Plan {
                for_ms,
                focus,
                close,
            })
        }),
        ["gui-request", requests @ ..] if !requests.is_empty() => {
            in_vm().and_then(|()| gui_request::gui_request(requests))
        }
        ["settle", rest @ ..] => in_vm().and_then(|()| {
            let n = option(rest, "--count")?
                .map(|s| s.parse::<u32>().map_err(|_| format!("bad --count {s}")))
                .transpose()?
                .unwrap_or(20);
            settle::settle(n)
        }),
        ["hid", phys, cmd, rest @ ..] => in_vm().and_then(|()| {
            let (data, opts) = match rest {
                [d, opts @ ..] if !d.starts_with("--") => (Some(unhex(d)?), opts),
                opts => (None, opts),
            };
            let ms = option(opts, "--read-ms")?
                .map(|s| s.parse::<u64>().map_err(|_| format!("bad --read-ms {s}")))
                .transpose()?
                .unwrap_or(200);
            client::hid(phys, cmd, data.as_deref(), ms)
        }),
        ["rumble", phys, rest @ ..] => in_vm().and_then(|()| {
            let ms = option(rest, "--ms")?
                .map(|s| s.parse::<u16>().map_err(|_| format!("bad --ms {s}")))
                .transpose()?
                .unwrap_or(300);
            client::rumble(phys, ms)
        }),
        ["check-vm"] => guard::check().map(|why| println!("{why}")),
        [] | ["help"] | ["--help"] | ["-h"] => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!("unknown command\n\n{HELP}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ic-sim: {e}");
            ExitCode::FAILURE
        }
    }
}

fn in_vm() -> Result<(), String> {
    guard::check().map(|_| ())
}

/// `--name value` pairs after the positional arguments.
fn option<'a>(rest: &[&'a str], name: &str) -> Result<Option<&'a str>, String> {
    let mut it = rest.iter();
    let mut found = None;
    while let Some(a) = it.next() {
        let value = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        if !a.starts_with("--") {
            return Err(format!("unexpected `{a}`"));
        }
        if *a == name {
            found = Some(*value);
        }
    }
    Ok(found)
}

fn cmd_record(ids: &str, rest: &[&str]) -> Result<(), String> {
    let (vid, pid) = ids
        .split_once(':')
        .and_then(|(v, p)| {
            Some((
                u16::from_str_radix(v, 16).ok()?,
                u16::from_str_radix(p, 16).ok()?,
            ))
        })
        .ok_or("expected <vid>:<pid> in hex, e.g. 1532:0067")?;
    let desc = record::record(vid, pid, option(rest, "--phys-prefix")?)?;
    let text = desc.to_toml(&format!(
        "Device description recorded with `ic-sim record {ids}` from a real device (ADR 0012).\n\
         Serials are never recorded. Reviewed by the author before it's tracked."
    ));
    Description::parse(&text)
        .map_err(|e| format!("the recorded description doesn't parse: {e}"))?;
    match option(rest, "--out")? {
        Some(out) => std::fs::write(out, text).map_err(|e| format!("{out}: {e}")),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn cmd_create(path: &str, rest: &[&str]) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let desc = Description::parse(&text).map_err(|e| format!("{path}: {e}"))?;
    let port = option(rest, "--port")?.unwrap_or("1-9");
    let seconds = option(rest, "--seconds")?
        .map(|s| s.parse::<u64>().map_err(|_| format!("bad --seconds {s}")))
        .transpose()?;
    let dev = Live::create(&desc, port)?;
    println!(
        "{}: {} (phys ic-sim/{port}/…)",
        desc.name,
        dev.sysnames().join(" ")
    );
    match seconds {
        Some(s) => std::thread::sleep(Duration::from_secs(s)),
        None => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
    }
    Ok(())
}
