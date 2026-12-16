"""T5.2 Offline mixer and deterministic stream failures."""
import json
import shutil
import sys
import build
import evidence as e


def verify(raw):
    rows = {}
    for line in raw.splitlines():
        if 'T5 ' in line:
            kind, *values = line.split('T5 ',1)[1].split()
            rows.setdefault(kind,[]).append(list(map(int, values)))
    for kind, count in dict(burst=5,fade=10,expired=1,recovery=4,initial_gap_starts=1).items():
        e.require(len(rows.get(kind,[])) == count, kind)
    for row, (n, different, ok) in zip(rows['burst'], [(1,0,1),(8,0,8),(9,0,8),(8,1,8),(32,1,32)]):
        e.require(row[:6] == [n,different,ok,n-ok,ok,ok], 'invalid delivery')
    e.require(len(rows.get('phase', [])) == 57, 'phase samples')
    return rows


def offline(out, root=e.ROOT, negative=False, prepare_only=False):
    src = build.workspace(out, root)
    dest = src/'crates/trellia-egui/src'
    build.include_test(dest/'audio.rs', 'mixer.rs')
    build.include_test(dest/'audio/link.rs','recovery.rs')
    # Separate cleanup, validation, decoder construction and attach. No I/O here.
    build.patch(dest/'audio.rs','self.sfx.retain(', 'let cleanup=Instant::now(); self.sfx.retain(')
    build.patch(dest/'audio.rs','match req {','let clean=cleanup.elapsed().as_nanos(); let check=Instant::now(); match req {')
    build.patch(dest/'audio.rs','match rodio::Decoder::new(source(&audio.bytes)) {',
                'let checked=check.elapsed().as_nanos(); let t=Instant::now(); match rodio::Decoder::new(source(&audio.bytes)) {')
    build.patch(dest/'audio.rs','Ok(decoded) => {','Ok(decoded) => { let decode=t.elapsed().as_nanos(); let t=Instant::now();')
    build.patch(dest/'audio.rs','self.sfx.push((clip, volume, player));',
                'self.sfx.push((clip, volume, player)); let attach=t.elapsed().as_nanos(); '
                'self.t5.push([clean,checked,decode,attach]);')
    build.patch(dest/'audio.rs','struct Playback {','struct Playback { t5: Vec<[u128;4]>,')
    build.patch(dest/'audio.rs','sfx: Vec::new(),','sfx: Vec::new(), t5:Vec::with_capacity(40),')
    if negative:
        build.patch(dest/'audio.rs','MAX_SAME_CLIP: usize = 8','MAX_SAME_CLIP: usize = 9')
    if prepare_only:
        build.patch(dest/'audio.rs','fn t5_bursts() {',
                    'fn t5_bursts() {t5_worker(t5_batch); }\n'+(e.HERE/'worker.rs').read_text()+'fn t5_batch() {')
        raw=build.cargo(src,'compile-audio','test','-p','trellia-egui','--lib','--no-run',
                        '--message-format=json',root=root)
        bins=[r['executable'] for r in map(json.loads,raw.splitlines()) if r.get('executable')]
        e.require(len(bins)==1,'audio binary')
        shutil.copy(bins[0],out/'offline')
        return
    raw = build.cargo(src,'offline' ,'test','-p','trellia-egui','--lib','t5_','--',
                      '--nocapture','--test-threads=1', root=root)
    e.require('test result: ok. 5 passed;' in raw, 'offline tests incomplete')
    rows = verify(raw)
    e.save(out/'events.json',rows)
    return rows


def recovery(rows):
    # Observe the mock independently of the strict policy verdict.
    startup = rows['startup']
    e.require([r[:3] for r in startup] == [[0,0,0], [1,0,0], [0,0,999], [0,0,1000], [0,1500,1500]]
              and all(len(r)==4 for r in startup)
              and rows['initial_gap_starts'] == [[startup[0][3]]], 'startup evidence')
    calls = rows['recovery']
    e.require([r[0] for r in calls] == [1,10,11,13] and all(len(r)==4 for r in calls)
              and calls[:2] == [[1,1,1,1], [10,1,1,1]] and calls[2] == [11,1,1,0]
              and calls[3][1] == calls[3][2] >= 1 and calls[3][3] in (0,1)
              and rows['late'] == [[1,1]], 'timeout or stale result isolation')
    violations = []
    if any(n != int(trigger >= 1000) for _, _, trigger, n in startup):
        violations.append('startup_gap')
    if any(r[2] > 1 for r in calls):
        violations.append('unfinished_opens')
    return dict(status='FAIL' if violations else 'PASS', violations=violations,
                source='mock senders, simulated clock', startup=startup, calls=calls,
                stale_discarded=True, restored=True)


def measure(out):
    tests = e.regress(out, 'audio', ['restore_plays_only_the_latest_loop_from_the_start',
                                      'startup_failure_backs_off_six_times_then_stops_waking',
                                      'focus_regain_hints_backend_once'])
    rows = offline(out)
    policy = recovery(rows)
    e.save(out/'recovery.json', policy)
    if '--strict-recovery' in sys.argv:
        e.require(policy['status']=='PASS', f"ADR-028 {policy['violations']}: see recovery.json")
    return dict(tests=tests, bursts=rows['burst'], expired=rows['expired'], mixer='48000 Hz stereo offline',
                regular='PASS', strict_recovery=policy, strict_required='--strict-recovery' in sys.argv,
                initial_gap_starts=rows['initial_gap_starts'][0][0],
                simultaneous_unreturned=max(r[2] for r in rows['recovery']))


if __name__ == '__main__':
    raise SystemExit(e.probe('audio', measure))
