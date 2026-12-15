"""macOS，两个已构建探针的工作树绝对路径。"""
import ctypes as c
import os
from pathlib import Path
import re
from statistics import median
import subprocess as sp
import sys

proc = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)


def observe(root, case):
    out = root / "target/p2"
    with (out / (case + ".log")).open("w") as log, sp.Popen(
        [out / "plain", case], cwd=root, stdin=sp.PIPE, stdout=sp.PIPE, stderr=log
    ) as p:
        samples = []
        for raw in p.stdout:
            buf = (c.c_uint64 * 12)()
            if proc.proc_pid_rusage(p.pid, 0, c.byref(buf)) != 0:
                if case == "long" and len(samples) == 59:
                    break
                raise OSError(c.get_errno(), "proc_pid_rusage")
            samples.append(raw.decode().strip() + "," + str(buf[8]))
            if case != "long":
                p.stdin.write(b"ok\n")
                p.stdin.flush()
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        assert not p.returncode, case
    assert len(samples) in ([59, 60] if case == "long" else [101])
    (out / (case + ".csv")).write_text("\n".join(samples) + "\n")
    rss = [int(s.split(",")[-1]) for s in samples]
    print(root.name, case, samples[0], samples[-1], "median", median(rss),
          "peak", usage.ru_maxrss, flush=True)


def measure(root, i, focus=False):
    out = root / "target/p2"
    label = "focus" if focus else "time"
    with (out / f"{label}{i}.csv").open("w") as f, sp.Popen(
        [out / ("focus" if focus else "plain")], cwd=root, stderr=f
    ) as p:
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        assert not p.returncode
    print(root.name, i, "peak", usage.ru_maxrss, flush=True)
    return [line.split(",") for line in (out / f"{label}{i}.csv").read_text().splitlines()[2:]]


def allocations(out):
    data = sp.check_output([out / "alloc", "measure"], stderr=sp.DEVNULL, text=True)
    blocks = re.findall(r"M131071\nF\n(.*?)M131069\nF\n(.*?)M131063\nF\n(.*?)M131059\nF\n(.*?)M131057\n", data, re.S)

    def count(s):
        sizes = list(map(int, re.findall(r"^[ACMR](\d+)", s, re.M)))
        return [len(sizes), s.splitlines().count("F"), sum(sizes)]

    result = []
    for push, sort, paint, copy in blocks:
        result.extend(map(count, [push, sort, push+sort, copy, push+sort+paint]))
    for i in range(0, len(result), 15):
        assert result[i:i+5] == result[i+5:i+10] == result[i+10:i+15], i
    return [values for i, values in enumerate(result) if i % 15 < 5]


def compare(roots, groups, focus=False):
    runs = {root: [] for root in roots}
    for i in range(groups):
        for root in roots[::(-1)**i]:
            runs[root].append(measure(root, i, focus))
    assert [x[:4] for x in runs[roots[0]][0]] == [x[:4] for x in runs[roots[1]][0]]
    for root in roots:
        out = root / "target/p2"
        alloc = [[] for _ in range(5)] if focus else allocations(out)
        assert len(alloc) == len(runs[root][0]) == (5 if focus else 180)
        with (out / ("focus.csv" if focus else "summary.csv")).open("w") as f:
            print("case,n,stage,cap,p50,p95,p99,total_ns,min95,max95" + ("" if focus else ",alloc,free,bytes"), file=f)
            for rows, counts in zip(zip(*runs[root]), alloc):
                assert all(row[:4] == rows[0][:4] for row in rows)
                cols = [list(map(int, x)) for x in list(zip(*rows))[4:]]
                print(*rows[0][:4], *map(median, cols), min(cols[1]), max(cols[1]),
                      *counts, sep=",", file=f)


if __name__ == "__main__":
    roots = [Path(x).resolve() for x in sys.argv[1:3]]
    mode = sys.argv[3] if len(sys.argv) > 3 else "all"
    if mode == "focus":
        compare(roots, 15, True)
    if mode in ("all", "time"):
        compare(roots, int(os.environ.get("P2_GROUPS", "7")))
    for key in ["reuse", "grow", "swap", "new", "close", "long"]:
        if mode in ("all", key, "life" if key != "long" else "long"):
            for root in roots:
                observe(root, key if key == "long" else "life-"+key)
