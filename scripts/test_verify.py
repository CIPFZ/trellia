"""仅在临时仓库中改写夹具。"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import verify as v


class Repository(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="验证 repo ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.git("init", "-q")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "user.name", "test")
        for name in v.PROTECTED:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"reference")
        self.base = self.commit()
        self.tip = self.commit()

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def commit(self):
        self.git("add", ".")
        self.git("-c", "commit.gpgsign=false", "commit", "-qm", "fixture", "--allow-empty")
        return self.git("rev-parse", "HEAD")

    def test_ancestor(self):
        v.validate(self.root, self.base, self.tip)
        for bad in (self.tip, self.base[:8], "0"*40, "1"*40):
            with self.subTest(bad=bad), self.assertRaises((ValueError, v.Blocked)):
                v.validate(self.root, bad, self.tip)

    def test_protected(self):
        v.protect(self.root, self.base)
        for name in v.PROTECTED:
            path = self.root / name
            path.write_bytes(b"modified")
            with self.subTest(name=name), self.assertRaises(ValueError):
                v.protect(self.root, self.base)
            path.write_bytes(b"reference")

    def test_isolated(self):
        with v.checkout(self.root, self.base) as first, v.checkout(self.root, self.base) as second:
            (first / v.PROTECTED[0]).write_bytes(b"changed")
            v.protect(second, self.base)
            v.protect(self.root, self.base)
        self.assertFalse(first.exists() or second.exists())

    def test_output(self):
        with self.assertRaises(OSError):
            v.Report(self.root / v.PROTECTED[0], ["check"])
        report = v.Report(self.root, ["check"])
        report.finish()
        other = v.Report(self.root, ["check"])
        self.assertNotEqual(report.out, other.out)
        self.assertFalse((other.out / "summary.json").exists())

    def test_process(self):
        r = v.Report(self.root, ["check"])
        with self.assertRaises(RuntimeError):
            r.run(self.root, sys.executable, "-c", "print('ok');raise SystemExit(9)")
        with self.assertRaises(v.Blocked):
            r.run(self.root, sys.executable, "-c",
                  "raise SystemExit('attempting to make an HTTP request, but --offline was specified')")
        out, err = r.run(self.root, sys.executable, "-c",
                         "import sys;print('test');print('log', file=sys.stderr)")
        self.assertEqual((out.strip(), err.strip()), ("test", "log"))

    def test_trial_merge(self):
        tree = self.git("rev-parse", "HEAD^{tree}")
        head = self.git("commit-tree", tree, "-p", self.base, "-m", "branch")
        trial = self.git("commit-tree", tree, "-p", self.tip, "-p", head, "-m", "trial")
        v.validate(self.root, self.tip, trial, head)
        for base, branch in ((self.base, head), (self.tip, self.base), (head, self.tip)):
            with self.assertRaises(ValueError):
                v.validate(self.root, base, trial, branch)

    def test_report_failed_write(self):
        r = v.Report(self.root, ["pr"])
        (r.out/"summary.tmp").mkdir()
        with self.assertRaises(OSError):
            r.finish()
        self.assertFalse((r.out/"summary.json").exists())

    def test_summary(self):
        r = v.Report(self.root, ["pr"])
        r.data.update(status="FAIL", base=self.base, candidate=self.tip, tree="a"*40,
                      reason="/private/path", coverage={"debug": dict(base=4, candidate=5,
                      missing=["sensitive"], added=["a", "b"])})
        text = v.summary(r.data)
        self.assertIn("FAIL", text)
        self.assertIn(self.base, text)
        self.assertIn("4 → 5", text)
        self.assertNotIn("/private", text)
        self.assertNotIn("sensitive", text)

    def test_clean_environment(self):
        from unittest.mock import patch
        with patch.dict(os.environ, TRELLIA_BLESS="0", TRELLIA_C1_TRACE="yes", TRELLIA_ASSETS="x"):
            env = v.environment(self.root)
            self.assertFalse(any(n in env for n in ("TRELLIA_BLESS", "TRELLIA_ASSETS", "TRELLIA_C1_TRACE")))

    def test_git_tree(self):
        actual = self.git("rev-parse", "HEAD^{tree}")
        v.verify_tree(actual, actual)
        with self.assertRaises(ValueError):
            v.verify_tree(actual, "0"*40)

    def test_empty_cache(self):
        r = v.Report(self.root, ["check"])
        with self.assertRaisesRegex(v.Blocked, "cargo fetch"):
            r.run(v.ROOT, "cargo", "metadata", "--format-version=1", "--frozen",
                  extra={"CARGO_HOME": str(self.root/"empty")})

    def test_job_summary_write(self):
        r = v.Report(self.root, ["check"])
        with self.assertRaises(OSError):
            r.finish(self.root)
        self.assertFalse((r.out/"summary.json").exists())
