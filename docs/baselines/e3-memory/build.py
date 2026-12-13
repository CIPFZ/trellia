"""只在 target/e3 构建，探针不进入 Cargo 工作区。"""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OUT = ROOT / "target/e3"
os.chdir(ROOT)
os.environ["TRELLIA_ASSETS"] = str(ROOT / "assets")
OUT.mkdir(parents=True, exist_ok=True)


def capacity_copy():
    tmp = OUT / "capacity"
    tmp.mkdir(exist_ok=True)
    for name in ["Cargo.toml", "Cargo.lock"]:
        shutil.copyfile(name, tmp / name)
    for name in ["crates", "examples"]:
        shutil.copytree(name, tmp / name, dirs_exist_ok=True)
    # 副本中仅追加对现有 Vec 的只读观察，不插入计时或分配路径。
    for name, ty, field, method in [
        ("core/src/world", "CommandBuffer", "cmds", "ecs"),
        ("gfx/src/draw", "DrawList", "cmds", "draw"),
        ("scene/src/lib", "SceneCommands", "0", "scene"),
        ("audio/src/lib", "AudioQueue", "requests", "queue"),
        ("headless/src/lib", "HeadlessRunner", "last_draw_list", "snapshot"),
        ("headless/src/lib", "HeadlessRunner", "audio_log", "log"),
    ]:
        with (tmp / f"crates/trellia-{name}.rs").open("a") as f:
            f.write(f'\nimpl {ty} {{ #[doc(hidden)] pub fn e3_{method}(&self) -> (usize,usize) '
                    f'{{ (self.{field}.len(),self.{field}.capacity()) }} }}\n')
    with (tmp / "crates/trellia-core/src/world.rs").open("a") as f:
        f.write('\nimpl CommandBuffer { #[doc(hidden)] pub fn e3_stride(&self) -> usize '
                '{ std::mem::size_of::<Command>() } }\n')
    return tmp


def build(capacity=False):
    root = capacity_copy() if capacity else ROOT
    cargo = ["cargo"]
    if capacity:
        cargo += ["--config", f"build.build-dir='{OUT}/cargo-build'"]
    else:
        cargo += ["--config", f"build.build-dir='{ROOT}/target/a2-build'"]
    cargo += ["build", "--release", "--frozen", "-p", "sprites", "-p", "lane_demo",
              "--message-format=json-render-diagnostics"]
    src = OUT / ("retain-src" if capacity else "alloc-src")
    shutil.copytree(root / "crates/trellia-egui/src", src, dirs_exist_ok=True)
    module = "retain" if capacity else "alloc"
    lib = src / "lib.rs"
    with lib.open("a") as f:
        f.write(f'\n#[path="{HERE / (module + ".rs")}"] mod probe;\nfn main(){{probe::run()}}\n')
    cmd = ["rustc", "--edition=2024", "-O", "-Dwarnings", "--crate-name", "e3", lib]
    names = set("eframe egui trellia_audio trellia_scene trellia_gfx trellia_assets trellia_core "
                "trellia_headless rodio log env_logger anyhow lane_demo sprites".split())
    paths = set()
    for line in sp.check_output(cargo, cwd=root, text=True).splitlines():
        row = json.loads(line)
        if row["reason"] != "compiler-artifact":
            continue
        for path in map(Path, row["filenames"]):
            if path.suffix in (".rlib", ".dylib"):
                paths.add(path.parent)
                name = row["target"]["name"]
                if name in names:
                    cmd.extend(["--extern", f"{name}={path}"])
    for path in sorted(paths):
        cmd.extend(["-L", f"dependency={path}"])
    env = dict(os.environ, CARGO_MANIFEST_DIR=str(root / "crates/trellia-egui"))
    if not capacity:
        sp.run([*cmd, "-o", OUT / "plain"], env=env, check=True)
        cc = ["cc", "-O2", "-Wall", "-Wextra", "-Werror", "-fno-builtin", HERE / "events.c"]
        lib = OUT / "liborigin.dylib"
        obj = OUT / "events.o"
        sp.run([*cc, "-DORIGIN", "-dynamiclib", "-o", lib], check=True)
        sp.run([*cc, "-c", "-o", obj], check=True)
        cmd += ["-C", f"link-arg={obj}", "-C", f"link-arg={lib}"]
    sp.run([*cmd, "-o", OUT / module], env=env, check=True)


if __name__ == "__main__":
    build(sys.argv[1:] == ["retain"])
