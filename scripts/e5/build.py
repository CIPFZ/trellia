"""只在 target 中导出、构建和装配测量副本。"""
import difflib
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BASE = "24c4d712ff3c157dad12ac7d50836476e699b8fa"
PARTS = ("Cargo.toml","Cargo.lock","rust-toolchain.toml","crates","examples","assets","tests")
VERSIONS = ("base","current")
PROGRAMS = ("sprites","lane_demo")
LIB = Path("crates/trellia-egui/src/lib.rs")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def save(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False)+"\n")


def manifest(root):
    files = []
    for part in PARTS:
        path = root/part
        require(path.exists(), part)
        for p in sorted(path.rglob("*")) if path.is_dir() else [path]:
            require(not p.is_symlink(), f"不复制符号链接 {p}")
            if p.is_file():
                files.append(p.relative_to(root))
    return {str(f):sha(root/f) for f in files}


def verify_inputs():
    sp.run([sys.executable, "-B", "scripts/verify.py", "--inputs"], cwd=ROOT, check=True)


def source(out, label):
    return out/label/"src"


def exe(out, label, program, measured):
    return out/label/("probe" if measured else "stock")/program


def prepare(out):
    verify_inputs()
    out.mkdir(parents=True, exist_ok=False)
    for v in VERSIONS:
        src = source(out,v)
        src.mkdir(parents=True)
        if v=="base":
            data=sp.check_output(["git","archive","--format=tar",BASE,*PARTS],cwd=ROOT)
            sp.run(["tar","-xf","-","-C",src],input=data,check=True)
        else:
            current=manifest(ROOT)
            for name in current:
                dest=src/name
                dest.parent.mkdir(exist_ok=True,parents=True)
                shutil.copyfile(ROOT/name,dest)
            require(manifest(src)==current,"完整工作树拷贝")
        files=manifest(src)
        text="".join(f"{h}  {k}\n" for k,h in sorted(files.items()))
        (out/f"{v}.sha256").write_text(text)
        for rel in ("Cargo.lock","tests/golden/lane_demo_seed42.snap"):
            require(files[rel]==sha(ROOT/rel),rel)
    a,b=[manifest(source(out,v)) for v in VERSIONS]
    assets={k:h for k,h in a.items() if k.startswith("assets/")}
    require(len(assets)==10 and assets=={k:h for k,h in b.items() if k.startswith("assets/")},"素材不一致")
    tracked=set(sp.check_output(["git","ls-files","-z"],cwd=ROOT).decode().split("\0"))
    save(out/"inputs.json",dict(base=BASE,base_count=len(a),current_count=len(b),
         untracked=sorted(set(b)-tracked),assets=assets,
         tools={k:sp.check_output(cmd,text=True,cwd=ROOT).strip() for k,cmd in
                [("rust",["rustc","-Vv"]),("cargo",["cargo","-V"]),("cc",["cc","--version"])]}))


def cargo(out,v,measured):
    work=out/v
    src=work/"measured" if measured else source(out,v)
    name="probe" if measured else "stock"
    dest=work/name
    dest.mkdir(exist_ok=True)
    # 每版有独立缓存，仅同版的两次构建复用第三方依赖。
    cmd=["cargo","--config",f"build.build-dir='{work}/build'","build","--frozen","--release",
         "--target-dir",str(work/"target"),"-p","sprites","-p","lane_demo","--examples"]
    print("building",v,name,flush=True)
    with (out/f"{v}-{name}.log").open("w") as log:
        sp.run(cmd,cwd=src,stdout=log,stderr=sp.STDOUT,check=True,env=dict(os.environ,CARGO_NET_OFFLINE="true"))
    for program in PROGRAMS:
        binary=work/"target/release/examples"/program
        shutil.copy2(binary,dest/program)
        require((b"TRELLIA_E5_" in binary.read_bytes())==measured,"测量标记不符")
    save(out/f"{v}-{name}.json",dict(command=cmd,cwd=str(src),binaries={p:sha(dest/p) for p in PROGRAMS}))


