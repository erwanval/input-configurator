"""Shared helpers for hardware spikes (throwaway code, not the real app)."""
import glob
import os
import re
import select
import time

import evdev

NAGA = (0x1532, 0x0067)
G910 = (0x046D, 0xC335)


def evdev_nodes(vid, pid):
    """All evdev nodes of a USB device (a device usually exposes several)."""
    out = []
    for path in evdev.list_devices():
        d = evdev.InputDevice(path)
        if d.info.vendor == vid and d.info.product == pid:
            out.append(d)
        else:
            d.close()
    return sorted(out, key=lambda d: d.path)


def hidraw_nodes(vid, pid):
    """[(path, usb_interface_number)] of hidraw nodes for a device."""
    out = []
    for sysdir in glob.glob('/sys/class/hidraw/hidraw*'):
        uevent = open(f'{sysdir}/device/uevent').read()
        m = re.search(r'HID_ID=\w+:0*([0-9A-Fa-f]+):0*([0-9A-Fa-f]+)', uevent)
        if not m or (int(m.group(1), 16), int(m.group(2), 16)) != (vid, pid):
            continue
        try:
            iface = int(open(f'{sysdir}/device/../bInterfaceNumber').read(), 16)
        except OSError:
            iface = -1
        out.append(('/dev/' + os.path.basename(sysdir), iface))
    return sorted(out, key=lambda x: x[1])


class HidPP20:
    """Minimal Logitech HID++ 2.0 client over hidraw (long reports, wired device index 0xFF)."""
    SWID = 0x0E
    FEATURE_NAMES = {
        0x0000: 'IRoot', 0x0001: 'FeatureSet', 0x0003: 'DeviceFwVersion', 0x0005: 'DeviceName',
        0x1B04: 'ReprogControlsV4', 0x1814: 'ChangeHost', 0x4522: 'DisableKeysByUsage',
        0x8010: 'GKEY', 0x8020: 'MKEYS', 0x8030: 'MR', 0x8040: 'BrightnessControl',
        0x8060: 'ReportRate', 0x8070: 'ColorLedEffects', 0x8071: 'RgbEffects',
        0x8080: 'PerKeyLighting', 0x8081: 'PerKeyLightingV2', 0x8100: 'OnboardProfiles',
    }

    def __init__(self, path, devidx=0xFF):
        self.fd = os.open(path, os.O_RDWR | os.O_NONBLOCK)
        self.devidx = devidx

    def close(self):
        os.close(self.fd)

    def request(self, feat_idx, fn, params=b'', timeout=1.0):
        msg = bytes([0x11, self.devidx, feat_idx, (fn << 4) | self.SWID]) + bytes(params)
        os.write(self.fd, msg.ljust(20, b'\0'))
        deadline = time.time() + timeout
        while (left := deadline - time.time()) > 0:
            r, _, _ = select.select([self.fd], [], [], left)
            if not r:
                break
            data = os.read(self.fd, 64)
            if len(data) < 5 or data[0] not in (0x10, 0x11):
                continue
            if data[2] == 0xFF and data[3] == feat_idx and data[4] == ((fn << 4) | self.SWID):
                raise RuntimeError(f'HID++ error 0x{data[5]:02x} for feature idx {feat_idx} fn {fn}')
            if data[2] == feat_idx and data[3] == ((fn << 4) | self.SWID):
                return data[4:]
        raise TimeoutError(f'no HID++ reply for feature idx {feat_idx} fn {fn}')

    def feature_index(self, feature_id):
        r = self.request(0x00, 0, bytes([feature_id >> 8, feature_id & 0xFF]))
        return r[0] or None  # 0 = not supported

    def list_features(self):
        fs = self.feature_index(0x0001)
        count = self.request(fs, 0)[0]
        feats = []
        for i in range(count + 1):
            r = self.request(fs, 1, bytes([i]))
            feats.append((i, (r[0] << 8) | r[1], r[3]))
        return feats
