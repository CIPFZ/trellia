"""macOS Release 对照。参数为已通过 build.py 构建的基线和候选检出目录。"""
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys


def run(root, name, args):
    out = root / "target/g1"
    pid = os.fork()
    if pid == 0:
        with (out / (name + ".csv")).open("w") as f:
            os.dup2(f.fileno(), 2)
            os.execl(out / "plain", "plain", *args)
    _, status, usage = os.wait4(pid, 0)
    assert status == 0
    rows = (out / (name + ".csv")).read_text().splitlines()
    print(root.name, name, usage.ru_maxrss, rows[0], flush=True)
    return [line.split(",") for line in rows[1:]]


def allocations(root):
    out = root / "target/g1"
    text = subprocess.check_output([out / "alloc", "measure"], stderr=subprocess.DEVNULL, text=True)

    def samples(a, b):
        result = []
        for s in re.findall(f"M{a}\n(.*?)M{b}\n", text, re.S):
            sizes = list(map(int, re.findall(r"^[ACMR](\d+)", s, re.M)))
            result.append([len(sizes), sum(sizes)])
        assert result and result[0::3] == result[1::3] == result[2::3]
        return result[0::3]

    return [x+y for x, y in zip(samples(131071, 131069), samples(131063, 131059))]


base, new = map(Path, sys.argv[1:])
data = {base: [], new: []}
for i in range(7):
    for root in [base, new][::(-1)**i]:
        data[root].append(run(root, "run"+str(i), ["sprites"]))
    assert [r[:9] for r in data[base][-1]] == [r[:9] for r in data[new][-1]]
for i in range(7):
    more = run(new, "all"+str(i), [])
    data[new][i].extend(r for r in more if r[0] != "sprite")
for root in data:
    with (root / "target/g1/summary.csv").open("w") as f:
        print("mode,case,n,len,capacity,batches,vertices,indices,cold,p50_ns,p95_ns,p99_ns,"
              "copy50_ns,copy95_ns,copy99_ns,mean_ps,alloc,bytes,copy_alloc,copy_bytes", file=f)
        counts = allocations(root)
        assert len(counts) == len(data[root][0])
        for group, alloc in zip(zip(*data[root]), counts):
            assert all(row[:9] == group[0][:9] for row in group)
            values = [median(map(int, x)) for x in list(zip(*group))[9:]]
            print(*group[0][:9], *values, *alloc, sep=",", file=f)
