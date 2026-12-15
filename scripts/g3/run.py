"""G3.7：交替运行基线与候选探针，汇总计时、分配和目录开关。用法见 README。"""
import json
import os
from pathlib import Path
import re
import statistics
import subprocess as sp
import sys

base, new = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
what = sys.argv[3:] or ["time", "memory", "open"]
secs = os.environ.get("G3_SECS", "60")
rounds = int(os.environ.get("G3_ROUNDS", "3"))
dest = new / "target/g3/perf"
dest.mkdir(parents=True, exist_ok=True)


def probe(root, name):
    return root / "target/g3/probe" / name


def timed(root, scenario, n):
    with sp.Popen([probe(root, "plain"), "time", scenario, str(n), secs], stdout=sp.PIPE, text=True) as p:
        out = p.stdout.read()
        _, status, usage = os.wait4(p.pid, 0)
        assert os.waitstatus_to_exitcode(status) == 0, out
    row = json.loads(out)
    row.update(build=root.name, rss_peak=usage.ru_maxrss)
    print(json.dumps(row, ensure_ascii=False), flush=True)
    return row


def time():
    jobs = [(base, "g2"), (new, "g2"), (new, "dual"), (new, "interrupt"), (new, "rehearse"), (new, "retry")]
    rows = []
    for r in range(rounds):
        for n in (1, 100):
            # 每轮轮换顺序，避免固定先后带来的热状态偏差。
            for root, scenario in jobs[r % len(jobs):] + jobs[:r % len(jobs)]:
                rows.append(dict(timed(root, scenario, n), round=r))
    (dest / "time.jsonl").write_text("".join(json.dumps(x, ensure_ascii=False) + "\n" for x in rows))
    print("| 构建 | 场景 | 实例 | 每轮帧数 | P50 / P95 / P99 µs（三轮中位数） | P95 范围 µs | 峰值 RSS MiB |")
    print("|---|---|---:|---|---|---|---:|")
    for root, scenario in jobs:
        for n in (1, 100):
            g = [x for x in rows if x["build"] == root.name and x["scenario"] == scenario and x["instances"] == n]
            med = lambda k: statistics.median(x[k] for x in g) / 1000
            p95 = [x["p95"] / 1000 for x in g]
            print(f"| {root.name} | {scenario} | {n} | {', '.join(str(x['frames']) for x in g)} | "
                  f"{med('p50'):.2f} / {med('p95'):.2f} / {med('p99'):.2f} | {min(p95):.2f}～{max(p95):.2f} | "
                  f"{max(x['rss_peak'] for x in g) / 2**20:.2f} |")


def regions(data, marks):
    """按标记大小切分观察器输出，返回每段的申请次数、释放次数、申请字节与存活变化。"""
    pattern = "|".join(str(m) for m in marks)
    cuts = [m for m in re.finditer(rf"^A({pattern}) \d+\nF0 \d+\n", data, re.M)]
    result = []
    for a, b in zip(cuts, cuts[1:]):
        body = data[a.end():b.start()]
        allocs = re.findall(r"^A(\d+) (\d+)$", body, re.M)
        frees = re.findall(r"^F0 (\d+)$", body, re.M)
        live = sum(int(x[1]) for x in allocs) - sum(map(int, frees))
        result.append((int(a.group(1)), int(b.group(1)), len(allocs), len(frees),
                       sum(int(x[0]) for x in allocs), live))
    return result


def memory():
    for root in (base, new):
        out = sp.run([probe(root, "alloc"), "memory"], capture_output=True, text=True, check=True)
        sizes = sp.run([probe(root, "plain"), "sizes"], capture_output=True, text=True, check=True).stdout.strip()
        (dest / f"memory-{root.name}.txt").write_text(out.stderr)
        rows = regions(out.stdout, [131071, 131069, 131063, 131059, 131057, 131053, 131051, 131049,
                                    131047, 131041, 131039, 131033, 131029, 131019, 131017, 131013])
        print(f"## {root.name} {sizes}")
        print("| 起 | 止 | 申请 | 释放 | 申请字节 | 存活变化 |")
        print("|---|---|---:|---:|---:|---:|")
        for row in rows:
            print("| " + " | ".join(map(str, row)) + " |")


def open_close():
    fox = new / "assets/demo/fox"
    out = sp.run([probe(new, "open"), fox], capture_output=True, text=True, check=True)
    (dest / "open.txt").write_text(out.stderr)
    rows = regions(out.stdout, [131027, 131023, 131021])
    total = 0
    print("| 轮 | 打开存活 | 释放后变化 | 净变化累计 | RSS MiB |")
    print("|---:|---:|---:|---:|---:|")
    rss = re.findall(r"rss=(\d+|NA)", out.stderr)
    opened = [r for r in rows if r[0] == 131027]
    closed = [r for r in rows if r[0] == 131023]
    assert len(opened) == len(closed) == len(rss) == 20, "目录开关采样不完整"
    for i, (o, c) in enumerate(zip(opened, closed)):
        total += o[5] + c[5]
        mib = "NA" if rss[i] == "NA" else f"{int(rss[i]) / 2**20:.2f}"
        print(f"| {i} | {o[5]} | {c[5]} | {total} | {mib} |")


for step in what:
    {"time": time, "memory": memory, "open": open_close}[step]()
