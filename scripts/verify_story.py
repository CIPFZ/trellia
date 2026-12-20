"""ADR-042、ADR-048、UC-83 H4、UC-86 L9。三平台分别检查门面、原消费者及启用功能的测试身份。"""
import hashlib
import json
import os
import re
from pathlib import Path

from verify import require
from verify_cases import artifacts, executed, flatten, identities, inventory, listed, order

STORY = "trellia-story"
STORAGE = "trellia-storage"
FACADE = "trellia"
EXAMPLE = "hello_window"
LIB = "hello_window/lib/hello_window"
DIALOGUE = "hello_window/example/dialogue"
LEGACY = {
    LIB + "/dialogue::story::tests::l2_branch_table",
    LIB + "/dialogue::tests::replay_complete_turn_choose_history_and_pass_through",
    LIB + "/dialogue::tests::replay_page_turns_in_a_small_box",
    LIB + "/dialogue::tests::perf_report_when_requested",
    DIALOGUE + "/dialogue_capture::tests::missing_framebuffer_fails_instead_of_waiting",
    DIALOGUE + "/dialogue_capture::tests::watchdog_expires_only_while_the_script_is_alive",
}
REQUIRED = {
    LIB + "/dialogue::widget::story_ui::tests::h2_restore_retained_text_and_reject_stale_press",
    LIB + "/dialogue::story_host::tests::round_trip_via_ui",
    LIB + "/dialogue::story_host::tests::local::p1_shared_pointer_saves_then_restarts_and_restores_by_preview",
    LIB + "/dialogue::story_host::store::tests::p3_reject_same_bytes_replacement_of_every_reviewed_object",
    DIALOGUE + "/tests::uc86_profile_entry",
    LIB + "/dialogue::story_host::profile::tests::uc86_confirm_and_resume",
}


REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
WINDOWS = "x86_64-pc-windows-msvc"
PROFILE = {"rand", "getrandom", "rand_core", "winapi-util", "windows-link", "windows-sys"}


# metadata 已展开继承。兼容 Python 3.9，仅接受规范的单行声明，避免把注释、
# 其他表或多行字符串当成真正的 workspace 继承。TOML 语义仍由 Cargo 校验。
def declarations(text, section):
    require('"""' not in text and "'''" not in text, "依赖清单不接受多行字符串")
    lines = [line.strip() for line in text.splitlines()]
    require(lines.count(section) == 1, f"缺少声明表 {section}")
    rows = set()
    for line in lines[lines.index(section)+1:]:
        if line.startswith("["):
            break
        rows.add(line)
    return rows


def profile_files(root, example, lock):
    require({'rand = { version = "0.10.3", default-features = false, features = ["std"] }',
             'winapi-util = "0.1.11"'} <= declarations(root, "[workspace.dependencies]"),
            "资料依赖工作区声明异常")
    require('rand = { workspace = true, optional = true, features = ["sys_rng"] }'
            in declarations(example, "[dependencies]") and
            'winapi-util = { workspace = true, optional = true }'
            in declarations(example, "[target.'cfg(windows)'.dependencies]"), "示例未按 ADR-048 继承依赖")

    # ADR-048 基线的 365 个外部包。只汇总 Cargo 生成的身份和校验值，不固化边的顺序。
    ids = re.findall(r'^name = ".+"\nversion = ".+"\nsource = ".+"\nchecksum = ".+"$', lock, re.M)
    digest = hashlib.sha256("\n".join(sorted(ids)).encode()).hexdigest()
    require(len(ids) == lock.count("\nsource = ") and
            digest == "102f4a85bc8202006f9b182440d088495e666147404ba61ee44e1b70fa5ea998",
            f"锁定包版本、来源或校验值变化 {digest}")


