"""macOS SDK sys/resource.h rusage_info_v0。两个边界读计数，不轮询。"""
from build import OUT, build
import ctypes as c
import gzip
import json
from pathlib import Path
import subprocess as sp
import sys
import time


def snap(pid):
    buf = (c.c_uint64 * 12)()
    if proc.proc_pid_rusage(pid, 0, c.byref(buf)) != 0:
        raise OSError(c.get_errno(), "proc_pid_rusage")
    return [time.monotonic_ns(), *buf[2:6], buf[8]]


def capture(name):
    with sp.Popen([OUT / "measure", name, "wall"], stdin=sp.PIPE, stdout=sp.PIPE) as p:
        try:
            samples = []
            for phase in (b"start", b"end"):
                assert p.stdout.readline().strip() == phase
                samples.append(snap(p.pid))
                p.stdin.write(b"ok\n")
                p.stdin.flush()
            data = p.stdout.read()
            assert p.wait() == 0
        finally:
            if p.poll() is None:
                p.kill()
    (folder / (name + ".csv.gz")).write_bytes(gzip.compress(data, mtime=0))
    return samples


def summary():
    obj = json.loads((folder / "runs.json").read_text())
    n, d = obj["timebase"]
    for case, (start, end) in obj["runs"].items():
        name="battle" if case=="baseline" else case
        dt, u, s, pkg, irq, _ = (y-x for x, y in zip(start, end))
        lines = gzip.decompress((folder / (case + ".csv.gz")).read_bytes()).decode().splitlines()
        if name != "battle":
            print(name, lines.pop(0))
        initial, final, count = [int(x.split("=")[1]) for x in lines.pop(0).split()]
        data = [[int(x) for x in row.split(",")] for row in lines]
        assert len(data) == count and final == (2400 if name == "battle" else 601)
        assert dt >= (30 if name == "battle" else 60)*10**9
        assert all(row[3] == 1 and row[4] == (602 if name == "battle" else 722)+i
                   and row[5] == (601+i if name == "battle" else 601) for i, row in enumerate(data))
        assert all(r[6]==r[7] and r[8]>=r[9]>0 for r in data)
        delays = [row[6] for row in data]
        assert initial == dict(paused=0, battle=0, wait=2**64*10**9-1, timer=233333332)[name]
        if name == "timer":
            assert delays == [0, 233333332] * 240
            assert [r[0] for r in data] == [k*250000000+i for k in range(240)
                                          for i in (233333332, 250000000)]
        elif name != "wait":
            assert not any(delays)
            assert all(r[0] == i*10**9//60 for i, r in enumerate(data, 1))
        assert all(a[1] < b[1] for a, b in zip(data, data[1:]))
        assert count == dict(battle=1800, paused=3600, wait=0, timer=480)[name]
        print(case, "callbacks", sum(r[8] for r in data), "valid", sum(r[9] for r in data), "initial", initial, "count", count, "zero", delays.count(0),
              "finite", sum(0 < x < 2**64*10**9-1 for x in delays),
              "seconds %.6f cpu_ms %.3f cpu_pct %.5f pkg %d irq %d" %
              (dt/1e9, (u+s)*n/d/1e6, (u+s)*n/d/dt*100, pkg, irq))
        if data:
            for key, values in [("elapsed_us", [row[2]/1e3 for row in data]),
                                ("interval_ms", [(b[1]-a[1])/1e6 for a, b in zip(data, data[1:])])]:
                values.sort()
                print(key, *(round(values[(len(values)*q-1)//100], 4) for q in (50, 95, 99, 100)))


folder = Path(sys.argv[2])
if sys.argv[1] in ("sample", "reverse"):
    folder.mkdir(parents=True, exist_ok=False)
    proc = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    ratio = (c.c_uint32 * 2)()
    assert c.CDLL(None).mach_timebase_info(c.byref(ratio)) == 0
    results = {"timebase": list(ratio), "runs": {}}
    build()
    modes = ["baseline", "battle"]
    cases = ["paused", "wait", "timer", *modes] if sys.argv[1] == "sample" else modes[::-1]
    for case in cases:
        print(case, flush=True)
        results["runs"][case] = capture(case)
        (folder / "runs.json").write_text(json.dumps(results, indent=2)+"\n")
summary()
