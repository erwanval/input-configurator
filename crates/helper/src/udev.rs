//! Applying the rules: udev reloads them, and each node is announced removed and added again
//! (synthetic events), so udev applies them and programs that hold the node open drop it
//! (`spikes/README.md`, Root helper spike: a change event alone left restored nodes mode `060`).

use std::fs;
use std::process::Command;

use crate::sysfs::Node;

const UDEVADM: &str = "/usr/bin/udevadm";

/// Rules reloaded, the nodes announced, then waits for udev to apply them.
pub fn apply(nodes: &[Node]) -> Result<(), String> {
    run(&["control", "--reload"])?;
    for n in nodes {
        for action in ["remove", "add"] {
            // An error here means the node went meanwhile (unplugged): nothing to apply.
            if let Err(e) = fs::write(n.sys.join("uevent"), action) {
                eprintln!("{}: {action}: {e}", n.sys.display());
            }
        }
    }
    run(&["settle", "--timeout=5"])
}

/// Removes the access ACL of hidden nodes, which udev's mode doesn't clear (their mode 0000
/// already makes it ineffective).
pub fn drop_acls(nodes: &[Node]) {
    for n in nodes {
        match rustix::fs::removexattr(&n.devnode, "system.posix_acl_access") {
            Ok(()) | Err(rustix::io::Errno::NODATA) | Err(rustix::io::Errno::NOENT) => {}
            Err(e) => eprintln!("{}: can't remove its ACL: {e}", n.devnode.display()),
        }
    }
}

fn run(args: &[&str]) -> Result<(), String> {
    let status = Command::new(UDEVADM)
        .args(args)
        .env_clear()
        .status()
        .map_err(|e| format!("udevadm {}: {e}", args.join(" ")))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("udevadm {}: {status}", args.join(" ")))
    }
}
