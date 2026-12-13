"""在 macOS 上离线构建并依次采集三个无窗口场景。仅使用 Python 标准库。"""
import csv
import ctypes as c
import gzip
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
DRIVER = ROOT / "target/a2-driver"


def build():
    # 直接使用 Cargo 返回的同一批 Release 产物，避免新增依赖边或修改锁文件。
    cargo = ["cargo", "--config", f"build.build-dir='{ROOT}/target/a2-build'",
             "build", "--release", "--frozen", "-p", "sprites", "-p", "lane_demo",
             "--message-format=json-render-diagnostics"]
    cmd = ["rustc", "--edition=2024", "-O", "scripts/a2/headless.rs"]
    paths = set()
    for line in subprocess.check_output(cargo, text=True).splitlines():
        msg = json.loads(line)
        if msg["reason"] != "compiler-artifact":
            continue
        name = msg["target"]["name"]
        for path in map(Path, msg["filenames"]):
            if path.suffix in (".rlib", ".dylib"):
                paths.add(path.parent)
                if name in ("sprites", "lane_demo", "trellia"):
                    cmd.extend(["--extern", f"{name}={path}"])
    for path in sorted(paths):
        cmd.extend(["-L", f"dependency={path}"])
    test = DRIVER.with_name("a2-test")
    subprocess.run([*cmd, "--test", "-o", test], check=True)
    subprocess.run([test], check=True)
    subprocess.run([*cmd, "-o", DRIVER], check=True)


def sample(pid):
    # macOS SDK sys/resource.h 中 rusage_info_v0 的 UUID 占前 16 字节。
    buf = (c.c_uint64 * 12)()
    if proc.proc_pid_rusage(pid, 0, c.byref(buf)) != 0:
        raise OSError(c.get_errno(), "proc_pid_rusage")
    return time.monotonic_ns(), buf[2], buf[3], buf[8]


def record(case, name, folder):
    print(time.strftime("%T"), name, flush=True)
    with subprocess.Popen([DRIVER, case], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        def expect(label):
            if not select.select([p.stdout], [], [], 15)[0] or p.stdout.readline().strip() != label:
                raise RuntimeError(f"{label!r} 未收到")

        def ack():
            p.stdin.write(b"ok\n")
            p.stdin.flush()

        try:
            expect(b"warmup")
            ack()
            expect(b"start")
            stats = [sample(p.pid)]
            ack()
            while not select.select([p.stdout], [], [], 0.1)[0]:
                stats.append(sample(p.pid))
                if stats[-1][0] - stats[0][0] > 35_000_000_000:
                    raise RuntimeError("采集超时")
            expect(b"done")
            stats.append(sample(p.pid))
            ack()
            frames = p.stdout.read()
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            if p.returncode or len(frames.splitlines()) != 1801:
                raise RuntimeError(f"{name} 采集失败")
        finally:
            if p.poll() is None:
                p.kill()

    with gzip.open(folder / f"{name}.csv.gz", "wb") as out:
        out.write(frames)
    with gzip.open(folder / f"{name}-proc.csv.gz", "wt", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["elapsed_ns", "user_ticks", "system_ticks", "rss_bytes"])
        writer.writerows((t - stats[0][0], u, s, r) for t, u, s, r in stats)
    return {"peak_rss_bytes": usage.ru_maxrss, "user_s": usage.ru_utime,
            "system_s": usage.ru_stime, "proc_samples": len(stats)}


if __name__ == "__main__":
    os.chdir(ROOT)
    os.environ["TRELLIA_ASSETS"] = str(ROOT / "assets")
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=False)
    proc = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    ratio = (c.c_uint32 * 2)()
    if c.CDLL(None).mach_timebase_info(c.byref(ratio)) != 0:
        raise RuntimeError("无法读取时钟比例")
    build()
    meta = {"commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
            "rustc": subprocess.check_output(["rustc", "-Vv"], text=True).strip(),
            "mach_timebase": list(ratio), "runs": {}}
    for i in range(1, 4):
        for case in ("sprites", "battle", "paused"):
            name = f"{case}-{i}"
            meta["runs"][name] = record(case, name, folder)
            (folder / "runs.json").write_text(json.dumps(meta, indent=2) + "\n")
