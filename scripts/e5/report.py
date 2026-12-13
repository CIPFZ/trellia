"""只接受逐帧证据完整的原生采集。不会把无窗口或超时结果换算为窗口预算。"""
import csv
import gzip
import io
import json
import math
from pathlib import Path
import re
import sys
from build import require, VERSIONS, save
from device import connected
from run import plan

S=10**9
IDLE=("pause","wait","timer")
FIELDS=("id ns prev_cpu_ns logic passes ui_ns frame tick scene commands input injected_ns "
        "game_click x y focus visible w h ppp reported effective cache issues animation "
        "event_mask turrets discarded end_ui_ns button_edge").split()


def read(p):
    return json.loads(p.read_text())


def rows(folder):
    text=gzip.decompress((folder/"frames.csv.gz").read_bytes()).decode()
    reader=csv.DictReader(io.StringIO(text))
    require(reader.fieldnames==FIELDS,"CSV 表头")
    result=[]
    for i,row in enumerate(reader):
        require(None not in row and all(row.values()),"缺列")
        for k in FIELDS:
            if k in ("scene","input"):
                continue
            row[k]=float(row[k]) if k in ("x","y","w","h","ppp","discarded") else int(row[k])
            require(math.isfinite(row[k]),"非有限值")
        require(row["id"]==i and (not i or row["ns"]>result[-1]["ns"]), "外帧缺失或乱序")
        require(row["logic"]>0 and row["passes"] in (0,row["logic"]), "遍次不完整")
        require((row["scene"]=="LogicOnly") == (row["passes"]==0),"场景与 UI 遍数矛盾")
        result.append(row)
    require(result,"没有外帧")
    return result


