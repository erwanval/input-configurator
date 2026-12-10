//! `input-configurator-service --test-grab <VID:PID> <interface>` (ROADMAP M0): one node passed
//! through to its device's virtual device, for the author's hardware checklist.
//!
//! - The node is chosen by VID:PID and USB interface, never by name; anything ambiguous (two
//!   such devices, sibling nodes on the interface) is refused (`AGENTS.md` Safety).
//! - Every keyboard is read for the emergency stop, the grabbed node included.
//! - It stops on Pause (any keyboard), on the emergency stop, on Ctrl+C or SIGTERM, and after
//!   60 s; a separate timer ends the process 2 s later whatever happens, which releases the grab.
//! - It runs apart from the service and never touches the state file.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ic_core::engine::{Engine, Input, NodePlan, PauseReason, REL_HWHEEL_HI_RES, REL_WHEEL_HI_RES};
use ic_core::session::{Request, Session};
use ic_definitions::VirtualDevice;
use ic_model::config::Config;

use crate::devices::{self, NodeKind};
use crate::engine_thread::{self, Command, Report};
use crate::safety::{Clock, Heartbeat, Safety};
use crate::{device_thread, log, nodes, razer_thread, reader};

const LIMIT_SECS: u64 = 60;
/// The hard timer's exit status.
const HARD_TIMEOUT_EXIT: i32 = 4;

static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::Relaxed);
}