def profile_edges(packages, local):
    example = local[EXAMPLE]
    require(example["features"] == {"story": ["trellia/story", "dep:rand", "dep:winapi-util", "dep:trellia-storage"]},
            "示例 story 转发或默认值异常")
    require(sorted(d["name"] for d in example["dependencies"]) ==
            ["rand", FACADE, STORAGE, "unicode-segmentation", "winapi-util"], "示例直接依赖异常")
    expected = {
        (STORAGE, "winapi-util"): ("^0.1.11", "cfg(windows)", False, True, []),
        (EXAMPLE, "rand"): ("^0.10.3", None, True, False, ["std", "sys_rng"]),
        (EXAMPLE, "winapi-util"): ("^0.1.11", "cfg(windows)", True, True, []),
        ("trellia-core", "rand"): ("^0.10.3", None, False, False, ["std"]),
    }
    for pkg in packages:
        for dep in pkg["dependencies"]:
            name = dep["name"]
            if name not in PROFILE:
                continue
            key = pkg["name"], name
            require(key in expected and pkg is local[key[0]], f"未授权或重复的资料依赖 {key}")
            require(dep["kind"] is None and dep["rename"] is None and not dep.get("path")
                    and dep["source"] == REGISTRY and dep.get("registry") is None
                    and (dep.get("req"), dep["target"], dep["optional"], dep["uses_default_features"],
                         dep["features"]) == expected.pop(key), f"资料依赖来源、目标或功能异常 {key}")
            require(all(not flag.startswith((name+"/", name+"?/"))
                        for flags in pkg["features"].values() for flag in flags), f"越权转发 {name}")
    require(not expected, f"缺少资料依赖 {sorted(expected)}")


def facade(root, packages):
    """metadata --no-deps 保留别名、开发依赖和当前平台未激活的声明。"""
    local = {}
    for name, folder in ((STORY, "crates"), (FACADE, "crates"), ("trellia-core", "crates"),
                         (EXAMPLE, "examples"), (STORAGE, "crates")):
        found = [p for p in packages if p["name"] == name]
        require(len(found) == 1, f"缺失或重复的包 {name}")
        pkg = local[name] = found[0]
        manifest = Path(pkg["manifest_path"])
        require(manifest == root/folder/name/"Cargo.toml" and manifest.resolve() == manifest
                and pkg.get("source") is None, f"{name} 来源异常")

    require(local[FACADE]["features"] == {
        "default": ["egui", "devtools"], "devtools": ["dep:trellia-devtools"],
        "egui": ["dep:trellia-egui", "dep:anyhow"], "story": ["dep:trellia-story"]},
        "门面功能或默认值异常")
    # UC-88 独立默认成员，唯一直接边由下方 profile_edges 连同全工作区例外一起核实。
    storage = local[STORAGE]
    require(not storage["features"] and len(storage["dependencies"]) == 1,
            "存储库不允许额外功能或依赖")
    manifest = Path(storage["manifest_path"]).read_text(encoding="utf8")
    require("winapi-util.workspace = true" in declarations(manifest, '[target."cfg(windows)".dependencies]'),
            "存储库未继承工作区 Windows 依赖")
    profile_edges(packages, local)
    profile_files((root/"Cargo.toml").read_text(encoding="utf8"),
                  (root/"examples"/EXAMPLE/"Cargo.toml").read_text(encoding="utf8"),
                  (root/"Cargo.lock").read_text(encoding="utf8"))

    edges = []
    for pkg in packages:
        for dep in pkg["dependencies"]:
            name = dep["name"]
            if name == STORAGE or (dep.get("path") and Path(dep["path"]).resolve() == root/"crates"/STORAGE):
                require(name == STORAGE and pkg is local[EXAMPLE], f"{pkg['name']} 反向依赖 {STORAGE}")
                edges.append((dep, STORAGE))
            if name == STORY or (dep.get("path") and Path(dep["path"]).resolve() == root/"crates"/STORY):
                require(name == STORY and pkg is local[FACADE], f"{pkg['name']} 反向依赖 {STORY}")
                edges.append((dep, STORY))
            if name in (FACADE, EXAMPLE):
                if pkg is local[EXAMPLE] and name == FACADE:
                    edges.append((dep, FACADE))
                alias = dep["rename"] or name
                switches = {alias+"/story", alias+"?/story"}
                require("story" not in dep["features"] and
                        (pkg is local[EXAMPLE] or
                         all(not switches.intersection(flags) for flags in pkg["features"].values())),
                        f"{pkg['name']} 越权开启 {name}/story")
    require(sorted(n for _, n in edges) == [FACADE, STORAGE, STORY], "story 可选边或转发边缺少或重复")
    for d, name in edges:
        optional = name in (STORY, STORAGE)
        require(d["optional"] == optional and d["uses_default_features"] == optional
                and d["features"] == ([] if optional else ["egui"])
                and d["kind"] is None and d["target"] is None and d["rename"] is None
                and d["source"] is None and d.get("registry") is None and d.get("path")
                and Path(d["path"]) == root/"crates"/name, f"{name} 路径、功能或依赖类型异常")


def invisible(code, stderr):
    errors = [row for row in map(json.loads, stderr.splitlines()) if row.get("code")]
    require(code == 1 and len(errors) == 1 and errors[0]["code"]["code"] == "E0432"
            and errors[0]["level"] == "error" and "trellia::story" in errors[0]["message"],
            "关闭 story 后应仅因 trellia::story 不可见而编译失败")


