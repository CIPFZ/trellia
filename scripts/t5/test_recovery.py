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
