"""Darwin link observer. Use G3 markers and keep resize distinct from free."""
import json
import shutil
import sys
import build
import evidence as e


def regions(lines, markers):
    cuts=set(markers)
    found=[]
    data=[]
    stats=None
    it=iter(lines)
    for line in it:
        kind=line[0]
        fields=list(map(int,line[1:].split()))
        n,size=fields[:2]
        if kind=='A' and n in cuts:
            e.require(next(it,'').strip()==f'F0 {size}', 'truncated marker')
            found.append(n)
            if stats is not None:
                data.append(stats)
            stats=dict(alloc=0,resize=0,free=0,alloc_B=0,resize_B=0,free_B=0,old_B=0,peak=0,net=0)
            continue
        if stats is None:
            continue
        key={'A':'alloc','R':'resize','F':'free'}[kind]
        stats[key]+=1
        stats[key+'_B']+=size if kind=='F' else n
        old=fields[2] if kind=='R' else 0
        stats['old_B']+=old
        stats['net']+=-size if kind=='F' else size-old
        stats['peak']=max(stats['peak'],stats['net'])
    e.require(found==markers,'missing or out-of-order allocation markers')
    return data


def observer(out):
    c=out/'events.c'
    shutil.copy(e.HERE.parent/'g3/live.c',c)
    build.patch(c,"if (p) emit('F', 0, old);\n        emit('A', n, malloc_size(q));",'''if (!p) emit('A', n, malloc_size(q));
        else if (!busy) {
            busy = 1;
            char buf[96];
            int len = snprintf(buf, sizeof buf, "R%zu %zu %zu\\n", n, malloc_size(q), old);
            if (len > 0) write(1, buf, (size_t)len);
            busy = 0;
        }''')
    lib,obj=out/'liborigin.dylib',out/'events.o'
    cc=['cc','-O2','-fno-builtin',c]
    e.run_log(out,'origin',cc+['-DORIGIN','-dynamiclib','-o',lib])
    e.run_log(out,'observer',cc+['-c','-o',obj])
    return ['-C',f'link-arg={obj}','-C',f'link-arg={lib}']


def instrument(src,root=e.ROOT):
    out=src.parent
    anim=src/'crates/trellia-animation/src/main.rs'
    shutil.copy(e.HERE.parent/'g3/anim.rs',anim)
    build.patch(anim,'pub fn memory() {',(e.HERE/'shared.rs').read_text()+'pub fn memory() { shared_matrix();')
    draw=src/'crates/trellia-gfx/src/draw.rs'
    with draw.open('a') as f:
        f.write('\nimpl DrawList { #[doc(hidden)] pub fn capacity(&self)->usize { self.cmds.capacity() } }\n')
    painter=src/'crates/trellia-egui/src/main.rs'
    shutil.copy(e.HERE.parent/'p2/probe.rs',painter)
    shutil.copy(e.HERE/'life.rs',painter.with_name('life.rs'))
    build.patch(painter,'case != "mixed" || n != 2000','case != "actors" || n != 2000')
    build.patch(painter,'if alloc { 3 } else { frames }','frames')
    build.patch(painter,'v.sort_unstable();','if !alloc { println!("{stage} {v:?}"); } v.sort_unstable();')
    build.patch(painter,'out.textures_delta.clear();','out.textures_delta.clear(); drop(out); if trace {mark(131051);}')
    build.patch(painter,'v.sort_unstable();','if stage=="draw" && !alloc { println!("capacity {}",list.capacity()); } v.sort_unstable();')
    worker=(e.HERE/'worker.rs').read_text()
    entry=worker+"""
fn main() {
    if std::env::var_os("T5_TIMED").is_some() {
        t5_worker(t5_round);
    } else {
        t5_round();
    }
}
fn t5_round() {"""
    for path in [painter,anim]:
        build.patch(path,'fn main() {',entry)
    build.patch(anim,'let mut i = 0;\n    let warm = Instant::now();',"""if std::env::var_os("T5_TIMED").is_some() {
        let mut values=Vec::with_capacity(10000);
        for i in 0..10120 {
            let t=Instant::now();
            let count=black_box(frame(i));
            let ns=t.elapsed().as_nanos();
            assert_eq!(count,n*20);
            if i>=120 {values.push(ns);}
        }
        println!("eval {values:?}");
        return;
    }
    let mut i = 0;
    let warm = Instant::now();""")
    flags=observer(out) if sys.platform=='darwin' else None
    if flags:
        pkg=src/'examples/character_player/src/t5packages.rs'
        build.patch(pkg,'fn main() {','''#[inline(never)]
fn mark(n:usize) {std::hint::black_box(Vec::<u8>::with_capacity(std::hint::black_box(n)));}
fn main() {''')
        build.patch(pkg,'let a = open(', 'mark(130051); let a = open(')
        build.patch(pkg,'let b = open(', 'mark(130053); let b = open(')
        build.patch(pkg,'for p in [&a, &b]', 'mark(130055); for p in [&a, &b]')
        build.patch(pkg,'std::hint::black_box((a, b));','std::hint::black_box((a, b)); mark(130057);')
        build.cargo(src,'decode-build','rustc','-p','character_player','--no-default-features',
                    '--bin','t5packages','--',*flags,root=root)
        shutil.copy(root/'target/t5-cache/release/t5packages',out/'decoder')

    for name,package,cfg in [('anim','trellia-animation','g3'),('draw','trellia-egui','focus')]:
        for tag,args in [('plain',[]),('alloc',flags)]:
            if args is None:
                continue
            build.cargo(src,name+'-'+tag,'rustc','-p',package,'--bin',package,'--',
                        '--check-cfg=cfg(g3,focus,p2)','--cfg',cfg,*args,root=root)
            build.binary(src,package,root).rename(out/(name+'-'+tag+('.exe' if sys.platform=='win32' else '')))


