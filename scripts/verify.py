"""Trellia 验证入口。日常用 check，交付要求明确的基线。"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import uuid

ROOT = Path(__file__).resolve().parents[1]
ANCHOR = "dc1858baa109cf359cf39a8fac200eecb270bfbc"
PROTECTED = ("tests/stage1.sha256", "tests/tests.txt", "tests/trace.gz",
             "tests/golden/lane_demo_seed42.snap")
PY = (sys.executable, "-B")


class Blocked(Exception):
    """必需工具、Git 对象或离线缓存不可用。"""


def require(condition, message):
    if not condition:
        raise ValueError(message)


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root, stderr=subprocess.PIPE)


def revision(root, sha):
    require(re.fullmatch("[0-9a-f]{40}", sha) and sha != "0"*40, f"需要完整提交 SHA：{sha}")
    try:
        require(git(root, "cat-file", "-t", sha).strip() == b"commit", sha)
    except subprocess.CalledProcessError as exc:
        raise Blocked(f"缺少 Git 提交 {sha}，请获取完整历史") from exc


def validate(root, base, tip, head=None):
    revision(root, base)
    require(base != tip, "基线与候选相同")
    try:
        git(root, "merge-base", "--is-ancestor", base, tip)
    except subprocess.CalledProcessError as exc:
        raise ValueError("基线不是候选祖先，检查浅克隆和主线前进") from exc
    if head:
        revision(root, head)
        parents = git(root, "show", "-s", "--format=%P", tip).decode().split()
        require(head != base and parents == [base, head], f"试合并父提交不匹配：{parents}")


def protect(root, base):
    for name in PROTECTED:
        path = root / name
        require(path.is_file() and not path.is_symlink() and
                path.read_bytes() == git(root, "show", f"{base}:{name}"), f"保护文件变化：{name}")


@contextmanager
def checkout(root, sha):
    revision(root, sha)
    with tempfile.TemporaryDirectory(prefix="trellia-") as tmp:
        src = Path(tmp).resolve() / "src"
        git(root, "worktree", "add", "--quiet", "--detach", str(src), sha)
        try:
            yield src
        finally:
            git(root, "worktree", "remove", "--force", str(src))


def environment(target):
    env = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_TERM_COLOR="never",
               CARGO_TARGET_DIR=str(target), CARGO_BUILD_BUILD_DIR=str(target / "a2-build"),
               RUSTDOCFLAGS="-D warnings", PYTHONDONTWRITEBYTECODE="1", PYTHONUTF8="1")
    for key in ("TRELLIA_ASSETS", "TRELLIA_BLESS", "TRELLIA_C1_TRACE", "G2_COMPAT_DUMP", "RUST_TEST_NOCAPTURE",
                "CARGO_ENCODED_RUSTDOCFLAGS", "PYTHONOPTIMIZE", "GITHUB_STEP_SUMMARY", "GITHUB_OUTPUT",
                "GITHUB_ENV", "GITHUB_PATH"):
        env.pop(key, None)
    return env


def size(path):
    return sum(p.stat().st_size for p in path.rglob("*") if p.is_file() and not p.is_symlink())


class Report:
    def __init__(self, root, args):
        self.root = root
        self.start = time.monotonic()
        self.out = root / "target/verify" / (time.strftime("%Y%m%d-%H%M%S-") + uuid.uuid4().hex[:10])
        self.out.mkdir(parents=True)
        self.tasks = []
        self.data = dict(schema=1, run=self.out.name, scope=args[0], platform=platform.platform(),
                         python=platform.python_version(), tasks=self.tasks, status="FAIL",
                         rerun=shlex.join(["python3", "-B", "scripts/verify.py", *args]))
        self.current = None
        self.serial = 0

    @contextmanager
    def task(self, name):
        item = dict(name=name, status="FAIL", commands=[])
        self.tasks.append(item)
        start = time.monotonic()
        self.current = item
        print("→", name, flush=True)
        try:
            yield item
            item["status"] = "PASS"
        except BaseException as exc:
            item.update(status="BLOCKED" if isinstance(exc, Blocked) else "FAIL", reason=str(exc))
            raise
        finally:
            item["seconds"] = round(time.monotonic()-start, 3)
            self.current = None

    def run(self, root, *command, extra=None, target=None, allow_failure=False, full_stdout=False):
        self.serial += 1
        name = f"{self.serial:03d}-{self.current['name'] if self.current else 'process'}"
        env = environment(target or root / "target")
        env.update(extra or {})
        log, err = name + ".log", name + ".err"
        record = dict(argv=list(map(str, command)), stdout=log, stderr=err)
        if self.current:
            self.current["commands"].append(record)
        start = time.monotonic()
        with (self.out/log).open("wb") as out, (self.out/err).open("wb") as errors:
            try:
                result = subprocess.run(command, cwd=root, env=env, stdout=out, stderr=errors)
            except FileNotFoundError as exc:
                raise Blocked(f"缺少入口 {command[0]}") from exc
        record.update(code=result.returncode, seconds=round(time.monotonic()-start, 3))
        stdout = (self.out/log).read_text(encoding="utf8")
        stderr = (self.out/err).read_text(encoding="utf8", errors="replace")
        if result.returncode and not allow_failure:
            if "offline mode" in stderr or ("HTTP request" in stderr and
                                             ("--offline" in stderr or "--frozen" in stderr)):
                raise Blocked(f"离线依赖缺失，先执行 cargo fetch --locked，详见 {err}")
            raise RuntimeError(f"{name} 退出 {result.returncode}，见 {log} 和 {err}\n"
                               + (stdout if full_stdout else stdout[-400:]) + stderr[-900:])
        return stdout, stderr

    def finish(self, job_summary=None):
        self.data.update(seconds=round(time.monotonic()-self.start, 3), log_bytes=size(self.out))
        path = self.out / "summary.json"
        raw = (json.dumps(self.data, ensure_ascii=False, indent=2)+"\n").encode()
        temp = path.with_suffix(".tmp")
        require(temp.write_bytes(raw) == len(raw) and temp.read_bytes() == raw, "报告写入不完整")
        if job_summary:
            message = summary(self.data)
            with Path(job_summary).open("a", encoding="utf8") as f:
                require(f.write(message) == len(message), "Job Summary 未完整写入")
        temp.replace(path)
        print(self.data["status"], self.data["seconds"], "s", path, flush=True)


def verify_tree(tree, expected):
    require(tree == expected, f"候选树 {tree} 与验收树 {expected} 不符，需重验专项")


def summary(data):
    # 仅输出固定标签、提交和计数。日志、自由文本与资源路径留在本机。
    lines = [f"### Trellia {data['scope']} · {data['status']}"]
    for key in ("base", "head", "candidate", "tree", "anchor"):
        sha = data.get(key)
        if sha and re.fullmatch("[0-9a-f]{40}", sha):
            lines.append(f"- {key} ``{sha}``")
    for mode, change in data.get("coverage", {}).items():
        lines.append(f"- {mode} {change['base']} → {change['candidate']}，"
                     f"新增 {len(change['added'])}，缺失 {len(change['missing'])}")
    for task in data["tasks"]:
        if task["status"] != "PASS":
            lines.append(f"- {task['name']} {task['status']}")
        elif "identical_bytes" in task:
            lines.append(f"- {task['name']} {task['identical_bytes']} 字节一致，SHA-256 ``{task['sha256']}``")
        elif "rows" in task:
            lines.append(f"- {task['name']} {task['rows']} 行一致")
        elif "passed" in task:
            lines.append(f"- {task['name']} {task['passed']} 项通过"
                         + ("，golden 已核对" if task.get("golden") == "PASS" else ""))
    lines.append(f"- 用时 {data.get('seconds', 0)} s")
    return "\n".join(lines)+"\n"



def tools(report, root, fetch):
    with report.task("environment"):
        for tool, flag in (("rustc", "-Vv"), ("cargo", "-V"), ("git", "--version")):
            result = report.run(root, tool, flag)[0].strip()
            require(result, f"{tool} 未返回版本")
            report.data[tool] = result
        if fetch:
            report.run(root, "cargo", "fetch", "--locked", extra={"CARGO_NET_OFFLINE": "false"})


def history(report, fetch):
    report.data["anchor"] = ANCHOR
    with report.task("anchor"):
        revision(ROOT, ANCHOR)
    with checkout(ROOT, ANCHOR) as src:
        tools(report, src, fetch)
        with report.task("stage1") as item:
            if sys.platform != "darwin":
                raise Blocked("历史脚本需要 macOS、zsh 和系统工具")
            try:
                out, _ = report.run(src, *PY, "scripts/verify.py")
                for evidence in ["109 stage 1 inputs match", "18 module examples verified",
                                 "Stage 1 checks passed", "debug 361 passed", "release 361 passed"]:
                    require(evidence in out, evidence)
                require(out.count("5800 identical rows") == 2, "历史回放不完整")
                protect(src, ANCHOR)
                item.update(inputs=109, debug=361, release=361, rows=5800, documents=18,
                            artifacts="legacy")
            finally:
                if (src/"target/verify").is_dir():
                    shutil.copytree(src/"target/verify", report.out/"legacy")
                item["temporary_bytes"] = size(src)


def basic(report):
    import verify_animator
    import verify_g2
    import verify_tools
    import verify_story
    import verify_cases
    with report.task("self-test") as item:
        _, err = report.run(ROOT, *PY, "-m", "unittest", "discover", "-s", "scripts",
                            "-p", "test_verify*.py")
        match = re.search(r"Ran ([1-9]\d*) tests?", err)
        require(match and err.strip().endswith("OK"), "验证器自测没有执行")
        item["passed"] = int(match[1])
    verify_tools.story(report)
    verify_g2.check(report)
    with report.task("fmt"):
        report.run(ROOT, "cargo", "fmt", "--all", "--", "--check")
    with report.task("clippy"):
        report.run(ROOT, "cargo", "clippy", "--frozen", "--workspace", "--all-targets",
                   "--", "-D", "warnings")
    with report.task("documentation"):
        report.run(ROOT, "cargo", "doc", "--workspace", "--no-deps", "--frozen")
    verify_animator.check(report)
    verify_tools.features(report)
    with report.task("examples") as item:
        packages = verify_cases.metadata(report, ROOT, ROOT/"target")
        item["artifacts"] = verify_tools.check_examples(report, {}, packages)
    if os.name != "nt":
        with report.task("R1-R5"):
            out, _ = report.run(ROOT, "bash", "scripts/check_deps.sh")
            require("R1 ～ R5" in out, "缺少依赖检查结果")
    else:
        report.tasks.append(dict(name="R1-R5", status="NOT_REQUESTED", reason="Windows"))
    return verify_story.check(report, packages)


def compare(report, args, src, dialogue):
    import verify_story
    import verify_cases as cases
    cache = ROOT/"target/verify-base"
    with report.task("metadata"):
        old = cases.metadata(report, src, cache)
        new = cases.metadata(report, ROOT, ROOT/"target")
    report.data.update(features="workspace default", coverage={})
    for mode in ("debug", "release"):
        before = cases.workspace(report, src, old, mode, baseline=True)
        current = cases.workspace(report, ROOT, new, mode)
        with report.task(mode+"-coverage"):
            change = cases.diff(cases.flatten(before), cases.flatten(current))
            change["missing_targets"] = sorted(before.keys()-current.keys())
            report.data["coverage"][mode] = change
            print(mode, change["base"], "→", change["candidate"],
                  "+", len(change["added"]), "-", len(change["missing"]), flush=True)
            require(not change["missing_targets"] and not change["missing"],
                    f"缺失目标或测试：{change['missing_targets']} {change['missing'][:10]}")
        verify_story.compare(report, src, old, mode, current, dialogue[mode])
        cases.replay(report, ROOT, args.base, mode, current)
    report.data["base_build_bytes"] = size(cache)
    import verify_tools as tools
    with report.task("example-coverage"):
        tools.preserve(tools.examples(old), tools.examples(new))
    with report.task("snippets") as item:
        item.update(tools.snippets(report, src, old, new))
    tools.portable(report)
    if args.mode == "full":
        tools.full(report, args.probe, args.resource)
    else:
        report.tasks.append(dict(name="platform-probes", status="NOT_REQUESTED"))


def execute(report, args):
    with report.task("identity"):
        tip = git(ROOT, "rev-parse", "HEAD").decode().strip()
        tree = git(ROOT, "rev-parse", "HEAD^{tree}").decode().strip()
        dirty = bool(git(ROOT, "status", "--porcelain"))
        report.data.update(candidate=tip, tree=tree, dirty=dirty, base=args.base, head=args.head or tip,
                           features="workspace default", rustflags=os.environ.get("RUSTFLAGS", ""))
        if args.mode in ("pr", "full"):
            require(not dirty, "候选有未提交文件")
            validate(ROOT, args.base, tip, args.head)
            if args.expected_tree:
                verify_tree(tree, args.expected_tree)
                report.data["expected_tree"] = args.expected_tree
            if args.base_ref:
                live = git(ROOT, "rev-parse", "--verify", "refs/remotes/origin/"+args.base_ref)
                require(live.decode().strip() == args.base, "目标分支已前进，更新试合并后重跑")
            protect(ROOT, args.base)
            print(args.base, "→", tip, flush=True)
    if args.mode == "stage1":
        return history(report, args.fetch)
    if args.mode == "check":
        tools(report, ROOT, args.fetch)
        basic(report)
        from verify_cases import executed
        with report.task("debug") as item:
            out, _ = report.run(ROOT, "cargo", "test", "--workspace", "--frozen")
            executed(out, item)
            require(item["passed"], "缺少测试结果")
        return
    try:
        tools(report, ROOT, args.fetch)
        dialogue = basic(report)
        with checkout(ROOT, args.base) as src:
            with report.task("baseline") as item:
                require(report.data["rustc"] == report.run(src, "rustc", "-Vv")[0].strip()
                        and report.data["cargo"] == report.run(src, "cargo", "-V")[0].strip(),
                        "两端工具链不同，请显式指定 RUSTUP_TOOLCHAIN")
                if args.fetch:
                    report.run(src, "cargo", "fetch", "--locked", extra={"CARGO_NET_OFFLINE": "false"})
                item["temporary_bytes"] = size(src)
            compare(report, args, src, dialogue)
            require(not git(src, "status", "--porcelain"), "执行改变了基线")
    finally:
        with report.task("integrity"):
            protect(ROOT, args.base)
            require(git(ROOT, "rev-parse", "HEAD").decode().strip() == tip
                    and not git(ROOT, "status", "--porcelain"), "候选在验证期间发生变化")


def main(argv):
    if not argv or argv == ["--inputs"]:
        print("旧入口严格核对当前目录。日常使用 check，历史复现使用 stage1。", file=sys.stderr)
        import verify_legacy
        verify_legacy.main()
        return 0
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["check", "pr", "full", "stage1"])
    parser.add_argument("--fetch", action="store_true", help="先按锁文件预取依赖")
    parser.add_argument("--base", help="目标提交完整 SHA")
    parser.add_argument("--head", help="试合并第二父提交完整 SHA")
    parser.add_argument("--expected-tree", help="已验收的文件树 ID")
    parser.add_argument("--base-ref", help="核对本次获取的远端目标分支")
    parser.add_argument("--probe", action="append", default=[], metavar="NAME=SCRIPT")
    parser.add_argument("--resource", action="append", default=[], metavar="NAME=FILE")
    args = parser.parse_args(argv)
    for key in ("probe", "resource"):
        paths = {}
        for value in getattr(args, key):
            name, _, file = value.partition("=")
            if not (args.mode == "full" and re.fullmatch("[a-z][a-z0-9_-]*", name)
                    and name not in paths and file):
                parser.error("专项仅用于 full，格式 NAME=PATH，名称不可重复")
            paths[name] = Path(file)
        setattr(args, key, paths)
    if args.resource.keys()-args.probe.keys():
        parser.error("资源须绑定对应的 --probe")
    if bool(args.base) != (args.mode in ("pr", "full")) or (
            (args.head or args.base_ref or args.expected_tree) and not args.base):
        parser.error("pr 和 full 要求 --base，其他模式不接受提交参数")
    report = Report(ROOT, argv)
    try:
        execute(report, args)
        report.data["status"] = "PASS"
    except BaseException as exc:
        report.data.update(status="BLOCKED" if isinstance(exc, Blocked) else "FAIL", reason=str(exc))
        (report.out/"failure.log").write_text(traceback.format_exc(), encoding="utf8")
        print(exc, file=sys.stderr)
    report.finish(os.environ.get("GITHUB_STEP_SUMMARY"))
    print(summary(report.data), end="")
    print(report.data["rerun"])
    return int(report.data["status"] != "PASS")


if __name__ == "__main__":
    sys.modules["verify"] = sys.modules[__name__]
    sys.exit(main(sys.argv[1:]))
