"""Darwin 独立进程。分配记录和容量采样分开，计时沿用 A2。"""
import ctypes as c
import gzip
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time

from build import OUT


def observe(folder):
    folder.mkdir(exist_ok=False)
    costs = {}
    for i in range(1, 4):
        for case in ("sprites", "battle", "paused", "micro", "passes"):
            key = f"{case}-{i}"
            costs[key] = {}
            prior = None
            for exe in (["alloc", "plain"] if i == 2 else ["plain", "alloc"]):
                start = time.monotonic_ns()
                p = sp.run([OUT / exe, case], capture_output=True)
                costs[key][exe] = time.monotonic_ns()-start
                if p.returncode:
                    raise RuntimeError(p.stderr[-1000:])
                assert prior is None or prior == p.stderr
                prior = p.stderr
                if exe == "alloc":
                    for ext, data in (("labels", p.stderr), ("events", p.stdout)):
                        (folder / f"{key}.{ext}.gz").write_bytes(gzip.compress(data, mtime=0))
                else:
                    assert not p.stdout
    (folder / "observer_ns.json").write_text(json.dumps(costs, indent=2)+"\n")


def retain(folder):
    folder.mkdir(exist_ok=False)
    proc = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    peaks = {}
    released = {}
    for assets in ["fixed", "grow"]:
        for log in ["take", "keep"]:
            name = f"{assets}-{log}"
            lines = ["round,phase,depth,entities,images,rgba,logical,ecs,ecs_cap,scene,scene_cap,"
                     "draw,draw_cap,snapshot,snapshot_cap,queue,queue_cap,log,log_cap,rss,sampled_peak"]
            high = 0
            with sp.Popen([OUT / "retain", assets, log], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE) as p:
                for raw in p.stdout:
                    buf = (c.c_uint64 * 12)()
                    assert proc.proc_pid_rusage(p.pid, 0, c.byref(buf)) == 0
                    high = max(high, buf[8])
                    if raw.strip()==b"dropped":
                        released[name] = {"rss": buf[8]}
                    else:
                        lines.append(f"{raw.decode().strip()},{buf[8]},{high}")
                    p.stdin.write(b"ok\n")
                    p.stdin.flush()
                _, status, usage = os.wait4(p.pid, 0)
                p.returncode = os.waitstatus_to_exitcode(status)
                err = p.stderr.read().decode()
                assert p.returncode == 0 and len(lines) == 56, err
                released[name]["ecs_stride"] = int(err.strip().split("ecs_stride=")[1])
                peaks[name] = usage.ru_maxrss
            (folder / f"{name}.csv").write_text("\n".join(lines)+"\n")
    (folder / "released.json").write_text(json.dumps(released, indent=2)+"\n")
    (folder / "peak_rss.json").write_text(json.dumps(peaks, indent=2)+"\n")


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    retain(out / "retain")
    observe(out / "alloc")
