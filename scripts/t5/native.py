"""Explicit Mac foreground measurements, never invoked by full."""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time

import build
import conditions as c
import evidence as e
sys.path.insert(0,str(e.HERE.parent/'e5'))
import device


def prepare(out,root=e.ROOT):
    src = build.workspace(out, root)
    dest = src/'crates/trellia-egui/src'
    shutil.copy(e.HERE/'host.rs',dest/'main.rs')
    for folder in [dest,src/'tools/animator/src']:
        shutil.copy(e.HERE/'hooks.rs',folder/'t5.rs')
    lib = dest/'lib.rs'
    build.patch(lib,'mod audio;', 'mod audio; mod t5;')
    build.patch(lib,'let audio = RodioBackend::new();',
                'let audio = if std::env::var("T5_MODE").as_deref()==Ok("A") '
                '{RodioBackend::silent()} else {RodioBackend::new()};')
    build.patch(lib,'self.repaint.begin_input();','''self.repaint.begin_input();
        if self.last_frame.is_none() {raw.events.push(egui::Event::PointerMoved(egui::pos2(17.,19.)));}''')
    build.patch(lib,'self.ui_at(ui, frame, Instant::now());','''t5::note("callback");
        self.ui_at(ui, frame, Instant::now()); t5::ui(ui);''')
    build.patch(dest/'repaint.rs','ctx.request_repaint();','crate::t5::note("request");ctx.request_repaint();')
    for path, fn in [(dest/'audio.rs','pub(super) fn silent()'),(dest/'audio/link.rs','pub fn disabled()')]:
        build.patch(path,'#[cfg(test)]\n    '+fn,fn)
    output=dest/'audio/output.rs'
    # Reuse the real signature for both Arc (legacy) and Weak (ADR-039).
    signature = next(line for line in output.read_text().splitlines()
                     if line.startswith('pub(crate) fn open_default_output('))
    inner = signature.replace('pub(crate) fn open_default_output(', 'fn t5_open(')
    build.patch(output,'let device = cpal::default_host()', '''crate::t5::note("open");
        let result=t5_open(waker);
        match &result {
            Ok(o)=>crate::t5::note(&format!("opened {}",o.format())),
            Err(_)=>crate::t5::note("failed"),
        }
        result
    }
    ''' + inner + '''
        let device = cpal::default_host()''')
    build.patch(dest/'audio.rs','self.playback.handle(req, clips, mixer);','''self.playback.handle(req, clips, mixer);
        crate::t5::note("audio_request");''')
    build.patch(dest/'audio.rs','let (change, due) = self.link.maintain(now, resumed);','''let (change, due) = self.link.maintain(now, resumed);
        crate::t5::note(&format!("players {} {} {}",usize::from(self.link.live().is_some()),
        usize::from(self.playback.music.as_ref().is_some_and(|x| !x.player.empty())),self.playback.sfx.len()));''')
    anim=src/'tools/animator/src/main.rs'
    build.patch(anim,'mod workbench;','mod workbench; mod t5;')
    build.patch(anim,'self.show(ui);','self.show(ui); t5::ui(ui);')
    names=['trellia-egui','trellia-animator','character_player']
    build.cargo(src,'desktop','build',*[x for name in names for x in ('-p',name,'--bin',name)],root=root)
    for name in names:
        build.binary(src,name,root)
    for mode, extra in [('check',[]), ('replay',['--until','7920','--step','120','--op','0:click'])]:
        raw=e.run_log(out,mode,[out/'character_player',mode,'assets/demo/fox',*extra],root)
        e.require(raw and ' open' not in (out/(mode+'.err')).read_text(), mode)
    e.save(out/'build.json',dict(source=e.identity(root),tools=e.identity(e.ROOT),
           content=e.digest((root/'assets/demo').rglob('*.*')),rust=e.command('rustc','-Vv'),
           binaries=e.digest(out/n for n in names), headless_opens=dict(check=0,replay=0)))


