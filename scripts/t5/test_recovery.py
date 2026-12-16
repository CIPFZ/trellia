import unittest
import audio


class Recovery(unittest.TestCase):
    def setUp(self):
        self.rows = dict(startup=[[0, 0, 0, 0], [1, 0, 0, 0], [0, 0, 999, 0],
                                  [0, 0, 1000, 1], [0, 1500, 1500, 1]],
                         initial_gap_starts=[[0]], late=[[1, 1]],
                         recovery=[[1,1,1,1], [10,1,1,1], [11,1,1,0], [13,1,1,0]])

    def test_serial_recovery(self):
        self.assertEqual(audio.recovery(self.rows)['status'], 'PASS')

    def test_startup_boundary(self):
        for index in range(5):
            row = self.rows['startup'][index]
            row[-1] ^= 1
            self.rows['initial_gap_starts'] = [[self.rows['startup'][0][-1]]]
            self.assertEqual(audio.recovery(self.rows)['violations'], ['startup_gap'])
            row[-1] ^= 1

    def test_overlapping_calls(self):
        self.rows['recovery'][-1] = [13,2,2,1]
        self.assertEqual(audio.recovery(self.rows)['violations'], ['unfinished_opens'])

    def test_incomplete_recovery(self):
        self.rows['late'] = [[0,1]]
        with self.assertRaises(ValueError):
            audio.recovery(self.rows)
        self.rows['late'] = [[1,1]]
        self.rows['recovery'].pop()
        with self.assertRaises(ValueError):
            audio.recovery(self.rows)

    def test_revoked_result_never_reopens(self):
        self.rows['recovery'][-1] = [13,1,1,1]
        with self.assertRaisesRegex(ValueError, 'revoked'):
            audio.recovery(self.rows)


class Completion(unittest.TestCase):
    def setUp(self):
        self.rows = dict(waiting=[[s,1,1,0,-1] for s in range(13,17)],
                         finish=[[s,1,1,0,1,1,s,1] for s in (13,16)],
                         budget=[[1,3,7,15,31,61,121,7]])

    def test_completion(self):
        audio.completion(self.rows, False)

    def test_blocked_deadline_or_readoption(self):
        for column, value in [(1,2), (2,0), (3,1), (4,13)]:
            self.setUp()
            self.rows['waiting'][2][column] = value
            with self.assertRaises(ValueError):
                audio.completion(self.rows, False)

    def test_completion_order_and_release(self):
        for col in range(8):
            self.setUp()
            self.rows['finish'][1][col] += 1
            with self.assertRaises(ValueError):
                audio.completion(self.rows, False)

    def test_budget_and_missing_evidence(self):
        self.rows['budget'][0][5] -= 1
        with self.assertRaises(ValueError):
            audio.completion(self.rows, False)
        self.setUp()
        self.rows['finish'].pop()
        with self.assertRaises(ValueError):
            audio.completion(self.rows, False)

    def test_legacy_overlap_remains_failure(self):
        old = Recovery()
        old.setUp()
        self.rows.update(old.rows)
        self.rows['recovery'][-1] = [13,2,2,1]
        self.rows['waiting'] = [[s,2,2,1,23] for s in range(13,17)]
        self.rows['finish'] = [[s,1,2,-1,-1,-1,s,1] for s in (13,16)]
        audio.completion(self.rows, True)
        self.assertEqual(audio.recovery(self.rows)['status'], 'FAIL')

    def test_hint_matrix(self):
        base = Recovery()
        base.setUp()
        self.rows.update(base.rows)
        hints = [[h,e,t,int(t >= 1000)] for h in range(3)
                 for e,t in [(0,0),(0,999),(0,1000),(200,200),(200,1000),(1500,1500)]]
        hints.extend([[3,200,1200,1],[3,1500,2500,1]])
        self.rows['hint'] = hints
        self.assertEqual(audio.diagnose(self.rows)['status'], 'PASS')
        hints[13][-1] = 1
        self.assertEqual(audio.diagnose(self.rows)['violations'], ['startup_gap'])
        hints.pop()
        with self.assertRaises(ValueError):
            audio.diagnose(self.rows)
