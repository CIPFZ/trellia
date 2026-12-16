"""Release 工作台 CPU 帧，合成 60 Hz 输入，不计 GPU。所有产物留在 target/h1。"""
import csv
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT/"target/h1"
FOX = ROOT/"assets/demo/fox"


def fixtures(out):
    large = out/"100轨 狐狸"
    shutil.copytree(FOX, large)
    text = (large/"character.ron").read_text()
    header = text.split("    clips: [")[0]
    joints = "".join(f'        (id:{i},name:"关节 {i}",parent:Some(1)),\n' for i in range(4,101))
    header = header.replace("    joints: [", "    joints: [\n"+joints)
    tracks = []
    for j in range(1,101):
        keys = ",".join(f"(at:{k*72},value:{(k+j)%6/100:.2f})" for k in range(100))
        tracks.append(f"Rotation(joint:{j},keys:[{keys}])")
    text = header.replace('["interaction"]','[]')+'    clips:[(id:10,name:"密集",duration:7200,looping:true,tracks:['+','.join(tracks)+'])],\n)'
    (large/"character.ron").write_text(text)
    return large


def main():
    OUTPUT.mkdir(parents=True,exist_ok=True)
    out=Path(tempfile.mkdtemp(prefix="timing-",dir=OUTPUT))
    env=dict(os.environ,CARGO_BUILD_BUILD_DIR=str(ROOT/"target/a2-build"),TRELLIA_TIMING=str(out),
             TRELLIA_TIMING_INPUT=str(fixtures(out)))
    subprocess.run(["cargo","test","--frozen","--release","-p","trellia-animator","--bin","trellia-animator",
                    "--","--exact","desktop_tests::timeline_workload","--nocapture"],env=env,cwd=ROOT,check=True)
    rows=[]
    for file in sorted(out.glob("*.csv")):
        data=sorted(int(r[0])/1e6 for r in csv.reader(file.open()))
        assert len(data)==1800
        rows.append(dict(case=file.stem,frames=len(data),p50=data[899],p95=data[1709],p99=data[1781],
                         peak=data[-1],slow=sum(x>16.67 for x in data)))
    assert len(rows)==27
    (out/"summary.json").write_text(json.dumps(rows,indent=2))
    print(out,flush=True)


if __name__=="__main__":
    main()
