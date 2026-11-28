#!/bin/bash
# Creates one test VM (ADR 0012) and boots its installer, for the author to click through once.
#
#   tools/test-vm/install-vm.sh <nobara-kde | bazzite-kde | fedora-kde | fedora-gnome>
#
# - Needs the pools from setup-pool.sh. The ISO goes into ic-test-vms-iso and is checked:
#   Fedora's checksum file is GPG-signed and checked against the Fedora key the host has in
#   /etc/pki/rpm-gpg; Nobara and Bazzite publish a sha256 only, fetched over HTTPS. A new ISO
#   uploaded under the same name (Bazzite's "stable") is noticed and downloaded again.
# - The VM `ic-<name>`: 4 vCPUs, 8 GiB RAM, a 64 GB qcow2 disk in ic-test-vms, UEFI without
#   Secure Boot (the test-vm skill), the default NAT network, the QEMU guest agent channel.
# - Nothing opens on screen: open the VM in virt-manager (or `virt-viewer -c qemu:///system <vm>`)
#   to run the installer.
#
# Releases are pinned below; override with FEDORA_RELEASE / FEDORA_BUILD / NOBARA_ISO.
set -euo pipefail
# virsh output is parsed below: untranslated, whatever the user's locale.
export LC_ALL=C

FEDORA_RELEASE=${FEDORA_RELEASE:-45}
FEDORA_BUILD=${FEDORA_BUILD:-1.4}
# The KDE edition, not "Official": the Nobara VM must not have the access rules that Steam and
# OpenRGB install, so it tests what the app installs itself (ADR 0012).
NOBARA_ISO=${NOBARA_ISO:-Nobara-44-KDE-2026-10-13.iso}

POOL=ic-test-vms
ISO_POOL=ic-test-vms-iso
DISK_GB=64
VIRSH=(virsh -c qemu:///system)
FEDORA_URL=https://dl.fedoraproject.org/pub/fedora/linux/releases

usage() { sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

[ $# -eq 1 ] || usage
vm=$1
case $vm in
  fedora-kde)
    iso=Fedora-KDE-Desktop-Live-$FEDORA_RELEASE-$FEDORA_BUILD.x86_64.iso
    sums=Fedora-KDE-$FEDORA_RELEASE-$FEDORA_BUILD-x86_64-CHECKSUM
    url=$FEDORA_URL/$FEDORA_RELEASE/KDE/x86_64/iso ;;
  fedora-gnome)
    iso=Fedora-Workstation-Live-$FEDORA_RELEASE-$FEDORA_BUILD.x86_64.iso
    sums=Fedora-Workstation-$FEDORA_RELEASE-$FEDORA_BUILD-x86_64-CHECKSUM
    url=$FEDORA_URL/$FEDORA_RELEASE/Workstation/x86_64/iso ;;
  nobara-kde)
    iso=$NOBARA_ISO
    sums=$NOBARA_ISO.sha256sum
    url=https://nobara-images.nobaraproject.org ;;
  bazzite-kde)
    # The desktop (KDE) image for AMD and Intel graphics, the one the T0 VM was installed from.
    iso=bazzite-stable-amd64.iso
    sums=bazzite-stable-amd64.iso-CHECKSUM
    url=https://download.bazzite.gg ;;
  *) usage ;;
esac
name=ic-$vm

if "${VIRSH[@]}" dominfo "$name" >/dev/null 2>&1; then
  echo "$name already exists. To start over: virsh -c qemu:///system undefine $name --nvram --remove-all-storage" >&2
  exit 1
fi
pool_path() { "${VIRSH[@]}" pool-dumpxml "$1" 2>/dev/null | sed -n 's|.*<path>\(.*\)</path>.*|\1|p'; }
iso_dir=$(pool_path "$ISO_POOL") || true
[ -n "$(pool_path "$POOL")" ] && [ -n "$iso_dir" ] \
  || { echo "missing pool $POOL or $ISO_POOL: run tools/test-vm/setup-pool.sh first" >&2; exit 1; }

