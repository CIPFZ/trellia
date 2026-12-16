"""T5.3. Real G3/P2 paths and a separate two-slot scheduling oracle."""
import subprocess as sp
import sys
import time

import allocations
import build
import evidence as e
import fixtures
sys.path.insert(0,str(e.HERE.parent/'e5'))
import device


def life(out, binaries):
    rows=[]
    readings=[]
    blocked=None
    start=time.monotonic_ns()
    with (out/'frames.log').open('xb') as err, sp.Popen(
            [binaries/'draw-plain','life-t5'], cwd=binaries, text=True, stderr=err,
            stdin=sp.PIPE, stdout=sp.PIPE) as child:
        try:
            with (out/'life.log').open('x') as log:
                for line in child.stdout:
                    log.write(line)
                    name,index,*values=line.split()
                    row=dict(zip(['sets','frees','pixel_peak_B','close_ns'],map(int,values)))
                    row.update(case=name,round=int(index),ns=time.monotonic_ns())
                    if sys.platform=='darwin' and blocked is None:
                        try:
                            reading=device.snap(child.pid)
                            row.update(rss_B=reading[5],footprint_B=reading[6])
                            readings.append(reading)
                        except OSError as exc:
                            blocked=str(exc)
                    rows.append(row)
                    child.stdin.write('\n')
                    child.stdin.flush()
        finally:
            child.stdin.close()
            try:
                child.wait(timeout=10)
            except sp.TimeoutExpired:
                child.kill()
                child.wait()
            e.save(out/'life.json',dict(start_ns=start,end_ns=time.monotonic_ns(),pid=child.pid,
                   exit=child.returncode,rows=rows,readings=readings,unavailable=blocked))
    e.require(child.returncode==0 and len(rows)==81,'incomplete lifetime run')
    e.require('owner=frame' in (out/'frames.log').read_text(),'negative control missing')
    result={}
    for name in ['swap','resize','aba','reopen','full']:
        subset=[r for r in rows if r['case']==name]
        e.require([r['round'] for r in subset]==([0] if name=='full' else list(range(20,40))),name)
        e.require(all(r['sets']==r['frees']>0 for r in subset),name)
        last=subset[-1]
        item=dict(rounds=len(subset),peak_B=last['pixel_peak_B'],close_ns=e.distribution([r['close_ns'] for r in subset]))
        if len(readings)==len(rows) and name!='full':
            for key in ['rss_B','footprint_B']:
                values=[r[key] for r in subset]
                item[key]=dict(first5=e.median(values[:5]),last5=e.median(values[-5:]),max=max(values))
        result[name]=item
    e.require(result['full']['peak_B']==384<<20,'missing upload copy')
    return result


def prepare(out,root=e.ROOT):
    fixtures.make(out,root)
    src=build.workspace(out,root)
    build.packages(src,root)
    allocations.instrument(src,root)


def check(out,binaries):
    raw=e.run_log(out,'g3',[binaries/'t5packages'],cwd=binaries)
    e.require('double ' in raw and raw.endswith(' 268435456\n'),'two groups')
    result=dict(p2=life(out,binaries),device_release='NOT_REQUESTED',
                r6=dict(status='BLOCKED',reason='no same-window transactional reload'))
    if sys.platform=='darwin':
        result.update(allocations.analyze(out,binaries))
    else:
        result['allocation']=dict(status='BLOCKED',reason='requires Darwin link observer')
    return result


def measure(out):
    tests=e.regress(out, 'p2_tests::', ['hidden_replacement_drops_only_old_binding_after_last_texture_reference',
                                        'last_owner_drops_even_invisible_textures_on_next_pass'])
    e.save(out/'model-only.json',fixtures.race())
    prepare(out)
    return dict(check(out,out),tests=tests)


if __name__ == '__main__':
    raise SystemExit(e.probe('memory',measure))
