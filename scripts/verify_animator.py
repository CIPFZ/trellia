"""ADR-037：单独核对工具清单、无窗口库及桌面产物。"""
import json
import os
import re
from pathlib import Path

from verify import require
from verify_cases import artifacts, executed, flatten, identities, inventory, listed, order

NAME = "trellia-animator"
UI = {"egui", "eframe", "trellia-egui"}


def boundaries(meta):
    root = Path(meta["workspace_root"])
    packages = {p["id"]: p for p in meta["packages"]}
    require(set(meta["workspace_members"]) == packages.keys(), "工具工作区清单不完整")
    tools = [p for p in packages.values() if p["name"] == NAME]
    require(len(tools) == 1, "缺少 Animator 或工具包名重复")
    tool = tools[0]
    require(Path(tool["manifest_path"]) == root/"tools/animator/Cargo.toml", "工具目录错误")
    expected = set()
    for p in packages.values():
        if p is not tool:
            rel = Path(p["manifest_path"]).relative_to(root)
            require(len(rel.parts) == 3 and rel.parts[0] in ("examples", "crates"),
                    f"未登记成员 {rel}")
            expected.add(p["id"])
            require(all(d["name"] != NAME for d in p["dependencies"]), f"{p['name']} 反向依赖工具")
    require(set(meta["workspace_default_members"]) == expected, "默认成员发生变化")
    local = {}
    for name, folder in (("character_player","examples"), ("trellia-animation","crates")):
        found = [p for p in packages.values() if p["name"] == name]
        local[name] = root/folder/name
        require(len(found)==1 and Path(found[0]["manifest_path"])==local[name]/"Cargo.toml",
                f"{name} 路径或身份不符")
        if name == "character_player":
            player = found[0]
            f = player["features"]
            require(f.get("default")==["window"] and f.get("draw")==["dep:trellia-gfx"]
                    and set(f.get("window",[]))=={"draw","dep:trellia"}, "播放器功能越界")
            require({d["name"] for d in player["dependencies"]} ==
                    {"trellia","trellia-gfx","trellia-animation","trellia-assets","ron","serde"}
                    and all(d["kind"] is None and d["optional"]==(d["name"] in {"trellia","trellia-gfx"})
                            for d in player["dependencies"]), "播放器直接依赖越界")
    features = tool["features"]
    require(features.get("default") == ["desktop"] and
            set(features.get("desktop", [])) == {"dep:"+n for n in UI} | {"character_player/draw"}, "桌面功能错误")
    deps = tool["dependencies"]
    require({d["name"] for d in deps} == UI | local.keys() and len(deps)==len(UI)+2 and
            all(d["kind"] is None and d["optional"] == (d["name"] in UI) for d in deps),
            "工具直接依赖越界")
    for d in deps:
        if d["name"] in local:
            require(Path(d["path"])==local[d["name"]] and not d["features"] and
                    (d["name"]!="character_player" or not d["uses_default_features"]),
                    "错误的工具库来源或默认功能")
    targets = tool["targets"]
    require(any("lib" in t["kind"] and t["test"] for t in targets), "缺少工具库测试")
    bins = [t for t in targets if "bin" in t["kind"]]
    require(len(bins) == 1 and bins[0]["name"] == NAME and bins[0]["test"] and
            bins[0].get("required-features") == ["desktop"], "桌面程序未隔离")
    return tool["id"]


def headless(names):
    required = {NAME, "character_player", "trellia-animation", "trellia-assets", "serde", "ron", "glam"}
    require(required <= names and not names & {"trellia-gfx", "trellia"} and
            all(not n.startswith(("egui","eframe","winit","rodio","cpal","trellia-egui",
                                  "trellia-audio","glutin")) for n in names),
            f"无窗口库依赖树异常 {sorted(names)}")


