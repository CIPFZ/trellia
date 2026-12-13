"""沿用 E2 静态等待，在进程两端记录 RSS，退出时读取峰值。"""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "e2-wake"))
import build

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=False)
proc = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)
ratio = (c.c_uint32 * 2)()
assert c.CDLL(None).mach_timebase_info(c.byref(ratio)) == 0
exe = build.build()
for index in range(1, 4):
    data = {"mach_timebase": list(ratio)}
    with sp.Popen([exe, "wait", "wall"], stdin=sp.PIPE, stdout=sp.PIPE) as p:
        for phase in ("start", "end"):
            assert p.stdout.readline().strip().decode() == phase
            buf = (c.c_uint64 * 12)()
            assert proc.proc_pid_rusage(p.pid, 0, c.byref(buf)) == 0
            data[phase] = dict(zip(("ns", "user", "system", "pkg", "irq", "rss"),
                                   [time.monotonic_ns(), *buf[2:6], buf[8]]))
            p.stdin.write(b"ok\n")
            p.stdin.flush()
        data["output"] = p.stdout.read().decode()
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        assert p.returncode == 0
        data["peak_rss"] = usage.ru_maxrss
    print(data, flush=True)
    (out / f"{index}.json").write_text(json.dumps(data, indent=2)+"\n")
