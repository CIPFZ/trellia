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
    features = tool["features"]
    require(features.get("default") == ["desktop"] and
            set(features.get("desktop", [])) == {"dep:"+n for n in UI}, "桌面功能错误")
    deps = tool["dependencies"]
    require({d["name"] for d in deps} == UI and
            all(d["kind"] is None and d["optional"] for d in deps), "工具直接依赖越界")
    targets = tool["targets"]
    require(any("lib" in t["kind"] and t["test"] for t in targets), "缺少工具库测试")
    bins = [t for t in targets if "bin" in t["kind"]]
    require(len(bins) == 1 and bins[0]["name"] == NAME and bins[0]["test"] and
            bins[0].get("required-features") == ["desktop"], "桌面程序未隔离")
    return tool["id"]


def headless(names):
    require(names == {NAME}, f"无窗口库应仅依赖标准库，实际依赖树 {sorted(names)}")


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
        item["normal"] = sorted(names)
        out, _ = report.run(root, "cargo", "test", *args, "--lib")
        executed(out, item)
        require(item["passed"], "无窗口库没有执行用例")
    with report.task("animator-desktop") as item:
        text, _ = report.run(root, "cargo", "build", "--frozen", "--release", "-p", NAME,
                             "--bin", NAME, "--message-format=json-render-diagnostics")
        path = executable(artifacts(text), package_id)
        item["bytes"] = path.stat().st_size
