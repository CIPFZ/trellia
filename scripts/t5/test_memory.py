import unittest
import fixtures
import allocations as a


class Memory(unittest.TestCase):
    def test_missing_or_misordered_markers(self):
        for rows in [[], ['A131071 140000','F0 140000'], ['A131069 140000','F0 140000']]:
            with self.assertRaises(ValueError):
                a.regions(rows, [131071,131069])

    def test_reallocation(self):
        rows=['A131071 140000','F0 140000','A4 8','R18 24 8','F0 24','A131069 140000','F0 140000']
        r=a.regions(rows,[131071,131069])[0]
        self.assertEqual((r['alloc'],r['resize'],r['free'],r['peak'],r['net']),(1,1,1,24,0))

    def test_third_group(self):
        with self.assertRaises(ValueError):
            fixtures.groups([1,2,3])
        self.assertEqual(fixtures.groups([1,1,2]),2)
        self.assertEqual(fixtures.race()['committed'],[1,3])