# The expected SHA-256, from the published checksum file (signature checked for Fedora).
curl -fsSL -o "$iso_dir/$sums" "$url/$sums"
case $vm in
  fedora-*)
    key=/etc/pki/rpm-gpg/RPM-GPG-KEY-fedora-$FEDORA_RELEASE-primary
    [ -f "$key" ] || { echo "no Fedora $FEDORA_RELEASE key in /etc/pki/rpm-gpg" >&2; exit 1; }
    keyring=$(mktemp)
    trap 'rm -f "$keyring"' EXIT
    gpg --dearmor <"$key" >"$keyring"
    gpgv --keyring "$keyring" "$iso_dir/$sums"
    expected=$(sed -n "s/^SHA256 ($iso) = \([0-9a-f]\{64\}\)$/\1/p" "$iso_dir/$sums") ;;
  *)
    expected=$(awk -v f="$iso" '{sub(/^\.\//, "", $2)} $2 == f {print $1; exit}' "$iso_dir/$sums") ;;
esac
[ ${#expected} -eq 64 ] || { echo "no checksum for $iso in $sums" >&2; exit 1; }

# `<iso>.ok` holds the SHA-256 of the checked ISO. An ISO without it is a partial download
# (resumed); one whose `.ok` differs from the published sum was replaced upstream.
ok=$iso_dir/$iso.ok
if [ "$(cat "$ok" 2>/dev/null)" != "$expected" ]; then
  if [ -s "$ok" ]; then
    echo "$iso changed upstream: downloading it again"
    rm -f "$iso_dir/$iso" "$ok"
  fi
  if [ ! -f "$iso_dir/$iso" ] || [ "$(sha256sum "$iso_dir/$iso" | awk '{print $1}')" != "$expected" ]; then
    echo "Downloading $iso into $iso_dir"
    curl -fL --retry 5 --retry-all-errors -C - -o "$iso_dir/$iso" "$url/$iso"
    echo "Checking the SHA-256"
    if [ "$(sha256sum "$iso_dir/$iso" | awk '{print $1}')" != "$expected" ]; then
      echo "checksum mismatch for $iso: removing it" >&2
      rm -f "$iso_dir/$iso"
      exit 1
    fi
  fi
  echo "$expected" >"$ok"
fi
"${VIRSH[@]}" pool-refresh "$ISO_POOL" >/dev/null

virt-install --connect qemu:///system \
  --name "$name" \
  --memory 8192 --vcpus 4 \
  --osinfo detect=on,name=fedora-unknown \
  --boot uefi,firmware.feature0.name=secure-boot,firmware.feature0.enabled=no,firmware.feature1.name=enrolled-keys,firmware.feature1.enabled=no \
  --disk pool=$POOL,size=$DISK_GB,format=qcow2,bus=virtio \
  --cdrom "$iso_dir/$iso" \
  --network network=default,model=virtio \
  --graphics spice --video virtio \
  --channel unix,target.type=virtio,target.name=org.qemu.guest_agent.0 \
  --noautoconsole

case $vm in
  bazzite-*) agent="(Bazzite ships the guest agent already)" ;;
  *) agent="sudo dnf install -y qemu-guest-agent && sudo systemctl enable --now qemu-guest-agent" ;;
esac
cat <<EOF

$name is booting its installer. Next, in the VM (virt-manager, or
  virt-viewer -c qemu:///system $name):
  1. Install to the disk. Create a user and keep its password for the agent; no disk encryption.
  2. When the VM has powered off after the install, start it from the disk:
       virsh -c qemu:///system start $name
  3. Log in to the desktop once, open a terminal, and run:
       sudo systemctl enable --now sshd
       $agent
  4. Tell the agent: it sets up the SSH key, the polkit rule and the clean snapshot (ADR 0012).
EOF
