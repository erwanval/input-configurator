//! A simulated device while it exists: its evdev nodes (uinput), its vendor hidraw nodes (uhid)
//! answered by its fake firmware, and the force-feedback requests its nodes receive. Threads
//! answer the kernel's requests while the scenario plays its steps; they stop when the device
//! is removed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use ic_codes::EventType;
use ic_uinput::{EV_FF, EV_KEY, EV_MSC, EV_UINPUT, Event, FF_GAIN, FfRequest};

use crate::description::{Description, ff_name, unhex};
use crate::firmware::{self, Answer, Firmware, Out};
use crate::uhid::{self, Request, Uhid};

const MSC_SCAN: u16 = 4;
/// `EIO`, for requests the firmware doesn't handle.
const EIO: u16 = 5;

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the threads share with the scenario.
struct Parts {
    desc: Description,
    nodes: Mutex<Vec<ic_uinput::Device>>,
    /// (USB interface, HID device).
    hid: Vec<(u8, Uhid)>,
    firmware: Option<Mutex<Box<dyn Firmware>>>,
    ff_log: Mutex<Vec<String>>,
}

pub struct Live {
    parts: Arc<Parts>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Live {
    pub fn create(desc: &Description, port: &str) -> Result<Live, String> {
        let mut nodes = Vec::new();
        for (i, n) in desc.nodes.iter().enumerate() {
            let dev = ic_uinput::Device::create(&n.spec(port, i)?)
                .map_err(|e| format!("node {i}: {e}"))?;
            nodes.push(dev);
        }
        let mut hid = Vec::new();
        for h in &desc.hidraw {
            let (Some(sim), Some(interface)) = (&h.simulate, h.interface) else {
                continue;
            };
            // Bus `virtual`, not the real one: vendor drivers bind by bus and ids (OpenRazer's
            // claims a USB 1532:0067 on Bazzite) and expect a real USB device behind it.
            let spec = uhid::Spec {
                name: desc.name.clone(),
                phys: format!("ic-sim/{port}/input{interface}"),
                bus: 0x06,
                vendor: u32::from(h.vid),
                product: u32::from(h.pid),
                version: 0,
                descriptor: unhex(sim)?,
            };
            let dev =
                Uhid::create(&spec).map_err(|e| format!("hidraw on interface {interface}: {e}"))?;
            hid.push((interface, dev));
        }
        let firmware = desc
            .firmware
            .as_deref()
            .map(firmware::by_name)
            .transpose()?
            .map(Mutex::new);
        let ff_nodes: Vec<usize> = desc
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.ff.is_empty())
            .map(|(i, _)| i)
            .collect();
        let readers = ff_nodes
            .iter()
            .map(|&i| nodes[i].reader().map(|f| (i, f)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("force feedback: {e}"))?;
        let parts = Arc::new(Parts {
            desc: desc.clone(),
            nodes: Mutex::new(nodes),
            hid,
            firmware,
            ff_log: Mutex::new(Vec::new()),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        for k in 0..parts.hid.len() {
            let (p, s) = (parts.clone(), stop.clone());
            threads.push(std::thread::spawn(move || serve_hid(&p, k, &s)));
        }
        for (i, file) in readers {
            let (p, s) = (parts.clone(), stop.clone());
            threads.push(std::thread::spawn(move || serve_ff(&p, i, &file, &s)));
        }
        Ok(Live {
            parts,
            stop,
            threads,
        })
    }

    pub fn sysnames(&self) -> Vec<String> {
        lock(&self.parts.nodes)
            .iter()
            .map(|n| n.sysname().to_owned())
            .collect()
    }

    pub fn write(&self, node: usize, events: &[Event]) -> Result<(), String> {
        lock(&self.parts.nodes)[node]
            .write(events)
            .map_err(|e| e.to_string())
    }

    /// Presses, releases or sets a vendor input through the firmware (`G1`, `panel`…).
    pub fn vendor(&self, input: &str, value: i32) -> Result<(), String> {
        let fw = self
            .parts
            .firmware
            .as_ref()
            .ok_or("this device has no fake firmware")?;
        let outs = lock(fw).input(input, value)?;
        apply(&self.parts, outs);
        Ok(())
    }

    /// The firmware's state and the force-feedback requests received, for scenario checks.
    pub fn state(&self) -> String {
        let mut s = self
            .parts
            .firmware
            .as_ref()
            .map(|f| lock(f).state())
            .unwrap_or_default();
        for l in lock(&self.parts.ff_log).iter() {
            s.push_str("ff: ");
            s.push_str(l);
            s.push('\n');
        }
        s
    }
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("device", &self.parts.desc.name)
            .finish_non_exhaustive()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Sends what the firmware produced: reports on its HID devices, key events on its nodes.
fn apply(p: &Parts, outs: Vec<Out>) {
    for out in outs {
        match out {
            Out::Report { interface, data } => {
                if let Some((_, dev)) = p.hid.iter().find(|(i, _)| *i == interface)
                    && let Err(e) = dev.input(&data)
                {
                    eprintln!("ic-sim: input report on interface {interface}: {e}");
                }
            }
            Out::Key {
                interface,
                code,
                scan,
                value,
            } => {
                let node =
                    p.desc.nodes.iter().position(|n| {
                        n.interface == Some(interface) && n.sends(EventType::Key, code)
                    });
                if let Some(i) = node {
                    let events = [
                        Event::new(EV_MSC, MSC_SCAN, scan),
                        Event::new(EV_KEY, code, value),
                        Event::syn(),
                    ];
                    if let Err(e) = lock(&p.nodes)[i].write(&events) {
                        eprintln!("ic-sim: key on interface {interface}: {e}");
                    }
                }
            }
        }
    }
}

/// Answers one HID device's requests through the firmware.
fn serve_hid(p: &Parts, k: usize, stop: &AtomicBool) {
    let (interface, dev) = &p.hid[k];
    let Some(fw) = &p.firmware else {
        return;
    };
    while !stop.load(Ordering::Relaxed) {
        let request = match dev.next(Duration::from_millis(100)) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                eprintln!("ic-sim: uhid on interface {interface}: {e}");
                return;
            }
        };
        let result = match request {
            Request::Output { data, .. } => {
                let outs = lock(fw).output(*interface, &data);
                apply(p, outs);
                Ok(())
            }
            Request::Set {
                id, rtype, data, ..
            } if rtype == uhid::FEATURE_REPORT => match lock(fw).set_feature(*interface, &data) {
                Answer::Ok(_) => dev.reply_set(id, 0),
                Answer::Stall => Ok(()),
            },
            Request::Set { id, .. } => dev.reply_set(id, EIO),
            Request::Get { id, rnum, rtype } if rtype == uhid::FEATURE_REPORT => {
                match lock(fw).get_feature(*interface, rnum) {
                    Answer::Ok(data) => dev.reply_get(id, 0, &data),
                    Answer::Stall => Ok(()),
                }
            }
            Request::Get { id, .. } => dev.reply_get(id, EIO, &[]),
        };
        if let Err(e) = result {
            eprintln!("ic-sim: uhid reply on interface {interface}: {e}");
        }
    }
}

/// Accepts force-feedback uploads and erases on one node at once, and logs every request.
fn serve_ff(p: &Parts, node: usize, file: &std::fs::File, stop: &AtomicBool) {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    let mut buf = [0u8; 24 * 16];
    while !stop.load(Ordering::Relaxed) {
        let mut pfd = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, owned here.
        if unsafe { libc::poll(&mut pfd, 1, 100) } <= 0 {
            continue;
        }
        let n = match (&*file).read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => return,
        };
        for ev in ic_uinput::parse_events(&buf[..n]) {
            let line = match (ev.ty, ev.code) {
                (EV_UINPUT, _) => match ic_uinput::answer_ff(file, ev) {
                    Ok(FfRequest::Upload(e, _)) => format!(
                        "upload id {} {} strong {:#06x} weak {:#06x} length {} ms",
                        e.id,
                        ff_name(e.kind).unwrap_or("?"),
                        e.strong,
                        e.weak,
                        e.length_ms
                    ),
                    Ok(FfRequest::Erase(id)) => format!("erase id {id}"),
                    Err(e) => format!("request failed: {e}"),
                },
                (EV_FF, FF_GAIN) => format!("gain {:#06x}", ev.value),
                (EV_FF, id) if ev.value == 0 => format!("stop id {id}"),
                (EV_FF, id) => format!("play id {id} count {}", ev.value),
                _ => continue,
            };
            lock(&p.ff_log).push(format!("node {node}: {line}"));
        }
    }
}