def isolated(tree, mode):
    names = set(tree)
    player = tree.get("character_player")
    require(player == ({"draw"} if mode in ("draw","desktop") else set()), "播放器功能泄漏")
    if mode == "desktop":
        require(UI | {NAME,"trellia-gfx"} <= names and "trellia" not in names
                and tree[NAME]=={"desktop","default"}, "桌面功能错误")
    else:
        require((mode=="headless")== (NAME in names) and not tree.get(NAME), "工具功能错误")
        require(("trellia-gfx" in names)==(mode=="draw"), "绘制依赖错误")
        headless((names-{"trellia-gfx"})|{NAME})


def trees(report, root):
    checked = {}
    for mode in ("headless","desktop","reader","draw"):
        package = NAME if mode in ("desktop","headless") else "character_player"
        args = ["--frozen","-p",package,"-e","normal","--prefix","none","--format","{p}|{f}"]
        if mode != "desktop":
            args.append("--no-default-features")
        if mode == "draw":
            args += ["--features","draw"]
        out, _ = report.run(root, "cargo","tree",*args)
        tree = {}
        for line in out.splitlines():
            desc, features = line.rsplit("|",1)
            name = desc.split()[0]
            tree.setdefault(name,set()).update(filter(None,features.removesuffix(" (*)").split(",")))
        isolated(tree,mode)
        checked[mode] = tree
    require(set(checked["headless"]) == set(checked["reader"]) | {NAME},
            "工具无窗口依赖超出读取器")
    require(set(checked["draw"]) == set(checked["reader"]) | {"trellia-gfx"},
            "绘制功能引入额外依赖")


def executable(rows, package_id):
    found = [r for r in rows if r["package_id"] == package_id and
             "bin" in r["target"]["kind"] and r["target"]["name"] == NAME]
    require(len(found) == 1 and found[0]["executable"] and "desktop" in found[0]["features"],
            "未构建 Animator 桌面程序")
    path = Path(found[0]["executable"])
    require(path.name == NAME + (".exe" if os.name == "nt" else "") and path.is_file()
            and path.stat().st_size and os.access(path, os.X_OK), "Animator 产物缺失或不可执行")
    return path


def player_inventory(root, player, rows, features):
    """只计该播放器自身的测试产物。设备功能不能经 Cargo 特性合并混入。"""
    own = [row for row in rows if row["package_id"] == player["id"]]
    require(own and all(set(r["features"]) == set(features) for r in own),
            "独立播放器测试产物功能不符")
    bins, docs = inventory(root, {player["id"]: player}, own)
    require(bins and all(p.stat().st_size and os.access(p, os.X_OK) for p in bins),
            "播放器测试产物不可执行")
    return bins, docs


def player_results(root, bins, docs, listing, run, item):
    expected = identities(root, listed(listing[0]), order(root, listing[1], bins, docs), docs)
    groups, _ = executed(run[0], item)
    actual = identities(root, groups, order(root, run[1], bins, docs), docs)
    require(actual == expected, "播放器枚举和实际执行身份不一致")
    return flatten(actual)


def same_player_tests(reader, draw):
    require(reader == draw and len(reader) >= 22 and all(n == 1 for n in reader.values())
            and "character_player/test/replay/wave_table_from_the_published_directory" in reader,
            "播放器独立配置缺少共同用例或绘制对照")


def check_fox(text):
    lines = text.splitlines()
    images = [line.partition(" ")[2].partition(" ")[0] for line in lines if line.startswith("图片 ")]
    require(images == list("123456") and lines[-1] == "检查通过", "狐狸图片清单或检查结论异常")
    budgets = [line for line in lines if line.startswith("预算：")]
    require(len(budgets) == 1 and re.fullmatch(
        r"预算：[^，]+，图片 6/256 张，[^，]+，解码 RGBA8 843776/134217728 字节，单边上限 4096",
        budgets[0]), "狐狸图片数或解码预算异常")


