"""G2 对照必须区分逐位差异与探针故障。"""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import verify
import verify_g2 as g2


class G2Comparison(unittest.TestCase):
    def setUp(self):
        # 模拟同一时刻的两条标记和一个 1.0f32 的位串。
        self.events = b"<4 0 1800 Marker(2)><4 0 1800 Marker(5)>"
        self.pose = b"@2:4891 3f800000;"
        self.old = (self.events + self.pose).ljust(g2.SIZE, b";")

    def test_identical(self):
        g2.compare("debug", self.old, self.old)

    def test_float_low_bit(self):
        changed = self.old.replace(b"3f800000", b"3f800001")
        with self.assertRaisesRegex(ValueError, r"release.*@2:4891.*byte.*3f800000.*3f800001"):
            g2.compare("release", self.old, changed)

    def test_event_order(self):
        changed = self.old.replace(self.events, b"<4 0 1800 Marker(5)><4 0 1800 Marker(2)>")
        with self.assertRaisesRegex(ValueError, r"debug.*byte.*Marker\(2\).*Marker\(5\)"):
            g2.compare("debug", self.old, changed)

    def test_truncated_or_empty_including_both_sides(self):
        for a, b in [(self.old, self.old[:-1]), (self.old[:-1], self.old),
                     (self.old[:-1], self.old[:-1]), (b"", b"")]:
            with self.subTest(lengths=(len(a), len(b))), self.assertRaisesRegex(
                    ValueError, "探针输出长度"):
                g2.compare("debug", a, b)

    def test_missing_reference_blocks_before_probe(self):
        with tempfile.TemporaryDirectory() as tmp:
            verify.git(Path(tmp), "init", "-q")
            report = verify.Report(Path(tmp), ["check"])
            with self.assertRaisesRegex(verify.Blocked, g2.G2):
                g2.check(report)
            self.assertEqual(report.tasks[0]["status"], "BLOCKED")

    def test_missing_or_failed_probe_is_not_a_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = verify.Report(root, ["check"])
            with report.task("probe"):
                with patch.object(report, "run", return_value=("", "")):
                    with self.assertRaisesRegex(RuntimeError, "未生成"):
                        g2.probe(report, root, root / "build", "G2", "debug")
                with patch.object(report, "run", side_effect=RuntimeError("原始断言")):
                    with self.assertRaisesRegex(RuntimeError, "G3.*探针执行失败.*原始断言"):
                        g2.probe(report, root, root / "build", "G3", "release")