def sample(folder, program, mode, static, ratio):
    import threading
    command = {'play':['character_player','play','assets/demo/fox'],
               'animator':['trellia-animator']}.get(mode,['trellia-egui'])
    folder.mkdir()
    events, rows, states = [], [], []
    ready = threading.Event()
    now = time.monotonic_ns
    output = c.transport() if mode not in ('A','animator') else None
    start = now()
    p = sp.Popen([program/command[0],*command[1:]],stdin=sp.PIPE,stderr=sp.PIPE,stdout=sp.DEVNULL,
                 env=dict(os.environ,T5_MODE=mode,RUST_LOG='error'))
    meta = dict(mode=mode,pid=p.pid,start_ns=start,events=events,rows=rows,states=states,
                interval='[first,last)',displayed=None,device_callback=None,hearing=None)

    def watch():
        for line in p.stderr:
            parts = line.decode(errors='replace').strip().split()
            if parts[:2] == ['T5',str(p.pid)]:
                events.append([now(),*parts[2:]])
                if parts[2]=='ready':
                    ready.set()

    def current():
        ui = next(x for x in reversed(events) if x[1]=='ui')
        return dict(pid=p.pid, focused=ui[3]=='true',
                    minimized={'Some(false)':False,'Some(true)':True}.get(ui[4]),
                    side=int(ui[5]),geometry=ui[6:9])

    reader = threading.Thread(target=watch)
    reader.start()
    try:
        if not ready.wait(15):
            if any(row[1]=='ui' for row in events):
                meta['window'] = current()
                if not current()['focused'] or current()['minimized'] is not False:
                    raise c.Changed('missing ready: focused/minimized state')
            raise ValueError('missing ready')
        e.require(p.poll() is None,'unexpected exit before sampling')
        meta['ready_ns']=now()
        if static:
            time.sleep(10)
            for i in range(61):
                if i:
                    time.sleep(max(0,(rows[0][0]+i*e.S-now())/e.S))
                e.require(p.poll() is None,'unexpected exit')
                rows.append(device.snap(p.pid))
                states.append(current())
            if any(s['focused'] is not True or s['minimized'] is not False for s in states):
                raise c.Changed('focused/minimized state changed')
            meta['metrics']=e.static(rows,ratio,dict(meta,focused=True,minimized=False),states)
            if any(s != states[0] for s in states):
                raise c.Changed('geometry/side changed within round')
            for row in events:
                if rows[0][0]<=row[0]<rows[-1][0] and row[1]=='ui':
                    if (row[3:5]!=['true','Some(false)'] or row[9]!='false'
                            or row[6:9]!=states[0]['geometry'] or int(row[5])!=states[0]['side']):
                        raise c.Changed('window/input interference')
        meta['window']=current()
        meta['end_ns']=now()
        log = [x for x in events if x[0] < meta['end_ns']]
        names=[x[1] for x in log]
        meta['counts']={k:names.count(k) for k in ['open','opened','failed','request','submit','callback','audio_request','ui']}
        meta['audio_format']=next((' '.join(x[2:]) for x in log if x[1]=='opened'),None)
        meta['output_category']=output
        meta['first_pass']=sum(r[1:3]==['ui','0'] for r in log)
        meta['relayout']=names.count('ui')-meta['first_pass']
        for key in ['callback','submit','injected_input','open','opened']:
            meta[key+'_ns']=next((r[0]-start for r in log if r[1]==key),None)
        opens=int(mode not in ('A','animator'))
        if opens and not names.count('opened'):
            raise e.Blocked('default output unavailable')
        e.require(names.count('open')==names.count('opened')==opens and 'submit' in names,'output')
        if mode!='animator':
            players=[list(map(int,r[2:])) for r in log if r[1]=='players']
            e.require(players and players[-1][:2]==[opens,int(mode=='C')], 'stream/music')
            e.require(names.count('audio_request')=={'C':2,'first':1}.get(mode,0),'request count')
            if mode=='first':
                e.require(players[0][-1]==1, 'first request not delivered')
            e.require('injected_input' in names,'input missing')
    finally:
        e.save(folder/'before-close.json',meta)
        if p.poll() is None:
            p.stdin.close()
        try:
            p.wait(timeout=8)
        except sp.TimeoutExpired:
            p.kill()
            p.wait()
        reader.join()
        meta.update(exit=p.returncode,exit_ns=now())
        e.save(folder/'sample.json',meta)
    e.require(p.returncode==0,'child exit')
    if output and c.transport() != output:
        raise c.Changed('output_category changed within round')
    return meta


