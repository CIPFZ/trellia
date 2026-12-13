"""无窗口基线统计的最小回归用例。"""
import unittest

from summary import check_frames, distribution, process_metrics


class SummaryTests(unittest.TestCase):
    def test_nearest_rank(self):
        self.assertEqual(distribution(range(100, 0, -1)), (50, 95, 99, 100))
        self.assertEqual(distribution([1, 2, 3]), (2, 3, 3, 3))

    def test_window_counters(self):
        rows = [
            dict(elapsed_ns=0, user_ticks=4, system_ticks=3, rss_bytes=100),
            dict(elapsed_ns=100, user_ticks=6, system_ticks=4, rss_bytes=400),
            dict(elapsed_ns=200, user_ticks=8, system_ticks=4, rss_bytes=200),
        ]
        self.assertEqual(process_metrics(rows, (4, 2)), (200, 5.0, 400))

    def test_pause_rejects_mid_run_tick_change(self):
        rows = [dict(frame=i, tick=601, scene="Paused", start_ns=i, interval_ns=1)
                for i in range(601, 2401)]
        check_frames(rows, "paused")
        rows[800]["tick"] += 1
        with self.assertRaises(ValueError):
            check_frames(rows, "paused")

    def test_reject_incomplete_window(self):
        with self.assertRaises(ValueError):
            check_frames([], "battle")


if __name__ == "__main__":
    unittest.main()
