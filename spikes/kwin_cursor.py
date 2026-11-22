"""Read the global cursor position on KDE Plasma (Wayland) via a one-shot KWin script.

This is how the real app could *record* absolute positions on KDE: Wayland doesn't let
ordinary clients query the cursor, but KWin scripts can, and console.info() lands in the system journal.
"""
import os
import subprocess
import tempfile
import time

TMP = os.environ.get('SPIKE_TMP', tempfile.gettempdir())


def _qdbus(*args):
    return subprocess.run(['qdbus', 'org.kde.KWin', *args], capture_output=True, text=True, check=True).stdout.strip()


def cursor_pos(timeout=2.0):
    tag = f'SPIKECURSOR{time.time_ns()}'
    path = os.path.join(TMP, f'{tag}.js')
    with open(path, 'w') as f:
        f.write(f'console.info("{tag} " + workspace.cursorPos.x + "," + workspace.cursorPos.y);')
    try:
        sid = _qdbus('/Scripting', 'org.kde.kwin.Scripting.loadScript', path, tag)
        _qdbus(f'/Scripting/Script{sid}', 'org.kde.kwin.Script.run')
        deadline = time.time() + timeout
        while time.time() < deadline:
            out = subprocess.run(['journalctl', '-o', 'cat', '--since', '-10s', '--no-pager'],
                                 capture_output=True, text=True).stdout
            for line in out.splitlines():
                if tag in line:
                    x, y = line.split(tag, 1)[1].strip().split(',')
                    return float(x), float(y)
            time.sleep(0.05)
        raise TimeoutError('cursor position not found in journal')
    finally:
        try:
            _qdbus('/Scripting', 'org.kde.kwin.Scripting.unloadScript', tag)
        except subprocess.CalledProcessError:
            pass
        os.remove(path)


if __name__ == '__main__':
    t = time.time()
    print('cursor at', cursor_pos(), f'({(time.time() - t) * 1000:.0f} ms)')
