"""ADR-042、UC-83 H4。三平台分别检查门面、原消费者及启用功能的测试身份。"""
import json
import os
from pathlib import Path

from verify import require
from verify_cases import artifacts, executed, flatten, identities, inventory, listed, order

STORY = "trellia-story"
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
}


def facade(root, packages):
    """metadata --no-deps 保留别名、开发依赖和当前平台未激活的声明。"""
    local = {}
    for name, folder in ((STORY, "crates"), (FACADE, "crates"), (EXAMPLE, "examples")):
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
    require(local[EXAMPLE]["features"] == {"story": ["trellia/story"]}, "示例应仅显式转发 story")

    edges = []
    for pkg in packages:
        for dep in pkg["dependencies"]:
            name = dep["name"]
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
    require(sorted(n for _, n in edges) == [FACADE, STORY], "story 可选边或转发边缺少或重复")
    for d, name in edges:
        optional = name == STORY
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


def matrix(report):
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
                                     "--prefix", "none", "--format", "{p}")
                names = {line.split()[0] for line in tree.splitlines() if line.strip()}
                item["normal"] = sorted(names)
                require({package, FACADE} <= names and (STORY in names) == enabled, "story 依赖异常")
                for dep in ("trellia-egui", "eframe", "rodio"):
                    require((dep in names) == (mode in ("default", "egui", "dialogue")),
                            f"窗口依赖异常 {dep}")
                require(("trellia-devtools" in names) == (mode in ("default", "devtools")),
                        "调试工具功能异常")
                if enabled:
                    require(names == previous | {STORY}, "story 改变了原正常依赖集合")
                else:
                    previous = names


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
