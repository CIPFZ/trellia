"""当前工作区的兼容性、旧调用示例和离线工具检查。"""
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import sys

from verify import Blocked, PY, require
from verify_cases import artifacts, executed, target_key


def examples(meta):
    return {target_key(p, t) for p in meta.values() for t in p["targets"] if "example" in t["kind"]}


def preserve(before, after):
    missing = sorted(set(before)-set(after))
    require(not missing, f"缺少原目标：{missing}")


def check_examples(report, old, new):
    required = examples(new)
    preserve(examples(old), required)
    out, _ = report.run(report.root, "cargo", "build", "--frozen", "--release", "--workspace",
                        "--examples", "--message-format=json-render-diagnostics")
    found = {}
    for row in artifacts(out):
        if "example" not in row["target"]["kind"]:
            continue
        key = target_key(new[row["package_id"]], row["target"])
        binary = row["executable"]
        files = [binary] if binary else row["filenames"]
        require(files and key not in found, key)
        for file in map(Path, files):
            require(file.is_file() and file.stat().st_size, f"空产物 {key}")
            if binary:
                require(file.suffix.lower() == (".exe" if os.name == "nt" else "")
                        and os.access(file, os.X_OK), f"不可执行 {key}")
        found[key] = [Path(f).name for f in files]
    require(found and required == found.keys(), f"示例产物不符：{required ^ found.keys()}")
    return found


# ADR-041 独立章节库。构建前先查所有直接声明，包含不在本平台激活的边。
STORY = "trellia-story"
STORY_TREE = ("cargo", "tree", "--frozen", "-p", STORY, "--target", "all",
              "-e", "normal,build,dev", "--prefix", "none", "--format", "{p}")


def story_dependencies(meta):
    root = Path(meta["workspace_root"])
    found = [p for p in meta["packages"] if p["name"] == STORY]
    require(len(found) == 1, f"缺少或重复的 {STORY}")
    story = found[0]
    require(Path(story["manifest_path"]) == root/"crates"/STORY/"Cargo.toml"
            and story["id"] in meta["workspace_default_members"], "章节库位置或默认成员身份异常")
    for p in meta["packages"]:
        for dep in p["dependencies"]:
            require(dep["name"] != STORY, f"{p['name']} 反向依赖 {STORY}")
    expected = {"serde": ["derive"], "ron": []}
    deps = story["dependencies"]
    require(len(deps) == len(expected) and {d["name"] for d in deps} == expected.keys(),
            f"{STORY} 直接依赖只允许 serde 和 ron")
    for d in deps:
        require(d["kind"] is None and d["target"] is None and not d["optional"]
                and d["rename"] is None and not d.get("path")
                and d["source"] == "registry+https://github.com/rust-lang/crates.io-index"
                and d["uses_default_features"] and d["features"] == expected[d["name"]],
                f"{STORY} 的 {d['name']} 来源、别名、功能或依赖类型异常")


def story_tree(output):
    # 当前锁定的 serde derive 和 ron 闭包。拒绝同名本地补丁或第二个版本。
    expected = {STORY, "serde", "serde_core", "serde_derive", "proc-macro2", "quote",
                "syn", "unicode-ident", "ron", "bitflags", "once_cell", "typeid"}
    versions = {}
    for i, line in enumerate(output.splitlines()):
        name, _, detail = line.partition(" ")
        if i == 0:
            require(name == STORY, "章节库依赖树根错误")
        else:
            detail = detail.removesuffix(" (*)").removesuffix(" (proc-macro)")
            require(name != STORY and re.fullmatch(r"v\d+\.\d+\.\d+", detail),
                    f"章节库依赖来源异常 {line}")
        require(versions.setdefault(name, detail) == detail, f"章节库依赖多版本 {name}")
    require(versions.keys() == expected, f"章节库依赖树差异 {sorted(versions.keys() ^ expected)}")
    return sorted(versions)


def story(report):
    with report.task("trellia-story-default") as item:
        metadata, _ = report.run(report.root, "cargo", "metadata", "--frozen", "--no-deps",
                                 "--format-version", "1")
        story_dependencies(json.loads(metadata))
        tree, _ = report.run(report.root, *STORY_TREE)
        item["dependencies"] = story_tree(tree)
        report.run(report.root, "cargo", "build", "--release", "--frozen", "-p", STORY, "--lib")


