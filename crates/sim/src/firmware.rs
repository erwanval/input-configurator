//! Fake firmware for the vendor protocols on hidraw (ADR 0012): just enough of the G910's HID++
//! and the Naga's Razer reports for the service's device modules, behaving as `spikes/README.md`
//! records the real devices. Pure logic: requests in, replies and events out.

use std::fmt::Write as _;

/// Something the firmware sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// An input report on the HID device of this USB interface.
    Report { interface: u8, data: Vec<u8> },
    /// A key event on the evdev node of this interface that sends the code, after an
    /// `MSC_SCAN` with this value.
    Key {
        interface: u8,
        code: u16,
        scan: i32,
        value: i32,
    },
}

/// How a feature request is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Accepted (set) or this report (get, report number first).
    Ok(Vec<u8>),
    /// Never answered: the kernel gives up after 5 s.
    Stall,
}

pub trait Firmware: Send {
    /// An output report written to the interface's hidraw node.
    fn output(&mut self, interface: u8, data: &[u8]) -> Vec<Out>;
    /// A set-feature request; `data` starts with the report number.
    fn set_feature(&mut self, interface: u8, data: &[u8]) -> Answer;
    /// A get-feature request.
    fn get_feature(&mut self, interface: u8, rnum: u8) -> Answer;
    /// A vendor input pressed (1), released (0) or set to a value (e.g. a Naga panel).
    fn input(&mut self, name: &str, value: i32) -> Result<Vec<Out>, String>;
    /// A short description of the state, for scenario checks.
    fn state(&self) -> String;
}

/// The firmware a description names.
pub fn by_name(name: &str) -> Result<Box<dyn Firmware>, String> {
    match name {
        "logitech-g910" => Ok(Box::new(G910::default())),
        "razer-naga-trinity" => Ok(Box::new(Naga::default())),
        _ => Err(format!("no fake firmware `{name}`")),
    }
}

// --- Logitech G910: HID++ 2.0 on interface 1 -----------------------------------------------

const HIDPP_LONG: u8 = 0x11;
const DEVICE: u8 = 0xff;
const GKEY: u8 = 8;
const MKEYS: u8 = 9;
const MR: u8 = 10;
const KEY_F1: u16 = 59;
const SCAN_F1: i32 = 0x7003a;

/// The G910's G-keys, M-keys and MR (`spikes/README.md`).
#[derive(Debug, Default)]
pub struct G910 {
    software: bool,
    /// G-keys physically held (bit 0 = G1).
    held: u16,
    /// G-keys whose press the current mode reported (a key held across a mode change isn't).
    reported: u16,
    m_keys: u8,
    mr: bool,
    /// Requests left unanswered on purpose (`drop-reply` input), as seen once on hardware.
    drop_replies: u32,
    /// Lock and unlock requests and dropped replies, since the start or the last `clear-log`.
    log: Vec<String>,
}

fn long(feature: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 20];
    r[0] = HIDPP_LONG;
    r[1] = DEVICE;
    r[2] = feature;
    r[3] = function;
    r[4..4 + params.len()].copy_from_slice(params);
    r
}

impl G910 {
    fn report(&self, feature: u8, params: &[u8]) -> Out {
        Out::Report {
            interface: 1,
            data: long(feature, 0x00, params),
        }
    }

    fn f_key(&self, key: u16, value: i32) -> Out {
        Out::Key {
            interface: 0,
            code: KEY_F1 + key,
            scan: SCAN_F1 + i32::from(key),
            value,
        }
    }

    fn g_mask(&self) -> [u8; 2] {
        (self.reported & 0x1ff).to_le_bytes()
    }

