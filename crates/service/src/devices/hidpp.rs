//! Logitech HID++ 2.0, as much as the G910's G-keys, M-keys and MR need (`spikes/README.md`):
//! long reports on the keyboard's interface 1 hidraw node, device index `0xff`. Pure: bytes in,
//! bytes out. Requests carry a software id of our own and replies with another are ignored, so
//! another program talking to the keyboard (Solaar, OpenRGB) doesn't confuse us (`SPEC.md`
//! §6.3 Coexistence).

/// Our software id (low nibble of the function byte).
pub const SWID: u8 = 0x0b;
const LONG: u8 = 0x11;
const SHORT: u8 = 0x10;
const DEVICE: u8 = 0xff;
pub const LONG_LEN: usize = 20;

/// Feature ids.
pub const GKEY: u16 = 0x8010;
pub const MKEYS: u16 = 0x8020;
pub const MR: u16 = 0x8030;

/// A request: feature index, function, parameters.
pub fn request(index: u8, function: u8, params: &[u8]) -> [u8; LONG_LEN] {
    let mut r = [0u8; LONG_LEN];
    r[0] = LONG;
    r[1] = DEVICE;
    r[2] = index;
    r[3] = (function << 4) | SWID;
    let n = params.len().min(LONG_LEN - 4);
    r[4..4 + n].copy_from_slice(&params[..n]);
    r
}

/// IRoot.getFeature(id).
pub fn get_feature(id: u16) -> [u8; LONG_LEN] {
    request(0, 0, &id.to_be_bytes())
}

/// GKEY.setSoftwareControl: G-keys report over HID++ (true) or type F1–F9 (false).
pub fn set_software(gkey: u8, on: bool) -> [u8; LONG_LEN] {
    request(gkey, 2, &[u8::from(on)])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    /// The answer to one of our requests.
    Reply {
        index: u8,
        function: u8,
        params: Vec<u8>,
    },
    /// One of our requests failed.
    Error { index: u8, function: u8, code: u8 },
    /// A notification (function 0, software id 0): key states.
    Notification { index: u8, params: Vec<u8> },
}

/// Reads one report; `None` for anything else (keyboard reports, other programs' replies).
pub fn parse(data: &[u8]) -> Option<Packet> {
    if data.len() < 7 || !(data[0] == LONG || data[0] == SHORT) || data[1] != DEVICE {
        return None;
    }
    // HID++ 2.0 errors (feature index 0xff) and HID++ 1.0 errors (sub id 0x8f).
    if data[2] == 0xff || data[2] == 0x8f {
        return (data[4] & 0x0f == SWID).then(|| Packet::Error {
            index: data[3],
            function: data[4] >> 4,
            code: data[5],
        });
    }
    let (index, fsw) = (data[2], data[3]);
    match fsw & 0x0f {
        SWID => Some(Packet::Reply {
            index,
            function: fsw >> 4,
            params: data[4..].to_vec(),
        }),
        0 if fsw == 0 => Some(Packet::Notification {
            index,
            params: data[4..].to_vec(),
        }),
        _ => None,
    }
}

/// The keyboard's feature indexes (0 when absent) and the keys it reports held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub gkey: u8,
    pub mkeys: u8,
    pub mr: u8,
    g: u16,
    m: u8,
    mr_down: bool,
}

impl Keys {
    pub fn new(gkey: u8, mkeys: u8, mr: u8) -> Keys {
        Keys {
            gkey,
            mkeys,
            mr,
            ..Keys::default()
        }
    }

    /// The key changes a notification reports, as (`G1`…`G9`, `M1`…`M3`, `MR`, pressed).
    pub fn notification(&mut self, index: u8, params: &[u8]) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if index == 0 || params.is_empty() {
            return out;
        }
        if index == self.gkey && params.len() >= 2 {
            let now = u16::from_le_bytes([params[0], params[1]]) & 0x1ff;
            diff(u32::from(self.g), u32::from(now), 9, "G", &mut out);
            self.g = now;
        } else if index == self.mkeys {
            let now = params[0] & 0x07;
            diff(u32::from(self.m), u32::from(now), 3, "M", &mut out);
            self.m = now;
        } else if index == self.mr {
            let now = params[0] & 1 == 1;
            if now != self.mr_down {
                out.push(("MR".to_owned(), now));
            }
            self.mr_down = now;
        }
        out
    }

    /// Every key reported held, released: the keyboard went away or stopped reporting.
    pub fn release_all(&mut self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        diff(u32::from(self.g), 0, 9, "G", &mut out);
        diff(u32::from(self.m), 0, 3, "M", &mut out);
        if self.mr_down {
            out.push(("MR".to_owned(), false));
        }
        self.g = 0;
        self.m = 0;
        self.mr_down = false;
        out
    }
}

fn diff(old: u32, new: u32, count: u32, prefix: &str, out: &mut Vec<(String, bool)>) {
    for i in 0..count {
        let bit = 1 << i;
        if (old ^ new) & bit != 0 {
            out.push((format!("{prefix}{}", i + 1), new & bit != 0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        assert_eq!(
            &get_feature(GKEY)[..6],
            &[0x11, 0xff, 0x00, 0x0b, 0x80, 0x10]
        );
        assert_eq!(&set_software(8, true)[..5], &[0x11, 0xff, 0x08, 0x2b, 0x01]);
        assert_eq!(set_software(8, false).len(), 20);
    }

    #[test]
    fn replies_errors_and_notifications() {
        let mut r = [0u8; 20];
        r[..6].copy_from_slice(&[0x11, 0xff, 0x00, 0x0b, 0x08, 0x00]);
        assert_eq!(
            parse(&r),
            Some(Packet::Reply {
                index: 0,
                function: 0,
                params: r[4..].to_vec()
            })
        );
        // Another program's reply (software id 0x0e) is ignored.
        r[3] = 0x0e;
        assert_eq!(parse(&r), None);
        let e = [0x11, 0xff, 0xff, 0x08, 0x2b, 0x07, 0, 0, 0, 0];
        assert_eq!(
            parse(&e),
            Some(Packet::Error {
                index: 8,
                function: 2,
                code: 7
            })
        );
        let n = [0x11, 0xff, 0x08, 0x00, 0x01, 0x00, 0, 0];
        assert_eq!(
            parse(&n),
            Some(Packet::Notification {
                index: 8,
                params: vec![1, 0, 0, 0]
            })
        );
        // A keyboard report on the same node isn't HID++.
        assert_eq!(parse(&[0x01, 0, 0x04, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn key_changes() {
        let mut k = Keys::new(8, 9, 10);
        assert_eq!(
            k.notification(8, &[0x01, 0x01]),
            [("G1".into(), true), ("G9".into(), true)]
        );
        assert_eq!(k.notification(8, &[0x01, 0x00]), [("G9".into(), false)]);
        assert_eq!(k.notification(9, &[0x04]), [("M3".into(), true)]);
        assert_eq!(k.notification(10, &[0x01]), [("MR".into(), true)]);
        assert_eq!(k.notification(10, &[0x01]), []);
        let mut all = k.release_all();
        all.sort();
        assert_eq!(
            all,
            [
                ("G1".into(), false),
                ("M3".into(), false),
                ("MR".into(), false)
            ]
        );
    }
}
