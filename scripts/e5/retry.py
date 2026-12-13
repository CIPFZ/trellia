"""补采同一台 Mac 已运行的自动组。只接受保留原二进制与运行清单的本地目录。"""
import argparse
from pathlib import Path
import shutil
import time

from build import ROOT, VERSIONS, require, save
from device import connected, device
from report import analyze, marker, read, report, rows
from run import launch, plan, validate

ORDER = {f"{v}-{mode}-{i}": (v,mode) for v,mode,i in plan()}
FIELDS = ("display","arch","os","timebase","power")


def same_device(a,b):
    return connected(a) and all(a[k]==b[k] for k in FIELDS)


def check_round(record,folder,version,mode,info,reference):
    machine=read(folder/"device.json")
    require(same_device(machine,info),"设备或显示模式变化")
    data=analyze(folder,machine)
    meta=read(folder/"run.json")
    program="sprites" if mode=="sprites" else "lane_demo"
    binary=read(record/f"{version}-probe.json")["binaries"][program]
    require((data["version"],data["case"],meta["binary"])==(version,mode,binary),"程序身份不匹配")
    require(data["gl"]==reference["gl"] and data["limits"]==reference["limits"]
            and data["silent"]==reference["silent"],"GL、纹理上限或音频状态变化")
    events=[l.split() for l in (folder/"events.txt").read_text().splitlines() if l.strip()]
    begin,end=marker(events,"START"),marker(events,"END")
    surfaces={(r["w"],r["h"],r["ppp"]) for r in rows(folder) if begin<=r["ns"]<end}
    require(surfaces=={(1080,720,1)},"采样窗口不是原来的 1080 × 720、1 倍缩放，请保持原窗口所在屏幕")
    return data


def assemble(record,out,original):
    # 只复制通过同口径验证的组。旧目录、失败记录和本次每次尝试均不覆盖。
    combined=out/"combined"
    combined.mkdir()
    for file in record.iterdir():
        if file.is_file() and file.name not in ("summary.json","record.sha256"):
            shutil.copyfile(file,combined/file.name)
    shutil.copytree(record/"dry",combined/"dry")
    used={}
    for name in ORDER:
        if name in original["native"]:
            src=record/"native"/name
            used[name]=record.name
        elif (out/"accepted"/name).exists():
            src=out/"accepted"/name
            used[name]=str(src.relative_to(ROOT))
        else:
            continue
        shutil.copytree(src,combined/"native"/name)
    save(combined/"provenance.json",used)
    result=report(combined)
    save(combined/"summary.json",result)
    return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-only",action="store_true")
    parser.add_argument("session", type=Path)
    args=parser.parse_args()
    record=args.session.resolve()
    require(record.parent == ROOT/"target/e5", "请指定 target/e5 内的原始测量目录")
    validate(record)
    original=report(record)
    require(all(f"{v}-battle-1" in original["native"] for v in VERSIONS), "缺少首轮战斗参考组，请重新采集")
    for name in original["native"]:
        version, mode=ORDER[name]
        meta=read(record/"native"/name/"run.json")
        binary=read(record/f"{version}-probe.json")["binaries"][meta["program"]]
        require((meta["version"],meta["case"],meta["binary"]) == (version, mode, binary), name)
    tasks=original["missing"]
    print("保留",len(original["native"]),"组，待补",*tasks,flush=True)
    if args.check_only:
        return 0
    info=original["device"]
    if not same_device(device(),info):
        print("请在同一台 Mac 的桌面终端运行，保持原来的双屏、分辨率、刷新率与供电。没有启动采样。")
        return 2
    out=record.parent/time.strftime("supplement-%Y%m%d-%H%M%S")
    out.mkdir()
    print("补测目录",out,flush=True)
    print("请让窗口保持前台，不点击或按键。4 秒后启动。",flush=True)
    time.sleep(4)
    failures={}
    for name in tasks:
        v,mode=ORDER[name]
        for i in (1,2):
            machine=device()
            if not same_device(machine,info):
                print("设备条件已变，停止。")
                failures[name]="设备条件已变"
                break
            folder=out/f"attempt-{i}"/name
            launch(record,v,mode,folder)
            save(folder/"device.json",machine)
            try:
                check_round(record,folder,v,mode,info,original["native"][f"{v}-battle-1"])
            except (ValueError,OSError,IndexError,KeyError,EOFError) as err:
                failures[str(folder.relative_to(out))]=str(err)
                print(name,"拒收",err,flush=True)
                if "1080" in str(err) or not (folder/"frames.csv.gz").exists():
                    break
                continue
            shutil.copytree(folder,out/"accepted"/name)
            print(name,"已通过",flush=True)
            break
        if not (out/"accepted"/name).exists() and not same_device(device(),info):
            break
    save(out/"rejected.json",failures)
    result=assemble(record,out,original)
    print(result["status"],out/"combined","缺测",result["missing"])
    return 0 if result["status"]=="native-records-complete" else 2


if __name__=="__main__":
    raise SystemExit(main())