    /// After a mode change, the keyboard ends a held G-key and reports every key's state.
    fn mode_changed(&mut self, software: bool) -> Vec<Out> {
        let mut out = Vec::new();
        if software && !self.software {
            for k in 0..9 {
                if self.reported & (1 << k) != 0 {
                    out.push(self.f_key(k, 0));
                }
            }
        }
        self.software = software;
        self.reported = 0;
        out.push(self.report(GKEY, &self.g_mask()));
        out.push(self.report(MKEYS, &[self.m_keys]));
        out.push(self.report(MR, &[u8::from(self.mr)]));
        out
    }
}

impl Firmware for G910 {
    fn output(&mut self, interface: u8, data: &[u8]) -> Vec<Out> {
        if interface != 1 || data.len() < 4 || data[0] != HIDPP_LONG || data[1] != DEVICE {
            return Vec::new();
        }
        let (feature, fsw) = (data[2], data[3]);
        let function = fsw >> 4;
        let params = &data[4..];
        if self.drop_replies > 0 {
            self.drop_replies -= 1;
            self.log
                .push(format!("dropped request {feature:#04x}/{function}"));
            return Vec::new();
        }
        let reply = |p: &[u8]| Out::Report {
            interface: 1,
            data: long(feature, fsw, p),
        };
        let error = |code: u8| Out::Report {
            interface: 1,
            data: long(0xff, feature, &[fsw, code]),
        };
        match (feature, function) {
            // IRoot: getFeature, getProtocolVersion (4.2).
            (0, 0) => {
                let id = u16::from_be_bytes([params[0], params[1]]);
                let index = match id {
                    0x0000 => 0,
                    0x8010 => GKEY,
                    0x8020 => MKEYS,
                    0x8030 => MR,
                    _ => 0,
                };
                vec![reply(&[index, 0, 0])]
            }
            (0, 1) => vec![reply(&[4, 2, params[2]])],
            // GKEY: getCount, setSoftwareControl.
            (GKEY, 0) => vec![reply(&[9])],
            (GKEY, 2) => {
                let on = params[0] & 1 == 1;
                self.log
                    .push(format!("G-keys {}", if on { "unlocked" } else { "locked" }));
                let mut out = vec![reply(&[params[0]])];
                out.extend(self.mode_changed(on));
                out
            }
            (GKEY | MKEYS | MR, _) => vec![error(0x07)],
            _ => vec![error(0x06)],
        }
    }

    fn set_feature(&mut self, _: u8, _: &[u8]) -> Answer {
        Answer::Stall
    }

    fn get_feature(&mut self, _: u8, _: u8) -> Answer {
        Answer::Stall
    }

    fn input(&mut self, name: &str, value: i32) -> Result<Vec<Out>, String> {
        let down = value != 0;
        if name == "drop-reply" {
            self.drop_replies += value.max(0) as u32;
            return Ok(Vec::new());
        }
        if name == "clear-log" {
            // So that a later `state` step sees only what happened after this point.
            self.log.clear();
            return Ok(Vec::new());
        }
        if let Some(n) = name.strip_prefix('G').and_then(|n| n.parse::<u16>().ok())
            && (1..=9).contains(&n)
        {
            let (k, bit) = (n - 1, 1u16 << (n - 1));
            if down == (self.held & bit != 0) {
                return Ok(Vec::new());
            }
            self.held ^= bit;
            if down {
                self.reported |= bit;
            } else if self.reported & bit == 0 {
                // Held across a mode change: its release is the empty report software mode
                // sends, or nothing in hardware mode.
                return Ok(if self.software {
                    vec![self.report(GKEY, &self.g_mask())]
                } else {
                    Vec::new()
                });
            } else {
                self.reported &= !bit;
            }
            return Ok(vec![if self.software {
                self.report(GKEY, &self.g_mask())
            } else {
                self.f_key(k, i32::from(down))
            }]);
        }
        if let Some(n) = name.strip_prefix('M').and_then(|n| n.parse::<u8>().ok())
            && (1..=3).contains(&n)
        {
            let bit = 1 << (n - 1);
            self.m_keys = if down {
                self.m_keys | bit
            } else {
                self.m_keys & !bit
            };
            // M1–M3 and MR report only in software mode (`spikes/README.md`, checked on the
            // author's G910).
            return Ok(if self.software {
                vec![self.report(MKEYS, &[self.m_keys])]
            } else {
                Vec::new()
            });
        }
        if name == "MR" {
            self.mr = down;
            return Ok(if self.software {
                vec![self.report(MR, &[u8::from(down)])]
            } else {
                Vec::new()
            });
        }
        Err(format!(
            "the G910 has no vendor input `{name}` (G1-G9, M1-M3, MR, drop-reply, clear-log)"
        ))
    }

