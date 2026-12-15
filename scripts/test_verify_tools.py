import json
from pathlib import Path
import tempfile
import unittest

import verify as v
import verify_tools as tools


class Compatibility(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="验证 文档 ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.report = v.Report(self.root, ["full"])
        self.report.data.update(candidate="1"*40, tree="2"*40)
        self.readme = self.root / "crates/solo/README.md"
        self.readme.parent.mkdir(parents=True)
        self.code = "```rust\nassert_eq!(1,1);\n```\n"
        self.readme.write_text(self.code)
        self.meta = {"solo": dict(name="solo", manifest_path=str(self.readme.parent/"Cargo.toml"),
                                  targets=[dict(kind=["lib"], name="solo")])}

    def test_standalone_crate(self):
        self.assertEqual(tools.documents(self.root, self.meta), {"crates/solo/README.md": ("solo", 1)})
        tools.compile_doc(self.report, self.root, self.readme, 1, [])
        self.readme.write_text("```rust\nbroken();\n```\n")
        with self.assertRaises(RuntimeError):
            tools.compile_doc(self.report, self.root, self.readme, 1, [])

    def test_missing_or_duplicate(self):
        for content in ("", self.code*2, "```rust\n```", self.code+"\n"*50):
            self.readme.write_text(content)
            with self.assertRaises(ValueError):
                tools.documents(self.root, self.meta)
        self.readme.unlink()
        with self.assertRaises(ValueError):
            tools.documents(self.root, self.meta)

    def test_removed_example(self):
        self.meta["solo"]["targets"].append(dict(kind=["example"], name="new"))
        with self.assertRaises(ValueError):
            tools.preserve(tools.examples(self.meta), set())

    def test_required_probe(self):
        runner = self.root/"check.py"
        with self.assertRaises(v.Blocked):
            tools.probe(self.report, "font", runner, None)
        for content in ("pass", "print('{}')", 'print(\'{"status":"PASS","run":"old"}\')'):
            runner.write_text(content)
            with self.assertRaises(ValueError):
                tools.probe(self.report, "font", runner, None)
        with self.assertRaises(v.Blocked):
            tools.probe(self.report, "font", runner, self.root/"absent.ttf")

    def test_evidence(self):
        runner = self.root/"check.py"
        runner.write_text("""import json, os
print(json.dumps(dict(status="PASS", run=os.environ["VERIFY_RUN"], evidence={"samples":2})))
""")
        self.assertEqual(tools.probe(self.report, "animation", runner, None), {"samples":2})
