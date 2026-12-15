"""ADR-035：在同一构建环境中逐字节比较固定 G2 与候选的旧入口。"""
from hashlib import sha256
import re
import shutil

from verify import checkout, git, require, revision

G2 = "812fbc99106ce2b3030072bdbfd36b5d4cc6ab22"
CRATE = "crates/trellia-animation"
TEST = CRATE + "/tests/g2_compat.rs"
SIZE = 45_593


def compare(mode, old, new):
    require(len(old) == len(new) == SIZE,
            f"{mode} 探针输出长度异常：G2={len(old)} G3={len(new)} 期望={SIZE} 字节")
    if old == new:
        return
    at = next(i for i, (a, b) in enumerate(zip(old, new)) if a != b)
    # 日志没有换行。用最近的采样、姿态、通知或错误用例标识定位。
    markers = re.finditer(rb"@-?\d+:\d+|s\d+|<\d+ -?\d+ \d+|#\d+(?:true|false)|!\w+", old)
    label = next((m.group().decode() for m in reversed(list(markers)) if m.start() <= at), "start")
    region = slice(max(0, at - 16), at + 17)
    raise ValueError(f"{mode} G2 逐位差异 {label} byte {at} (0-based): "
                     f"G2=0x{old[at]:02x} {old[region]!r} G3=0x{new[at]:02x} {new[region]!r}")


def probe(report, root, target, side, mode):
    dump = report.out / f"{side}-{mode}.bin"
    args = ["cargo", "test", "--frozen", "--manifest-path", str(root / "Cargo.toml"),
            "-p", "trellia-animation", "--test", "g2_compat"]
    if mode == "release":
        args.append("--release")
    try:
        report.run(report.root, *args, "--", "--exact", "g2_outputs_are_bit_identical",
                   target=target / side, extra={"G2_COMPAT_DUMP": str(dump)}, full_stdout=True)
    except RuntimeError as exc:
        raise RuntimeError(f"{mode} {side} 探针执行失败：{exc}") from exc
    if not dump.is_file():
        raise RuntimeError(f"{mode} {side} 探针未生成 {dump.name}")
    return dump.read_bytes()


def check(report):
    root = report.root
    with report.task("g2-reference") as item:
        revision(root, G2)
        item["reference"] = G2
    # 在临时检出中仅还原运行时代码。两边沿用候选清单、锁文件、工具链和同一份测试。
    with checkout(root, report.data["candidate"]) as old:
        git(old, "restore", "--source", G2, "--worktree", "--", CRATE + "/src")
        shutil.copyfile(root / TEST, old / TEST)
        for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", CRATE + "/Cargo.toml"):
            require((root / path).read_bytes() == (old / path).read_bytes(),
                    f"G2 对照的构建配置不一致：{path}")
        # 从同一目录启动 Cargo，继承相同工具链和配置。两个全新构建目录不共享产物。
        target = old.parent / "build"
        for mode in ("debug", "release"):
            with report.task("g2-" + mode) as item:
                reference = probe(report, old, target, "G2", mode)
                candidate = probe(report, root, target, "G3", mode)
                compare(mode, reference, candidate)
                item.update(identical_bytes=len(reference), sha256=sha256(reference).hexdigest())
                print(f"G2 {G2} → G3 {mode}: {len(reference)} identical bytes "
                      f"sha256={item['sha256']}", flush=True)
