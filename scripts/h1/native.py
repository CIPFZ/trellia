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


def record(exe,mode,out):
    log=out/(mode+".stderr")
    with log.open("w") as err, sp.Popen([exe,mode,out,FOX],stdout=sp.PIPE,stderr=err,text=True,cwd=out) as p:
        try:
            if not select.select([p.stdout],[],[],30)[0] or p.stdout.readline().strip()!="ready":
                raise RuntimeError(f"{mode} 启动失败，见 {log}")
            time.sleep(1)
            raw=[]
            start=time.monotonic()
            for k in range(61):
                time.sleep(max(0,start+k-time.monotonic()))
                raw.append(device.snap(p.pid))
            logtext=p.communicate(timeout=12)[0]
            assert p.returncode==0 and "callbacks " in logtext,logtext
            dt=raw[-1][0]-raw[0][0]
            result=dict(cpu_percent=100*sum(raw[-1][i]-raw[0][i] for i in [1,2])/dt,
                        interrupt_wakeups_s=1e9*(raw[-1][3]-raw[0][3])/dt,
                        rss_peak=max(v[5] for v in raw),rss_end=raw[-1][5],
                        callbacks_with_resume=logtext.strip(),raw=raw)
            (out/(mode+".json")).write_text(json.dumps(result,indent=2))
        finally:
            if p.poll() is None:
                p.terminate()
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
    (out/"device.json").write_text(json.dumps(device.device(),indent=2))
    capture(exe,out)
    for case in ("empty","idle","paused","hidden"):
        print(case,flush=True)
        record(exe,case,out)
    print("采集结束",out)


if __name__=="__main__":
    main()