def features(report):
    root = report.root
    for package, mode in [("trellia-core", "default"), ("trellia-animation", "default"),
                          *(("trellia", f) for f in ("default", "none", "egui", "devtools"))]:
        with report.task(f"{package}-{mode}") as item:
            args = ["--frozen", "-p", package]
            if mode != "default":
                args += ["--no-default-features"]
            if mode in ("egui", "devtools"):
                args += ["--features", mode]
            report.run(root, "cargo", "build", "--release", *args)
            out, _ = report.run(root, "cargo", "tree", *args, "-e", "normal",
                                "--prefix", "none", "--format", "{p}")
            names = {line.split()[0] for line in out.splitlines() if line.strip()}
            item["normal"] = sorted(names)
            require(package in names, "缺少依赖树")
            if package == "trellia-animation":
                require(names == {package, "glam"}, "动画库依赖越界")
            elif package == "trellia-core":
                require(not any(n.startswith("trellia") for n in names-{package})
                        and not names.intersection({"egui", "eframe", "rodio", "image"}), "core 依赖越界")
            else:
                for dep in ("trellia-egui", "eframe", "rodio"):
                    require((dep in names) == (mode in ("default", "egui")), f"窗口依赖异常 {dep}")
                require(("trellia-devtools" in names) == (mode in ("default", "devtools")),
                        "调试工具功能异常")


def documents(root, meta):
    crates = {p["name"]: Path(p["manifest_path"]).parent for p in meta.values()
              if any("lib" in t["kind"] for t in p["targets"])
              and not Path(p["manifest_path"]).is_relative_to(root/"examples")}
    files = {folder/"README.md": name for name, folder in crates.items()}
    for path in (root/"docs/crates").glob("*.md"):
        require(path.stem in crates, f"文档没有对应 crate：{path.name}")
        files[path] = path.stem
    preserve((root/"crates").glob("*/README.md"), files)
    result = {}
    for path, name in files.items():
        require(path.is_file(), f"缺少 {path}")
        text = path.read_text(encoding="utf8")
        blocks = re.findall(r"^```rust([^\n]*)\n(.*?)^```[ \t]*$", text, re.M | re.S)
        bodies = [code.strip() for _, code in blocks]
        require(len(text.splitlines()) <= 50 and bodies and all(bodies)
                and len(set(bodies)) == len(bodies) == len(re.findall(r"^```rust", text, re.M))
                and not any("ignore" in flags for flags, _ in blocks), f"模块示例缺失、重复或无效 {path}")
        result[path.relative_to(root).as_posix()] = (name, len(blocks))
    return result


def externs(report, package):
    out, _ = report.run(report.root, "cargo", "build", "--frozen", "--lib", "-p", package["name"],
                        "--message-format=json-render-diagnostics")
    allowed = {d["name"].replace("-", "_"): (d["rename"] or d["name"]).replace("-", "_")
               for d in package["dependencies"] if d["kind"] is None}
    own = next(t["name"] for t in package["targets"] if "lib" in t["kind"])
    allowed[own] = own
    args, paths, linked = [], set(), set()
    for row in artifacts(out):
        name = row["target"]["name"]
        for file in map(Path, row["filenames"]):
            if file.suffix in (".rlib", ".dylib", ".so", ".dll"):
                paths.add(file.parent)
                if name in allowed:
                    args += ["--extern", f"{allowed[name]}={file}"]
                    linked.add(name)
    require(own in linked, f"未构建 {own}")
    for path in sorted(paths):
        args.extend(["-L", f"dependency={path}"])
    return args


def compile_doc(report, root, path, count, args):
    out, _ = report.run(root, "rustdoc", "--test", "--edition=2024", path, *args)
    require(executed(out)[1]["passed"] == count, f"用例未全部执行：{path}")


def snippets(report, src, old, new):
    root = report.root
    before, after = documents(src, old), documents(root, new)
    preserve(before, after)
    packages = {p["name"]: p for p in new.values()}
    flags = {}
    previous = []
    for name, (owner, count) in sorted(after.items()):
        if owner not in flags:
            flags[owner] = externs(report, packages[owner])
        compile_doc(report, root, root/name, count, flags[owner])
        if name in before:
            require(before[name][0] == owner and count >= before[name][1], f"示例减少或迁移 {name}")
            if (root/name).read_bytes() != (src/name).read_bytes():
                compile_doc(report, root, src/name, before[name][1], flags[owner])
                previous.append(name)
    require(after, "没有找到模块文档")
    return dict(documents=after, old_calls=previous)


def portable(report):
    root = report.root
    with report.task("scripts") as item:
        for folder in ("scripts", "docs/baselines"):
            for path in (root/folder).rglob("*.py"):
                compile(path.read_bytes(), str(path), "exec")
            for path in (root/folder).rglob("*.sh"):
                shell = "bash" if "bash" in path.read_text(encoding="utf8").splitlines()[0] else "zsh"
                report.run(root, shell, "-n", path)
        for test in ("scripts/a2/test_summary.py", "scripts/test_texture_budget.py"):
            _, err = report.run(root, *PY, "-m", "unittest", "discover", "-s",
                                str(Path(test).parent), "-p", Path(test).name)
            require(re.search(r"Ran [1-9]\d* tests?", err) and err.strip().endswith("OK"), test)
        _, err = report.run(root, "zsh", "scripts/e5/verify.sh")
        require(len(re.findall(r"Ran [1-9]\d* tests?", err)) == 2
                and len(re.findall("^OK$", err, re.M)) == 2, "E5 报告与重试未完整执行")
        out, _ = report.run(root, *PY, "scripts/check_texture_budget.py", "--max-side", "2048", "assets")
        require(re.search(r"[1-9]\d* 张图中 0 张超限", out), "纹理预算缺少有效输出")
        item["textures"] = out.splitlines()[-1]


