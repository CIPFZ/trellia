"""复用 E1 的构建器。库副本使用当前后端，测量模块换成 E2。"""
from pathlib import Path
import sys
import subprocess

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'e1-wake'))
import run as base

base.HERE = HERE
base.OUT = OUT = base.ROOT / "target/e2"


def build():
    return base.build("release", False)


if __name__ == "__main__":
    if sys.argv[1:] == ["test"]:
        for profile in ["debug", "release"]:
            subprocess.run([base.build(profile, True), "probe::checks::", "--test-threads=1",
                            "--nocapture"], check=True)
    else:
        build()