def consumer(report, rows, example, enabled):
    # Cargo 可能把每个包的产物放到不同目录。用 rustc 响应文件避免超出 Windows 命令行长度。
    libs = {"trellia", "hello_window"} if example else {"trellia"}
    paths, externs = set(), {}
    for row in rows:
        name = row["target"]["name"]
        for path in map(Path, row["filenames"]):
            if path.suffix in (".rlib", ".dylib", ".so", ".dll"):
                paths.add(path.parent)
                if name in libs and path.suffix == ".rlib":
                    require(name not in externs and path.is_file(), f"缺失或重复的产物 {name}")
                    externs[name] = path
    require(externs.keys() == libs, "旧调用缺少输入库")
    flags = ["-Ldependency=" + str(p) for p in sorted(paths)]
    flags += [f"--extern={k}={p}" for k, p in externs.items()]
    rsp = report.out / (report.current["name"] + ".args")
    rsp.write_text("\n".join(flags)+"\n", encoding="utf8")
    cmd = ["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata", "-Dwarnings",
           "--error-format=json", "--out-dir", report.out, "@"+str(rsp), "scripts/verify_story.rs"]
    if example:
        cmd.extend(["--cfg", "probe_dialogue"])
    report.run(report.root, *cmd)
    _, err = report.run(report.root, *cmd, "--cfg", "probe_story", allow_failure=not enabled)
    if not enabled:
        invisible(report.current["commands"][-1]["code"], err)


# ADR-048 批准前关闭 story 的正常依赖图。按包和版本合并 Cargo 重复行，排除路径差异。
BASELINES = {
    "aarch64-apple-darwin": "11beaa9e0472dfbde7fdb7e59b77af320f25fc7ed07dd9332724ddc2fde66850",
    "x86_64-apple-darwin": "1e637401f41f529db9f8b32ace7aea40145b4f899bf6dacc9bb9f630c739a54f",
    "x86_64-unknown-linux-gnu": "6c337480465e26ac4143ae479a7a7722405ff71423dda23cb9609dac0104bdfb",
    WINDOWS: "8142ef6f7c44bc0d2e0af460ffac8ea2d629562cc391cb3dfc4e633cd168edf1",
}


def normal_graph(tree):
    graph = {}
    for line in tree.splitlines():
        row = re.fullmatch(r"([\w-]+ v\d+\.\d+\.\d+[\w+.-]*)(?: \(.*\))?(?: ([^ ]*))?",
                           line.removesuffix(" (*)"))
        require(row, f"无法解析正常依赖 {line}")
        key, features = row.groups()
        graph.setdefault(key, set()).update(features.split(",") if features else [])
    require(graph, "正常依赖图为空")
    return graph


def story_delta(before, after, example, windows):
    expected = dict(before)
    expected["trellia v0.1.0"] = before["trellia v0.1.0"] | {"story"}
    expected["trellia-story v0.1.0"] = set()
    require(before.get("rand v0.10.3") == {"alloc", "std"}
            and "winapi-util v0.1.11" not in before and "getrandom v0.4.3" not in before,
            "story 关闭时已引入资料依赖")
    if example:
        expected["hello_window v0.1.0"] = {"story"}
        expected["trellia-storage v0.1.0"] = set()
        expected["rand v0.10.3"] = {"alloc", "std", "sys_rng"}
        expected["getrandom v0.4.3"] = {"std", "sys_rng"}
        if windows:
            expected["winapi-util v0.1.11"] = set()
            expected["windows-sys v0.61.2"] = before["windows-sys v0.61.2"] | {
                "Win32_Storage", "Win32_Storage_FileSystem", "Win32_System_SystemInformation"}
    diff = [key for key in expected.keys() | after.keys() if expected.get(key) != after.get(key)]
    require(not diff, f"story 正常依赖或功能变化 {sorted(diff)}")


def profile_artifacts(rows, graph):
    # 与宿主实际链接的库交叉核对，防止仅凭包名放行同名补丁或错误版本。
    expected = {REGISTRY + "#" + key.replace(" v", "@"): flags for key, flags in graph.items()
                if key.split()[0] in PROFILE}
    actual = {}
    for row in rows:
        target = row["target"]
        if "lib" in target["kind"] and target["name"] in {n.replace("-", "_") for n in PROFILE}:
            actual.setdefault(row["package_id"], set()).update(row["features"])
    require(actual == expected, f"资料依赖构建来源或功能异常 {actual}")


