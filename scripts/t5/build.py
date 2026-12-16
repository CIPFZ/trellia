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
