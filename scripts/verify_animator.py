"""ADR-037：单独核对工具清单、无窗口库及桌面产物。"""
import json
import os
from pathlib import Path

from verify import require
from verify_cases import artifacts, executed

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


def check(report):
    root = report.root
    with report.task("animator-members"):
        text, _ = report.run(root, "cargo", "metadata", "--frozen", "--format-version=1", "--no-deps")
        package_id = boundaries(json.loads(text))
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
    with report.task("animator-desktop") as item:
        text, _ = report.run(root, "cargo", "build", "--frozen", "--release", "-p", NAME,
                             "--bin", NAME, "--message-format=json-render-diagnostics")
        path = executable(artifacts(text), package_id)
        item["bytes"] = path.stat().st_size
