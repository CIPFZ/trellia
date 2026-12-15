"""稳定版 Cargo 的产物、libtest 分组及 rustdoc 身份。"""
from collections import Counter
import gzip
from itertools import zip_longest
import json
from pathlib import Path
import re
import time

from verify import git, require

RESULT = re.compile(r"test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; "
                    r"(\d+) measured; (\d+) filtered out;(?: finished in .+)?")
DOC = re.compile(r"(.+?) - (.*?)\(line (\d+)\)")


def diff(old, new):
    return dict(base=sum(old.values()), candidate=sum(new.values()),
                added=sorted((new-old).elements()), missing=sorted((old-new).elements()))


def listed(text):
    groups, names = [], []
    for line in text.splitlines():
        if line.endswith(": test"):
            names.append(line[:-6])
        elif match := re.fullmatch(r"(\d+) tests?, 0 benchmarks?", line):
            require(int(match[1]) == len(names), f"枚举不完整 {line} {names[:2]}")
            groups.append(names)
            names = []
        elif line and not line.startswith("all doctests ran in "):
            raise ValueError(f"未知枚举格式：{line[:200]}")
    require(groups and not names, f"缺少枚举结尾 {names[:2]}")
    return groups


def executed(text, stats=None, *, filtered=False):
    """每组均须有开头、用例结果和结尾。并发完成顺序不参与比较。"""
    groups, names = [], []
    running = pending = None
    if stats is None:
        stats = {}
    stats.update(passed=0, failed=0, ignored=0, measured=0, filtered=0)
    for line in text.splitlines():
        if pending and line == "ok":
            line, pending = pending+"ok", None
        if start := re.fullmatch(r"running (\d+) tests?", line):
            require(running is None, "上一目标缺少结束统计")
            running = int(start[1])
        elif end := RESULT.fullmatch(line):
            counts = list(map(int, end.groups()[1:]))
            for key, value in zip(("passed", "failed", "ignored", "measured", "filtered"), counts):
                stats[key] += value
            require(not pending and end[1] == "ok" and not any(counts[1:4]) and (filtered or not counts[4])
                    and running == counts[0] == len(names), f"第 {len(groups)+1} 组计数不符：{line}")
            groups.append(names)
            running, names = None, []
        elif match := re.search(r"\btest (.+?) \.\.\. ok$", line):
            require(running is not None, "结果在目标范围外")
            names.append(re.sub(r" - (should panic|compile fail|compile)$", "", match[1]))
        elif line.startswith(("running ", "test result:")):
            raise ValueError(f"未知统计格式：{line}")
        elif line.startswith("test ") and " ... " in line:
            require(running is not None, f"结果在目标范围外：{line}")
            if not re.search(r" \.\.\. (ignored|FAILED)", line):
                require(not pending, "上一用例缺少结束标记")
                pending = line.split(" ... ", 1)[0]+" ... "
    require(groups and running is None and not pending, f"第 {len(groups)+1} 组缺少执行结尾")
    return groups, stats


def doc_key(root, name):
    match = DOC.fullmatch(name.replace("\\", "/"))
    require(match, f"未知文档用例：{name}")
    path, item, line = match.groups()
    source = (root/path).resolve()
    rel = source.relative_to(root.resolve()).as_posix()
    fence = source.read_text(encoding="utf8").splitlines()[int(line)-1]
    kinds = re.findall(r"\b(?:compile_fail|should_panic|no_run|ignore)\b", fence)
    return f"{rel}/{item.strip()}/" + (",".join(kinds) or "run")


def metadata(report, root, target):
    text, _ = report.run(root, "cargo", "metadata", "--frozen", "--format-version=1",
                         "--no-deps", target=target)
    data = json.loads(text)
    packages = {p["id"]: p for p in data["packages"] if p["id"] in data["workspace_members"]}
    require(packages and len(packages) == len(data["workspace_members"]), "工作区清单不完整")
    return packages