def resolved_profile(meta, graph, enabled, windows):
    packages = {p["id"]: p for p in meta["packages"]}
    keys = set()
    for p in packages.values():
        key = p["name"] + " v" + p["version"]
        require(key not in keys and (p["id"] in meta["workspace_members"] or p["source"] == REGISTRY),
                f"重复或异常解析来源 {key}")
        keys.add(key)
    require(graph.keys() <= keys, f"缺少正常依赖来源 {sorted(graph.keys() - keys)}")
    nodes = [n for n in meta["resolve"]["nodes"] if packages[n["id"]]["name"] == EXAMPLE]
    require(len(nodes) == 1, "示例解析节点缺失或重复")
    deps = [packages[d["pkg"]]["name"] for d in nodes[0]["deps"]]
    expected = [FACADE, "unicode-segmentation"]
    if enabled:
        expected.extend(["rand", STORAGE])
        if windows:
            expected.append("winapi-util")
    require(sorted(deps) == sorted(expected), f"目标实际启用的示例依赖异常 {deps}")


def storage_graph(graph, windows):
    expected = {"trellia-storage v0.1.0": set()}
    if windows:
        expected.update({
            "winapi-util v0.1.11": set(),
            "windows-link v0.2.1": set(),
            "windows-sys v0.61.2": {
                "default", "Win32", "Win32_Foundation", "Win32_Storage", "Win32_Storage_FileSystem",
                "Win32_System", "Win32_System_Console", "Win32_System_SystemInformation"},
        })
    require(graph == expected, f"独立存储库依赖或功能异常 {graph}")


def target_graphs(report):
    # 沿用 verify.py 的锁定预取。跨目标只检查解析结果，不要求交叉编译器。
    for target, baseline in BASELINES.items():
        with report.task("storage-tree-" + target):
            tree, _ = report.run(report.root, "cargo", "tree", "--frozen", "-p", STORAGE,
                                 "--target", target, "-e", "normal,build,dev", "--prefix", "none",
                                 "--format", "{p} {f}")
            storage_graph(normal_graph(tree), target == WINDOWS)
        with report.task("dialogue-tree-" + target):
            for enabled in (False, True):
                flags = ["--features", "hello_window/story"] if enabled else []
                tree, _ = report.run(report.root, "cargo", "tree", "--frozen", "-p", EXAMPLE,
                                     "--target", target, "-e", "normal", "--prefix", "none",
                                     "--format", "{p} {f}", *flags)
                graph = normal_graph(tree)
                meta, _ = report.run(report.root, "cargo", "metadata", "--frozen", "--format-version=1",
                                     "--filter-platform", target, *flags)
                resolved_profile(json.loads(meta), graph, enabled, target == WINDOWS)
                if enabled:
                    story_delta(previous, graph, True, target == WINDOWS)
                else:
                    data = json.dumps({k: sorted(v) for k, v in graph.items()}, sort_keys=True)
                    digest = hashlib.sha256(data.encode()).hexdigest()
                    require(digest == baseline, f"{target} 关闭 story 的依赖基线变化 {digest}")
                    previous = graph


def matrix(report):
    target_graphs(report)
    for mode in ("default", "none", "egui", "devtools", "dialogue"):
        example = mode == "dialogue"
        package = EXAMPLE if example else FACADE
        for enabled in (False, True):
            tag = f"{package}-{mode}" + ("-story" if enabled else "")
            with report.task(tag) as item:
                flags = ["--frozen", "-p", package]
                if mode not in ("default", "dialogue"):
                    flags.append("--no-default-features")
                features = [mode] if mode in ("egui", "devtools") else []
                if enabled:
                    features.append("story")
                if features:
                    flags.extend(["--features", ",".join(features)])
                targets = ["--lib", "--example", "dialogue"] if example else ["--lib"]
                out, _ = report.run(report.root, "cargo", "build", "--release", *flags, *targets,
                                    "--message-format=json-render-diagnostics")
                rows = artifacts(out)
                if example:
                    bins = [r for r in rows if "example" in r["target"]["kind"]
                            and r["target"]["name"] == "dialogue" and r["executable"]]
                    require(len(bins) == 1 and set(bins[0]["features"]) == set(features),
                            "dialogue 构建功能异常")
                    path = Path(bins[0]["executable"])
                    require(path.is_file() and path.stat().st_size and os.access(path, os.X_OK),
                            "dialogue 产物不可执行")
                consumer(report, rows, example, enabled)
                tree, _ = report.run(report.root, "cargo", "tree", *flags, "-e", "normal",
                                     "--prefix", "none", "--format", "{p} {f}")
                graph = normal_graph(tree)
                profile_artifacts(rows, graph)
                names = {key.split()[0] for key in graph}
                item["normal"] = sorted(names)
                require({package, FACADE} <= names and (STORY in names) == enabled, "story 依赖异常")
                require((STORAGE in names) == (enabled and example), "本地槽存储依赖异常")
                for dep in ("trellia-egui", "eframe", "rodio"):
                    require((dep in names) == (mode in ("default", "egui", "dialogue")),
                            f"窗口依赖异常 {dep}")
                require(("trellia-devtools" in names) == (mode in ("default", "devtools")),
                        "调试工具功能异常")
                if enabled:
                    story_delta(previous, graph, example, os.name == "nt")
                else:
                    previous = graph


