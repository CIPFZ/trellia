from contextlib import nullcontext
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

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


class Story(unittest.TestCase):
    """UC-80：包括当前平台不会编译的声明。"""

    def setUp(self):
        root = Path.cwd()
        self.source = "registry+https://github.com/rust-lang/crates.io-index"
        self.deps = [dict(name=name, source=self.source, kind=None, target=None,
                          optional=False, rename=None, uses_default_features=True,
                          features=["derive"] if name == "serde" else [])
                     for name in ("serde", "ron")]
        self.story = dict(id="story", name="trellia-story", dependencies=self.deps,
                          manifest_path=str(root/"crates/trellia-story/Cargo.toml"))
        self.facade = dict(id="facade", name="trellia", dependencies=[],
                           manifest_path=str(root/"crates/trellia/Cargo.toml"))
        self.meta = dict(workspace_root=str(root), workspace_default_members=["story", "facade"],
                         packages=[self.story, self.facade])

    def test_separate_member(self):
        tools.story_dependencies(self.meta)
        for change in (dict(packages=[self.facade]), dict(workspace_default_members=["facade"])):
            with self.assertRaises(ValueError):
                tools.story_dependencies(dict(self.meta, **change))
        self.story["manifest_path"] = self.facade["manifest_path"]
        with self.assertRaises(ValueError):
            tools.story_dependencies(self.meta)

    def test_alias_source_and_features(self):
        valid = self.deps[0]
        for change in (dict(rename="alias"), dict(name="egui", rename="serde"),
                       dict(source=None, path=str(Path.cwd()/"shadow")),
                       dict(source="git+file:///shadow"), dict(optional=True),
                       dict(features=["derive", "rc"]), dict(uses_default_features=False)):
            self.deps[0] = dict(valid, **change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                tools.story_dependencies(self.meta)

    def test_extra_dependency_and_reverse_edge(self):
        for change in (dict(kind="dev"), dict(kind="build"), dict(target="cfg(windows)"),
                       dict(kind="dev", target="cfg(unix)"), dict(rename="serde2")):
            for deps, name in ((self.deps, "serde"), (self.facade["dependencies"], "trellia-story")):
                deps.append(dict(self.deps[0], name=name, **change))
                with self.subTest(change=change, name=name), self.assertRaises(ValueError):
                    tools.story_dependencies(self.meta)
                deps.pop()

    def test_replaced_declaration(self):
        valid = self.deps[1]
        for change in (dict(kind="build"), dict(kind="dev"), dict(target="cfg(unix)")):
            self.deps[1] = dict(valid, **change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                tools.story_dependencies(self.meta)

    @staticmethod
    def tree():
        return "trellia-story v0.1.0 (/path with spaces)\n" + "".join(
            n+" v1.0.0\n" for n in ("serde", "ron", "serde_derive", "serde_core", "proc-macro2",
                                    "quote", "syn", "unicode-ident", "bitflags", "once_cell", "typeid"))

    def test_build_and_all_target_tree(self):
        report = Mock(root=Path.cwd(), task=lambda _: nullcontext({}))
        report.run.side_effect = [(json.dumps(self.meta), ""), (self.tree(), ""), ("", "")]
        tools.story(report)
        meta, tree, build = [call.args[1:] for call in report.run.call_args_list]
        self.assertEqual(meta[:2], ("cargo", "metadata"))
        self.assertEqual(tree[:2], ("cargo", "tree"))
        self.assertEqual(tree[tree.index("--target")+1], "all")
        self.assertEqual(set(tree[tree.index("-e")+1].split(",")), {"normal", "build", "dev"})
        self.assertEqual(build[:2], ("cargo", "build"))
        self.assertIn("--release", build)
        for args in (tree, build):
            self.assertIn("--frozen", args)
            self.assertEqual(args[args.index("-p")+1], "trellia-story")

    def test_tree_keeps_derive_and_rejects_substitution(self):
        tree = self.tree()
        tools.story_tree(tree)
        for bad in (tree+"egui v1.0.0\n", tree.replace("syn v1.0.0", "syn v1.0.0 (/shadow)"),
                    tree.replace("serde_derive v1.0.0\n", ""), tree+"serde v2.0.0\n"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                tools.story_tree(bad)
