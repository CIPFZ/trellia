"""Instrument disposable source copies only. Cargo cache belongs to this checkout."""
import os
import shutil
from evidence import ROOT, HERE, require, run_log


def workspace(out, root=ROOT):
    src = out/'src'
    src.mkdir()
    for f in ['Cargo.toml','Cargo.lock']:
        shutil.copy(root/f, src/f)
    for d in ['crates','examples','tools','assets']:
        shutil.copytree(root/d, src/d, copy_function=shutil.copy)
    return src


def patch(path, old, new):
    text = path.read_text()
    require(text.count(old) == 1, f"expected one {old!r} in {path}")
    path.write_text(text.replace(old,new))


def include_test(path, name):
    head, tail = path.read_text().rstrip().rsplit('}',1)
    require(not tail and 'mod tests {' in head, path.name)
    path.write_text(head + (HERE/name).read_text() + '}\n')


def cargo(src, tag, *args, root=ROOT):
    cache = root/'target/t5-cache'
    env = dict(os.environ, CARGO_TARGET_DIR=str(cache), CARGO_BUILD_BUILD_DIR=str(cache/'build'))
    env.pop('TRELLIA_BLESS',None)
    return run_log(src.parent, tag, ['cargo',args[0],'--release','--frozen',*args[1:]],src,env=env)


def binary(src, name, root=ROOT):
    suffix = '.exe' if os.name == 'nt' else ''
    dest = src.parent/(name+suffix)
    shutil.copy(root/'target/t5-cache/release'/(name+suffix),dest)
    return dest


def packages(src, root=ROOT):
    player=src/'examples/character_player'
    shutil.copy(HERE/'packages.rs',player/'src/t5packages.rs')
    with (player/'Cargo.toml').open('a') as f:
        f.write('\n[[bin]]\nname="t5packages"\npath="src/t5packages.rs"\n')
    cargo(src,'g3-build','build','-p','character_player','--no-default-features','--bin','t5packages',root=root)
    return binary(src,'t5packages',root)
