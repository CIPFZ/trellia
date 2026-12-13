"""macOS 图形桌面与子进程计数。无屏幕录制、辅助功能或提权要求。"""
import ctypes as c
import json
import platform
import subprocess as sp
import time


def read(*args):
    try:
        p=sp.run(args,capture_output=True,text=True,timeout=12)
        return p.stdout.strip() if not p.returncode else "unknown "+p.stderr.strip()[:240]
    except (OSError,sp.TimeoutExpired) as exc:
        return "unknown "+str(exc)


def displays():
    g=c.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    ids=(c.c_uint32*64)()
    n=c.c_uint32()
    status=g.CGGetActiveDisplayList(len(ids),ids,c.byref(n))
    main=g.CGMainDisplayID()
    rows=[]
    g.CGDisplayCopyDisplayMode.restype=c.c_void_p
    for display in ids[:n.value]:
        mode=g.CGDisplayCopyDisplayMode(display)
        item=dict(id=display,main=main==display)
        if mode:
            for key,fn in (("pixel_w","PixelWidth"),("pixel_h","PixelHeight"),
                           ("points_w","Width"),("points_h","Height"),("hz","RefreshRate")):
                f=getattr(g,"CGDisplayModeGet"+fn)
                f.argtypes=[c.c_void_p]
                f.restype=c.c_double if key=="hz" else c.c_size_t
                item[key]=f(mode) or None
            g.CGDisplayModeRelease(c.c_void_p(mode))
            if item["points_w"] and item["pixel_w"]:
                item["mode_scale"]=item["pixel_w"]/item["points_w"]
        rows.append(item)
    return dict(status=status,main=main,active=n.value,displays=rows)


def device():
    result=dict(os=read("sw_vers"),arch=platform.machine(),power=read("pmset","-g","batt"),
                display=displays(),vsync_requested=True,vsync_actual=None,backend="Glow",
                gpu_time=None,vram=None,power_watts=None,driver_receipt=None)
    # 仅记录机器型号、芯片、GPU 和显示参数，不归档序列号等标识。
    for section in ("SPHardwareDataType","SPDisplaysDataType"):
        data=read("system_profiler",section,"-json")
        try:
            items=json.loads(data)[section]
            result[section]=[{k:v for k,v in row.items() if k in
                ("machine_model","chip_type","sppci_model","spdisplays_vendor",
                 "spdisplays_metal","spdisplays_vram","spdisplays_revision-id")} for row in items]
        except (ValueError,KeyError):
            result[section]="unavailable"
    ratio=(c.c_uint32*2)()
    if c.CDLL(None).mach_timebase_info(c.byref(ratio))!=0 or not all(ratio):
        raise OSError("mach_timebase_info")
    result["timebase"]=list(ratio)
    return result


def connected(data):
    d=data["display"]
    return d["status"]==0 and d["active"]>0 and any(x["id"]==d["main"]!=0 for x in d["displays"])


def snap(pid):
    proc=c.CDLL("/usr/lib/libproc.dylib",use_errno=True)
    buf=(c.c_uint64*12)()
    if proc.proc_pid_rusage(pid,0,c.byref(buf)):
        raise OSError(c.get_errno(),"proc_pid_rusage")
    return [time.monotonic_ns(), *buf[2:6],buf[8],buf[9]]


if __name__=="__main__":
    print(json.dumps(device(),ensure_ascii=False,indent=2))