def schedule():
    for r in range(5):
        for key in ('AB' if r%2==0 else 'BA'):
            yield f'start-{r}-{key}',key,False
    for key in ['first','play','animator']:
        yield key,key,False
    for r,order in enumerate(['ABC','CBA','ABC']):
        for key in order:
            yield f'idle-{r}-{key}',key,True


PLAN = tuple(schedule())


def run(program, only):
    out = e.directory('native')
    print(out, flush=True)
    rounds, references = {}, {}
    result = dict(rounds=rounds, status='RUNNING', scope='partial' if only else 'full')
    summary = out/'summary.json'
    tag = 'preflight'
    try:
        env = result['environment'] = device.device()
        info = result['build'] = json.loads((program/'build.json').read_text())
        if not device.connected(env):
            raise e.Blocked('no active display')
        e.require(info['source']==e.identity(e.ROOT) and not e.command('git','status','--porcelain'), 'checkout')
        e.require(info['binaries']==e.digest(program/n for n in ('trellia-egui','trellia-animator','character_player')),
                  'binary mismatch')
        expected = {key for key, _, _ in PLAN}
        e.require(len(expected) == 22, 'invalid 22-round plan')
        if only:
            e.require(set(only) <= expected, f'unknown rounds {sorted(set(only)-expected)}')
            expected = set(only)
        for tag, mode, idle in schedule():
            if tag not in expected:
                continue
            print(tag, flush=True)
            e.require(tag not in rounds, 'duplicate round')
            item = dict(status='RUNNING', order=len(rounds))
            rounds[tag] = item
            e.save(summary, result)
            try:
                data = sample(out/tag, program, mode, idle, env['timebase'])
                for key in ('pid','window','submit_ns','opened_ns','output_category',
                            'audio_format','counts','exit','ready_ns','mode'):
                    item[key] = data.get(key)
                c.check_round(item, mode)
                if idle:
                    for key in ('cpu_pct','irq_s','pkg_s'):
                        value = data['metrics'][key]
                        e.require(math.isfinite(value) and value >= 0, key)
                    item['metrics'] = data['metrics']
                c.compare(tag, item, references)
                item.update(status='PASS')
            except (ValueError, KeyError, TypeError, IndexError, OSError, e.Blocked) as exc:
                failure(item, exc)
            e.save(summary, result)
        tag = 'aggregate'
        e.require(set(rounds) == expected and rounds, f'missing rounds {sorted(expected-set(rounds))}')
        bad = [(k,v) for k,v in rounds.items() if v['status'] != 'PASS']
        if bad:
            result.update(status='FAIL' if any(v['status']=='FAIL' for _,v in bad) else 'BLOCKED',
                          reason='; '.join(f"{k}: {v['reason']}" for k,v in bad))
        else:
            if not only:
                result.update(c.deltas(rounds))
            result.update(status='PASS')
    except Exception as exc:
        failure(result, exc)
        result['reason'] = f"{tag}: {result['reason']}"
    e.save(summary, result)
    return {'PASS':0, 'FAIL':1, 'BLOCKED':2}[result['status']]


def failure(item, exc):
    blocked = isinstance(exc, (e.Blocked, OSError))
    kind = 'device' if blocked else 'conditions' if isinstance(exc, c.Changed) else 'assertion'
    item.update(status='BLOCKED' if blocked else 'FAIL', kind=kind, reason=str(exc))


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('program', help='build or previously prepared directory')
    parser.add_argument('--only',nargs='+')
    args=parser.parse_args()
    if args.program=='build':
        out=e.directory('desktop')
        print(out,flush=True)
        prepare(out)
    else:
        raise SystemExit(run(Path(args.program).resolve(),args.only))