    fn state(&self) -> String {
        let mut s = format!(
            "g910: {} mode\n",
            if self.software {
                "software"
            } else {
                "hardware"
            }
        );
        for l in &self.log {
            let _ = writeln!(s, "g910: {l}");
        }
        s
    }
}

// --- Razer Naga Trinity: Razer reports on interface 0, panel swaps on interface 1 -----------

const REPORT_LEN: usize = 90;
/// The transaction id the reference mouse answers (`spikes/README.md`).
const TRANSACTION_ID: u8 = 0x3f;
const OK: u8 = 0x02;
const FAILURE: u8 = 0x03;
const NOT_SUPPORTED: u8 = 0x05;

/// The Naga's DPI (current and stored) and panel reports.
#[derive(Debug)]
pub struct Naga {
    current: (u16, u16),
    stored: (u16, u16),
    /// The last reply, which a get-feature request returns (stale until the next request).
    last: Vec<u8>,
    /// No longer answering: what the reference mouse did after one request with another
    /// transaction id (cause unknown), until it was replugged.
    stalled: bool,
    log: Vec<String>,
}

impl Default for Naga {
    fn default() -> Naga {
        Naga {
            current: (800, 800),
            stored: (800, 800),
            last: vec![0; REPORT_LEN],
            stalled: false,
            log: Vec::new(),
        }
    }
}

fn crc(r: &[u8]) -> u8 {
    r[2..88].iter().fold(0, |c, b| c ^ b)
}

impl Naga {
    fn answer(&mut self, req: &[u8]) -> Vec<u8> {
        let mut r = req.to_vec();
        let (class, command, storage) = (req[6], req[7], req[8]);
        let be = |i: usize| u16::from_be_bytes([req[8 + i], req[9 + i]]);
        r[0] = match (class, command) {
            _ if crc(req) != req[88] => FAILURE,
            (0x04, 0x85) => {
                let (x, y) = if storage == 0x01 {
                    self.stored
                } else {
                    self.current
                };
                r[9..11].copy_from_slice(&x.to_be_bytes());
                r[11..13].copy_from_slice(&y.to_be_bytes());
                OK
            }
            (0x04, 0x05) => {
                let dpi = (be(1), be(3));
                self.current = dpi;
                if storage == 0x01 {
                    self.stored = dpi;
                    self.log.push(format!("STORED dpi {}x{}", dpi.0, dpi.1));
                } else {
                    self.log.push(format!("dpi {}x{}", dpi.0, dpi.1));
                }
                OK
            }
            _ => NOT_SUPPORTED,
        };
        r[88] = crc(&r);
        r
    }
}

impl Firmware for Naga {
    fn output(&mut self, _: u8, _: &[u8]) -> Vec<Out> {
        Vec::new()
    }

    fn set_feature(&mut self, interface: u8, data: &[u8]) -> Answer {
        // hidraw puts the report number (0) first.
        let req = data.strip_prefix(&[0]).unwrap_or(data);
        if interface != 0 || req.len() != REPORT_LEN || self.stalled {
            return Answer::Stall;
        }
        if req[1] != TRANSACTION_ID {
            self.stalled = true;
            self.log.push(format!(
                "transaction id {:#04x}: no longer answering until replugged",
                req[1]
            ));
            return Answer::Stall;
        }
        self.last = self.answer(req);
        Answer::Ok(Vec::new())
    }

