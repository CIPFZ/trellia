"""校验 A2 的九个独立进程，输出可直接复核的 Markdown 表格。"""
import csv
import gzip
import json
from pathlib import Path
import sys


def distribution(values):
    data = sorted(values)
    return tuple(data[(p * len(data) - 1) // 100] for p in (50, 95, 99, 100))


def process_metrics(rows, timebase):
    elapsed = rows[-1]["elapsed_ns"] - rows[0]["elapsed_ns"]
    ticks = sum(rows[-1][k] - rows[0][k] for k in ("user_ticks", "system_ticks"))
    cpu = 100 * ticks * timebase[0] / timebase[1] / elapsed
    return elapsed, cpu, max(r["rss_bytes"] for r in rows)


def read_rows(path):
    with gzip.open(path, "rt", newline="") as f:
        return [{k: v if k == "scene" else int(v) for k, v in row.items()}
                for row in csv.DictReader(f)]


def check_frames(rows, case):
    scene = {"sprites": "Sprites", "battle": "Battle", "paused": "Paused"}[case]
    if len(rows) != 1800:
        raise ValueError("逐帧样本数不符")
    last = None
    for i, r in enumerate(rows, 601):
        tick = 601 if case == "paused" else i
        if (r["frame"], r["scene"], r["tick"]) != (i, scene, tick):
            raise ValueError(f"{case} 第 {i} 帧场景或 tick 不符")
        if last is not None and r["start_ns"] - last != r["interval_ns"]:
            raise ValueError(f"第 {i} 帧间隔不符")
        last = r["start_ns"]


def report(folder):
    meta = json.loads((folder / "runs.json").read_text())
    expected = {f"{case}-{i}" for case in ("sprites", "battle", "paused") for i in range(1, 4)}
    if set(meta["runs"]) != expected:
        raise ValueError("需要三个场景各三轮完整的进程数据")
    print("| 轮次 | 单帧 µs | 起点间隔 ms | ≥ 参考值 | 采集 s | 进程 CPU | RSS 采样峰值 MiB | 全程峰值 MiB |")
    print("|---|---|---|---:|---:|---:|---:|---:|")
    for case in ("sprites", "battle", "paused"):
        commands = None
        for i in range(1, 4):
            name = f"{case}-{i}"
            run = meta["runs"][name]
            frames = read_rows(folder / f"{name}.csv.gz")
            check_frames(frames, case)
            current = [r["commands"] for r in frames]
            if commands is not None and commands != current:
                raise ValueError(f"{name} 绘制命令数量与同组前一轮不一致")
            commands = current
            stats = read_rows(folder / f"{name}-proc.csv.gz")
            elapsed, cpu, rss = process_metrics(stats, meta["mach_timebase"])
            if len(stats) != run["proc_samples"] or not 30e9 <= elapsed < 31e9:
                raise ValueError(f"{name} 进程采样不完整")
            if cpu * elapsed / 1e11 > run["user_s"] + run["system_s"] + 0.001:
                raise ValueError(f"{name} CPU 计数与全程用时不符")
            times = [r["frame_ns"] for r in frames]
            work = " / ".join(f"{t / 1000:.3f}" for t in distribution(times))
            gaps = " / ".join(f"{t / 1e6:.3f}" for t in distribution(r["interval_ns"] for r in frames))
            count = sum(t >= (4e6 if case == "sprites" else 2e6) for t in times)
            peak = run["peak_rss_bytes"]
            print(f"| {name} | {work} | {gaps} | {count if case != 'paused' else '—'} "
                  f"| {elapsed / 1e9:.3f} | {cpu:.3f}% | {rss / 2**20:.2f} | {peak / 2**20:.2f} |")


if __name__ == "__main__":
    report(Path(sys.argv[1]))
