import copy
import unittest
from pathlib import Path
import tempfile
import sys

import evidence as e
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verify
import verify_tools


class Calibration(unittest.TestCase):
    def setUp(self):
        self.rows = [[i*10**9, i*2000000, i*400000, i*3//2, i//5, i+1, i+2]
                     for i in range(61)]
        self.plan = dict(pid=22, ready_ns=-10**10, focused=True, minimized=False)
        self.states = [dict(pid=22, focused=True, minimized=False)]*61

    def test_invalid(self):
        for row, col, value in [(15, 1, 0), (10, 2, 0), (30, 3, 0), (45, 4, 0), (8, 0, 0)]:
            rows = copy.deepcopy(self.rows)
            rows[row][col] = value
            with self.assertRaises(ValueError):
                e.static(rows, [125, 3], self.plan, self.states)
        for key, val in [('pid', 23), ('focused', False), ('minimized', None), ('minimized', True)]:
            states = self.states[:]
            states[9] = dict(states[9], **{key: val})
            with self.assertRaises(ValueError):
                e.static(self.rows, [125, 3], self.plan, states)
        for rows, ratio in [(self.rows[:-1], [1, 1]), (self.rows, None), (self.rows, [1, 0])]:
            with self.assertRaises(ValueError):
                e.static(rows, ratio, self.plan, self.states)
        with self.assertRaises(ValueError):
            e.static(self.rows, [1, 1], dict(self.plan, minimized=True), [])
        with self.assertRaises(ValueError):
            e.distribution([])
        with self.assertRaises(ValueError):
            e.released({'frame': 1})
        with self.assertRaises(ValueError):
            e.pixel([255, 0, 0], [0, 0, 255])

    def test_vector(self):
        stats = e.static(self.rows, [125, 3], self.plan, self.states)
        self.assertEqual([stats[k] for k in ('cpu_pct','pkg_s','irq_s')], [10,1.5,.2])
        self.assertEqual(stats['rss_B'], dict(median=31, max=61, end=61))
        for row in self.rows:
            row[3], row[4] = row[4], row[3]
        self.assertNotEqual(e.static(self.rows, [125, 3], self.plan, self.states), stats)

    def test_pairs_and_frames(self):
        self.assertEqual(e.distribution(range(1,101))['p95'], 95)
        self.assertNotIn('slow', e.distribution([17000000]))
        self.assertEqual(e.distribution([16670000,16670001], frame=True)['slow'], 1)
        self.assertTrue(e.compare([1,-1,0], [3,4,-1])['reverse_required'])
        self.assertFalse(e.compare([1,-1,0], [1,1,0])['reverse_required'])

    def test_verifier(self):
        with tempfile.TemporaryDirectory() as d:
            report = verify.Report(Path(d), ['full'])
            runner = Path(d)/'bad.py'
            for run, evidence in [('old', {'x':1}), (report.out.name, {})]:
                runner.write_text(f'import json; print(json.dumps(dict(status="PASS",run={run!r},evidence={evidence!r})))')
                with self.assertRaises(ValueError):
                    verify_tools.probe(report,'audio',runner,None)
