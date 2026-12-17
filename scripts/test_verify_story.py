"""UC-83 H4。门面、旧调用和按功能独立的测试证据。"""
from copy import deepcopy
from pathlib import Path
import json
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
    example = package("hello_window", "examples", story=["trellia/story"])
    example["dependencies"].append(edge("trellia", False, ["egui"]))
    return [facade, example, package("trellia-story", "crates"), package("another", "examples")]


class Admission(unittest.TestCase):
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