pub fn run(args: &[&str]) -> ExitCode {
    match parse(args).and_then(|(vid, pid, iface, secs)| grab(vid, pid, iface, secs)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("input-configurator-service: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `<VID:PID> <interface> [--seconds <n>]`, n at most 60.
fn parse(args: &[&str]) -> Result<(u16, u16, u8, u64), String> {
    let usage = "--test-grab <VID:PID> <interface> [--seconds <1-60>]";
    let (ids, iface, rest) = match args {
        [ids, iface, rest @ ..] => (*ids, *iface, rest),
        _ => return Err(format!("usage: {usage}")),
    };
    let (vid, pid) = ids
        .split_once(':')
        .and_then(|(v, p)| {
            Some((
                u16::from_str_radix(v, 16).ok()?,
                u16::from_str_radix(p, 16).ok()?,
            ))
        })
        .ok_or("expected <VID:PID> in hex, e.g. 046d:c335")?;
    let iface: u8 = iface
        .parse()
        .map_err(|_| format!("`{iface}`: the interface is a number, e.g. 0"))?;
    let secs = match rest {
        [] => LIMIT_SECS,
        ["--seconds", n] => n
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=LIMIT_SECS).contains(n))
            .ok_or(format!("--seconds takes 1 to {LIMIT_SECS}"))?,
        _ => return Err(format!("usage: {usage}")),
    };
    Ok((vid, pid, iface, secs))
}

fn grab(vid: u16, pid: u16, iface: u8, secs: u64) -> Result<ExitCode, String> {
    log::init();
    let all = devices::group(
        devices::scan().map_err(|e| format!("can't read udev: {e}"))?,
        cfg!(feature = "simulated-devices"),
    );
    let listed: Vec<&devices::Device> = all.iter().filter(|d| d.listed).collect();
    let matching: Vec<usize> = (0..listed.len())
        .filter(|&i| listed[i].vid == vid && listed[i].pid == pid)
        .collect();
    let index = match matching.as_slice() {
        [i] => *i,
        [] => return Err(format!("no device {vid:04x}:{pid:04x} is connected")),
        _ => {
            return Err(format!(
                "{} devices {vid:04x}:{pid:04x} are connected: unplug all but one",
                matching.len()
            ));
        }
    };
    let device = listed[index];
    let targets: Vec<&devices::Node> = device
        .nodes
        .iter()
        .filter(|n| n.raw.kind == NodeKind::Event && n.interface == Some(iface))
        .collect();
    let target = match targets.as_slice() {
        [n] => *n,
        [] => {
            return Err(format!(
                "{} has no event node on interface {iface}",
                device.name
            ));
        }
        many => {
            let list: Vec<&str> = many.iter().map(|n| n.raw.devnode.as_str()).collect();
            return Err(format!(
                "{} has {} event nodes on interface {iface} ({}): one node at a time only",
                device.name,
                many.len(),
                list.join(", ")
            ));
        }
    };

    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
    std::thread::Builder::new()
        .name("hard-timeout".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(secs + 2));
            eprintln!(
                "input-configurator-service: hard timeout: exiting, the kernel releases the grab"
            );
            // SAFETY: ends the process at once.
            unsafe { libc::_exit(HARD_TIMEOUT_EXIT) };
        })
        .map_err(|e| e.to_string())?;

    let clock = Arc::new(Clock::new());
    // Nothing to save on a forced exit: `--test-grab` has no state.
    let safety = Safety::spawn(clock.clone(), || {}).map_err(|e| e.to_string())?;
    let (cmd_tx, cmd_rx) = crossbeam_channel::bounded(256);
    let (ev_tx, ev_rx) = crossbeam_channel::bounded(4096);
    let (em_tx, em_rx) = crossbeam_channel::bounded(1);
    let (rep_tx, reports) = async_channel::bounded(256);
    let (pause_tx, pause_rx) = crossbeam_channel::bounded(1);
    // No vendor node here: the device thread only keeps the engine thread's interface whole.
    let hid = device_thread::spawn(ev_tx.clone(), async_channel::bounded(1).0)
        .map_err(|e| e.to_string())?;
    let razer = razer_thread::spawn(async_channel::bounded(1).0).map_err(|e| e.to_string())?;
    let reader = reader::spawn(reader::Setup {
        events: ev_tx,
        emergency: em_tx,
        safety: safety.clone(),
        clock: clock.clone(),
        heartbeat: Arc::new(Heartbeat::default()),
        pause_key: Some(pause_tx),
    })
    .map_err(|e| e.to_string())?;
    engine_thread::spawn(
        Session::new(
            Engine::new(None, engine_thread::seed()),
            Arc::new(Config::default()),
            None,
            BTreeMap::new(),
        ),
        reader.clone(),
        engine_thread::Vendor { hid, razer },
        engine_thread::Channels {
            emergency: em_rx,
            events: ev_rx,
            commands: cmd_rx,
            reports: rep_tx,
            streams: async_channel::bounded(1).0,
            overflow: Arc::default(),
            latency: Arc::default(),
        },
        safety,
        clock,
        Arc::new(Heartbeat::default()),
    )
    .map_err(|e| e.to_string())?;

    // Every keyboard for the emergency stop, and the node to grab.
    let mut next = 1;
    let mut target_id = None;
    let target_device = index as u32 + 1;
    for (i, d) in listed.iter().enumerate() {
        let device_id = i as u32 + 1;
        for n in &d.nodes {
            let is_target = std::ptr::eq(n, target);
            if !is_target && !nodes::is_keyboard(&n.raw) {
                continue;
            }
            match nodes::attach(&n.raw, None, next, device_id, &reader, &cmd_tx) {
                Ok(_) => {
                    if is_target {
                        target_id = Some(next);
                    }
                }
                Err(e) if is_target => return Err(format!("{}: {e}", n.raw.devnode)),
                Err(e) => eprintln!("{}: {e} (not read for the emergency stop)", n.raw.devnode),
            }
            next += 1;
        }
    }
    let node = target_id.expect("the target was attached");
    let identity = VirtualDevice::for_device(&device.name, &device.type_id, 1, vid, pid);
    let virtual_name = identity.name.clone();
    let _ = cmd_tx.try_send(Command::Device {
        id: target_device,
        identity,
        pad: None,
    });
    let _ = cmd_tx.try_send(Command::input(Input::Node {
        node,
        device: target_device,
        plan: NodePlan::pass_through(
            target.raw.rel.has(REL_WHEEL_HI_RES),
            target.raw.rel.has(REL_HWHEEL_HI_RES),
        ),
    }));
    println!(
        "Grabbing {} {} (interface {iface}) for {secs} s. Stop: Pause, hold Ctrl+Alt+Backspace \
         for 2 s (emergency stop), or Ctrl+C.",
        device.name, target.raw.devnode
    );

    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut failed = false;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let mut stop = false;
        while let Ok(r) = reports.try_recv() {
            match r {
                Report::Waiting(..) => println!("waiting for you to release the keys held on it"),
                Report::Grabbed(_) => {
                    println!("grabbed: its events now come from \"{virtual_name}\"")
                }
                Report::GrabFailed(_, why) => {
                    println!("can't grab it: {why}");
                    failed = true;
                    stop = true;
                }
                Report::Paused(Some(PauseReason::EmergencyStop)) => {
                    println!("emergency stop: everything released");
                    stop = true;
                }
                _ => {}
            }
        }
        if pause_rx.try_recv().is_ok() {
            println!("Pause: stopping");
            stop = true;
        }
        if SIGNALLED.load(Ordering::Relaxed) {
            println!("signal: stopping");
            stop = true;
        }
        if Instant::now() >= deadline {
            println!("time's up ({secs} s): stopping");
            stop = true;
        }
        if stop {
            break;
        }
    }
    let (done, wait) = async_channel::bounded(1);
    let _ = cmd_tx.try_send(Command::Do {
        request: Request::Engine(Input::Exit),
        done: Some(done),
    });
    let until = Instant::now() + Duration::from_secs(2);
    while wait.try_recv().is_err() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("released");
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn arguments() {
        assert_eq!(parse(&["046d:c335", "1"]), Ok((0x046d, 0xc335, 1, 60)));
        assert_eq!(
            parse(&["1532:0067", "2", "--seconds", "5"]),
            Ok((0x1532, 0x0067, 2, 5))
        );
        assert!(parse(&["1532:0067", "2", "--seconds", "61"]).is_err());
        assert!(parse(&["Razer", "2"]).is_err());
        assert!(parse(&["1532:0067", "if2"]).is_err());
        assert!(parse(&["1532:0067"]).is_err());
    }
}
