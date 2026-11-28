#!/bin/bash
# One-time: libvirt storage pools for the test VMs' disks, on a data disk (ADR 0012), not on
# the system disk. About 35 GB per installed VM, plus snapshots.
#
#   tools/test-vm/setup-pool.sh <folder on a data disk>
#
# Two pools, started with libvirt: ic-test-vms holds the VM disks, ic-test-vms-iso (its iso/
# subfolder) the installer ISOs that install-vm.sh downloads. The ISO folder must be a pool:
# otherwise virt-install defines one by itself for any ISO's folder. Safe to run again.
set -euo pipefail
# virsh output is parsed below: untranslated, whatever the user's locale.
export LC_ALL=C

POOL=ic-test-vms
VIRSH=(virsh -c qemu:///system)

[ $# -eq 1 ] || { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
dir=$(realpath -m "$1")

# define_pool <name> <folder>
define_pool() {
  local name=$1 path=$2 existing active
  if "${VIRSH[@]}" pool-info "$name" >/dev/null 2>&1; then
    existing=$("${VIRSH[@]}" pool-dumpxml "$name" | sed -n 's|.*<path>\(.*\)</path>.*|\1|p')
    if [ "$existing" != "$path" ]; then
      echo "pool $name already exists at $existing; remove it first to move it" >&2
      exit 1
    fi
  else
    other=$("${VIRSH[@]}" pool-list --all --name | while read -r p; do
      # Output captured before matching: with pipefail, `virsh … | grep -q` can fail when grep
      # exits early and virsh gets a broken pipe.
      if [ -n "$p" ] && [[ $("${VIRSH[@]}" pool-dumpxml "$p") == *"<path>$path</path>"* ]]; then
        echo "$p"
      fi
    done)
    if [ -n "$other" ]; then
      echo "pool '$other' already uses $path; remove it first:" >&2
      echo "  virsh -c qemu:///system pool-destroy $other; virsh -c qemu:///system pool-undefine $other" >&2
      exit 1
    fi
    "${VIRSH[@]}" pool-define-as "$name" dir --target "$path"
    "${VIRSH[@]}" pool-build "$name"
  fi
  "${VIRSH[@]}" pool-autostart "$name" >/dev/null
  active=$("${VIRSH[@]}" pool-list --name)
  grep -qx "$name" <<<"$active" || "${VIRSH[@]}" pool-start "$name"
}

define_pool "$POOL" "$dir"
# ISOs are downloaded as the user; libvirt hands them to qemu when a VM starts.
if [ ! -d "$dir/iso" ] && [ ! -w "$dir" ]; then
  echo "$dir isn't writable by $USER. For the ISO folder, run once, then this script again:"
  echo "  sudo install -d -o $USER -g $(id -gn) $dir/iso"
  exit 1
fi
mkdir -p "$dir/iso"
define_pool "$POOL-iso" "$dir/iso"
"${VIRSH[@]}" pool-list --details | grep -E "Name|$POOL"
