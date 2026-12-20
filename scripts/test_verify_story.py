"""UC-83 H4、UC-86 L9。门面、旧调用和按功能独立的测试证据。"""
from copy import deepcopy
from pathlib import Path
import json
import subprocess
import unittest

import verify_story as story


def packages():
    root = Path.cwd()

    def package(name, folder, **features):
        return dict(name=name, manifest_path=str(root/folder/name/"Cargo.toml"),
                    source=None, features=features, dependencies=[])

    def edge(name, optional, features):
        return dict(name=name, path=str(root/"crates"/name), source=None, optional=optional,
                    kind=None, rename=None, target=None, features=features,
                    uses_default_features=optional)

    facade = package("trellia", "crates", default=["egui", "devtools"],
                     egui=["dep:trellia-egui", "dep:anyhow"], devtools=["dep:trellia-devtools"],
                     story=["dep:trellia-story"])
    facade["dependencies"].append(edge("trellia-story", True, []))
    example = package("hello_window", "examples", story=["trellia/story", "dep:rand", "dep:winapi-util", "dep:trellia-storage"])
    example["dependencies"].append(edge("trellia", False, ["egui"]))
    rand = dict(name="rand", req="^0.10.3", features=["std", "sys_rng"], target=None,
                source="registry+https://github.com/rust-lang/crates.io-index", registry=None,
                rename=None, optional=True, kind=None, uses_default_features=False)
    example["dependencies"].extend([
        rand,
        dict(rand, name="winapi-util", req="^0.1.11", features=[], target="cfg(windows)",
             uses_default_features=True),
        dict(rand, name="unicode-segmentation", req="^1.13.3", features=[], optional=False,
             uses_default_features=True),
    ])
    example["dependencies"].append(edge("trellia-storage", True, []))
    core = package("trellia-core", "crates")
    core["dependencies"].append(dict(rand, optional=False, features=["std"]))
    storage = package("trellia-storage", "crates")
    storage["dependencies"].append(dict(example["dependencies"][2], optional=False))
    return [facade, example, package("trellia-story", "crates"), package("another", "examples"), core, storage]


