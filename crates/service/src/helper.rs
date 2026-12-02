//! The service's side of the controller helper (ADR 0001, ADR 0021; `SPEC.md` §5.2 Ghost
//! controller): a connection to its socket, and what the helper hid for this service.
//!
//! Requests are short and answered at once, so they block the control thread for a moment
//! (at most [`TIMEOUT`]); input never goes through this thread (ADR 0016). The helper never sends
//! anything unprompted, so a connection that becomes readable between requests has closed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use ic_core::engine::DeviceId;
use ic_helper_proto::{self as proto, Answer, PadType, Request, SysPath};
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};

/// The longest a request may take: a hide reloads udev's rules and waits for it.
const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug)]
pub enum Error {
    /// The connection is gone or broken: the helper counts as missing until it reconnects.
    Lost(String),
    /// The helper refused or failed this request.
    Refused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Lost(e) | Error::Refused(e) => f.write_str(e),
        }
    }
}

fn lost(e: impl std::fmt::Display) -> Error {
    Error::Lost(format!("the connection to the helper failed: {e}"))
}

#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    /// The helper's build, from its hello.
    pub build: String,
}

impl Client {
    /// Connects and checks the hello: a helper speaking another protocol counts as missing
    /// (`SPEC.md` §6.3 Updates).
    pub fn connect() -> Result<Client, String> {
        let stream = UnixStream::connect(proto::SOCKET).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                "the controller helper isn't installed".to_owned()
            }
            _ => format!("can't reach the controller helper: {e}"),
        })?;
        stream
            .set_read_timeout(Some(TIMEOUT))
            .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
            .map_err(|e| format!("controller helper: {e}"))?;
        // One byte at a time, so nothing after the hello is read ahead.
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while line.len() < proto::MAX_HELLO {
            match (&stream).read(&mut byte) {
                Ok(1) if byte[0] == b'\n' => break,
                Ok(1) => line.push(byte[0]),
                Ok(_) => return Err("the controller helper closed the connection".into()),
                Err(e) => return Err(format!("controller helper: {e}")),
            }
        }
        let line = String::from_utf8_lossy(&line);
        let (protocol, build) = proto::parse_hello(&line).ok_or_else(|| {
            format!(
                "not the controller helper's hello: {}",
                proto::printable(&line)
            )
        })?;
        if protocol != proto::PROTOCOL {
            return Err(format!(
                "the controller helper speaks protocol {protocol}, this service {}",
                proto::PROTOCOL
            ));
        }
        Ok(Client {
            build: build.to_owned(),
            stream,
        })
    }

    /// Hides the type of the pad at this input device (`/sys/devices/…/inputN`); returns the
    /// type as the helper read it.
    pub fn hide(&mut self, input: &str) -> Result<PadType, Error> {
        let path = SysPath::new(input).map_err(Error::Refused)?;
        match self.request(&Request::Hide(path))? {
            (Answer::Hidden(t), _) => Ok(t),
            (a, _) => Err(lost(format!("unexpected answer {a:?}"))),
        }
    }

    /// The open joystick event node of a pad whose type this connection hid.
    pub fn open(&mut self, input: &str) -> Result<OwnedFd, Error> {
        let path = SysPath::new(input).map_err(Error::Refused)?;
        match self.request(&Request::Open(path))? {
            (Answer::Ok, Some(fd)) => Ok(fd),
            (a, _) => Err(lost(format!("unexpected answer {a:?}"))),
        }
    }

    pub fn restore(&mut self, ty: PadType) -> Result<(), Error> {
        match self.request(&Request::Restore(ty))? {
            (Answer::Ok, _) => Ok(()),
            (a, _) => Err(lost(format!("unexpected answer {a:?}"))),
        }
    }

    /// A second handle on the connection, to wait for it to become readable (closed).
    pub fn watch_fd(&self) -> io::Result<OwnedFd> {
        self.stream.as_fd().try_clone_to_owned()
    }

    /// Whether the helper closed the connection. Never blocks.
    pub fn closed(&self) -> bool {
        let mut b = [0u8; 1];
        match rustix::net::recv(&self.stream, &mut b, RecvFlags::PEEK | RecvFlags::DONTWAIT) {
            Ok(_) => true, // EOF, or data nobody asked for: either way, start again.
            Err(e) => e != rustix::io::Errno::AGAIN && e != rustix::io::Errno::INTR,
        }
    }

    /// Sends a request and reads its answer, with the file passed alongside it, if any.
    fn request(&mut self, request: &Request) -> Result<(Answer, Option<OwnedFd>), Error> {
        self.stream
            .write_all(&proto::frame(&request.encode()))
            .map_err(lost)?;
        let mut header = [0u8; 4];
        let mut got = 0;
        let mut file = None;
        while got < 4 {
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let mut iov = [IoSliceMut::new(&mut header[got..])];
            let msg = rustix::net::recvmsg(
                &self.stream,
                &mut iov,
                &mut control,
                RecvFlags::CMSG_CLOEXEC,
            )
            .map_err(lost)?;
            for m in control.drain() {
                if let RecvAncillaryMessage::ScmRights(fds) = m {
                    for fd in fds {
                        // More than one: the extra ones close here.
                        file.get_or_insert(fd);
                    }
                }
            }
            if msg.bytes == 0 {
                return Err(lost("closed"));
            }
            got += msg.bytes;
        }
        let len = proto::frame_len(header).map_err(lost)?;
        let mut text = vec![0u8; len];
        self.stream.read_exact(&mut text).map_err(lost)?;
        let text = String::from_utf8(text).map_err(lost)?;
        match Answer::parse(&text).map_err(lost)? {
            Answer::Error(e) => Err(Error::Refused(e)),
            a => Ok((a, file)),
        }
    }
}

/// The helper as this service sees it.
#[derive(Debug, Default)]
pub struct Link {
    pub client: Option<Client>,
    /// Why the helper is missing, once it was needed and couldn't be used: the ghost pads stay
    /// visible (`SPEC.md` §5.2 Ghost controller).
    pub missing: Option<String>,
    /// The types the helper hid for this service, as it read them, with their device type.
    pub hidden: BTreeMap<PadType, String>,
    /// The device types that have virtual pads, and the pads driving one (the session's
    /// latest report).
    pub types: BTreeSet<String>,
    pub devices: BTreeSet<DeviceId>,
}

impl Link {
    /// The connection is gone: what it hid has been restored by the helper.
    pub fn drop_client(&mut self, why: String) {
        self.client = None;
        self.hidden.clear();
        self.missing = Some(why);
    }
}
