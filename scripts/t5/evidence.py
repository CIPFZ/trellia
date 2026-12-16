"""T5 common evidence and validation. Times are monotonic nanoseconds."""
import hashlib
import json
import os
from pathlib import Path
import platform
from statistics import median
import subprocess as sp
import sys
import time
import traceback
import uuid

S = 10**9
HERE = Path(__file__).resolve().parent
ROOT = Path.cwd()


class Blocked(Exception):
    pass


def require(ok, why):
    if not ok:
        raise ValueError(why)


def pixel(actual, expected):
    require(actual == expected, f"pixel {actual} != {expected}")


def released(owners):
    require(not any(owners.values()), f"retained by {owners}")


def static(rows, ratio, plan, states):
    require(ratio and len(ratio) == 2 and min(ratio) > 0, "mach timebase")
    require(len(rows) == len(states) == 61, "incomplete interval")
    require(rows[0][0] - plan['ready_ns'] >= 10*S, "not warm")
    for state, row in zip(states, rows):
        require(all(state[k] == plan[k] and state[k] is not None
                    for k in ('pid', 'focused', 'minimized')), "window identity/state")
        require(len(row) == 7 and min(row[1:]) >= 0 and min(row[5:]) > 0, "process counters")
    for a, b in zip(rows, rows[1:]):
        require(S/2 < b[0]-a[0] < 1.5*S and all(x <= y for x, y in zip(a[1:5], b[1:5])),
                "sample gap or counter rollback")
    dt, user, system, pkg, irq, _, _ = [y-x for x, y in zip(rows[0], rows[-1])]
    require(60*S <= dt < 61*S, "duration")
    result = dict(seconds=dt/S, cpu_pct=100*(user+system)*ratio[0]/ratio[1]/dt,
                  pkg_s=pkg*S/dt, irq_s=irq*S/dt)
    for col, name in [(5, 'rss_B'), (6, 'footprint_B')]:
        v = [r[col] for r in rows]
        result[name] = dict(median=median(v), max=max(v), end=v[-1])
    return result


def distribution(values, frame=False):
    v = sorted(values)
    require(v and v[0] >= 0, "no valid operations")
    n = len(v)
    out = {f'p{p}': v[(n*p-1)//100] for p in (50, 95, 99)}
    if frame:
        out['slow'] = sum(x > 16670000 for x in v)
        out['slow_fraction'] = out['slow']/n
    return dict(out, n=n, max=v[-1])


def span(values):
    return dict(median=median(values), min=min(values), max=max(values))


def compare(noise, delta):
    require(len(noise) == len(delta) == 3, "need three pairs")
    limit = max(map(abs, noise))
    return dict(noise=noise, limit=limit, delta=delta, median=median(delta),
                reverse_required=abs(median(delta)) > limit)


def command(*args, cwd=ROOT):
    return sp.check_output(args, cwd=cwd, text=True).strip()


def identity(root, ref='HEAD'):
    sha, tree = command('git', 'show', '-s', '--format=%H %T', ref, cwd=root).split()
    return dict(commit=sha, tree=tree)


def digest(files):
    h = hashlib.sha256()
    for f in sorted(files):
        h.update(f.name.encode() + b'\0' + hashlib.sha256(f.read_bytes()).digest())
    return h.hexdigest()


def save(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + '\n')


def directory(name, root=ROOT):
    out = root/'target/t5'/(time.strftime('%Y%m%d-%H%M%S-') + name + '-' + uuid.uuid4().hex[:10])
    out.mkdir(parents=True)
    return out


def run_log(out, name, args, cwd=ROOT, **kw):
    with (out/(name+'.log')).open('xb') as f, (out/(name+'.err')).open('xb') as err:
        proc = sp.Popen(args, cwd=cwd, stdout=f, stderr=err, **kw)
        start = time.monotonic_ns()
        code = proc.wait()
        save(out/(name+'.json'), dict(pid=proc.pid, start_ns=start, end_ns=time.monotonic_ns(),
                                      code=code, argv=list(map(str, args))))
    require(code == 0, f"{name} exited {code}, see {out}")
    return (out/(name+'.log')).read_text()


def regress(out, pattern, required):
    raw = run_log(out, 'regression', ['cargo','test','--frozen','-p','trellia-egui','--lib',
                                      pattern, '--', '--test-threads=1'])
    passed = [s.split()[1] for s in raw.splitlines() if s.startswith('test ') and s.endswith(' ... ok')]
    for suffix in required:
        require(any(test.endswith('::'+suffix) for test in passed), suffix)
    require(passed and f'test result: ok. {len(passed)} passed;' in raw, "incomplete suite")
    return passed


def probe(name, measure):
    out = directory(name)
    os.environ.pop('T5_TIMED',None)
    report = dict(run=os.environ.get('VERIFY_RUN') or out.name, status='FAIL')
    meta = dict(id=out.name, start_ns=time.monotonic_ns(), pid=os.getpid(), scope='headless',
                native='NOT_REQUESTED', device='NOT_REQUESTED', units='ns, bytes, counts',
                audio_format=None, texture_limit=None, timebase='monotonic_ns', ready=None)
    try:
        meta.update(candidate=identity(ROOT), base=identity(ROOT, os.getenv('VERIFY_BASE') or 'HEAD'),
                    dirty=bool(command('git','status','--porcelain')), rust=command('rustc','-Vv'),
                    cargo=command('cargo','-V'), platform=platform.platform(), features='default',
                    input_sha256=digest(p for p in HERE.iterdir() if p.is_file()),
                    content_sha256=digest((ROOT/'assets/demo').rglob('*.*')))
        resource = os.getenv('VERIFY_RESOURCE')
        if resource:
            f = Path(resource)
            if not f.is_file() or not f.stat().st_size:
                raise Blocked('resource unavailable')
            report['sha256'] = hashlib.sha256(f.read_bytes()).hexdigest()
        data = measure(out)
        require(isinstance(data, dict) and data, "empty measurement")
        report.update(status='PASS', evidence=dict(data, path=str(out.relative_to(ROOT)), scope='headless'))
    except (Blocked, FileNotFoundError) as exc:
        report.update(status='BLOCKED', reason=str(exc))
    except Exception as exc:
        traceback.print_exc()
        report.update(reason=str(exc))
    save(out/'summary.json', dict(meta, **report, end_ns=time.monotonic_ns()))
    print(json.dumps(report, allow_nan=False))
    return int(report['status'] == 'FAIL')
