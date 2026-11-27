# ADR 0008: A user service with udev rules, not a root system service

- **Status:** Accepted (2026-11-22). Records a decision already applied in `SPEC.md` §6.3 before ADR 0001, which adds the one exception (the controller helper).
- **Related:** `SPEC.md` §6.1, §6.3; `spikes/README.md` (Permissions); ADR 0001 (root helper), ADR 0002 (distribution).

## Context

The service must read evdev and hidraw nodes of keyboards, mice and controllers, grab them, and create virtual devices through `/dev/uinput`. By default, those nodes are not accessible to a normal user.

Verified on the reference machine (`spikes/README.md`, Permissions):
- with `uaccess` udev rules, the desktop user gets read/write access to the Naga and G910 evdev and hidraw nodes and to `/dev/uinput`, without being in the `input` group;
- `uaccess` only grants access to the active local session, which matches when the service needs to run;
- virtual controllers get user access automatically (systemd's joystick `uaccess` rule).

## Decision

**Model A:** the service runs as the logged-in user, as a systemd **user** unit. A udev rule gives `uaccess` to `/dev/uinput`, to keyboard, mouse and joystick event nodes, and to the hidraw nodes of supported vendor devices. Setup installs the rule only if access doesn't already work. Hiding controllers is the one thing that needs root; it's done by the small helper of ADR 0001.

## Rejected options

| Option | Why not |
|---|---|
| **B.** System service running as root | A root process that parses input and serves IPC is a much bigger attack surface. It's also harder to install without a package manager, which matters for the self-installing download (ADR 0002). |

## Consequences

- No root process handles input events or the configuration.
- Any program run by the user can read the input devices covered by the rule: the same exposure as being in the `input` group. That's acceptable for this audience, and the setup dialog says so.
- The app must ship and install its own udev rule on distros that don't already grant this access (`SPEC.md` §6.3).
- The service only has device access while its session is the active local one. It must wait quietly while the session is inactive (`SPEC.md` §5.2, Suspend, resume, user switching).

## Amendments

### 2026-11-27
- **An inactive session closes the device files.** logind removes access for new opens but doesn't revoke files already open. When its session becomes inactive, the service does a full release and closes every evdev and hidraw file it has open, and reopens them when the session is active again; otherwise it would go on reading the other user's keys (`SPEC.md` §5.2 Suspend, resume, user switching).
- **The udev rule is always installed** (no "already works" check), leaves out virtual devices so the app's own virtual keyboards and mice stay unreadable, and gives `/dev/uinput` `static_node=uinput`. The root step reloads udev and loads `uinput`; *Fix device access* repeats it later (`SPEC.md` §6.3).
