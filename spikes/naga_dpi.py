"""Spike (ROADMAP M2 step 1): Naga Trinity DPI over the Razer protocol.

  python3 naga_dpi.py read
      Reads the current DPI (NOSTORE) and the stored one (VARSTORE). Changes nothing.
  python3 naga_dpi.py set <dpi>
      Reads both values, writes <dpi> to the mouse's working memory only (NOSTORE), reads both back.
      The stored value must not change. The previous DPI is NOT restored, so a replug can be checked.
  python3 naga_dpi.py range
      Writes a series of values (NOSTORE only), reads each back to find the range and step, then
      writes back the DPI read at the start. The stored value is checked at the end.

Protocol from OpenRazer's driver (razercommon.h, razerchromacommon.c): a 90-byte report sent as a
HID feature report (report id 0, wIndex 0 = USB interface 0), answered with GET_REPORT 600 us later.
  status, transaction id, remaining packets (2, BE), protocol type, data size, class, command,
  arguments[80], crc (XOR of bytes 2..87), reserved.
Get DPI: class 0x04, command 0x85, size 7, arg0 = storage. Set DPI: class 0x04, command 0x05, size 7,
arg0 = storage, X and Y as big-endian u16. NOSTORE = 0x00, VARSTORE = 0x01.
OpenRazer's set_dpi_xy always sends VARSTORE (onboard storage); this script never does: every set
command is built by set_report(), which hard-codes NOSTORE.
"""
import fcntl
import os
import sys
import time

from common import NAGA, hidraw_nodes

NOSTORE, VARSTORE = 0x00, 0x01
STATUS = {0x00: 'new', 0x01: 'busy', 0x02: 'ok', 0x03: 'failure', 0x04: 'timeout', 0x05: 'not supported'}
REPORT_LEN = 90


def _ioc(direction, nr, size):
    return (direction << 30) | (size << 16) | (ord('H') << 8) | nr


def HIDIOCSFEATURE(n):
    return _ioc(3, 0x06, n)


def HIDIOCGFEATURE(n):
    return _ioc(3, 0x07, n)


def report(tid, cls, cmd, args):
    r = bytearray(REPORT_LEN)
    r[1] = tid
    r[5] = 7
    r[6] = cls
    r[7] = cmd
    r[8:8 + len(args)] = bytes(args)
    crc = 0
    for b in r[2:88]:
        crc ^= b
    r[88] = crc
    return r


def get_report(tid, storage):
    assert storage in (NOSTORE, VARSTORE)
    return report(tid, 0x04, 0x85, [storage])


def set_report(tid, dpi):
    # The only place a set command is built. Storage is always NOSTORE: never onboard memory.
    assert 100 <= dpi <= 0xFFFF
    return report(tid, 0x04, 0x05, [NOSTORE, dpi >> 8, dpi & 0xFF, dpi >> 8, dpi & 0xFF, 0, 0])


class Naga:
    def __init__(self):
        paths = [p for p, iface in hidraw_nodes(*NAGA) if iface == 0]
        if not paths:
            sys.exit('Naga Trinity hidraw node on USB interface 0 not found')
        self.path = paths[0]
        self.fd = os.open(self.path, os.O_RDWR)
        self.tid = None

    def transact(self, req):
        buf = bytearray(1 + REPORT_LEN)  # report id 0, then the report
        buf[1:] = req
        for _ in range(5):
            fcntl.ioctl(self.fd, HIDIOCSFEATURE(len(buf)), bytes(buf))
            time.sleep(0.001)
            resp = bytearray(1 + REPORT_LEN)
            fcntl.ioctl(self.fd, HIDIOCGFEATURE(len(resp)), resp, True)
            r = resp[1:]
            if r[0] == 0x01:  # busy
                time.sleep(0.01)
                continue
            if r[6] != req[6] or r[7] != req[7]:
                raise RuntimeError(f'reply for another command: {r[:10].hex(" ")}')
            return r
        raise RuntimeError('device stayed busy')

    def find_tid(self):
        # 0x3F first: OpenRGB's lighting replies on this mouse carry it, and a wrong id stalls
        # the SET_REPORT until the kernel's 5 s timeout instead of failing.
        for tid in (0x3F, 0xFF, 0x1F):
            try:
                r = self.transact(get_report(tid, NOSTORE))
            except TimeoutError:
                print(f'  transaction id 0x{tid:02x}: timed out')
                continue
            print(f'  transaction id 0x{tid:02x}: status {STATUS.get(r[0], hex(r[0]))}')
            if r[0] == 0x02:
                self.tid = tid
                return
        sys.exit('no transaction id answered with success')

    def get(self, storage):
        r = self.transact(get_report(self.tid, storage))
        if r[0] != 0x02:
            raise RuntimeError(f'get DPI: status {STATUS.get(r[0], hex(r[0]))}')
        return (r[9] << 8) | r[10], (r[11] << 8) | r[12]

    def set(self, dpi):
        r = self.transact(set_report(self.tid, dpi))
        return STATUS.get(r[0], hex(r[0]))


def show(dev, label):
    cur, stored = dev.get(NOSTORE), dev.get(VARSTORE)
    print(f'{label}: current {cur[0]}x{cur[1]}, stored {stored[0]}x{stored[1]}')
    return cur, stored


mode = sys.argv[1] if len(sys.argv) > 1 else 'read'
dev = Naga()
print(f'{dev.path} (interface 0)')
dev.find_tid()
_, stored0 = show(dev, 'before')

if mode == 'read':
    pass
elif mode == 'set':
    dpi = int(sys.argv[2])
    print(f'set {dpi} (NOSTORE): {dev.set(dpi)}')
    _, stored1 = show(dev, 'after')
    print('stored value unchanged' if stored1 == stored0 else '!!! STORED VALUE CHANGED')
elif mode == 'range':
    start = dev.get(NOSTORE)[0]
    try:
        for dpi in (100, 125, 150, 175, 200, 250, 800, 850, 860, 875, 900, 1000,
                    15900, 15950, 16000, 16050, 16100, 20000, 30000):
            status = dev.set(dpi)
            got = dev.get(NOSTORE)
            print(f'  set {dpi:5d}: {status:8s} read back {got[0]}x{got[1]}')
            time.sleep(0.05)
    finally:
        print(f'restore {start}: {dev.set(start)}')
    _, stored1 = show(dev, 'after')
    print('stored value unchanged' if stored1 == stored0 else '!!! STORED VALUE CHANGED')
else:
    sys.exit(__doc__)
os.close(dev.fd)