def preserve_tests(legacy, enabled):
    require(LEGACY <= legacy.keys(), "缺少固定短篇的回放、性能或截图测试")
    missing = legacy - enabled
    require(not missing, f"story 缺少旧测试 {sorted(missing)}")
    require(REQUIRED <= (enabled - legacy).keys(), "story 缺少独立的阅读与宿主测试")


def package(packages):
    matches = [p for p in packages.values() if p["name"] == EXAMPLE]
    require(len(matches) == 1, "缺少原 hello_window 或重名")
    return matches[0]


def dialogue_tests(report, root, pkg, mode, enabled, *, baseline=False):
    """只枚举 --lib --example dialogue 选择的两个单元测试目标，原工作区清单独立核对。"""
    tag = ("base-" if baseline else "") + ("dialogue-story-" if enabled else "dialogue-") + mode
    flags = ["--release"] if mode == "release" else []
    features = ["story"] if enabled else []
    if enabled:
        flags.extend(["--features", "story"])
    cmd = ["cargo", "test", "--frozen", "-p", EXAMPLE, "--lib", "--example", "dialogue", *flags]
    target = report.root/"target/verify-base" if baseline else root/"target"
    with report.task(tag) as item:
        text, _ = report.run(root, *cmd, "--no-run", "--message-format=json-render-diagnostics",
                             target=target)
        rows = [r for r in artifacts(text) if r["package_id"] == pkg["id"]]
        require(rows and all(sorted(r["features"]) == features for r in rows),
                "dialogue 测试构建功能异常")
        selected = [dict(t, doctest=False) for t in pkg["targets"]
                    if "lib" in t["kind"] or ("example" in t["kind"] and t["name"] == "dialogue")]
        bins, docs = inventory(root, {pkg["id"]: dict(pkg, targets=selected)}, rows)
        require(set(bins.values()) == {LIB, DIALOGUE} and
                all(p.stat().st_size and os.access(p, os.X_OK) for p in bins), "dialogue 测试产物异常")
        out, err = report.run(root, *cmd, "--", "--list", target=target)
        expected = identities(root, listed(out), order(root, err, bins, docs), docs)
        require(all(expected.values()), "dialogue 测试清单为空")
        counts = flatten(expected)
        item.update(features=features, identities=sorted(counts.elements()), enumerated=sum(counts.values()))
        if enabled and not baseline:
            out, err = report.run(root, *cmd, "--", "--format", "pretty", target=target)
            groups, _ = executed(out, item)
            actual = identities(root, groups, order(root, err, bins, docs), docs)
            require(actual == expected, "dialogue 测试枚举与执行不一致")
        return counts


def check(report, packages):
    matrix(report)
    with report.task("dialogue-story-quality"):
        flags = ["--frozen", "-p", EXAMPLE, "-p", FACADE, "--features", "hello_window/story"]
        report.run(report.root, "cargo", "clippy", *flags, "--all-targets", "--", "-D", "warnings")
        report.run(report.root, "cargo", "doc", *flags, "--no-deps")
    pkg = package(packages)
    results = {}
    for mode in ("debug", "release"):
        results[mode] = dialogue_tests(report, report.root, pkg, mode, True)
        # pr 和 full 随后将用默认工作区清单核对，避免重复构建与枚举。
        if report.data["scope"] == "check":
            original = dialogue_tests(report, report.root, pkg, mode, False)
            preserve_tests(original, results[mode])
    return results


def compare(report, src, old, mode, current, enabled):
    original = flatten({key: current[key] for key in (LIB, DIALOGUE)})
    preserve_tests(original, enabled)
    pkg = package(old)
    if "story" in pkg["features"]:
        before = dialogue_tests(report, src, pkg, mode, True, baseline=True)
        missing = before - enabled
        require(not missing, f"缺少原 story 测试 {sorted(missing)}")
