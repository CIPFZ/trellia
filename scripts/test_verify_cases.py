from collections import Counter
from pathlib import Path
import tempfile
import unittest

import verify_cases as c


def suite(body, n=1, passed=1, ignored=0, filtered=0):
    return (f"running {n} tests\n{body}\ntest result: ok. {passed} passed; 0 failed; "
            f"{ignored} ignored; 0 measured; {filtered} filtered out; finished in 0.01s\n")


class Cases(unittest.TestCase):
    def test_coverage(self):
        old = Counter(["a/lib/a/same", "b/lib/b/same", "b/lib/b/same"])
        for new in (old, old + Counter(["new"])):
            self.assertFalse(c.diff(old, new)["missing"])
        for remove in old:
            for add in ([], ["new"], ["c/lib/c/same"]):
                change = c.diff(old, old - Counter([remove]) + Counter(add))
                self.assertEqual(change["missing"], [remove])

    def test_list(self):
        self.assertEqual(c.listed("a: test\na: test\n2 tests, 0 benchmarks\n0 tests, 0 benchmarks"),
                         [["a", "a"], []])
        for bad in ("", "a: test", "a: test\n2 tests, 0 benchmarks", "unknown"):
            with self.assertRaises(ValueError):
                c.listed(bad)

    def test_parallel(self):
        text = suite("test b ... ok\n[log] event\ntest a - should panic ... ok", 2, 2)
        self.assertEqual(c.executed(text)[0], [["b", "a"]])
        self.assertEqual(c.executed(suite("", 0, 0))[0], [[]])

    def test_split_diagnostics(self):
        text = suite("test probe::wake ... frame=10\nframe=11\nok")
        self.assertEqual(c.executed(text)[0], [["probe::wake"]])

    def test_incomplete(self):
        for bad in ("", "running 1 test\ntest a ... ok", suite("test a ... unknown"),
                    suite("test a ... ignored", passed=0, ignored=1), suite("", 0, 0, filtered=1),
                    suite("test a ... ok", 2), suite("test x ... FAILED")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                c.executed(bad)

    def test_docs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            file = root / "lib.rs"
            file.write_text("/// ```compile_fail\n\n/// ```compile_fail\n/// ```rust\n")
            keys = [c.doc_key(root, f"lib.rs - Foo (line {n})") for n in (1, 3, 4)]
            self.assertEqual(keys[0], keys[1])
            self.assertNotEqual(keys[0], keys[2])
            self.assertIn("compile_fail", keys[0])

    def test_replay(self):
        rows = [f"C3/{n}/{i} Tick {{ value }}".encode()
                for n in (1800, 4000) for i in range(1, n+1)]
        c.trace(rows, rows)
        for bad in (rows[:-1], rows+rows[-1:], rows[:10]+rows[11:], rows[:2][::-1]+rows[2:],
                    rows[:3]+[rows[3]+b"!"]+rows[4:], rows[:3]+[rows[2]]+rows[4:]):
            with self.assertRaisesRegex(ValueError, "回放"):
                c.trace(rows, bad)
