//! `ic-sim settle`: how long KWin takes to start reading a new virtual device (ROADMAP M1: the
//! settle delay before a node is grabbed for it, `SPEC.md` §5.2 Virtual devices). Events written
//! before KWin opens the device's event node never reach it. KWin's open files can't be read
//! (`kwin_wayland` has a file capability, so `/proc/<pid>/fd` is root's), so the measure is the
//! time from creating the device to KWin's `deviceAdded` D-Bus signal for its node, which KWin
//! sends once libinput has opened it. It also prints when udev finished processing the node,
//! which is when the compositor learns of it. Test VMs only, in the Plasma session.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ic_definitions::VirtualDevice;

const TIMEOUT: Duration = Duration::from_secs(5);

pub fn settle(count: u32) -> Result<(), String> {
    let mut monitor = Command::new("stdbuf")
        .args([
            "-oL",
            "gdbus",
            "monitor",
            "--session",
            "--dest",
            "org.kde.KWin",
        ])
        .args(["--object-path", "/org/kde/KWin/InputDevice"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("gdbus monitor: {e}"))?;
    // udev's processed events: when the compositor's libinput learns of the device.
    let mut udev = Command::new("stdbuf")
        .args([
            "-oL",
            "udevadm",
            "monitor",
            "--udev",
            "--subsystem-match=input",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("udevadm monitor: {e}"))?;
    let (tx, rx) = mpsc::channel::<(Instant, String)>();
    for out in [
        monitor.stdout.take().ok_or("no gdbus output")?,
        udev.stdout.take().ok_or("no udevadm output")?,
    ] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send((Instant::now(), line)).is_err() {
                    return;
                }
            }
        });
    }
    std::thread::sleep(Duration::from_millis(500)); // gdbus subscribes
    // The service's own capability set (keys, buttons, relative axes, LEDs) under a name and
    // `phys` the service ignores.
    let id = VirtualDevice::for_device("Settle test", "settle-test", 1, 0x1234, 0x5678);
    let spec = ic_uinput::Spec {
        name: "Settle test (ic-sim)".into(),
        bus: id.bus,
        vendor: id.vid,
        product: id.pid,
        version: 1,
        phys: "ic-sim-settle/0".into(),
        keys: id.keys,
        rel: id.rel,
        leds: id.leds,
        ..ic_uinput::Spec::default()
    };
    let mut times = Vec::new();
    let mut gaps = Vec::new();
    for i in 0..count {
        while rx.try_recv().is_ok() {}
        let t0 = Instant::now();
        let dev = ic_uinput::Device::create(&spec).map_err(|e| format!("uinput: {e}"))?;
        let created = t0.elapsed();
        let node = event_node(&dev.syspath(), t0)?;
        let wanted = format!("deviceAdded ('{node}',)");
        let devpath = dev.syspath();
        let devpath = devpath.strip_prefix("/sys").unwrap_or(&devpath);
        let udev_add = format!("add      /{}/{node} (input)", devpath.display());
        let mut processed = None;
        // Both lines, in whatever order the two readers get them.
        let mut added = None;
        while added.is_none() || processed.is_none() {
            let left = TIMEOUT.saturating_sub(t0.elapsed());
            match rx.recv_timeout(left) {
                Ok((at, line)) if line.contains(&wanted) => added = Some(at - t0),
                Ok((at, line)) if line.starts_with("UDEV") && line.contains(&udev_add) => {
                    processed = Some(at - t0);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        match added {
            Some(t) => {
                let udev = processed.map_or("—".to_owned(), |u| format!("{:.1} ms", ms(u)));
                println!(
                    "run {i}: created in {:.1} ms, udev done after {udev}, KWin added {node} \
                     after {:.1} ms",
                    ms(created),
                    ms(t)
                );
                if let Some(u) = processed {
                    gaps.push(t.saturating_sub(u));
                }
                times.push(t);
            }
            None => println!("run {i}: no deviceAdded for {node} within {TIMEOUT:?}"),
        }
        let t = Instant::now();
        drop(dev);
        println!("  destroyed in {:.1} ms", ms(t.elapsed()));
        std::thread::sleep(Duration::from_millis(500));
    }
    let _ = monitor.kill();
    let _ = udev.kill();
    gaps.sort();
    if let (Some(min), Some(max)) = (gaps.first(), gaps.last()) {
        println!(
            "udev done to KWin added: min {:.1} ms, median {:.1} ms, max {:.1} ms",
            ms(*min),
            ms(gaps[gaps.len() / 2]),
            ms(*max)
        );
    }
    times.sort();
    if let (Some(min), Some(max)) = (times.first(), times.last()) {
        println!(
            "{} runs: min {:.1} ms, median {:.1} ms, max {:.1} ms",
            times.len(),
            ms(*min),
            ms(times[times.len() / 2]),
            ms(*max)
        );
    }
    Ok(())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The `eventN` under the device's sysfs folder, once the kernel has made it.
fn event_node(syspath: &Path, t0: Instant) -> Result<String, String> {
    loop {
        if let Ok(dir) = fs::read_dir(syspath) {
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("event") {
                    return Ok(name);
                }
            }
        }
        if t0.elapsed() > TIMEOUT {
            return Err(format!("{}: no event node", syspath.display()));
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}