def probe(report, name, runner, resource):
    if not runner.is_file() or not runner.stat().st_size:
        raise Blocked(f"{name} 缺少专项脚本")
    env = dict(VERIFY_RUN=report.out.name, VERIFY_RESOURCE="",
               VERIFY_BASE=report.data.get("base") or "")
    if resource:
        if not resource.is_file() or not resource.stat().st_size:
            raise Blocked(f"{name} 指定资源不可用")
        env["VERIFY_RESOURCE"] = str(resource.resolve())
    out, _ = report.run(report.root, *PY, runner.resolve(), extra=env)
    data = json.loads(out)
    require(data.get("run") == report.out.name, f"{name} 不是本轮结果")
    if data.get("status") == "BLOCKED":
        raise Blocked(data.get("reason") or name)
    require(data.get("status") == "PASS" and isinstance(data.get("evidence"), dict)
            and data["evidence"], f"{name} 缺少实测证据")
    if resource:
        require(data.get("sha256") == hashlib.sha256(resource.read_bytes()).hexdigest(),
                f"{name} 没有确认指定的资源")
    return data["evidence"]


def binaries(root, names):
    for name in names:
        path = root/"target"/name
        require(path.is_file() and path.stat().st_size and os.access(path, os.X_OK),
                f"缺少探针产物 {name}")


def mac_probes(report):
    root = report.root
    with report.task("a2") as item:
        out, _ = report.run(root, *PY, "-c",
                            "import sys; sys.path.insert(0,'scripts/a2'); import run; run.build()",
                            extra={"TRELLIA_ASSETS": str(root/"assets")})
        executed(out, item)
        require("test tests::workloads_match_examples ... ok" in out, "A2 驱动自测缺失")
        binaries(root, ["a2-driver", "a2-test"])
    for tag, script, n in (("e1", "run", 10), ("e2", "build", 2)):
        with report.task(tag) as item:
            out, _ = report.run(root, *PY, f"docs/baselines/{tag}-wake/{script}.py", "test")
            groups, _ = executed(out, filtered=True)
            require(len(groups) == 2 and len(groups[0]) == n and Counter(groups[0]) == Counter(groups[1]),
                    f"{tag} 双构建不完整")
            item["per_profile"] = n
            binaries(root, [f"{tag}/test-{p}" for p in ("debug", "release")])
    with report.task("e3"):
        report.run(root, *PY, "docs/baselines/e3-memory/build.py")
        binaries(root, ["e3/plain", "e3/alloc"])
        for driver in ("plain", "alloc"):
            out, err = report.run(root, root/"target/e3"/driver, "micro")
            require("calibrate,0" in err and "#sizes,DrawCmd=" in err and "audio_extend_64,100" in err,
                    "E3 样本不完整")
            if driver == "alloc":
                require(out.strip(), "E3 未捕获分配")
    with report.task("g1") as item:
        report.run(root, *PY, "scripts/g1/build.py")
        binaries(root, ["g1/plain", "g1/alloc"])
        for driver, flags in (("plain", []), ("alloc", ["measure"])):
            out, err = report.run(root, root/"target/g1"/driver, *flags)
            rows = [line.split(",") for line in err.splitlines() if "," in line]
            expected = {(m, c, str(n)) for m in ("sprite", "affine", "mixed")
                        for c in ("same", "switch", "break", "group") for n in (1, 65, 1000)}
            require(len(rows) == len(expected) and {tuple(r[:3]) for r in rows} == expected
                    and all(len(r) == 16 and all(v.isdigit() for v in r[2:]) for r in rows),
                    "G1 样本不完整")
            if driver == "alloc":
                require(all(out.splitlines().count("M"+key) == 3*len(rows)
                            for key in ("131071", "131069", "131063", "131059")), "G1 分配边界缺失")
            item[driver] = len(rows)


def full(report, probes, resources):
    if sys.platform == "darwin":
        mac_probes(report)
    else:
        report.tasks.append(dict(name="mac-probes", status="BLOCKED", required=False,
                                 reason="A2、E1～E3 和 G1 完整驱动需要 macOS"))
    for name in sorted({"animation", "text", "story", "memory", "audio", "window"} | probes.keys()):
        if name not in probes:
            report.tasks.append(dict(name=name, status="NOT_REQUESTED", reason="未指定专项脚本或设备"))
            continue
        with report.task("probe-"+name) as item:
            item["evidence"] = probe(report, name, probes[name], resources.get(name))