def replay_fox(text):
    lines = text.splitlines()
    require(len(lines) == 9 and lines[:2] == [
        "# 角色 1 小狐狸 实例 1 终点 7920", "t=0 操作 1@0 Trigger(100) → Accepted"]
        and lines[3] == "t=1800 提示 回应 代次=1 动作=20 轮次=0 时刻=1800 标记 1 铃声"
        and lines[5] == "t=7200 提示 回应 代次=1 动作=20 轮次=0 时刻=7200 完成"
        and lines[-1] == "# 结束 t=7920 帧 66 标记 1 完成 1", "狐狸操作、通知时序或帧数不符")
    for index, state, eyes, hand in [
        (2, "t=0 待机 10:0/0 阶段=播放 回应 20:0 代次=1 权重=1.000000", 5, 4),
        (4, "t=1800 待机 10:1800/0 阶段=播放 回应 20:1800 代次=1 权重=1.000000", 6, 3),
        (6, "t=7200 待机 10:2400/1 阶段=淡回 回应 20:7200 代次=1 权重=1.000000", 5, 4),
        (7, "t=7920 待机 10:3120/1 阶段=仅待机", 5, 4),
    ]:
        fields = lines[index].split(" | ")
        require(len(fields) == 5 and fields[0] == state
                and all(fields[i].startswith(f"关节{i} ") for i in range(1, 4))
                and fields[-1] == f"部件 1:1 4:{eyes} 2:2 3:{hand}", f"狐狸回放采样不符 {state}")


def player_checks(report, player):
    root = report.root
    args = ["--frozen", "-p", "character_player", "--no-default-features"]
    results = {}
    for mode, features in (("reader", []), ("draw", ["draw"])):
        with report.task("player-"+mode) as item:
            cmd = ["cargo", "test", *args]
            if features:
                cmd.extend(["--features", "draw"])
            text, _ = report.run(root, *cmd, "--no-run", "--message-format=json-render-diagnostics")
            bins, docs = player_inventory(root, player, artifacts(text), features)
            listing = report.run(root, *cmd, "--", "--list")
            run = report.run(root, *cmd)
            results[mode] = player_results(root, bins, docs, listing, run, item)
            item.update(identities=sorted(results[mode]), features=features)
    with report.task("player-fox") as item:
        same_player_tests(results["reader"], results["draw"])
        cmd = ["cargo", "run", *args, "--"]
        fox = "assets/demo/fox"
        text, _ = report.run(root, *cmd, "check", fox)
        check_fox(text)
        text, _ = report.run(root, *cmd, "replay", fox, "--until", "7920", "--step", "120",
                             "--op", "0:click", "--sample", "0,1800,7200,7920")
        replay_fox(text)
        item.update(images=6, rgba_bytes=843776, frames=66, marker=1800, complete=7200, idle=3120)


def check(report):
    root = report.root
    with report.task("animator-members"):
        text, _ = report.run(root, "cargo", "metadata", "--frozen", "--format-version=1", "--no-deps")
        meta = json.loads(text)
        package_id = boundaries(meta)
        player = next(p for p in meta["packages"] if p["name"] == "character_player")
    with report.task("animator-headless") as item:
        args = ["--frozen", "-p", NAME, "--no-default-features"]
        out, _ = report.run(root, "cargo", "tree", *args, "-e", "normal",
                            "--prefix", "none", "--format", "{p}")
        names = {line.split()[0] for line in out.splitlines() if line.strip()}
        headless(names)
        trees(report,root)
        item["normal"] = sorted(names)
        out, _ = report.run(root, "cargo", "test", *args, "--lib")
        executed(out, item)
        require(item["passed"], "无窗口库没有执行用例")
    player_checks(report, player)
    with report.task("animator-desktop") as item:
        text, _ = report.run(root, "cargo", "build", "--frozen", "--release", "-p", NAME,
                             "--bin", NAME, "--message-format=json-render-diagnostics")
        path = executable(artifacts(text), package_id)
        item["bytes"] = path.stat().st_size
