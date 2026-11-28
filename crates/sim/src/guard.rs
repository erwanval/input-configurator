//! Simulated devices run only in the test VMs, never on the author's desktop: KWin would take
//! their events as real input (AGENTS.md Safety, ADR 0012). There is no override.

use std::process::Command;

/// Why this machine counts as a VM, or why it doesn't.
pub fn check() -> Result<String, String> {
    let detect = Command::new("systemd-detect-virt")
        .arg("--vm")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    let vendor = std::fs::read_to_string("/sys/class/dmi/id/sys_vendor")
        .unwrap_or_default()
        .trim()
        .to_owned();
    decide(detect.as_deref(), &vendor)
}

fn decide(detect: Option<&str>, dmi_vendor: &str) -> Result<String, String> {
    // Both must agree: systemd sees a hypervisor, and the firmware is QEMU's (libvirt's VMs).
    match detect {
        Some(virt) if dmi_vendor == "QEMU" => Ok(format!("VM ({virt}, {dmi_vendor})")),
        _ => Err(format!(
            "not a test VM (systemd-detect-virt: {}, firmware vendor: {dmi_vendor:?}). \
             Simulated devices run only in the test VMs (AGENTS.md Safety).",
            detect.unwrap_or("none")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::decide;

    #[test]
    fn only_a_qemu_vm_passes() {
        assert!(decide(Some("kvm"), "QEMU").is_ok());
        assert!(decide(None, "QEMU").is_err());
        assert!(decide(Some("kvm"), "Micro-Star International Co., Ltd.").is_err());
        assert!(decide(None, "Micro-Star International Co., Ltd.").is_err());
    }
}
