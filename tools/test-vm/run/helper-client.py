#!/usr/bin/python3 -I
# A raw client of the controller helper's socket (ADR 0021), for layer 2 scenarios: requests the
# service would send, and ones it never sends. Test VMs only.
#   helper-client.py send <request>...       sends each request, prints each answer
#   helper-client.py hold <request> <secs>   sends it, then keeps the connection open
# `@<phys prefix>` in a request is replaced by the sysfs path of the first input device whose phys
# starts with it.
import glob
import os
import socket
import struct
import sys
import time


def input_path(prefix):
    for d in sorted(glob.glob("/sys/class/input/input*")):
        try:
            with open(d + "/phys") as f:
                if f.read().strip().startswith(prefix):
                    return os.path.realpath(d)
        except OSError:
            pass
    sys.exit(f"no input device with phys {prefix}*")


def expand(request):
    return " ".join(input_path(w[1:]) if w.startswith("@") else w for w in request.split(" "))


def recv_exact(s, n):
    data = b""
    while len(data) < n:
        chunk = s.recv(n - len(data))
        if not chunk:
            sys.exit("the helper closed the connection")
        data += chunk
    return data


def connect():
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect("/run/input-configurator-helper.sock")
    hello = b""
    while not hello.endswith(b"\n"):
        hello += recv_exact(s, 1)
    print("hello", hello.decode().strip(), flush=True)
    return s


def ask(s, request):
    text = expand(request).encode()
    s.sendall(struct.pack("<I", len(text)) + text)
    (n,) = struct.unpack("<I", recv_exact(s, 4))
    print(f"{request} -> {recv_exact(s, n).decode()}", flush=True)


cmd, args = sys.argv[1], sys.argv[2:]
s = connect()
if cmd == "send":
    for r in args:
        ask(s, r)
elif cmd == "hold":
    ask(s, args[0])
    time.sleep(float(args[1]))
else:
    sys.exit("usage: helper-client.py send <request>... | hold <request> <secs>")