class Admission(unittest.TestCase):
    def test_uc86_story_activates_only_profile_dependencies(self):
        meta = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--frozen", "--no-deps", "--format-version", "1"]))
        example = next(p for p in meta["packages"] if p["name"] == "hello_window")
        self.assertEqual(example["features"], {"story": ["trellia/story", "dep:rand", "dep:winapi-util", "dep:trellia-storage"]})
        self.assertEqual(sorted((d["name"], d["target"]) for d in example["dependencies"] if d["optional"]),
                         [("rand", None), ("trellia-storage", None), ("winapi-util", "cfg(windows)")])

    def test_uc88_storage_edges(self):
        story.facade(Path.cwd(), packages())
        for change in (dict(rename="alias"), dict(kind="dev"), dict(kind="build"), dict(optional=True),
                       dict(target=None), dict(target="cfg(unix)"), dict(target="cfg(all(windows))"),
                       dict(path="local"), dict(registry="mirror"), dict(source="git+url"), dict(req="*"),
                       dict(features=["extra"]), dict(uses_default_features=False)):
            pkgs = packages()
            pkgs[-1]["dependencies"][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)
        for change in (
            lambda p: p.pop(),
            lambda p: p.append(deepcopy(p[-1])),
            lambda p: p[-1].update(manifest_path=p[0]["manifest_path"]),
            lambda p: p[-1].update(source="registry+mirror"),
            lambda p: p[-1]["features"].update(default=[]),
            lambda p: p[-1]["dependencies"].clear(),
            lambda p: p[-1]["dependencies"].append(p[-1]["dependencies"][0]),
        ):
            pkgs = packages()
            change(pkgs)
            with self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)
        for kind in (None, "dev", "build"):
            for origin, target in ((-1, "trellia"), (-1, "serde"), (0, "trellia-storage"),
                                   (1, "trellia-storage"), (3, "trellia-storage")):
                pkgs = packages()
                pkgs[origin]["dependencies"].append(dict(pkgs[0]["dependencies"][0], name=target,
                    path=str(Path.cwd()/"crates"/target), kind=kind, rename="shadow", target="cfg(unix)"))
                with self.subTest(kind=kind, target=target), self.assertRaises(ValueError):
                    story.facade(Path.cwd(), pkgs)

    def test_uc85_only_optional_story_storage(self):
        for change in (dict(rename="alias"), dict(optional=False), dict(kind="dev"), dict(kind="build"),
                       dict(target="cfg(windows)"), dict(path="local"), dict(source="git+url"),
                       dict(features=["extra"]), dict(uses_default_features=False)):
            pkgs = packages()
            pkgs[1]["dependencies"][-1].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)

    def test_uc88_platform_graph(self):
        base = {"trellia-storage v0.1.0": set()}
        story.storage_graph(base, False)
        for graph, windows in ((base, True), (dict(base, extra=set()), False),
                               ({**base, "winapi-util v0.1.11": set()}, False)):
            with self.assertRaises(ValueError):
                story.storage_graph(graph, windows)

    def test_profile_edges(self):
        for index, target in [(1, "cfg(unix)"), (2, None), (2, 'cfg(all(windows, target_arch = "x86"))')]:
            for change in (dict(rename="alias"), dict(kind="build"), dict(kind="dev"), dict(target=target),
                           dict(optional=False), dict(path="local"), dict(registry="mirror"),
                           dict(source="git+url"), dict(req="*"), dict(features=["thread_rng"]),
                           dict(uses_default_features=index == 1)):
                pkgs = packages()
                pkgs[1]["dependencies"][index].update(change)
                with self.subTest(index=index, change=change), self.assertRaises(ValueError):
                    story.facade(Path.cwd(), pkgs)
        for change in (
            lambda p: p[1]["dependencies"].pop(1),
            lambda p: p[1]["dependencies"].pop(2),
            lambda p: p[1]["dependencies"].append(p[1]["dependencies"][1]),
            lambda p: p[3]["dependencies"].append(dict(p[1]["dependencies"][2], kind="dev")),
            lambda p: p[1].update(manifest_path=p[3]["manifest_path"]),
            lambda p: p[1]["features"].update(extra=["dep:rand"]),
            lambda p: p[4]["features"].update(other=["rand?/sys_rng"]),
            lambda p: p[4]["dependencies"][0].update(features=["std", "sys_rng"]),
        ):
            pkgs = packages()
            change(pkgs)
            with self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)

    def test_profile_inheritance_and_checksum(self):
        root = Path("Cargo.toml").read_text(encoding="utf8")
        example = Path("examples/hello_window/Cargo.toml").read_text(encoding="utf8")
        lock = Path("Cargo.lock").read_text(encoding="utf8")
        story.profile_files(root, example, lock)
        for change in (
            (root.replace('["std"]', '["std", "sys_rng"]'), example, lock),
            (root, example.replace("rand = { workspace = true", 'rand = { version = "0.10.3"'), lock),
            (root, example.replace("winapi-util = { workspace = true", 'winapi-util = { version = "0.1.11"'), lock),
            (root, example, lock.replace("c2a7b1c03c876122", "0000000000000000")),
            (root, example, lock.replace("0.10.3", "0.10.4")),
        ):
            with self.assertRaises(ValueError):
                story.profile_files(*change)

    def test_one_optional_edge(self):
        story.facade(Path.cwd(), packages())
        for change in (dict(rename="alias"), dict(kind="dev"), dict(kind="build"),
                       dict(optional=False), dict(source="registry+mirror"), dict(source="git+url"),
                       dict(target="cfg(windows)"), dict(features=["extra"]), dict(path="shadow"),
                       dict(uses_default_features=False)):
            pkgs = packages()
            pkgs[0]["dependencies"][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)

    def test_missing_duplicate_foreign_and_replaced(self):
        for change in (
            lambda p: p[0]["dependencies"].clear(),
            lambda p: p[0]["dependencies"].extend(p[0]["dependencies"]),
            lambda p: p[3]["dependencies"].extend(p[0]["dependencies"]),
            lambda p: p.append(deepcopy(p[2])),
            lambda p: p[2].update(manifest_path=p[0]["manifest_path"]),
            lambda p: p[0].update(manifest_path=p[1]["manifest_path"]),
            lambda p: p[0]["features"]["default"].append("story"),
            lambda p: p[0]["features"]["egui"].append("dep:trellia-story"),
            lambda p: p[1]["features"].update(default=["story"]),
            lambda p: p[1]["dependencies"][0].update(features=["egui", "story"]),
            lambda p: p[1]["dependencies"][0].update(uses_default_features=True),
        ):
            pkgs = packages()
            change(pkgs)
            with self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)

    def test_renamed_forwarder(self):
        for flag in ("x/story", "x?/story"):
            pkgs = packages()
            pkgs[3]["dependencies"] = [dict(pkgs[1]["dependencies"][0], rename="x")]
            pkgs[3]["features"] = {"default": [flag]}
            with self.assertRaises(ValueError):
                story.facade(Path.cwd(), pkgs)

    def test_exact_diagnostic(self):
        error = dict(code=dict(code="E0432"), level="error", message="unresolved import `trellia::story`")
        story.invisible(1, json.dumps(error))
        for rc, err in [(0, error), (1, dict(error, code=dict(code="E0463"))),
                        (1, dict(error, message="unknown other"))]:
            with self.assertRaises(ValueError):
                story.invisible(rc, json.dumps(err))

    def test_missing_legacy_or_story_case(self):
        from collections import Counter
        legacy = Counter(story.LEGACY)
        with self.assertRaises(ValueError):
            story.preserve_tests(Counter(), Counter(story.REQUIRED))
        new = legacy + Counter(story.REQUIRED)
        story.preserve_tests(legacy, new)
        for key in new:
            partial = new.copy()
            del partial[key]
            with self.assertRaises(ValueError):
                story.preserve_tests(legacy, partial)


