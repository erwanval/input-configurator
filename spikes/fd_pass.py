"""Spike (ROADMAP M2 step 6): the helper hands a hidden pad's open file to the user service.
Test VMs only. Standard library only (no python-evdev needed).

  sudo python3 fd_pass.py serve <devnode> <socket>
      As root: opens the (hidden) node, waits for one client on the Unix socket, sends it the
      open file (SCM_RIGHTS) and closes its own copy at once, as the helper will (SPEC §6.3).
  python3 fd_pass.py client <socket> <seconds>
      As the user: receives the file, grabs the node (EVIOCGRAB) and prints the buttons and axes
      it reads for that long, then releases the grab.
  python3 fd_pass.py hold <devnode> <seconds>
      As the user, before the hide: a program that already has the pad open (a game, Steam).
      Prints what it reads, and whether reads fail.
"""
import fcntl
import os
import select
import socket
import struct
import sys
import time

EVENT = struct.Struct('llHHi')
EVIOCGRAB = 0x40044590
EV_KEY, EV_ABS = 1, 3


def read_events(fd, seconds, label):
    end = time.time() + seconds
    n = 0
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.5)
        if not r:
            continue
        try:
            data = os.read(fd, EVENT.size * 64)
        except OSError as e:
            print(f'{label}: read failed: {e}')
            return
        for off in range(0, len(data), EVENT.size):
            _, _, ty, code, value = EVENT.unpack_from(data, off)
            if ty == EV_KEY or (ty == EV_ABS and code >= 0x10):
                n += 1
                print(f'{label}: type {ty} code {code:#x} value {value}')
    print(f'{label}: {n} button/hat events in {seconds}s')


mode = sys.argv[1] if len(sys.argv) > 1 else ''
if mode == 'serve':
    devnode, path = sys.argv[2], sys.argv[3]
    fd = os.open(devnode, os.O_RDWR | os.O_NONBLOCK | os.O_CLOEXEC)
    if os.path.exists(path):
        os.unlink(path)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(path)
    os.chmod(path, 0o666)
    srv.listen(1)
    conn, _ = srv.accept()
    uid = struct.unpack('3i', conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[1]
    socket.send_fds(conn, [b'pad'], [fd])
    os.close(fd)
    print(f'sent {devnode} to uid {uid}; own copy closed')
    conn.close()
    srv.close()
    os.unlink(path)
elif mode == 'client':
    path, seconds = sys.argv[2], float(sys.argv[3])
    c = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    c.connect(path)
    _, fds, _, _ = socket.recv_fds(c, 16, 1)
    fd = fds[0]
    fcntl.ioctl(fd, EVIOCGRAB, 1)
    print(f'received the pad\'s file as uid {os.getuid()}, grabbed')
    read_events(fd, seconds, 'service')
    fcntl.ioctl(fd, EVIOCGRAB, 0)
    os.close(fd)
elif mode == 'hold':
    devnode, seconds = sys.argv[2], float(sys.argv[3])
    fd = os.open(devnode, os.O_RDONLY | os.O_NONBLOCK)
    print(f'holding {devnode} open')
    read_events(fd, seconds, 'game')
    os.close(fd)
else:
    sys.exit(__doc__)
