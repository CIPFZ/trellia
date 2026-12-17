"""Serial fixed-count comparisons on two clean checkouts. No windows or devices."""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time

import audio
import evidence as e
import memory


@contextmanager
def worker(cmd, out, side):
    with (out/(side+'.err')).open('xb') as err, sp.Popen(
            cmd, cwd=cmd[0].parent, env=dict(os.environ,T5_TIMED='1'),
            stdin=sp.PIPE,stdout=sp.PIPE,text=True,stderr=err) as proc:
        def batch(tag,op='run'):
            start=time.monotonic_ns()
            proc.stdin.write(op+'\n')
            proc.stdin.flush()
            rows=[]
            with (out/(tag+'.log')).open('x') as log:
                for line in proc.stdout:
                    if line.strip()=='T5_END':
                        break
                    log.write(line)
                    rows.append(line.strip())
                else:
                    raise ValueError(f'worker exited early: {tag}')
            end=time.monotonic_ns()
            meta=dict(pid=proc.pid,start_ns=start,end_ns=end,seconds=(end-start)/e.S,side=side)
            e.save(out/(tag+'.json'),meta)
            return rows
        try:
            rows=batch('warm-'+side,'warm')
            e.require(rows[-1].startswith('warm_ns ') and int(rows[-1].split()[1])>=10*e.S,'warmup')
            yield batch
        finally:
            proc.stdin.close()
            proc.stdout.read()
            e.require(proc.wait()==0,'worker shutdown')


def metrics(kind,rows):
    if kind=='audio':
        bursts=[list(map(int,r.split('T5 burst ')[1].split())) for r in rows if 'T5 burst ' in r]
        e.require([r[2] for r in bursts]==[1,8,8,8,32],'invalid burst')
        return {key+suffix:r[i] for key,r in zip(['one','same8','same9','unique8','unique32'],bursts)
                for suffix,i in [('_deliver_ns',7),('_mix_ns',8),('_clean_ns',9)]}
    result={}
    for row in rows:
        key,raw=row.split(' ',1)
        if key=='capacity':
            result[key]=int(raw)
            continue
        values=json.loads(raw)
        e.require(len(values)==10000 and min(values)>0,key)
        summary=e.distribution(values,frame=key=='draw')
        result.update({key+'_'+name:v for name,v in summary.items()})
    e.require('eval_p95' in result if kind=='anim' else len(result)==28,'incomplete samples')
    return result


def paired(name,commands,out):
    out.mkdir()
    print(name,flush=True)
    rounds=[]
    with ExitStack() as stack:
        batches={k:stack.enter_context(worker(c,out,k)) for k,c in commands.items()}
        def pairs(phase,order):
            deltas=[]
            for i,sides in enumerate(order):
                readings=[]
                for j,side in enumerate(sides):
                    tag=f'{phase}-{i}-{j}-{side}'
                    data=metrics(name,batches[side](tag))
                    readings.append(data)
                    rounds.append(dict(tag=tag,values=data))
                    e.save(out/'rounds.json',rounds)
                a,b=readings if sides!='BA' else readings[::-1]
                deltas.append({key:b[key]-a[key] for key in a})
            return {k:[r[k] for r in deltas] for k in deltas[0]}
        noise=pairs('noise',['AA']*3)
        delta=pairs('compare',['AB','BA','AB'])
        selected=[k for k in delta if k.endswith(('_p95','_ns','capacity'))]
        decisions={k:e.compare(noise[k],delta[k]) for k in selected}
        if any(d['reverse_required'] for d in decisions.values()):
            reverse=pairs('reverse',['BA','AB','BA'])
            for key,d in decisions.items():
                repeat=e.compare(noise[key],reverse[key])
                d.update(reverse=repeat,confirmed=d['reverse_required'] and repeat['reverse_required']
                         and d['median']*repeat['median']>0)
    spans={s:{key:e.span([r['values'][key] for r in rounds if r['tag'].startswith('compare')
                        and r['tag'].endswith(s)]) for key in delta} for s in commands}
    return dict(spans=spans,decisions=decisions)


def run(base):
    os.environ.pop('T5_TIMED',None)
    roots={'A':base,'B':e.ROOT}
    for root in roots.values():
        e.require(not e.command('git','status','--porcelain',cwd=root),'dirty checkout')
    ids={k:e.identity(v) for k,v in roots.items()}
    sp.run(['git','merge-base','--is-ancestor',ids['A']['commit'],ids['B']['commit']],check=True)
    e.require(ids['A']!=ids['B'],'same revision')
    out=e.directory('paired')
    print(out,flush=True)
    report=dict(status='FAIL',run=out.name,source=ids,features='release locked',scope='headless',
                input_sha256=e.digest(p for p in e.HERE.iterdir() if p.is_file()),
                clock='monotonic_ns',unit='ns, bytes, counts',device='NOT_REQUESTED',
                rust=e.command('rustc','-Vv'),cargo=e.command('cargo','-V'),runs={},results={})
    summary=out/'summary.json'
    e.save(summary,report)
    bins={}
    for side,root in roots.items():
        e.require(report['rust']==e.command('rustc','-Vv',cwd=root) and
                  report['cargo']==e.command('cargo','-V',cwd=root),'toolchain mismatch')
        content=e.digest((root/'assets/demo').rglob('*.*'))
        e.require(report.setdefault('content',content)==content,'different content')
        d=e.directory('prepared',root)
        bins[side]=d
        report['runs'][side]=d.name
        e.save(summary,report)
        memory.prepare(d,root)
        (d/'sound').mkdir()
        audio.offline(d/'sound',root,prepare_only=True)
    for side,d in bins.items():
        dest=d/'allocation'
        dest.mkdir()
        report[side]=memory.check(dest,d)
        e.save(summary,report)
    for name,args in [('audio',['sound/offline','t5_bursts','--nocapture','--test-threads=1']),
                      ('anim',['anim-plain','time','dual','100','0']),('draw',['draw-plain'])]:
        commands={k:[v/args[0],*args[1:]] for k,v in bins.items()}
        report['results'][name]=paired(name,commands,out/name)
        e.save(summary,report)
    for side,root in roots.items():
        e.require(ids[side]==e.identity(root) and not e.command('git','status','--porcelain',cwd=root),
                  'changed checkout')
    e.save(summary,dict(report,status='PASS'))


if __name__=='__main__':
    run(Path(sys.argv[1]).resolve())
