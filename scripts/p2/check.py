"""对照两个独立检出的实际测试名、基准轨迹和不应修改的文件。"""
from collections import Counter
import gzip
import os
from pathlib import Path
import re
import subprocess as sp
import sys


def run(root, *args, log=None, trace=False):
    out = root / "target/p2"
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CARGO_TERM_COLOR="never",
               CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(root / "target"),
               CARGO_BUILD_BUILD_DIR=str(root / "target/build"), RUSTDOCFLAGS="-D warnings")
    for key in ["TRELLIA_BLESS", "TRELLIA_ASSETS", "TRELLIA_C1_TRACE"]:
        env.pop(key, None)
    if trace:
        env["TRELLIA_C1_TRACE"] = "1"
    if not log:
        sp.run(args, cwd=root, env=env, check=True)
        return
    stdout, stderr = out / log, out / (log + ".err")
    with stdout.open("wb") as results, stderr.open("wb") as diagnostics:
        result = sp.run(args, cwd=root, env=env, stdout=results, stderr=diagnostics)
    if result.returncode:
        sys.exit(f"{args} failed: {stdout}, {stderr}")
    return stderr.read_bytes() if trace else stdout.read_bytes()


def test_names(raw):
    names = Counter()
    passed = 0
    for line in raw.decode().splitlines():
        if match := re.fullmatch(r"test (.+) \.\.\. ok", line):
            names[match[1]] += 1
        elif line.startswith("test result:"):
            summary = re.match(
                r"test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
                line,
            )
            if not summary:
                sys.exit(line)
            passed += int(summary[1])
    if not names or sum(names.values()) != passed:
        sys.exit(f"parsed {sum(names.values())} test names, expected {passed} passing tests")
    return names


def check(root, profile, flags, expected):
    raw = run(root, "cargo", "test", "--workspace", "--frozen", *flags, log=profile + ".log")
    names = test_names(raw)
    output = run(root, "cargo", "test", "--frozen", *flags, "-p", "trellia-headless",
                 "--test", "c1_lane", "replay::", "--", "--nocapture", "--test-threads=1",
                 trace=True, log=profile + ".trace")
    rows = [line for line in output.splitlines() if line.startswith(b"C3/")]
    if len(rows) != len(expected):
        sys.exit(f"{root} {profile}: {len(rows)} trace rows, expected {len(expected)}")
    for i, pair in enumerate(zip(rows, expected), 1):
        if pair[0] != pair[1]:
            sys.exit(f"{root} {profile}: trace differs at row {i}")
    print(root, profile, sum(names.values()), "tests,", len(rows), "identical rows", flush=True)
    return names


base, candidate = (Path(x).resolve() for x in sys.argv[1:])
if base == candidate or sp.check_output(["git", "status", "--porcelain"], cwd=base):
    sys.exit("use a clean, independent baseline checkout")
baseline = sp.check_output(["git", "rev-parse", "HEAD"], cwd=base, text=True).strip()
print("baseline", baseline, flush=True)
expected = gzip.decompress((base / "tests/trace.gz").read_bytes()).splitlines()
if len(expected) != 5800:
    sys.exit("incomplete baseline trace")
run(candidate, "git", "diff", "--exit-code", baseline, "--",
    "Cargo.lock", "SPEC.md", "tests", "docs/baselines", "assets")
run(candidate, "cargo", "fmt", "--all", "--", "--check")
run(candidate, "cargo", "clippy", "--frozen", "--workspace", "--all-targets", "--", "-D", "warnings")
run(candidate, "cargo", "doc", "--frozen", "--workspace", "--no-deps")
run(candidate, "./scripts/check_deps.sh")
run(candidate, "cargo", "build", "--frozen", "--release", "--workspace", "--examples")
for mode in ([], ["--no-default-features"], ["--no-default-features", "--features", "egui"],
             ["--no-default-features", "--features", "devtools"]):
    run(candidate, "cargo", "build", "--frozen", "-p", "trellia", "--release", *mode)
seen = []
for profile, flags in (("debug", []), ("release", ["--release"])):
    old = check(base, profile, flags, expected)
    new = check(candidate, profile, flags, expected)
    if old - new:
        sys.exit(f"{profile}: missing baseline tests: {old - new}")
    print("added", new - old)
    seen.append((old, new))
if seen[0] != seen[1]:
    sys.exit("debug and release test lists differ")
