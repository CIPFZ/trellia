"""Exercise the real native report writer without opening a window."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import native as n


class Native(unittest.TestCase):
    def measure(self, change=lambda tag, row: None, only=None, same_pid=False):
        with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
            root = Path(tmp)
            n.e.save(root/'build.json', dict(source={}, binaries='ok'))
            pids = iter(range(101, 123))

            def sample(folder, program, mode, idle, ratio):
                tag = folder.name
                pid = 101 if same_pid else next(pids)
                opened = int(mode not in ('A', 'animator'))
                row = dict(pid=pid, exit=0, ready_ns=1, submit_ns=2, mode=mode,
                           window=dict(pid=pid, geometry=['2','800','500'], side=8192,
                                       focused=True, minimized=False),
                           counts=dict(open=opened, opened=opened, failed=0),
                           output_category='bltn' if opened else None,
                           audio_format='2ch 48000 F32' if opened else None,
                           opened_ns=1 if opened else None)
                if idle:
                    v = {'A':[5, 6, 7], 'B':[8, 4, 8], 'C':[7, 10, 6]}[mode][int(tag[5])]
                    row['metrics'] = dict(cpu_pct=v, irq_s=2*v, pkg_s=3*v)
                change(tag, row)
                return row

            stack.enter_context(patch.multiple(n.e, directory=lambda _:root, command=lambda *_:'',
                                               digest=lambda _: 'ok', identity=lambda _:{}))
            stack.enter_context(patch.multiple(n.device, device=lambda:dict(timebase=[1,1]),
                                               connected=lambda _:True))
            stack.enter_context(patch.object(n, 'sample', sample))
            with contextlib.redirect_stdout(io.StringIO()):
                code = n.run(root, only)
            report = json.loads((root/'summary.json').read_text())
            self.assertEqual(code == 0, report['status'] == 'PASS')
            return report

    def test_distinct_processes(self):
        report = self.measure()
        self.assertEqual(report['status'], 'PASS')
        self.assertEqual(len(report['rounds']), 22)
        for name, values, mid in [('B-A',[3,-2,1],1), ('C-B',[-1,6,-2],-1)]:
            for scale, key in enumerate(['cpu_pct','irq_s','pkg_s'], 1):
                self.assertEqual(report[name][key]['pairs'], [scale*v for v in values])
                self.assertEqual(report[name][key]['median'], scale*mid)

    def test_window_conditions(self):
        for key, value in [('pid',102), ('focused',False), ('minimized',True), ('side',4096),
                           ('geometry',['2','801','500']), ('geometry',['1','800','500'])]:
            with self.subTest(key=key, value=value):
                def change(tag, row):
                    if tag == 'idle-1-C':
                        row['window'][key] = value
                self.rejected(self.measure(change, same_pid=True), key)

    def rejected(self, result, field):
        self.assertEqual(result['status'], 'FAIL')
        self.assertIn('idle-1-C', result['reason'])
        self.assertIn(field, result['reason'])
        self.assertNotIn('B-A', result)
        self.assertNotIn('C-B', result)

    def test_output_conditions(self):
        for key, value in [('audio_format','2ch 44100 F32'), ('output_category','blue'),
                           ('audio_format', None)]:
            with self.subTest(key=key):
                def change(tag, row):
                    if tag == 'idle-1-C':
                        row[key] = value
                self.rejected(self.measure(change, same_pid=True), key)

    def test_invalid_metrics(self):
        for value in [None, float('nan'), -1]:
            with self.subTest(value=value):
                def change(tag, row):
                    if tag == 'idle-1-C':
                        row['metrics']['cpu_pct'] = value
                result = self.measure(change)
                self.assertEqual(result['status'], 'FAIL')
                self.assertIn('idle-1-C', result['reason'])
                self.assertNotIn('B-A', result)

    def test_missing_or_partial(self):
        partial = self.measure(only=['idle-0-A'])
        self.assertNotIn('B-A', partial)
        self.assertEqual(partial['scope'], 'partial')
        schedule = list(n.schedule())
        with patch.object(n, 'schedule', return_value=schedule[:-1]):
            result = self.measure()
        self.assertEqual(result['status'], 'FAIL')
        self.assertIn('idle-2-C', result['reason'])
        self.assertNotIn('B-A', result)

    def test_silent_host(self):
        def change(tag, row):
            if tag == 'idle-0-A':
                row['counts']['open'] = 1
        result = self.measure(change, same_pid=True)
        self.assertEqual(result['status'], 'FAIL')
        self.assertIn('idle-0-A', result['reason'])

    def test_no_device(self):
        def change(tag, row):
            if tag == 'idle-1-C':
                raise n.e.Blocked("default output unavailable")
        result = self.measure(change, same_pid=True)
        self.assertEqual(result['status'], 'BLOCKED')
        self.assertIn('idle-1-C', result['reason'])
        self.assertNotIn('B-A', result)
