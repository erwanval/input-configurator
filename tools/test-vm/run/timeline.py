"""Checks the timeline of events in an `ic-sim watch --times on` log (ROADMAP M3: macro timing).

Usage: timeline.py <log> <expected> [--tolerance <ms>] [--first]

<expected> is a comma-separated list of `<name> <value>@<ms>`, e.g.
`KEY_E 1@0,KEY_E 0@32,BTN_LEFT 1@228`: each event, in order, at that time from the first one.
Only events whose name and value appear in the list are compared. Prints the timeline it read,
then exits 1 if an event is missing, out of order, or more than the tolerance (default 8 ms)
away from its expected time. With `--first`, only the first events are compared (a loop whose
last repetitions depend on when the harness released the key).
"""
import sys


def main():
    args = sys.argv[1:]
    tolerance = 8.0
    if '--tolerance' in args:
        i = args.index('--tolerance')
        tolerance = float(args[i + 1])
        del args[i:i + 2]
    first = '--first' in args
    if first:
        args.remove('--first')
    log, expected = args
    want = []
    for item in expected.split(','):
        event, at = item.strip().rsplit('@', 1)
        want.append((event, float(at)))
    names = {e for e, _ in want}
    got = []
    with open(log) as f:
        for line in f:
            parts = line.split()
            if len(parts) != 4 or not parts[0].isdigit():
                continue
            event = f'{parts[2]} {parts[3]}'
            if event in names:
                got.append((event, int(parts[0]) / 1000.0))
    if not got:
        print('no matching events')
        return 1
    start = got[0][1]
    timeline = [(e, t - start) for e, t in got]
    for e, t in timeline:
        print(f'{t:8.1f} ms  {e}')
    if first:
        timeline = timeline[:len(want)]
    if len(timeline) != len(want):
        print(f'expected {len(want)} events, got {len(timeline)}')
        return 1
    for (e, t), (we, wt) in zip(timeline, want):
        if e != we or abs(t - wt) > tolerance:
            print(f'mismatch: got {e} at {t:.1f} ms, expected {we} at {wt:.0f} ms (±{tolerance:.0f})')
            return 1
    print('timeline ok')
    return 0


if __name__ == '__main__':
    sys.exit(main())
