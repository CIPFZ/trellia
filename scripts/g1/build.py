"""从指定检出根目录离线构建。只给副本增加容量读取和独立测量入口。"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

here = Path(__file__).resolve().parent
root = Path.cwd()
out = root / "target/g1"
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "build"))
env.pop("CARGO_BUILD_BUILD_DIR", None)

with tempfile.TemporaryDirectory(dir=out) as tmp:
    copy = Path(tmp)
    for name in ["Cargo.toml", "Cargo.lock"]:
        shutil.copyfile(root / name, copy / name)
    # Animator 加入工作区后 Cargo 要求副本含全部成员。保留早期无 tools 的 G1 对照。
    for name in ["crates", "examples"]:
        shutil.copytree(root / name, copy / name, copy_function=shutil.copy)
    if (root / "tools/animator").is_dir():
        shutil.copytree(root / "tools/animator", copy / "tools/animator", copy_function=shutil.copy)
    draw = copy / "crates/trellia-gfx/src/draw.rs"
    affine = "pub fn affine(" in draw.read_text()
    with draw.open("a") as f:
        f.write("\nimpl DrawList { #[doc(hidden)] pub fn capacity(&self)->usize "
                "{ self.cmds.capacity() } }\n")
    shutil.copyfile(here / "probe.rs", copy / "crates/trellia-egui/src/main.rs")
    cmd = ["cargo", "rustc", "--frozen", "--release", "-p", "trellia-egui",
           "--bin", "trellia-egui", "--", "--check-cfg=cfg(g1)"]
    if affine:
        cmd += ["--cfg", "g1"]

    def build(name, flags):
        subprocess.run(cmd + flags, cwd=copy, env=env, check=True)
        shutil.copy(out / "build/release/trellia-egui", out / name)

    build("plain", [])
    # 复用 E3 的独立链接观察器，计时进程不链接观察器。
    cc = ["cc", "-O2", "-fno-builtin", root / "docs/baselines/e3-memory/events.c"]
    lib = out / "liborigin.dylib"
    obj = out / "events.o"
    subprocess.run([*cc, "-DORIGIN", "-dynamiclib", "-o", lib], check=True)
    subprocess.run([*cc, "-c", "-o", obj], check=True)
    build("alloc", ["-C", f"link-arg={obj}", "-C", f"link-arg={lib}"])