def analyze(out,binaries):
    trace=e.run_log(out,'decoder-events',[binaries/'decoder'],cwd=binaries)
    chunks=regions([r for r in trace.splitlines() if r and r[0] in 'AFR' and r[1].isdigit()],
                   [130051,130053,130055,130057])
    e.save(out/'decode-stages.json',chunks)
    raw=e.run_log(out,'heap',[binaries/'anim-alloc','memory'])
    sizes=json.loads(e.run_log(out,'values',[binaries/'anim-plain','sizes']))
    marks=[131047,131041,131039,131033,131029]+[130001,130003,130005,130007,130009,130011]*5
    marks+=[131071,131069,131063,131019]*3+[131059,131057]*2+[131053,131051,131049]+[131017,131013]*2
    rows=regions(raw.splitlines(),marks)
    shared=[]
    for i,(clips,n) in enumerate([(1,1),(1,10),(1,100),(10,100),(50,100)]):
        start=5+i*6
        compiled,heap,one,two,warm=rows[start:start+5]
        shared.append(dict(clips=clips,instances=n,definition=compiled['net'],value=sizes['Performer'],
                           initial=heap['net']/n,first=one['net']/n,second=two['net']/n,steady=warm['net']/n))
    e.require(len({s['definition'] for s in shared[:3]})==1,'definition scales with instances')
    e.require(len({(s['initial'],s['first'],s['second'],s['steady']) for s in shared})==1,
              'unexpected per-instance growth')
    stages=dict(zip(['legacy','unmarked','marked','replace1','replace2','preview','retry'],
                    [rows[i] for i in [3,47,49,51,52,54,56]]))
    e.save(out/'heap-stages.json',dict(shared=shared,sizes=sizes,stages=stages,regions=rows))
    for key,r in stages.items():
        e.require(r['net']==0 and (key=='retry' or r['alloc']+r['resize']==0), key)
    raw=e.run_log(out,'paint',[binaries/'draw-alloc','measure'])
    frames=regions(raw.splitlines(),[131071,131069,131063,131059,131057,131051]*10000)
    draw={}
    for i,key in enumerate(['push','sort','paint','snapshot','output_drop']):
        samples=frames[i::6]
        e.require(len(samples)==10000,key)
        draw[key]={k:sum(r[k] for r in samples) for k in samples[0]}
        draw[key]['peak']=max(r['peak'] for r in samples)
    e.require(not any(draw[s]['alloc']+draw[s]['resize'] for s in ['sort','push','snapshot']), 'draw growth')
    e.save(out/'paint-stages.json',draw)
    return dict(shared=shared,steady=stages,draw=draw,decode=chunks)
