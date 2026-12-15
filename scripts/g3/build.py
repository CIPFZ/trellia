"""G3.7：在当前目录的检出离线构建探针副本，产物只写入该检出的 target/g3/probe。"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

here = Path(__file__).resolve().parent
root = Path.cwd()
out = root / "target/g3/probe"
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "build"))
env.pop("CARGO_BUILD_BUILD_DIR", None)
g3 = (root / "crates/trellia-animation/src/performer.rs").exists()

# 分配观察器：原函数放在独立 dylib，可执行文件链接单元内的请求才被记录。
cc = ["cc", "-O2", "-fno-builtin", here / "live.c"]
lib, obj = out / "liborigin.dylib", out / "live.o"
subprocess.run([*cc, "-DORIGIN", "-dynamiclib", "-o", lib], check=True)
subprocess.run([*cc, "-c", "-o", obj], check=True)
observe = ["-C", f"link-arg={obj}", "-C", f"link-arg={lib}"]

with tempfile.TemporaryDirectory(dir=out) as tmp:
    copy = Path(tmp)
    for name in ["Cargo.toml", "Cargo.lock"]:
        shutil.copyfile(root / name, copy / name)
    # 工作区成员需齐全才能解析；基线没有 tools 时跳过。
    for name in ["crates", "examples", "tools"]:
        if (root / name).is_dir():
            shutil.copytree(root / name, copy / name, copy_function=shutil.copy)
    shutil.copyfile(here / "anim.rs", copy / "crates/trellia-animation/src/main.rs")
    cmd = ["cargo", "rustc", "--frozen", "--release", "-p", "trellia-animation",
           "--bin", "trellia-animation", "--", "--check-cfg=cfg(g3)"]
    if g3:
        cmd += ["--cfg", "g3"]
    for name, flags in [("plain", []), ("alloc", observe)]:
        subprocess.run(cmd + flags, cwd=copy, env=env, check=True)
        shutil.copy(out / "build/release/trellia-animation", out / name)
    if g3:
        player = copy / "examples/character_player"
        shutil.copyfile(here / "open.rs", player / "src/g3open.rs")
        with (player / "Cargo.toml").open("a") as f:
            f.write('\n[[bin]]\nname = "g3open"\npath = "src/g3open.rs"\n')
        subprocess.run(["cargo", "rustc", "--frozen", "--release", "-p", "character_player",
                        "--no-default-features", "--bin", "g3open", "--", *observe],
                       cwd=copy, env=env, check=True)
        shutil.copy(out / "build/release/g3open", out / "open")
print("built", root.name, "g3" if g3 else "g2")
