"""Offline checks for a fresh source tree. Run cargo fetch --locked first."""
from collections import Counter
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/verify"
os.chdir(ROOT)
os.environ.update(CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(ROOT/"target"),
                  CARGO_BUILD_BUILD_DIR=str(ROOT/"target/a2-build"),
                  RUSTDOCFLAGS="-D warnings", PYTHONDONTWRITEBYTECODE="1")
for name in ("TRELLIA_ASSETS", "TRELLIA_BLESS", "TRELLIA_C1_TRACE"):
    os.environ.pop(name, None)


def check(ok, detail):
    if not ok:
        raise ValueError(detail)


def run(*cmd, log=None, env=None):
    if not log:
        subprocess.run(cmd, check=True, env=env)
        return
    with (OUT/log).open("w") as f, (OUT/(log+".err")).open("w") as err:
        result = subprocess.run(cmd, stdout=f, stderr=err, env=env)
    text = (OUT/log).read_text()
    if result.returncode:
        print(text[-1200:], (OUT/(log+".err")).read_text()[-1200:], file=sys.stderr)
        raise RuntimeError(f"{cmd[0]} failed, see {OUT/log}")
    return text


def inputs():
    check(hashlib.sha256(Path("tests/stage1.sha256").read_bytes()).hexdigest() ==
          "687b12b92cb7e68740ca7b1691a69306193075f8b7321bbc5fd2a99504fc05a7", "历史清单变化")
    entries = Path("tests/stage1.sha256").read_text().splitlines()
    for line in entries:
        digest, name = line.split("  ", 1)
        check(hashlib.sha256(Path(name).read_bytes()).hexdigest() == digest, name)
    check(not Path("crates/trellia-egui/src/input_map.rs").exists(), "old input mapper")
    print(len(entries), "stage 1 inputs match", flush=True)


def workspace():
    names = Counter(Path("tests/tests.txt").read_text().splitlines())
    check(sum(names.values()) == 361, "reference tests")
    ref = gzip.decompress(Path("tests/trace.gz").read_bytes()).splitlines()
    check(len(ref) == 5800, "reference trace")
    for profile, flags in (("debug", []), ("release", ["--release"])):
        text = run("cargo", "test", "--frozen", "--workspace", *flags, log=profile+".log")
        found = Counter(re.findall(r"^test (.+?) \.\.\. ok$", text, re.M))
        check(found == names, (profile, names-found, found-names))
        check(not re.search(r"[1-9]\d* (?:failed|ignored);", text), profile)
        trace = run("cargo", "test", "--frozen", *flags, "-p", "trellia-headless",
                    "--test", "c1_lane", "replay::", "--", "--nocapture", "--test-threads=1",
                    env=dict(os.environ, TRELLIA_C1_TRACE="1"), log=profile+"-trace.log")
        trace += (OUT/(profile+"-trace.log.err")).read_text()
        rows = re.findall(rb"C3/(?:4000|1800)/\d+ Tick .*", trace.encode())
        check(len(rows) == len(ref), "trace length")
        for i, (expected, actual) in enumerate(zip(ref, rows), 1):
            check(expected == actual, f"{profile} trace row {i}")
        print(profile, "361 passed, 0 failed, 0 ignored, 5800 identical rows", flush=True)


def snippets():
    # Use the facade's default features and Cargo's exact artifact paths.
    data = subprocess.check_output(["cargo", "build", "--frozen", "-p", "trellia",
                                    "--message-format=json-render-diagnostics"], text=True)
    args = []
    paths = set()
    for row in map(json.loads, data.splitlines()):
        if row["reason"] != "compiler-artifact":
            continue
        name = row["target"]["name"]
        for file in map(Path, row["filenames"]):
            if file.suffix in (".rlib", ".dylib", ".so"):
                paths.add(file.parent)
                if name.startswith("trellia") or name == "anyhow":
                    args.extend(["--extern", f"{name}={file}"])
    for path in paths:
        args.extend(["-L", f"dependency={path}"])
    docs = sorted(Path("crates").glob("*/README.md")) + sorted(Path("docs/crates").glob("*.md"))
    check(len(docs) == 18, docs)
    for doc in docs:
        text = doc.read_text()
        check(len(text.splitlines()) <= 50 and "```rust" in text, doc)
        log = run("rustdoc", "--test", "--edition=2024", str(doc), *args,
                  log=doc.parent.name+"-"+doc.stem+".log")
        check("1 passed; 0 failed; 0 ignored" in log, doc)
    print("18 module examples verified", flush=True)


def main():
    OUT.mkdir(exist_ok=True, parents=True)
    inputs()
    if sys.argv[1:] == ["--inputs"]:
        return
    check(not sys.argv[1:], "usage: python3 -B scripts/verify.py [--inputs]")
    run("cargo", "fmt", "--all", "--", "--check")
    run("cargo", "clippy", "--frozen", "--workspace", "--all-targets", "--", "-D", "warnings")
    run("cargo", "build", "--workspace", "--frozen")
    run("cargo", "doc", "--workspace", "--no-deps", "--frozen")
    run("./scripts/check_deps.sh")
    run("cargo", "build", "--frozen", "--release", "--workspace", "--examples")
    for name in ("core_counter", "hello_window", "sprites", "lane_demo"):
        check(os.access(ROOT/"target/release/examples"/name, os.X_OK), name)
    for mode in ([], ["--no-default-features"], ["--no-default-features", "--features", "egui"],
                 ["--no-default-features", "--features", "devtools"]):
        run("cargo", "build", "--frozen", "--release", "-p", "trellia", *mode)
    run("cargo", "build", "--frozen", "--release", "-p", "trellia-core")
    workspace()
    for name, script, count in (("e1-wake", "run", 10), ("e2-wake", "build", 2)):
        output = run(sys.executable, "-B", f"docs/baselines/{name}/{script}.py",
                     "test", log=name+".log")
        check(output.count(f"test result: ok. {count} passed; 0 failed; 0 ignored;") == 2, name)
        print(name, count, "passed in debug and release", flush=True)
    snippets()
    for folder in ("scripts", "docs/baselines"):
        for path in Path(folder).rglob("*.py"):
            compile(path.read_bytes(), str(path), "exec")
        for path in Path(folder).rglob("*.sh"):
            run("bash" if "bash" in path.read_text().splitlines()[0] else "zsh", "-n", str(path))
    for test in ("scripts/a2/test_summary.py", "scripts/test_texture_budget.py"):
        run(sys.executable, "-B", "-m", "unittest", "discover", "-s", str(Path(test).parent), "-p", Path(test).name)
    run("scripts/e5/verify.sh")
    run(sys.executable, "-B", "-c", "import sys; sys.path.insert(0,'scripts/a2'); import run; run.build()",
        env=dict(os.environ, TRELLIA_ASSETS=str(ROOT/"assets")))
    inputs()
    print("Stage 1 checks passed")


if __name__ == "__main__":
    main()