    fn get_feature(&mut self, interface: u8, rnum: u8) -> Answer {
        if interface != 0 || rnum != 0 {
            return Answer::Stall;
        }
        let mut r = vec![0];
        r.extend_from_slice(&self.last);
        Answer::Ok(r)
    }

    fn input(&mut self, name: &str, value: i32) -> Result<Vec<Out>, String> {
        match name {
            // A swap report, `05 0e <panel>` (0 removed, 1 two-button, 2 seven, 3 twelve).
            "panel" if (0..=3).contains(&value) => {
                let mut data = vec![0u8; 16];
                data[0] = 0x05;
                data[1] = 0x0e;
                data[2] = value as u8;
                Ok(vec![Out::Report { interface: 1, data }])
            }
            "panel" => Err(format!("panel {value}: 0 to 3")),
            _ => Err(format!("the Naga has no vendor input `{name}` (panel)")),
        }
    }

    fn state(&self) -> String {
        let mut s = format!(
            "naga: dpi {}x{}, stored {}x{}{}\n",
            self.current.0,
            self.current.1,
            self.stored.0,
            self.stored.1,
            if self.stalled { ", not answering" } else { "" }
        );
        for l in &self.log {
            let _ = writeln!(s, "naga: {l}");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g910_request(fw: &mut G910, feature: u8, function: u8, params: &[u8]) -> Vec<Out> {
        fw.output(1, &long(feature, (function << 4) | 0x0e, params))
    }

    fn report(out: &Out) -> &[u8] {
        match out {
            Out::Report { data, .. } => data,
            Out::Key { .. } => panic!("{out:?}"),
        }
    }

    #[test]
    fn g910_features_and_unlock() {
        let mut fw = G910::default();
        let r = g910_request(&mut fw, 0, 0, &[0x80, 0x10]);
        assert_eq!(&report(&r[0])[..5], &[0x11, 0xff, 0x00, 0x0e, GKEY]);
        let r = g910_request(&mut fw, GKEY, 2, &[1]);
        assert_eq!(&report(&r[0])[..5], &[0x11, 0xff, GKEY, 0x2e, 1]);
        // Then the state of G-keys, M-keys and MR.
        assert_eq!(&report(&r[1])[..6], &[0x11, 0xff, GKEY, 0x00, 0, 0]);
        assert_eq!(r.len(), 4);
        assert!(fw.state().contains("software mode"));
        // An unknown feature index is an error.
        let r = g910_request(&mut fw, 20, 0, &[]);
        assert_eq!(&report(&r[0])[..6], &[0x11, 0xff, 0xff, 20, 0x0e, 0x06]);
    }

    #[test]
    fn g_keys_send_f_keys_in_hardware_mode_and_reports_in_software_mode() {
        let mut fw = G910::default();
        let r = fw.input("G2", 1).unwrap();
        assert_eq!(
            r,
            vec![Out::Key {
                interface: 0,
                code: KEY_F1 + 1,
                scan: 0x7003b,
                value: 1
            }]
        );
        fw.input("G2", 0).unwrap();
        g910_request(&mut fw, GKEY, 2, &[1]);
        let r = fw.input("G9", 1).unwrap();
        assert_eq!(&report(&r[0])[4..6], &[0x00, 0x01]);
    }

    #[test]
    fn a_g_key_held_across_a_mode_change_is_ended_by_the_keyboard() {
        // Hardware to software: its F-key is released, and its own release sends an empty report.
        let mut fw = G910::default();
        fw.input("G1", 1).unwrap();
        let r = g910_request(&mut fw, GKEY, 2, &[1]);
        assert!(r.contains(&Out::Key {
            interface: 0,
            code: KEY_F1,
            scan: SCAN_F1,
            value: 0
        }));
        let r = fw.input("G1", 0).unwrap();
        assert_eq!(&report(&r[0])[4..6], &[0, 0]);
        // Software to hardware: no F-key press, and its release sends nothing.
        fw.input("G1", 1).unwrap();
        let r = g910_request(&mut fw, GKEY, 2, &[0]);
        assert!(!r.iter().any(|o| matches!(o, Out::Key { .. })));
        assert!(fw.input("G1", 0).unwrap().is_empty());
    }

    #[test]
    fn a_dropped_reply_is_never_sent() {
        let mut fw = G910::default();
        fw.input("drop-reply", 1).unwrap();
        assert!(g910_request(&mut fw, GKEY, 2, &[1]).is_empty());
        assert!(fw.state().contains("hardware mode"));
        assert!(!g910_request(&mut fw, GKEY, 2, &[1]).is_empty());
    }

    #[test]
    fn clear_log_keeps_the_mode() {
        let mut fw = G910::default();
        g910_request(&mut fw, GKEY, 2, &[1]);
        fw.input("clear-log", 1).unwrap();
        assert_eq!(fw.state(), "g910: software mode\n");
        g910_request(&mut fw, GKEY, 2, &[0]);
        assert_eq!(fw.state(), "g910: hardware mode\ng910: G-keys locked\n");
    }

    fn razer(tid: u8, class: u8, command: u8, args: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[1] = tid;
        r[5] = 7;
        r[6] = class;
        r[7] = command;
        r[8..8 + args.len()].copy_from_slice(args);
        r[88] = crc(&r);
        let mut with_id = vec![0];
        with_id.extend(r);
        with_id
    }

    fn reply(fw: &mut Naga) -> Vec<u8> {
        match fw.get_feature(0, 0) {
            Answer::Ok(r) => r[1..].to_vec(),
            Answer::Stall => panic!("stalled"),
        }
    }

    #[test]
    fn naga_dpi_volatile_and_stored() {
        let mut fw = Naga::default();
        // 1800 (0x0708) written volatile: current changes, stored stays 800 (0x0320).
        let set = razer(0x3f, 0x04, 0x05, &[0x00, 0x07, 0x08, 0x07, 0x08]);
        assert_eq!(fw.set_feature(0, &set), Answer::Ok(Vec::new()));
        assert_eq!(reply(&mut fw)[0], OK);
        fw.set_feature(0, &razer(0x3f, 0x04, 0x85, &[0x00]));
        assert_eq!(&reply(&mut fw)[9..13], &[0x07, 0x08, 0x07, 0x08]);
        fw.set_feature(0, &razer(0x3f, 0x04, 0x85, &[0x01]));
        assert_eq!(&reply(&mut fw)[9..13], &[0x03, 0x20, 0x03, 0x20]);
        assert!(!fw.state().contains("STORED"));
        // A stored write is logged, so a test can check it never happens.
        fw.set_feature(0, &razer(0x3f, 0x04, 0x05, &[0x01, 0x07, 0x08, 0x07, 0x08]));
        assert!(fw.state().contains("STORED dpi 1800x1800"));
        // A bad checksum fails.
        let mut bad = razer(0x3f, 0x04, 0x85, &[0x00]);
        bad[89] ^= 1;
        fw.set_feature(0, &bad);
        assert_eq!(reply(&mut fw)[0], FAILURE);
    }

    #[test]
    fn naga_stops_answering_after_another_transaction_id() {
        let mut fw = Naga::default();
        assert_eq!(
            fw.set_feature(0, &razer(0xff, 0x04, 0x85, &[0x00])),
            Answer::Stall
        );
        assert_eq!(
            fw.set_feature(0, &razer(0x3f, 0x04, 0x85, &[0x00])),
            Answer::Stall
        );
        assert!(fw.state().contains("not answering"));
    }

    #[test]
    fn naga_panel_reports() {
        let mut fw = Naga::default();
        let r = fw.input("panel", 2).unwrap();
        assert_eq!(&report(&r[0])[..3], &[0x05, 0x0e, 0x02]);
        assert!(fw.input("panel", 4).is_err());
    }
}