def dist(values):
    data=sorted(values)
    require(data and data[0]>0,"缺少耗时或非正耗时")
    return {key:data[(p*len(data)-1)//100]/1e6
            for p,key in ((50,"p50"),(95,"p95"),(99,"p99"),(100,"max"))}


def metrics(data,threshold):
    return dict(ms=dist(data),reference_ms=threshold,
                at_or_above=sum(x>=threshold*1_000_000 for x in data) if threshold else None)


def process(meta,ratio,ns):
    samples=meta["samples"]
    require(len(samples)>=2 and all(len(r)==7 and r[5]>0 and r[6]>0 for r in samples),"进程采样缺失")
    for a,b in zip(samples,samples[1:]):
        require(0<b[0]-a[0]<S and all(x<=y for x,y in zip(a[1:5],b[1:5])),"进程采样间断或计数回退")
    dt,u,s,pkg,irq,_,_=[y-x for x,y in zip(samples[0],samples[-1])]
    require(abs(dt-ns)<S//2 and min(ratio)>0,"父子边界不一致")
    peak=max(r[5] for r in samples)
    require(meta["peak_bytes"]>=peak,"RSS 峰值矛盾")
    return dict(seconds=dt/S,cpu_percent=100*(u+s)*ratio[0]/ratio[1]/dt,
                package_idle_wakes=pkg,interrupt_wakes=irq,interrupt_per_s=irq*S/dt,
                samples=len(samples),sample_peak_bytes=peak,process_peak_bytes=meta["peak_bytes"])


def marker(events,key):
    hits=[x[1] for x in events if x[0]==key]
    require(len(hits)==1,"缺少或重复 "+key)
    return int(hits[0])


def header(folder,dry,info):
    meta=read(folder/"run.json")
    require(meta["dry"]==dry and not meta["stock"] and meta["source"]==("dry" if dry else "native"),
            "来源不匹配")
    require(meta["reason"] is None and meta["exit"]==0,"进程未正常结束")
    events=[line.split() for line in (folder/"events.txt").read_text().splitlines() if line.strip()]
    context=[r for r in events if r[0]=="CONTEXT"]
    require(len(context)==1 and context[0][1]==str(not dry).lower() and context[0][-1]==meta["case"],
            "未确认 Glow 上下文或场景错误")
    marker(events,"UI")
    shots=[r for r in events if r[0]=="PIXEL"]
    if dry:
        require(context[0][3]=="true" and not shots and any(r[0]=="DRY" for r in events),"无窗口标识")
    else:
        require(connected(info),"无活动主显示器")
        require(shots and all(len(r)==10 and r[-1]=="true" and min(map(int,r[3:5]))>0 for r in shots),
                "缺少首帧非黑像素读回")
    log=(folder/"stderr.log").read_text(errors="replace")
    gl=dict(re.findall(r"opengl (version|vendor|renderer): ([^\n]+)",log))
    renderer=gl.get("renderer","")
    software=any(s in renderer.lower() for s in ("software","llvmpipe","swiftshader","softpipe","swrast"))
    result=dict(case=meta["case"],version=meta["version"],silent=context[0][3]=="true",
                gl=gl,renderer_class="software" if software else "unconfirmed" if not renderer else "reported",
                readbacks=shots,visible_confirmed=None,driver_receipt=None)
    return meta,events,result


def analyze(folder,info,dry=False):
    meta,events,result=header(folder,dry,info)
    case=meta["case"]
    allrows=rows(folder)
    ui=[r for r in allrows if r["passes"]]
    require(ui,"无 UI 帧")
    result.update(state="dry-only" if dry else "observed",outer=len(allrows),ui_frames=len(ui),
                  logic_only=len(allrows)-len(ui),limits=sorted({(r["reported"],r["effective"]) for r in ui}),
                  surfaces=sorted({(r["w"],r["h"],r["ppp"]) for r in ui}))
    if case.startswith("manual"):
        if dry:
            require(len(allrows)==16 and [r["game_click"] for r in allrows[2:5]]==[1,0,0]
                    and [r["button_edge"] for r in allrows[2:5]]==[1,1,0] and
                    allrows[12]["scene"]=="LogicOnly" and allrows[13]["discarded"]>=8
                    and allrows[13]["tick"]==allrows[11]["tick"]<allrows[14]["tick"]
                    and any(r[1:]==["controls","close=true"] for r in events),"输入与隐藏对照")
        result.update(state="dry-only" if dry else "manual-review",focus_loss=sum(not r["focus"] for r in allrows),
                      hidden_logic=sum(r["visible"]==0 and not r["passes"] for r in allrows),
                      click_frames=[r["id"] for r in ui if r["event_mask"]&1],
                      game_presses=[r["id"] for r in ui if r["game_click"]],
                      scenes=sorted({r["scene"] for r in ui}))
        return result
    done=marker(events,"DONE")
    require(done>=marker(events,"UI"),"结束早于首帧")
    require(all(r["scene"] and r["passes"] and r["w"]>0 and r["h"]>0 and r["ppp"]>0
                for r in allrows if r["ns"]<=done),"中途隐藏或空帧")
    require(all(r["tick"]>=l["tick"] and r["frame"]==l["frame"]+
                (1 if meta["version"]=="current" else r["passes"]) for l,r in zip(ui,ui[1:])),
            "游戏帧不连续或 tick 回退")
    if case=="texture":
        phases=[]
        for r in ui:
            k=[r["effective"],r["issues"],r["cache"]]
            if not phases or phases[-1]!=k:
                phases.append(k)
        require(len(phases)==3 and phases[0]==phases[2] and phases[0][0]>=1025
                and phases[0][1:]==[0,1] and phases[1]==[1024,1,1],"纹理上限或诊断不符")
        if not dry:
            shots=result["readbacks"]
            require(len(shots)==3 and all(int(r[2])==i for i,r in enumerate(shots)),"缺少纹理读回")
            for r,color in zip(shots,[(213,61,137,255),(224,32,160,255),(213,61,137,255)]):
                require(max(abs(int(c)-t) for c,t in zip(r[5:9],color))<=2,"纹理或占位像素不符")
        result["phases"]=phases
        return result
    start,end=marker(events,"START"),marker(events,"END")
    idle=case in IDLE
    index={r["ns"]:i for i,r in enumerate(allrows)}
    require(start in index and end in index and start>=10*S and end-start>=(60 if idle else 30)*S
            and end<=done, "采集区间不完整")
    a,b=index[start],index[end]
    require(a>0 and b>a and (dry or int(result["readbacks"][0][1])<=start-10*S),"首帧预热不足")
    segment=allrows[a:b]
    require(all(r["focus"] and r["visible"]!=0 and not r["event_mask"] and not r["issues"]
                and r["logic"]==r["passes"] for r in allrows[a:b+1]),"失焦、隐藏、物理干扰或诊断")
    require(len({(r["w"],r["h"],r["ppp"]) for r in segment})==1,"采集中窗口变化")
    inputs=[r for r in ui if r["input"]!="-"]
    expected=[] if case=="sprites" else ["cell0","cell1"]+(["esc","space"] if idle else [])
    require([r["input"] for r in inputs]==expected,"输入序列")
    result["script"]=[[r["input"],r["ns"],r["tick"]] for r in inputs]
    if case=="sprites":
        require(all(r["scene"]=="Sprites" and r["commands"]==1001 and r["cache"]==1 for r in segment),
                "精灵数或缓存不符")
    else:
        for r,x in zip(inputs,(150,250)):
            require(r["ns"]<start and r["game_click"] and abs(r["x"]-x)<2 and abs(r["y"]-400)<2,
                    "格位点击未正确交付")
        require(any(r["turrets"]==2 and r["ns"]<start for r in ui),"未核实两座炮塔")
        if not idle:
            require(all(r["scene"]=="Battle" for r in ui if r["ns"]<=end),"战斗提前结束")
    result.update(seconds=(end-start)/S,frames=b-a,passes=sum(r["passes"] for r in segment),
                  tick_start=allrows[a-1]["tick"],tick_last=segment[-1]["tick"],
                  fixed_steps=segment[-1]["tick"]-allrows[a-1]["tick"])
    if idle:
        resume=allrows[b:b+61]
        tick=inputs[-2]["tick"]
        require(start-inputs[-2]["ns"]>=10*S and all(r["scene"]=="Paused" and r["tick"]==tick
                for r in allrows[inputs[-2]["id"]:b]),"暂停未冻结")
        require(len(resume)==61 and resume[0]["input"]=="space" and resume[0]["tick"]==tick and
                all(r["scene"]=="Battle" and 0<=r["tick"]-l["tick"]<=5 for l,r in zip([segment[-1]]+resume,resume))
                and resume[-1]["tick"]>tick,"恢复首帧或后续 60 帧异常")
        result.update(redraws_inside=b-a-1,after60_tick=resume[-1]["tick"],resume_tick=tick,
                      animation_epochs=len({r["animation"] for r in segment}),
                      wake_late_ns=end-start-60*S)
        if case=="timer":
            require(result["animation_epochs"]>1 and all(r["animation"]>=l["animation"]
                        for l,r in zip(segment,segment[1:])),"定时动画未推进")
            result["missed_250ms"]=len(set(range(240))-{r["animation"] for r in segment})
        if not dry:
            require(resume[0]["end_ui_ns"]>=resume[0]["injected_ns"]>=end,"输入时序")
            result.update(inject_to_ui_ns=resume[0]["end_ui_ns"]-resume[0]["injected_ns"],
                          resume_submission_ms=dist([allrows[b+1]["prev_cpu_ns"]]),
                          next60_ms=dist([r["prev_cpu_ns"] for r in allrows[b+2:b+62]]))
            require(len(allrows[b+2:b+62])==60,"缺少恢复后 CPU 记录")
    else:
        require(result["fixed_steps"]>0 and len(segment)>1,"活动场景未推进")
    if not dry:
        result["process"]=process(meta,info["timebase"],end-start)
        # 第 i+1 次回调的 cpu_usage 归还第 i 次提交。采集结束的边界帧不计入。
        result["submission"]=metrics([r["prev_cpu_ns"] for r in allrows[a+1:b+1]],
                                     None if idle else 4 if case=="sprites" else 2)
        result["ui_ms"]=dist([r["ui_ns"] for r in segment])
        result["interval_ms"]=dist([allrows[i]["ns"]-allrows[i-1]["ns"] for i in range(a,b)])
    return result


def report(out):
    info=read(out/"device.json")
    result=dict(device=info,dry={},native={},attempts={},errors={},status="incomplete")
    for v,case,i in plan():
        name=f"{v}-{case}"
        if i==1:
            result["dry"][name]=analyze(out/"dry"/name,info,True)
        folder=out/"native"/f"{name}-{i}"
        if not folder.exists():
            continue
        try:
            local=read(folder/"device.json")
            require(all(info[k]==local[k] for k in ("display","arch","os","timebase","power")),"设备条件变化")
            stats=analyze(folder,local)
            require((stats["version"],stats["case"])==(v,case),"版本或场景错误")
            result["native"][folder.name]=stats
        except (ValueError,OSError,KeyError,IndexError,EOFError) as error:
            result["errors"][folder.name]=str(error)
    result["dry"]["current-controls"]=analyze(out/"dry/current-controls",info,True)
    for folder in sorted((out/"attempts").glob("*")):
        meta=read(folder/"run.json")
        log=(folder/"stderr.log").read_text(errors="replace")
        events=(folder/"events.txt").read_text()
        result["attempts"][folder.name]=dict(reason=meta["reason"],exit=meta["exit"],
            glow_selected="Using the glow renderer" in log,xpc_invalid="Connection Invalid" in log,
            context_marker="CONTEXT true" in events,ui_marker="UI " in events,readback="PIXEL " in events)
    if not connected(info):
        result["status"]="blocked-no-display"
    elif (out/"manual").exists():
        result["status"]="manual-review"
        for folder in sorted((out/"manual").glob("*")):
            try:
                result["native"][folder.name]=analyze(folder,info)
            except (ValueError,OSError,KeyError,IndexError,EOFError) as e:
                result["errors"][folder.name]=str(e)
    elif len(result["native"])==len(list(plan())) and not result["errors"]:
        result["status"]="native-records-complete"
    result["missing"]=[f"{v}-{c}-{i}" for v,c,i in plan() if f"{v}-{c}-{i}" not in result["native"]]
    return result


if __name__=="__main__":
    folder=Path(sys.argv[1])
    result=report(folder)
    print(json.dumps(result,ensure_ascii=False,indent=2))
    if "--check" in sys.argv:
        require(json.loads(json.dumps(result))==read(folder/"summary.json"),"归档复算不一致")
