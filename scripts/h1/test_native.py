"""以不相等的两类唤醒和非 1:1 时基核对 Mac 进程口径。"""
import unittest

import native


class NativeMetrics(unittest.TestCase):
    def test_process_counters(self):
        # 单调纳秒、用户与内核 tick、包空闲与中断唤醒、RSS、物理占用
        rows = [[(10+i)*10**9, 10+180000*i, 20+60000*i, 7+i, 50+3*i,
                 123 if i == 15 else 100, 200] for i in range(61)]
        result = native.summarize(rows, [125, 3])
        self.assertAlmostEqual(result["cpu_percent"], 1.0)
        self.assertEqual(result["interrupt_wakeups_s"], 3.0)
        self.assertEqual(result["rss_peak"], 123)
        self.assertEqual(result["rss_end"], 100)

    def test_warmup_and_end_excluded(self):
        log = """0 true true 4 true
10 true true 0 false
19 true true 2 true
20 false false 3 true"""
        stats = native.frames(log, 10, 20)
        self.assertEqual(stats["callbacks"], 2)
        self.assertEqual(stats["repaint_requested"], 1)
        self.assertEqual(stats["events"], 2)
        self.assertEqual(native.frames(log, 21, 30)["callbacks"], 0)

    def test_invalid_clock_and_counter_reset(self):
        start = [0, 10, 20, 30, 40, 100, 200]
        for end in [start, [10**9, 20, 30, 31, 0, 100, 200]]:
            with self.assertRaises(ValueError):
                native.summarize([start, end], [1, 1])


if __name__ == "__main__":
    unittest.main()
