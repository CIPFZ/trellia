"""从指定检出根目录离线构建。只给副本增加容量读取和独立测量入口。"""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
root = Path.cwd()
out = root / "target/p2"
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "build"))
env.pop("CARGO_BUILD_BUILD_DIR", None)

with tempfile.TemporaryDirectory(dir=out) as tmp:
    copy = Path(tmp)
    for name in ["Cargo.toml", "Cargo.lock"]:
        shutil.copyfile(root / name, copy / name)
    for name in ["crates", "examples"]:
        shutil.copytree(root / name, copy / name, copy_function=shutil.copy)
    # 不同入口共用探针自己的依赖缓存，强制重新链接本次源码副本。
    subprocess.run(["cargo", "clean", "--release", "--frozen", "-p", "trellia-gfx",
                    "-p", "trellia-egui", "-p", "trellia-assets"], cwd=copy, env=env, check=True)
    if sys.argv[1:] == ["--window"]:
        shutil.copyfile(here / "window.rs", copy / "crates/trellia-egui/src/main.rs")
        subprocess.run(["cargo", "build", "--frozen", "--release", "-p", "trellia-egui",
                        "--bin", "trellia-egui"], cwd=copy, env=env, check=True)
        shutil.copy(out / "build/release/trellia-egui", out / "window")
        sys.exit(0)
    draw = copy / "crates/trellia-gfx/src/draw.rs"
    updated = "replace_images(" in (copy / "crates/trellia-assets/src/handle.rs").read_text()
    with draw.open("a") as f:
        f.write("\nimpl DrawList { #[doc(hidden)] pub fn capacity(&self)->usize "
                "{ self.cmds.capacity() } }\n")
    shutil.copyfile(here / "probe.rs", copy / "crates/trellia-egui/src/main.rs")
    shutil.copyfile(here / "life.rs", copy / "crates/trellia-egui/src/life.rs")
    cmd = ["cargo", "rustc", "--frozen", "--release", "-p", "trellia-egui",
           "--bin", "trellia-egui", "--", "--check-cfg=cfg(p2,focus)"]
    if updated:
        cmd += ["--cfg", "p2"]

    def build(name, flags):
        subprocess.run(cmd + flags, cwd=copy, env=env, check=True)
        shutil.copy(out / "build/release/trellia-egui", out / name)

    if sys.argv[1:] == ["--focus"]:
        build("focus", ["--cfg", "focus"])
        sys.exit(0)
    build("plain", [])
    # 复用 E3 的独立链接观察器，计时进程不链接观察器。
    cc = ["cc", "-O2", "-fno-builtin", root / "docs/baselines/e3-memory/events.c"]
    lib = out / "liborigin.dylib"
    obj = out / "events.o"
    subprocess.run([*cc, "-DORIGIN", "-dynamiclib", "-o", lib], check=True)
    subprocess.run([*cc, "-c", "-o", obj], check=True)
    build("alloc", ["-C", f"link-arg={obj}", "-C", f"link-arg={lib}"])