def artifacts(text):
    rows = [json.loads(line) for line in text.splitlines()]
    require(rows and rows[-1].get("reason") == "build-finished" and rows[-1]["success"],
            "Cargo 未报告构建完成")
    return [r for r in rows if r["reason"] == "compiler-artifact"]


def target_key(pkg, t):
    return "/".join([pkg["name"], "+".join(t["kind"]), t["name"]])


def inventory(root, packages, rows):
    bins, docs = {}, {}
    expected = set()
    for pkg in packages.values():
        for t in pkg["targets"]:
            if t["test"]:
                expected.add(target_key(pkg, t))
            if t["doctest"]:
                require(t["name"] not in docs, f"文档目标重名 {t['name']}")
                directory = Path(pkg["manifest_path"]).resolve().parent.relative_to(root).as_posix()
                docs[t["name"]] = (pkg["name"] + "/doc/" + t["name"], directory)
    for row in rows:
        if row["profile"]["test"] and row["executable"]:
            path = Path(row["executable"]).resolve()
            require(path.is_file() and path not in bins, f"缺失或重复的测试产物 {path.name}")
            bins[path] = target_key(packages[row["package_id"]], row["target"])
    require(Counter(bins.values()) == Counter(expected), f"测试目标变化 {expected ^ set(bins.values())}")
    return bins, docs


def order(root, stderr, bins, docs):
    targets, seen = [], []
    for line in stderr.splitlines():
        line = line.strip()
        if line.startswith("Running "):
            paths = [bins[p] for i, ch in enumerate(line) if ch == "(" and line.endswith(")")
                     and (p := (root / line[i+1:-1]).resolve()) in bins]
            require(len(paths) == 1 and not seen, f"无法归属：{line}")
            targets.append(paths[0])
        elif line.startswith("Doc-tests "):
            seen.append(line.split()[-1])
    require(Counter(targets) == Counter(bins.values()), "Cargo 实际启动的测试目标与构建不符")
    require(Counter(seen) == Counter(docs.keys()), f"文档目标不符 {seen}")
    return targets


def identities(root, groups, targets, docs):
    require(len(groups) >= len(targets)+len(docs), "缺少测试组")
    counts = {k: Counter() for k in [*targets, *(v[0] for v in docs.values())]}
    for key, names in zip(targets, groups):
        counts[key].update(names)
    # 一个 crate 可分别输出合并与独立文档测试，按用例源码归属，不能按组号猜。
    for group in groups[len(targets):]:
        for name in group:
            key = doc_key(root, name)
            owners = [(len(folder), target) for target, folder in docs.values()
                      if folder == "." or key.startswith(folder+"/")]
            owners = [target for n, target in owners if n == max(owners)[0]]
            require(len(owners) == 1, f"文档测试归属不明确：{name}")
            counts[owners[0]][key] += 1
    return counts


def flatten(counts):
    return Counter({f"{key}/{name}": n for key, names in counts.items() for name, n in names.items()})


