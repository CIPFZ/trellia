"""E1 独立测试与测量。所有构建副本都留在 target/e1。"""
import ctypes as c
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = ROOT / "target/e1"
os.chdir(ROOT)
OUT.mkdir(parents=True, exist_ok=True)
os.environ["TRELLIA_ASSETS"] = str(ROOT / "assets")


def build(profile, test, native=False):
    # 私有窗口入口。原样复制源树，库根文件末尾只接入测试或独立入口。
    src = OUT / "copy/crates/trellia-egui/src"
    shutil.copytree("crates/trellia-egui/src", src, dirs_exist_ok=True)
    shutil.copytree("crates/trellia-gfx/tests/d1_assets", src.parents[1] / "trellia-gfx/tests/d1_assets",
                    dirs_exist_ok=True)
    lib = src / "lib.rs"
    with lib.open("a") as f:
        module = "native.rs" if native else "probe.rs"
        f.write(f'\n#[path = "{HERE / module}"] mod probe;\n')
        if not test:
            f.write('fn main() { probe::measure(); }\n')
    cargo = ["cargo", "--config", f"build.build-dir='{ROOT}/target/a2-build'",
             "build", "--frozen", "-p", "lane_demo", "--message-format=json-render-diagnostics"]
    output = OUT / (("test-" + profile) if test else "measure")
    if native:
        output = OUT / "native"
    cmd = ["rustc", "--edition=2024", "--crate-name", "e1", lib, "-o", output, "-Dwarnings"]
    if test:
        cmd.append("--test")
    if profile == "release":
        cargo.append("--release")
        cmd.append("-O")
    names = set("eframe egui trellia_audio trellia_scene trellia_gfx trellia_assets trellia_core "
                "rodio log env_logger anyhow lane_demo".split())
    paths = set()
    for line in sp.check_output(cargo, text=True).splitlines():
        row = json.loads(line)
        if row["reason"] != "compiler-artifact":
            continue
        name = row["target"]["name"]
        for path in map(Path, row["filenames"]):
            if path.suffix in (".rlib", ".dylib"):
                paths.add(path.parent)
                if name in names:
                    cmd.extend(["--extern", f"{name}={path}"])
    for path in sorted(paths):
        cmd.extend(["-L", f"dependency={path}"])
    sp.run(cmd, check=True, env=dict(os.environ, CARGO_MANIFEST_DIR=str(ROOT / "crates/trellia-egui")))
    return output


def desktop():
    cg = c.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    count = c.c_uint32()
    status = cg.CGGetActiveDisplayList(0, None, c.byref(count))
    main = cg.CGMainDisplayID()
    print("CGGetActiveDisplayList", status, "active", count.value, "main", main, flush=True)
    if not count.value and not main:
        # 只对无显示器的会话进行有界启动探测。
        try:
            sp.run(["target/release/examples/sprites", "--count", "1000"],
                   env=dict(os.environ, RUST_LOG="eframe=debug,trellia=info"), timeout=5, check=True)
        except sp.TimeoutExpired:
            print("probe timeout 5s")


if __name__ == "__main__":
    if sys.argv[1] == "desktop":
        desktop()
    elif sys.argv[1] == "test":
        for p in sys.argv[2:] or ["debug", "release"]:
            sp.run([build(p, True), "probe::", "--nocapture", "--test-threads=1"], check=True)
    elif sys.argv[1] == "native":
        build("release", False, True)
    elif sys.argv[1] == "build":
        build("release", False)
    else:
        raise SystemExit("test [debug|release] / desktop / build / native")
