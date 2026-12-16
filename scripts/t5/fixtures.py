"""Synthetic directories and the tool-only two-group scheduling oracle."""
import re
import shutil
import sys
import evidence as e
sys.path.insert(0,str(e.HERE.parent))
from gen_fox import read_png, write_png


def make(out, root=e.ROOT):
    fox=root/'assets/demo/fox'
    for name in ['A','B','wide','broken']:
        shutil.copytree(fox,out/name)
    w,h,rows=read_png(fox/'images/open.png')
    e.require((w,h)==(68,68) and rows[34][139]==255,'fox interior')
    rows[34]=rows[34][:136]+bytes([0,255,128,255])+rows[34][140:]
    for name,pad in [('B',0),('wide',1)]:
        write_png(out/name/'images/open.png',w+pad,h,b''.join(b'\0'+r+b'\0'*4*pad for r in rows))
    path=out/'wide/character.ron'
    path.write_text(path.read_text().replace('(68, 68)','(69, 68)'))
    (out/'broken/images/open.png').write_bytes(b'not PNG')
    template=(fox/'character.ron').read_text()
    for name,n in [('full',8),('over',9)]:
        d=out/name
        d.mkdir()
        images, extra=[],[]
        for i in range(1,n+1):
            side=2048 if i<=8 else 1
            path=d/f'{i}.png'
            if name=='over' and i<=8:
                shutil.copy(out/'full'/path.name,path)
            else:
                row=b'\0'+bytes([i,45,95,255])*side
                write_png(path,side,side,row*side,mode='xb')
            e.require(path.stat().st_size<=32<<20,'encoded limit')
            images.append(f'(id: {i}, path: "{path.name}", size: ({side}, {side})),')
            if i>6:
                extra.append(f'(id: {i}, image: {i}, anchor: (0, 0)),')
        text=re.sub(r'images: \[.*?\],','images: ['+''.join(images)+'],',template,count=1,flags=re.S)
        text=text.replace('(id: 1, image: 1,',''.join(extra)+'(id: 1, image: 1,')
        e.require(len(text.encode())<=4<<20 and n<=256,'manifest limit')
        (d/'character.ron').write_text(text)


def groups(ids):
    count=len(set(ids))
    e.require(count<=2, 'third group')
    return count


def race():
    # Model only. No asynchronous loader is enabled by this probe.
    events=[]
    active, job, waiting, retired = 1,None,None,None
    committed=[active]

    def record(action):
        live=groups(x for x in [active,job,retired] if x is not None)
        events.append([action,active,job,waiting,retired,live])

    def launch():
        nonlocal job,waiting
        if waiting and job is None and retired is None:
            job,waiting=waiting,None
            record('launch')

    def request(seq):
        nonlocal waiting
        waiting=seq
        record('cancel' if job else 'request')
        launch()

    def complete(valid=True):
        nonlocal active,job,retired
        if not waiting and valid and active:
            retired,active=active,job
            committed.append(active)
        job=None
        record('exit')
        launch()

    request(2)
    request(3)
    e.require(job==2 and waiting==3,'A2 must wait for B')
    complete()
    e.require(active==1 and job==3,'late B')
    complete()
    request(4)
    request(5)
    e.require(retired==1 and job is None and waiting==5,'retirement delay')
    retired=None
    record('free')
    launch()
    complete(valid=False)
    e.require(active==3,'tighter limit')
    request(6)
    active=None
    record('closing')
    complete()
    e.require(committed==[1,3] and events[-1][-1]==0,'close race')
    return dict(committed=committed,events=events)