if __name__=="__main__":
    folder=Path(sys.argv[1]).resolve()
    prepare(folder)
    for version in VERSIONS:
        cargo(folder,version,False)


def workloads(out,v):
    src=source(out,v)
    cmd=json.loads((out/f"{v}-stock.json").read_text())["command"][:-1]+["--message-format=json-render-diagnostics"]
    flags=[]
    paths=set()
    for line in sp.check_output(cmd,cwd=src,text=True).splitlines():
        msg=json.loads(line)
        if msg["reason"]!="compiler-artifact":
            continue
        for path in map(Path,msg["filenames"]):
            if path.suffix in (".rlib",".dylib"):
                paths.add(path.parent)
                name=msg["target"]["name"]
                if name in ("trellia",*PROGRAMS):
                    flags.extend(["--extern",f"{name}={path}"])
    for path in sorted(paths):
        flags.extend(["-L",f"dependency={path}"])
    test=out/v/"workloads"
    sp.run(["rustc","--edition=2024","-O","--test",ROOT/"scripts/a2/headless.rs",*flags,"-o",test],cwd=src,check=True)
    with (out/f"{v}-assets.log").open("w") as log:
        sp.run([test],cwd=out/v,env=dict(os.environ,TRELLIA_ASSETS=str(src/"assets")),
               stdout=log,stderr=sp.STDOUT,check=True)


def instrument(out,v):
    src=source(out,v)
    tmp=out/v/"measured"
    if not tmp.exists():
        shutil.copytree(src,tmp)
    lib=tmp/LIB
    audio=lib.with_name("audio.rs")
    def single(content,a,b):
        require(content.count(a)==1,a)
        return content.replace(a,b)
    data=(src/LIB).read_text()
    origin="backend" if v=="current" else "EguiApp::new(app, title)"
    data=single(data,f"Ok(Box::new({origin}))",f"Ok(Box::new(e5::Probe::new({origin}, cc.gl.is_some())))")
    anchor="    let (w, h) = cfg.initial_window_px;"
    data=single(data,anchor,'''    e5::configure(&mut app);
    if std::env::var_os("TRELLIA_E5_DRY").is_some() {
        e5::dry(app, cfg.title);
        return Ok(());
    }
'''+anchor)
    lib.write_text(data+"\nmod e5;\n")
    audio_src=(src/LIB.with_name("audio.rs")).read_text()
    marker="let device = match rodio::DeviceSinkBuilder::open_default_sink() {"
    data=single(audio_src,marker,'let device = if std::env::var_os("TRELLIA_E5_DRY").is_some() { None } else { match rodio::DeviceSinkBuilder::open_default_sink() {')
    pos=data.index("\n        };",data.index("let device = if"))
    audio.write_text(data[:pos]+"\n        }"+data[pos:])
    shutil.copyfile(HERE/"probe.rs",lib.with_name("e5.rs"))
    hook=lib.parents[1]/"build.rs"
    require(not (src/hook.relative_to(tmp)).exists(),"unexpected build.rs")
    cfg='println!("cargo::rustc-cfg=e5_current");' if v=="current" else ''
    hook.write_text('//! E5 measurement build.\nfn main(){println!("cargo::rustc-check-cfg=cfg(e5_current)");'+cfg+'}\n')
    changed={str(f.relative_to(tmp)) for f in (lib,audio,hook,lib.with_name("e5.rs"))}
    a,b=manifest(src),manifest(tmp)
    require({k for k in set(a)|set(b) if a.get(k)!=b.get(k)}==changed, "测量副本范围")
    with (out/f"{v}.diff").open("w") as f:
        for name in sorted(changed):
            if name.endswith("/e5.rs"):
                continue
            old=(src/name).read_text() if (src/name).exists() else ""
            f.writelines(difflib.unified_diff(old.splitlines(True),(tmp/name).read_text().splitlines(True),
                                             fromfile="a/"+name,tofile="b/"+name))
    save(out/f"{v}-hooks.json",{k:b[k] for k in sorted(changed)})
    cargo(out,v,True)
