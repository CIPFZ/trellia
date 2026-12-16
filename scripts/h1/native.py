"""Mac 原生窗口探针。只创建独立测试目录，关闭重开，不开放在线替换。"""
import json
import os
from pathlib import Path
import select
import shutil
import subprocess as sp
import sys
import tempfile
import time
import traceback
from measure import ROOT, OUTPUT, FOX

sys.path.insert(0,str(ROOT/"scripts/e5"))
sys.path.insert(0,str(ROOT/"scripts"))
import device
import gen_fox


def build(out):
    build_dir=OUTPUT/"probe-build"
    env=dict(os.environ,CARGO_BUILD_BUILD_DIR=str(build_dir/"objects"),CARGO_TARGET_DIR=str(build_dir))
    copy=out/"source"
    copy.mkdir()
    for name in ("Cargo.toml","Cargo.lock","rust-toolchain.toml"):
        shutil.copyfile(ROOT/name,copy/name)
    for name in ("crates","examples","tools"):
        shutil.copytree(ROOT/name,copy/name)
    src=copy/"tools/animator/src"
    p=src/"main.rs"
    p.write_text(p.read_text().split("fn main()")[0]+'\ninclude!("probe.rs");\n')
    shutil.copyfile(Path(__file__).with_name("probe.rs"),src/"probe.rs")
    sp.run(["cargo","build","--release","--frozen","-p","trellia-animator"],cwd=copy,env=env,check=True)
    exe=out/"probe"
    shutil.copy(build_dir/"release/trellia-animator",exe)
    return exe


def summarize(raw, timebase):
    """按 device.snap 的字段顺序换算计数，只有 CPU 时间使用 Mach 时基。"""
    if len(raw) < 2 or min(timebase) <= 0:
        raise ValueError("缺少进程样本或时基无效")
    for a, b in zip(raw, raw[1:]):
        if b[0] <= a[0] or any(y < x for x, y in zip(a[1:5], b[1:5])):
            raise ValueError("采样时钟或进程计数回退")
    dt, user, system, _pkg, irq, _, _ = [y-x for x, y in zip(raw[0], raw[-1])]
    numer, denom = timebase
    return dict(cpu_percent=100*(user+system)*numer/denom/dt,
                interrupt_wakeups_s=1e9*irq/dt,
                rss_peak=max(v[5] for v in raw), rss_end=raw[-1][5])


def frames(log, start, end):
    rows = [line.split() for line in log.splitlines()]
    if not rows or any(len(row) != 5 for row in rows):
        raise ValueError("缺少完整回调日志")
    measured = [r for r in rows if start <= int(r[0]) < end]
    return dict(callbacks=len(measured),
                repaint_requested=sum(r[4] == "true" for r in measured),
                events=sum(int(r[3]) for r in measured),
                last_focus_visible=next((r[1:3] for r in reversed(rows) if int(r[0]) < end), None))


def record(exe, mode, out, timebase):
    log = out/(mode+".stderr")
    with log.open("w") as err, sp.Popen([exe, mode, out, FOX], stdin=sp.PIPE,
                                        stdout=sp.PIPE, stderr=err, text=True, cwd=out) as p:
        try:
            if not select.select([p.stdout], [], [], 30)[0] or p.stdout.readline().strip() != "ready":
                raise RuntimeError(f"{mode} 启动失败，见 {log}")
            base = time.monotonic_ns()
            time.sleep(2)
            start = time.monotonic()
            raw = []
            with (out/(mode+".jsonl")).open("w") as samples:
                for k in range(61):
                    time.sleep(max(0, start+k-time.monotonic()))
                    raw.append(device.snap(p.pid))
                    print(json.dumps(raw[-1]), file=samples, flush=True)
            counts = frames((out/(mode+".frames")).read_text(), raw[0][0]-base, raw[-1][0]-base)
            result = dict(**summarize(raw, timebase), **counts, start_ns=raw[0][0]-base, raw=raw)
            (out/(mode+".json")).write_text(json.dumps(result, indent=2))
            print(mode, counts, flush=True)
            p.communicate("close\n", timeout=8)
            if p.returncode:
                raise RuntimeError(f"{mode} 退出异常，见 {log}")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait(timeout=5)


def capture(exe,out):
    b=out/"B"
    shutil.copytree(FOX,b)
    gen_fox.OUT=str(b/"images")
    gen_fox.PAD=(22,155,220)
    gen_fox.open_paw()
    colors=[]
    for name,source in [("A1",FOX),("B1",b),("A2",FOX)]:
        folder=out/name
        folder.mkdir()
        log=sp.check_output([exe,"capture",folder,source],cwd=out,text=True,timeout=35)
        (folder/"shots.txt").write_text(log)
        shots=[s.split() for s in log.splitlines() if s.startswith("shot ")]
        assert len(shots)==4 and [int(s[7]) for s in shots]==[0,0,2,2],shots
        data=(folder/"1-wave.ppm").read_bytes()
        _,size,_,pixels=data.split(b"\n",3)
        w,h=map(int,size.split())
        x,y=map(lambda v:round(float(v)),shots[1][5:7])
        assert 0<=x<w and 0<=y<h
        i=3*(x+w*y)
        colors.append(list(pixels[i:i+3]))
    (out/"colors.json").write_text(json.dumps(colors))
    assert colors[0]==colors[2] and colors[0]!=colors[1],colors


def main():
    OUTPUT.mkdir(parents=True,exist_ok=True)
    out=Path(tempfile.mkdtemp(prefix="mac-",dir=OUTPUT))
    print(out,flush=True)
    exe=build(out)
    if "--build-only" in sys.argv:
        return
    if not device.displays()["active"]:
        raise SystemExit("未连接图形桌面，无法运行原生窗口")
    info=device.device()
    (out/"device.json").write_text(json.dumps(info,indent=2))
    if "--metrics-only" not in sys.argv:
        capture(exe,out)
    failed = []
    for case in ("empty", "idle", "paused", "hidden"):
        print(case, flush=True)
        try:
            record(exe, case, out, info["timebase"])
        except Exception:
            failed.append(case)
            (out/(case+".failure")).write_text(traceback.format_exc())
            traceback.print_exc()
    if failed:
        raise SystemExit(f"需复核 {failed}，见 {out}")
    print("采集结束",out)


if __name__=="__main__":
    main()
