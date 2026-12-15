"""ADR-037：只在内存和独立临时目录破坏工具边界。"""
import os
from pathlib import Path
import tempfile
import unittest

import verify_animator as a


class Animator(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.app = dict(id="tool", name=a.NAME, manifest_path=str(self.root/"tools/animator/Cargo.toml"),
                        features={"default": ["desktop"], "desktop": ["dep:"+n for n in a.UI]},
                        dependencies=[dict(name=n, kind=None, optional=True) for n in a.UI],
                        targets=[dict(kind=["lib"], name="trellia_animator", test=True),
                                 {"kind": ["bin"], "name": a.NAME, "test": True,
                                  "required-features": ["desktop"]}])
        self.player = dict(id="player", name="character_player",
                           manifest_path=str(self.root/"examples/character_player/Cargo.toml"),
                           features={"default":["window"], "draw":["dep:trellia-gfx"],
                                     "window":["draw","dep:trellia"]},
                           dependencies=[dict(name=n, kind=None, optional=n in ("trellia-gfx","trellia"))
                                         for n in ("trellia-gfx","trellia","ron","serde","trellia-animation","trellia-assets")])
        self.animation = dict(id="animation",name="trellia-animation",dependencies=[],
                              manifest_path=str(self.root/"crates/trellia-animation/Cargo.toml"))
        self.app["features"]["desktop"].append("character_player/draw")
        for package in (self.player, self.animation):
            self.app["dependencies"].append(dict(name=package["name"],kind=None,optional=False,
                path=str(Path(package["manifest_path"]).parent),features=[],
                uses_default_features=package is self.animation))
        self.game = dict(id="game", name="game", dependencies=[],
                         manifest_path=str(self.root/"examples/game/Cargo.toml"))
        self.meta = dict(workspace_root=str(self.root), workspace_members=["tool", "game","player","animation"],
                         workspace_default_members=["game","player","animation"], packages=[self.app, self.game,self.player,self.animation])

    def test_members(self):
        self.assertEqual(a.boundaries(self.meta), "tool")
        for key, value in (("workspace_members", ["game"]), ("workspace_default_members", []),
                           ("workspace_default_members", ["tool", "game"])):
            with self.subTest(key=key), self.assertRaises(ValueError):
                a.boundaries(dict(self.meta, **{key: value}))

    def test_wrong_location(self):
        self.app["manifest_path"] = str(self.root/"examples/fake/Cargo.toml")
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_reverse_edge_even_when_renamed(self):
        self.game["dependencies"].append(dict(name=a.NAME, rename="editor", kind="build"))
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_desktop_gate(self):
        self.app["targets"][1]["required-features"] = []
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_unconditional_ui(self):
        self.app["dependencies"][0]["optional"] = False
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_wrong_feature(self):
        self.app["features"]["default"] = []
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_transitive_device(self):
        for dep in ("egui", "eframe", "winit", "rodio", "cpal", "trellia-egui", "unknown"):
            with self.subTest(dep=dep), self.assertRaises(ValueError):
                a.headless({a.NAME, dep})

    def test_missing_or_wrong_executable(self):
        exe = self.root/(a.NAME + (".exe" if os.name == "nt" else ""))
        row = dict(package_id="tool", target=self.app["targets"][1],
                   features=["desktop"], executable=str(exe))
        for rows in ([], [row], [dict(row, executable=None)]):
            with self.assertRaises(ValueError):
                a.executable(rows, "tool")
        exe.write_bytes(b"file")
        exe.chmod(0o755)
        self.assertEqual(a.executable([row], "tool"), exe)
        for change in (dict(package_id="game"), dict(features=[])):
            with self.assertRaises(ValueError):
                a.executable([dict(row, **change)], "tool")

    def test_player_edges(self):
        edge = self.app["dependencies"][-2]
        for changes in (dict(uses_default_features=True),dict(features=["draw"]),
                        dict(name="trellia"),dict(path=str(self.root/"other"))):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                old = edge.copy()
                edge.update(changes)
                try:
                    a.boundaries(self.meta)
                finally:
                    edge.update(old)
        self.player["manifest_path"]=str(self.root/"examples/fake/Cargo.toml")
        with self.assertRaises(ValueError):
            a.boundaries(self.meta)

    def test_single_package_features(self):
        normal = {"character_player":set(), "trellia-animation":set(),"trellia-assets":set(),
                  a.NAME:set(),"glam":set(),"ron":set(),"serde":set()}
        a.isolated(normal, "headless")
        for n in ("rodio","trellia-gfx","trellia","egui","winit"):
            with self.subTest(name=n), self.assertRaises(ValueError):
                a.isolated(dict(normal, **{n:set()}),"headless")
        desktop = dict(normal, **{n:set() for n in a.UI|{"trellia-gfx"}})
        desktop[a.NAME]={"desktop","default"}
        desktop["character_player"]={"draw"}
        a.isolated(desktop,"desktop")
        desktop["character_player"].add("window")
        with self.assertRaises(ValueError):
            a.isolated(desktop,"desktop")
