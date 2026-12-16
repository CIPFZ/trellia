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

    def test_player_artifact_and_features(self):
        target = dict(name="character_player", kind=["bin"], test=True, doctest=False)
        player = dict(self.player, targets=[target])
        exe = self.root/"test-player"
        row = dict(package_id="player", target=target, profile=dict(test=True),
                   features=["draw"], executable=str(exe))
        with self.assertRaises(ValueError):
            a.player_inventory(self.root, player, [row], ["draw"])
        exe.write_bytes(b"test")
        exe.chmod(0o755)
        a.player_inventory(self.root, player, [row], ["draw"])
        for rows in ([], [dict(row, features=["draw", "window"])],
                     [dict(row, features=[])], [dict(row, package_id="wrong")],
                     [dict(row, executable=None)]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                a.player_inventory(self.root, player, rows, ["draw"])

    def test_player_identity_requires_execution(self):
        exe = self.root/"replay"
        bins = {exe: "character_player/test/replay"}
        err = f"Running tests/replay.rs ({exe})"
        listing = "wave: test\n\n1 test, 0 benchmarks\n"
        passing = ("running 1 test\ntest wave ... ok\n"
                   "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n")
        result = a.player_results(self.root, bins, {}, (listing, err), (passing, err), {})
        self.assertEqual(dict(result), {"character_player/test/replay/wave": 1})
        for run in [("", err), (passing, ""), (listing, err),
                    (passing.replace("wave", "other"), err)]:
            with self.subTest(run=run), self.assertRaises(ValueError):
                a.player_results(self.root, bins, {}, (listing, err), run, {})

    def test_player_different_test_same_count(self):
        names = {"character_player/test/replay/wave_table_from_the_published_directory": 1}
        names.update({f"p/test/t/name{i}": 1 for i in range(21)})
        a.same_player_tests(names, names)
        changed = dict(names)
        changed["other"] = changed.pop("p/test/t/name1")
        with self.assertRaises(ValueError):
            a.same_player_tests(names, changed)
        with self.assertRaises(ValueError):
            a.same_player_tests({}, {})

    def test_cli_rejects_wrong_count_and_bytes(self):
        line = "预算：清单 3493/4194304 字节，图片 6/256 张，文件合计 32881 字节，解码 RGBA8 843776/134217728 字节，单边上限 4096"
        good = "\n".join([*(f"图片 {i} images/{i}.png：1×1" for i in range(1,7)), line, "检查通过"])
        a.check_fox(good)
        for bad in [good.replace("图片 6/", "图片 5/"), good.replace("843776", "843775"),
                    good.replace("图片 3 ", "图片 2 "), good.replace("通过", "失败"), ""]:
            with self.assertRaises(ValueError):
                a.check_fox(bad)

    def test_cli_replay_requires_ordered_cues_and_final_state(self):
        def pose(t, state, eyes, hand):
            return (f"t={t} 待机 {state} | 关节1 ... | 关节2 ... | 关节3 ... | "
                    f"部件 1:1 4:{eyes} 2:2 3:{hand}")
        lines = ["# 角色 1 小狐狸 实例 1 终点 7920", "t=0 操作 1@0 Trigger(100) → Accepted",
                 pose(0,"10:0/0 阶段=播放 回应 20:0 代次=1 权重=1.000000",5,4),
                 "t=1800 提示 回应 代次=1 动作=20 轮次=0 时刻=1800 标记 1 铃声",
                 pose(1800,"10:1800/0 阶段=播放 回应 20:1800 代次=1 权重=1.000000",6,3),
                 "t=7200 提示 回应 代次=1 动作=20 轮次=0 时刻=7200 完成",
                 pose(7200,"10:2400/1 阶段=淡回 回应 20:7200 代次=1 权重=1.000000",5,4),
                 pose(7920,"10:3120/1 阶段=仅待机",5,4), "# 结束 t=7920 帧 66 标记 1 完成 1"]
        good = "\n".join(lines)
        a.replay_fox(good)
        for bad in [good.replace("帧 66","帧 65"), good.replace("3120","3121"),
                    good.replace("仅待机","播放"), good.replace("t=1800 提示","t=1799 提示"),
                    good.replace("t=7200 提示","t=7199 提示"), good.replace("铃声","错误"),
                    good.replace("4:6","4:5"), "\n".join(lines[:3]+lines[4:]),
                    "\n".join(lines[:4]+lines[3:]), ""]:
            with self.assertRaises(ValueError):
                a.replay_fox(bad)
