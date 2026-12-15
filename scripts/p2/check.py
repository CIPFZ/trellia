"""对照两个独立检出的实际测试名、基准轨迹和不应修改的文件。"""
from collections import Counter
import gzip
import os
from pathlib import Path
import re
import subprocess as sp
import sys

base, candidate = (Path(x).resolve() for x in sys.argv[1:])
expected = gzip.decompress((base / "tests/trace.gz").read_bytes()).splitlines()
assert len(expected) == 5800


def run(root, *args, log=None, trace=False):
    out = root / "target/p2"
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(root / "target"),
               CARGO_BUILD_BUILD_DIR=str(root / "target/build"), RUSTDOCFLAGS="-D warnings")
    for key in ["TRELLIA_BLESS", "TRELLIA_ASSETS", "TRELLIA_C1_TRACE"]:
        env.pop(key, None)
    if trace:
        env["TRELLIA_C1_TRACE"] = "1"
    if not log:
        sp.run(args, cwd=root, env=env, check=True)
        return
    with (out / log).open("wb") as f:
        sp.run(args, cwd=root, env=env, stdout=f, stderr=sp.STDOUT, check=True)
    return (out / log).read_bytes()


def check(root, profile, flags):
    raw = run(root, "cargo", "test", "--workspace", "--frozen", *flags, log=profile+".log")
    names = Counter(re.findall(r"^test (.+?) \.\.\. ok$", raw.decode(), re.M))
    assert not re.search(rb"[1-9]\d* (failed|ignored);", raw)
    output = run(root, "cargo", "test", "--frozen", *flags, "-p", "trellia-headless",
                 "--test", "c1_lane", "replay::", "--", "--nocapture", "--test-threads=1",
                 trace=True, log=profile+".trace")
    rows = re.findall(rb"C3/(?:4000|1800)/\d+ Tick .*", output)
    assert len(rows) == 5800
    for i, pair in enumerate(zip(rows, expected), 1):
        assert pair[0] == pair[1], i
    print(root, profile, sum(names.values()), "tests, 5800 identical rows", flush=True)
    return names


for path in ["Cargo.lock", "SPEC.md", "tests", "docs/baselines", "assets"]:
    run(candidate, "git", "diff", "--exit-code", "5481e51", "--", path)
run(candidate, "cargo", "fmt", "--all", "--", "--check")
run(candidate, "cargo", "clippy", "--frozen", "--workspace", "--all-targets", "--", "-D", "warnings")
run(candidate, "cargo", "doc", "--frozen", "--workspace", "--no-deps")
run(candidate, "./scripts/check_deps.sh")
run(candidate, "cargo", "build", "--frozen", "--release", "--workspace", "--examples")
for mode in ([], ["--no-default-features"], ["--no-default-features", "--features", "egui"],
             ["--no-default-features", "--features", "devtools"]):
    run(candidate, "cargo", "build", "--frozen", "-p", "trellia", "--release", *mode)
reference = Counter((base / "tests/tests.txt").read_text().splitlines())
seen = []
for profile, flags in (("debug", []), ("release", ["--release"])):
    old = check(base, profile, flags)
    new = check(candidate, profile, flags)
    assert sum(old.values()) == 393 and not reference-old and not old-new, (reference-old, old-new)
    print("added", new-old)
    seen.append((old, new))
assert seen[0] == seen[1]