def workspace(report, root, packages, mode, *, baseline=False):
    flags = ["--release"] if mode == "release" else []
    tag = ("base-" if baseline else "") + mode
    target = report.root/"target/verify-base" if baseline else root/"target"
    cmd = ["cargo", "test", "--workspace", "--frozen", *flags]
    with report.task(tag+"-build") as item:
        text, _ = report.run(root, *cmd, "--no-run", "--message-format=json-render-diagnostics",
                             target=target)
        rows = artifacts(text)
        bins, docs = inventory(root, packages, rows)
        item["rebuilt"] = sum(not r["fresh"] for r in rows)
        item["features"] = {target_key(packages[r["package_id"]], r["target"]): r["features"]
                            for r in rows if r["executable"] and r["profile"]["test"]}
    with report.task(tag+"-list") as item:
        out, err = report.run(root, *cmd, "--", "--list", target=target)
        targets = order(root, err, bins, docs)
        counts = identities(root, listed(out), targets, docs)
        item["targets"] = {k: sum(v.values()) for k, v in counts.items()}
        item["enumerated"] = sum(item["targets"].values())
        require(item["enumerated"], "工作区没有可验证的测试")
        path = report.out / (tag+".json")
        path.write_text(json.dumps(counts, ensure_ascii=False, indent=2), encoding="utf8")
        item["manifest"] = path.name
    if baseline:
        return counts
    with report.task(tag+"-run") as item:
        item["enumerated"] = sum(flatten(counts).values())
        item["order"] = targets
        out, err = report.run(root, *cmd, "--", "--format", "pretty", allow_failure=True)
        rc = item["commands"][-1]["code"]
        try:
            try:
                groups, _ = executed(out, item)
            except ValueError as exc:
                started = [line.strip() for line in err.splitlines()
                           if line.strip().startswith(("Running ", "Doc-tests "))]
                n = len(re.findall(r"^test result: ok\.", out, re.M))
                target_name = targets[n] if n < len(targets) else "rustdoc"
                raise ValueError(f"{target_name}，退出 {rc}，最后启动 {started[-1:]}：{exc}") from exc
            require(not rc, f"测试进程退出 {rc}")
            actual = identities(root, groups, order(root, err, bins, docs), docs)
            for key, expected in counts.items():
                require(actual[key] == expected, f"{key} 清单与执行不符 {diff(expected, actual[key])}")
            require(counts.get("trellia-headless/test/lane_demo", {}).get("lane_demo_determinism"),
                    "缺少种子 42 golden 测试")
            item["results"] = {k: sum(v.values()) for k, v in actual.items()}
            item["golden"] = "PASS"
        finally:
            item["unexecuted"] = max(0, item["enumerated"]-sum(
                item.get(k, 0) for k in ("passed", "failed", "ignored", "measured")))
    return counts


def trace(expected, actual):
    for index, (want, got) in enumerate(zip_longest(expected, actual), 1):
        segment, tick = (1800, index) if index <= 1800 else (4000, index-1800)
        if want != got or not want or not want.startswith(f"C3/{segment}/{tick} Tick ".encode()):
            offset = next((i for i, (a, b) in enumerate(zip_longest(want or b"", got or b""))
                           if a != b), 0)
            start = max(0, offset-40)
            raise ValueError(f"回放第 {index} 行 {segment}/{tick} 字节 {offset}："
                             f"{(want or b'')[start:start+130]!r} → {(got or b'')[start:start+130]!r}")
    require(len(expected) == 5800, "回放长度错误")


def replay(report, root, base, mode, counts):
    with report.task(mode+"-replay") as item:
        flags = ["--release"] if mode == "release" else []
        out, err = report.run(root, "cargo", "test", "--frozen", *flags, "-p", "trellia-headless",
                              "--test", "c1_lane", "replay::", "--", "--nocapture", "--test-threads=1",
                              extra={"TRELLIA_C1_TRACE": "1"})
        groups, stats = executed(out, filtered=True)
        lane = counts["trellia-headless/test/c1_lane"]
        selected = Counter({k: n for k, n in lane.items() if "replay::" in k})
        require(selected and len(groups) == 1 and Counter(groups[0]) == selected
                and stats["filtered"] == sum((lane-selected).values()), "回放用例不完整")
        start = time.monotonic()
        ref = gzip.decompress(git(root, "show", f"{base}:tests/trace.gz")).splitlines()
        require("C3/" not in out, "回放被拆到两个输出流")
        trace(ref, [line for line in err.encode().splitlines() if b"C3/" in line])
        item.update(segments=[1800, 4000], rows=len(ref), compare_seconds=round(time.monotonic()-start, 4))
        record = item["commands"][0]
        log = report.out / record["stderr"]
        with gzip.open(str(log)+".gz", "wb", compresslevel=1) as stream:
            stream.write(log.read_bytes())
        record["stderr"] += ".gz"
        log.unlink()
