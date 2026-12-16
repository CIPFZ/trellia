"""在待测工作树根目录运行 python -B scripts/check_d1_dirs.py。
旧版对照在基线根目录用候选脚本的绝对路径，追加 --baseline。仅 Windows 结果算实机证据。
"""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import re
import subprocess
import tempfile

CARGO = ["cargo", "test", "--locked", "-p", "trellia-gfx", "--test", "d1_assets"]
# 7439403 的 26 个测试名，按字典序以 LF 连接（无尾换行）。
ORIGINAL = "d825128028405966d8837a87ed3d89fa647c484789a589ec0cb98f4f8f3a9846"


def run(out, name, args):
    cmd = CARGO + args
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    (out / f"{name}.log").write_bytes(result.stdout)
    return result.returncode, result.stdout.decode("utf-8", errors="replace")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", action="store_true")
    baseline = parser.parse_args().baseline
    os.environ.pop("RUST_TEST_THREADS", None)
    os.environ.pop("RUST_TEST_NOCAPTURE", None)
    os.environ["CARGO_TERM_COLOR"] = "never"
    Path("target").mkdir(exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="d1-", dir="target"))
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    with (out / "results.txt").open("w", encoding="utf-8") as log:
        def report(line):
            print(line, flush=True)
            print(line, file=log, flush=True)

        report(f"{platform.platform()} {revision} baseline={baseline} {out}")
        code, _ = run(out, "build", ["--no-run"])
        report(f"build exit={code}")
        if code:
            return 1
        failed = 0
        for mode, args in [("default", []), ("eight", ["--", "--test-threads=8"])]:
            for i in range(1, 21):
                name = f"{mode}-{i:02}"
                code, text = run(out, name, args)
                tests = re.findall(r"^test (\S+) \.\.\. (ok|FAILED|ignored)\s*$", text, re.M)
                old = sorted(n for n, _ in tests if not n.startswith("temp_roots::"))
                digest = hashlib.sha256("\n".join(old).encode()).hexdigest()
                errors = [n for n, status in tests if status != "ok"]
                count = len(tests)
                ok = (code == 0 and not errors and digest == ORIGINAL
                      and count == len(set(tests)) == (26 if baseline else 31)
                      and f"test result: ok. {count} passed; 0 failed; 0 ignored; "
                          "0 measured; 0 filtered out;" in text)
                failed += not ok
                report(f"{name} tests={count} failed_or_ignored={errors} exit={code} "
                       f"original26={digest == ORIGINAL} pass={ok}")
        report(f"failed_rounds={failed}/40")
        return int(failed != 0)


if __name__ == "__main__":
    raise SystemExit(main())
