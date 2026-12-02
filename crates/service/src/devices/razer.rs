//! The Razer protocol, as much as the Naga Trinity's DPI needs (`spikes/README.md`): a 90-byte
//! feature report on USB interface 0's hidraw node, answered by a get-feature request. Pure:
//! bytes in, bytes out. DPI is only ever written to the mouse's working memory (`NOSTORE`),
//! never to its onboard storage (`SPEC.md` §5.1 DPI): [`set_dpi`] is the only set request built
//! here, and it hard-codes that.

pub const REPORT_LEN: usize = 90;
/// The transaction id the reference Naga Trinity answers; the mouse once stopped answering
/// altogether after a request with another one (`spikes/README.md`).
pub const TRANSACTION_ID: u8 = 0x3f;
const NOSTORE: u8 = 0x00;
const OK: u8 = 0x02;
const BUSY: u8 = 0x01;

fn report(class: u8, command: u8, args: &[u8]) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[1] = TRANSACTION_ID;
    r[5] = 7;
    r[6] = class;
    r[7] = command;
    r[8..8 + args.len()].copy_from_slice(args);
    r[88] = crc(&r);
    r
}

/// XOR of bytes 2 to 87.
fn crc(r: &[u8]) -> u8 {
    r[2..88].iter().fold(0, |c, b| c ^ b)
}

/// Get DPI, current (working memory) value.
pub fn get_dpi() -> [u8; REPORT_LEN] {
    report(0x04, 0x85, &[NOSTORE])
}

/// Set DPI in the mouse's working memory only, the same value on both axes.
pub fn set_dpi(dpi: u16) -> [u8; REPORT_LEN] {
    let [hi, lo] = dpi.to_be_bytes();
    report(0x04, 0x05, &[NOSTORE, hi, lo, hi, lo, 0, 0])
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Ok([u8; REPORT_LEN]),
    /// Still working on it: ask again.
    Busy,
    /// Failure, not supported, or a reply to another command (another program's).
    Failed(u8),
}

/// Checks a reply against the request it answers (`SPEC.md` §6.3: Razer replies are checked
/// against the command sent).
pub fn check(request: &[u8; REPORT_LEN], reply: &[u8]) -> Reply {
    let Ok(r) = <[u8; REPORT_LEN]>::try_from(reply) else {
        return Reply::Failed(0xff);
    };
    if r[0] == BUSY {
        return Reply::Busy;
    }
    if r[6] != request[6] || r[7] != request[7] || r[1] != request[1] {
        return Reply::Failed(0xfe);
    }
    if r[0] == OK {
        Reply::Ok(r)
    } else {
        Reply::Failed(r[0])
    }
}

/// The X value of a get-DPI reply.
pub fn dpi_of(reply: &[u8; REPORT_LEN]) -> u32 {
    u32::from(u16::from_be_bytes([reply[9], reply[10]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_the_spike_s() {
        let g = get_dpi();
        assert_eq!(&g[..9], &[0, 0x3f, 0, 0, 0, 7, 0x04, 0x85, 0]);
        assert_eq!(g[88], 0x86);
        let s = set_dpi(1800);
        assert_eq!(
            &s[..13],
            &[0, 0x3f, 0, 0, 0, 7, 0x04, 0x05, 0, 0x07, 0x08, 0x07, 0x08]
        );
        assert_eq!(s[88], 0x06);
    }

    #[test]
    fn replies_are_checked_against_the_request() {
        let req = get_dpi();
        let mut r = req;
        r[0] = OK;
        r[9..11].copy_from_slice(&800u16.to_be_bytes());
        let Reply::Ok(ok) = check(&req, &r) else {
            panic!()
        };
        assert_eq!(dpi_of(&ok), 800);
        r[0] = BUSY;
        assert_eq!(check(&req, &r), Reply::Busy);
        // Another command's reply, a stale one from another program.
        let mut other = r;
        other[0] = OK;
        other[6] = 0x0f;
        assert_eq!(check(&req, &other), Reply::Failed(0xfe));
        r[0] = 0x05;
        assert_eq!(check(&req, &r), Reply::Failed(0x05));
    }
}
