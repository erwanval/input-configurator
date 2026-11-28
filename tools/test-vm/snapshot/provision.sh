#!/bin/sh
# Turns a test VM reverted to `clean` into its `harness` snapshot (ADR 0012). `cargo xtask`
# runs it as root (sudo, since pkexec has no rule yet), then shuts the VM down and snapshots it.
#
#   provision.sh <test user>
#
# - The polkit rule (polkit.rules): pkexec without a password for the test user.
# - Autologin of the test user on the VM's screen, so the user owns seat0's active session:
#   uaccess ACLs (/dev/uinput, simulated nodes) go to that user, and the user's graphical
#   session exists for the app's user service.
# Test VMs only: never run this on a real system.
set -eu
user=$1
here=$(dirname "$0")

sed "s/@USER@/$user/" "$here/polkit.rules" > /etc/polkit-1/rules.d/90-ic-test-harness.rules
chmod 644 /etc/polkit-1/rules.d/90-ic-test-harness.rules

dm=$(basename "$(readlink -f /etc/systemd/system/display-manager.service)" .service)
case $dm in
  plasmalogin)
    conf=/etc/plasmalogin.conf.d/90-ic-test-autologin.conf
    printf '[Autologin]\nUser=%s\nSession=plasma\n' "$user" > "$conf" ;;
  sddm)
    mkdir -p /etc/sddm.conf.d
    conf=/etc/sddm.conf.d/90-ic-test-autologin.conf
    printf '[Autologin]\nUser=%s\nSession=plasma\n' "$user" > "$conf" ;;
  gdm)
    conf=/etc/gdm/custom.conf
    grep -q '^AutomaticLogin=' "$conf" 2>/dev/null && sed -i '/^AutomaticLogin/d' "$conf"
    if grep -q '^\[daemon\]' "$conf" 2>/dev/null; then
      sed -i "/^\[daemon\]/a AutomaticLoginEnable=True\nAutomaticLogin=$user" "$conf"
    else
      printf '[daemon]\nAutomaticLoginEnable=True\nAutomaticLogin=%s\n' "$user" >> "$conf"
    fi ;;
  *)
    echo "provision.sh: unknown display manager '$dm'" >&2
    exit 1 ;;
esac
chmod 644 "$conf"

if command -v restorecon >/dev/null; then
  restorecon /etc/polkit-1/rules.d/90-ic-test-harness.rules "$conf"
fi
echo "harness: polkit rule for $user, autologin through $dm ($conf)"
