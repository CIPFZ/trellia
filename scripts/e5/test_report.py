"""构造内存/临时文件样本自测拒收分支。这些合成数据不会进入归档。"""
import csv
import gzip
import io
import tempfile
import unittest
from pathlib import Path
import json
from build import save
from report import analyze, dist, metrics, read, rows
from run import plan

DISPLAY={"status":0,"active":1,"main":1,"displays":[{"id":1}]}
INFO={"display":DISPLAY,"timebase":[1,1]}


class Acceptance(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temp.cleanup)
        cls.archive = Path(temp.name)
        data = json.loads(gzip.decompress(Path(__file__).with_name("dry.json.gz").read_bytes()))
        for mode, (meta, events, frames) in data.items():
            folder = cls.archive/"dry"/("current-"+mode)
            folder.mkdir(parents=True)
            save(folder/"run.json", meta)
            (folder/"events.txt").write_text(events)
            (folder/"frames.csv.gz").write_bytes(gzip.compress(frames.encode()))
            (folder/"stderr.log").write_text("")

    def setUp(self):
        d=tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.path=Path(d.name)
        self.source=self.archive/"dry/current-battle"
        self.meta=read(self.source/"run.json")
        self.meta.update(peak_bytes=64,dry=False,source="native",samples=[
            [i*100_000_000,10_000_000*i,0,i,2*i,32,31] for i in range(301)])
        self.events=(self.source/"events.txt").read_text().replace("CONTEXT false","CONTEXT true")
        self.events="\n".join(l for l in self.events.splitlines() if not l.startswith("DRY"))
        self.events+="\nPIXEL 1 0 1000 720 76 102 36 255 true\n"
        self.data=rows(self.source)
        for row in self.data:
            row["prev_cpu_ns"]=2_000_000
        (self.path/"stderr.log").write_text("")

    def run_case(self,info=INFO):
        save(self.path/"run.json",self.meta)
        (self.path/"events.txt").write_text(self.events)
        f=io.StringIO()
        w=csv.DictWriter(f,fieldnames=self.data[0])
        w.writeheader()
        w.writerows(self.data)
        (self.path/"frames.csv.gz").write_bytes(gzip.compress(f.getvalue().encode()))
        return analyze(self.path,info)

    def test_nearest_rank_and_thresholds(self):
        self.assertEqual(dist([x*10**6 for x in range(1,101)]),dict(p50=50,p95=95,p99=99,max=100))
        for line in (2,4):
            self.assertEqual(metrics([line*10**6+d for d in (-1,0,1)],line)["at_or_above"],2)

    def test_shifted_submission_and_counters(self):
        self.data[602]["prev_cpu_ns"]=1
        self.data[2402]["prev_cpu_ns"]=9_000_000
        r=self.run_case()
        self.assertEqual((r["frames"],r["submission"]["at_or_above"],r["submission"]["ms"]["max"]),(1800,1800,9))
        self.assertAlmostEqual(r["process"]["cpu_percent"],10,places=4)
        self.assertEqual(r["process"]["interrupt_wakes"],600)
        self.assertEqual(r["fixed_steps"],1800)

    def test_no_display(self):
        with self.assertRaisesRegex(ValueError,"主显示器"):
            self.run_case({"display":dict(DISPLAY,active=0)})

    def test_missing_first_frame(self):
        self.events=self.events.split("PIXEL")[0]
        with self.assertRaisesRegex(ValueError,"像素"):
            self.run_case()

    def test_no_context(self):
        self.events=self.events.replace("CONTEXT true","CONTEXT false")
        with self.assertRaisesRegex(ValueError,"上下文"):
            self.run_case()

    def test_short_battle(self):
        self.data[1200]["scene"]="Victory"
        with self.assertRaisesRegex(ValueError,"提前结束"):
            self.run_case()

    def test_incomplete_frame_stream(self):
        del self.data[1250]
        with self.assertRaisesRegex(ValueError,"外帧"):
            self.run_case()

    def test_truncated_sampling(self):
        self.data=self.data[:-4]
        with self.assertRaisesRegex(ValueError,"不完整"):
            self.run_case()

    def test_missing_submission(self):
        self.data[1100]["prev_cpu_ns"]=-1
        with self.assertRaisesRegex(ValueError,"耗时"):
            self.run_case()

    def test_missing_process_samples(self):
        self.meta["samples"]=self.meta["samples"][:1]
        with self.assertRaisesRegex(ValueError,"进程采样"):
            self.run_case()

    def test_timeout_or_interference(self):
        self.meta["reason"]="timeout"
        with self.assertRaisesRegex(ValueError,"进程"):
            self.run_case()
        self.meta["reason"]=None
        self.data[1000]["event_mask"]=1
        with self.assertRaisesRegex(ValueError,"干扰"):
            self.run_case()

    def test_hidden_logic_only_is_not_a_game_frame(self):
        r=analyze(self.archive/"dry/current-controls",INFO,True)
        self.assertEqual((r["outer"],r["ui_frames"],r["hidden_logic"]),(16,15,1))
        self.assertEqual(r["click_frames"],[2,3,4])
        self.assertEqual(r["game_presses"],[2])

    def test_dry_not_native(self):
        with self.assertRaisesRegex(ValueError,"来源"):
            analyze(self.source,INFO)

    def test_resume_and_timer(self):
        for name in ("pause","timer","wait"):
            folder=self.archive/("dry/current-"+name)
            result=analyze(folder,INFO,True)
            self.assertEqual(result["state"],"dry-only")
            self.assertEqual((result["resume_tick"],result["after60_tick"]),(601,661))
            self.assertNotIn("submission",result)
        self.assertEqual(len(list(plan())),17)


if __name__=="__main__":
    unittest.main(verbosity=2)