class ProfileGraph(unittest.TestCase):
    def test_versions_features_and_repetitions(self):
        tree = "rand v0.10.3 alloc,std\nrand v0.10.3 alloc,std (*)\nrand v0.9.1 "
        self.assertEqual(story.normal_graph(tree), {"rand v0.10.3": {"alloc", "std"}, "rand v0.9.1": set()})
        for text in ("", "rand", "rand v0.10.3 std extra"):
            with self.assertRaises(ValueError):
                story.normal_graph(text)

    def test_profile_delta(self):
        before = {"hello_window v0.1.0": set(), "trellia v0.1.0": {"egui"},
                  "rand v0.10.3": {"alloc", "std"}, "windows-sys v0.61.2": {"Win32"},
                  "windows-sys v0.52.0": {"Win32"}}
        after = {**before, "hello_window v0.1.0": {"story"}, "trellia v0.1.0": {"egui", "story"},
                 "trellia-story v0.1.0": set(), "trellia-storage v0.1.0": set(), "getrandom v0.4.3": {"std", "sys_rng"},
                 "rand v0.10.3": {"alloc", "std", "sys_rng"}, "winapi-util v0.1.11": set(),
                 "windows-sys v0.61.2": {"Win32", "Win32_Storage", "Win32_Storage_FileSystem",
                                       "Win32_System_SystemInformation"}}
        story.story_delta(before, after, True, True)
        for change in (
            lambda g: g.pop("trellia-storage v0.1.0"),
            lambda g: g.pop("winapi-util v0.1.11"),
            lambda g: g.update({"rand v0.10.4": set()}),
            lambda g: g["rand v0.10.3"].add("thread_rng"),
            lambda g: g["windows-sys v0.52.0"].add("Win32_Storage"),
            lambda g: g["windows-sys v0.61.2"].remove("Win32"),
        ):
            wrong = deepcopy(after)
            change(wrong)
            with self.assertRaises(ValueError):
                story.story_delta(before, wrong, True, True)
        for example in (False, True):
            with self.assertRaises(ValueError):
                story.story_delta(before, after, example, False)

    def test_artifact_source_and_features(self):
        graph = {"rand v0.10.3": {"alloc", "std"}}
        row = dict(package_id="registry+https://github.com/rust-lang/crates.io-index#rand@0.10.3",
                   features=["alloc", "std"], target=dict(kind=["lib"], name="rand"))
        story.profile_artifacts([row], graph)
        for rows in ([], [dict(row, package_id="path+file:///shadow#rand@0.10.3")],
                     [dict(row, features=["alloc", "std", "sys_rng"])]):
            with self.assertRaises(ValueError):
                story.profile_artifacts(rows, graph)
