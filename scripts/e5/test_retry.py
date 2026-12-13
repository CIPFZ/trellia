"""使用合成进程样本核对补采，历史原机对照见 E6 快照。"""
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import retry
import test_report
from build import save


class TestRetry(unittest.TestCase):
    def setUp(self):
        # Reuse the dry battle fixture and the 30 second synthetic counter series.
        test_report.Acceptance.setUpClass()
        self.addCleanup(test_report.Acceptance.doClassCleanups)
        case = test_report.Acceptance()
        case.setUp()
        self.addCleanup(case.doCleanups)
        self.record = case.archive
        self.info = dict(test_report.INFO, arch="test", os="test", power="test")
        save(self.record/"device.json", self.info)
        save(self.record/"current-probe.json", {"binaries": {"lane_demo": "example"}})
        case.meta["binary"] = "example"
        for row in case.data:
            row.update(w=1080, h=720, ppp=1)
        self.case = case
        self.reference = case.run_case()
        save(case.path/"device.json", self.info)

    def test_same_criteria(self):
        def check():
            return retry.check_round(self.record, self.case.path, "current", "battle",
                                     self.info, self.reference)
        self.assertEqual(check(), self.reference)
        self.case.meta["binary"] = "different"
        save(self.case.path/"run.json", self.case.meta)
        with self.assertRaisesRegex(ValueError, "程序身份"):
            check()
        self.case.meta["binary"] = "example"
        self.case.data[1000]["event_mask"] = 1
        with self.assertRaisesRegex(ValueError, "干扰"):
            self.case.run_case()
        with self.assertRaisesRegex(ValueError, "干扰"):
            check()

    def test_display(self):
        self.assertTrue(retry.same_device(self.info, self.info))
        self.assertFalse(retry.same_device(dict(self.info, display=dict(self.info["display"],active=0)), self.info))
        self.assertFalse(retry.same_device(dict(self.info, power="changed"), self.info))

    def test_no_supplement_is_incomplete(self):
        name = "current-battle-1"
        shutil.copytree(self.case.path, self.record/"native"/name)
        with tempfile.TemporaryDirectory() as tmp, patch("report.plan", return_value=[
            ("current","battle",1), ("current","battle",2)
        ]):
            original = retry.report(self.record)
            result = retry.assemble(self.record, Path(tmp), original)
            self.assertEqual(result["status"], "incomplete")
            self.assertEqual(result["missing"], ["current-battle-2"])
            self.assertEqual(result["native"], original["native"])
            self.assertIn(name, result["native"])


if __name__ == "__main__":
    unittest.main()
