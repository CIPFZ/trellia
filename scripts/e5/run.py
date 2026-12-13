"""单台 Mac 独立运行。子进程只在边界打印标记，逐帧 CSV 在退出时落盘。"""
import argparse
import gzip
import json
import os
from pathlib import Path
import select
import shutil
import subprocess as sp
import sys
import time
from build import (ROOT, HERE, VERSIONS, PROGRAMS, prepare, cargo, instrument, workloads,
                   source, exe, save, sha, require, manifest, verify_inputs)
from device import device, connected, snap


def plan():
    for v in VERSIONS:
        for i in range(1,4):
            for mode in ("sprites","battle"):
                yield v,mode,i
        yield v,"pause",1
    for mode in ("wait","timer","texture"):
        yield "current",mode,1


def launch(out,v,mode,folder,*,dry=False,stock=False,timeout=15):
    program="sprites" if mode in ("sprites","manual","manual-frozen") else "lane_demo"
    folder.mkdir(parents=True)
    csv=folder/"frames.csv"
    cmd=[exe(out,v,program,not stock)]
    if program=="sprites":
        cmd+=["--count","1000"]
    env=dict(os.environ,TRELLIA_ASSETS=str(source(out,v)/"assets"),
             RUST_LOG="info,egui_glow=debug,eframe=debug")
    for k in ("TRELLIA_E5_DRY","TRELLIA_E5_CASE","TRELLIA_E5_CSV","TRELLIA_BLESS"):
        env.pop(k,None)
    if not stock:
        env.update(TRELLIA_E5_CASE=mode,TRELLIA_E5_CSV=str(csv))
    if dry:
        env["TRELLIA_E5_DRY"]="1"
    meta=dict(version=v,case=mode,program=program,binary=sha(cmd[0]),stock=stock,dry=dry,
              args=cmd[1:],timeout_s=timeout,samples=[],exit=None,reason=None,
              source="dry" if dry else "native",started=time.time())
    print(v,mode,folder.name,flush=True)
    deadline=time.monotonic()+timeout
    with (folder/"stderr.log").open("wb") as err, (folder/"events.txt").open("wb") as log:
        p=sp.Popen(cmd,cwd=out/v,env=env,stdout=sp.PIPE,stderr=err,bufsize=0)
        measuring=False
        buffer=b""
        try:
            first=False
            while True:
                wait=deadline-time.monotonic()
                if wait<=0:
                    raise TimeoutError("启动或采集超时")
                if not select.select([p.stdout],[],[],min(wait,0.1) if measuring else wait)[0]:
                    if measuring:
                        meta["samples"].append(snap(p.pid))
                    continue
                chunk=os.read(p.stdout.fileno(),65536)
                if not chunk:
                    break
                log.write(chunk)
                log.flush()
                buffer+=chunk
                while b"\n" in buffer:
                    line,buffer=buffer.split(b"\n",1)
                    if dry or stock:
                        continue
                    if line.startswith(b"PIXEL ") and not first:
                        first=True
                        if not mode.startswith("manual"):
                            deadline=time.monotonic()+(110 if mode in ("pause","wait","timer") else 60)
                    if line.startswith((b"START ",b"END ")):
                        meta["samples"].append(snap(p.pid))
                        measuring=line.startswith(b"START ")
        except (TimeoutError,OSError) as e:
            meta["reason"]=str(e)
        finally:
            if meta["reason"] or sys.exc_info()[0]:
                try:
                    p.kill()
                except ProcessLookupError:
                    pass
            # 等待管道 EOF 后仍给进程有限的退出时间。
            until=time.monotonic()+3
            while True:
                pid,status,usage=os.wait4(p.pid,os.WNOHANG)
                if pid:
                    break
                if time.monotonic()>until:
                    meta["reason"]="关闭超时"
                    p.kill()
                    _,status,usage=os.wait4(p.pid,0)
                    break
                time.sleep(0.01)
            p.returncode=os.waitstatus_to_exitcode(status)
            p.stdout.close()
            meta.update(exit=p.returncode,peak_bytes=usage.ru_maxrss,
                        user_s=usage.ru_utime,system_s=usage.ru_stime,ended=time.time())
    if csv.exists():
        (folder/"frames.csv.gz").write_bytes(gzip.compress(csv.read_bytes(),mtime=0))
        csv.unlink()
    save(folder/"run.json",meta)
    return meta


def validate(out):
    verify_inputs()
    for v in VERSIONS:
        files=manifest(source(out,v))
        require((out/f"{v}.sha256").read_text()=="".join(f"{h}  {k}\n" for k,h in sorted(files.items())),v)
        for name in ("stock","probe"):
            info=json.loads((out/f"{v}-{name}.json").read_text())
            for p,h in info["binaries"].items():
                require(sha(out/v/name/p)==h,p)
        hooks=json.loads((out/f"{v}-hooks.json").read_text())
        require(manifest(out/v/"measured")==dict(files,**hooks), "measurement source drift")
        require(sha(HERE/"probe.rs")==hooks["crates/trellia-egui/src/e5.rs"],"probe.rs drift")


def dry_runs(out):
    for v,mode,i in plan():
        if i==1:
            result=launch(out,v,mode,out/"dry"/f"{v}-{mode}",dry=True)
            require(result["exit"]==0,mode)


    result=launch(out,"current","manual-frozen",out/"dry/current-controls",dry=True)
    require(result["exit"]==0,"controls")


def blocked(out):
    for v in VERSIONS:
        for name,stock in (("stock",True),("probe",False)):
            for mode in ("sprites","battle"):
                launch(out,v,mode,out/"attempts"/f"{v}-{name}-{mode}",stock=stock,timeout=5)


def run(out,manual=False):
    prepare(out)
    for v in VERSIONS:
        cargo(out,v,False)
        workloads(out,v)
        instrument(out,v)
    validate(out)
    dry_runs(out)
    info=device()
    save(out/"device.json",info)
    if not connected(info):
        print("无可用主显示器。仅记录限时启动，不采集窗口性能。",flush=True)
        blocked(out)
    elif manual:
        for mode in ("manual","manual-frozen","manual-lane"):
            print("按说明操作，在十分钟内关闭当前窗口切换下一项。",flush=True)
            launch(out,"current",mode,out/"manual"/mode,timeout=600)
    else:
        from report import analyze
        for v,mode,i in plan():
            folder=out/"native"/f"{v}-{mode}-{i}"
            save(out/"last-device.json",device())
            if not connected(json.loads((out/"last-device.json").read_text())):
                print("显示器已断开，保留未完成序列。")
                break
            launch(out,v,mode,folder)
            shutil.copyfile(out/"last-device.json",folder/"device.json")
            try:
                print(analyze(folder,info)["state"],flush=True)
            except (ValueError,OSError,KeyError,IndexError) as exc:
                print("采样不完整",exc,flush=True)
                if not (folder/"frames.csv.gz").exists():
                    break
    from report import report
    result=report(out)
    save(out/"summary.json",result)
    print(result["status"],out,flush=True)
    return result


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--manual",action="store_true")
    parser.add_argument("--out",type=Path,default=ROOT/"target/e5"/time.strftime("mac-%Y%m%d-%H%M%S"))
    args=parser.parse_args()
    path=args.out.resolve()
    require(ROOT/"target/e5" in path.parents,"请使用 target/e5 下的新目录")
    result=run(path,args.manual)
    if result["status"] not in ("native-records-complete","manual-review") or result["errors"]:
        sys.exit(2)
