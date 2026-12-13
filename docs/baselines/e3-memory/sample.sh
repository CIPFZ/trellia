#!/bin/zsh
# 在仓库根目录运行。新采样约需九分钟，另计离线构建时间。
set -eu
export CARGO_NET_OFFLINE=true
unset TRELLIA_BLESS
d=docs/baselines/e3-memory
out=${1:-target/e3/sample-$(date +%Y%m%d-%H%M%S)}
mkdir -p target/e3
mkdir "$out"
python3 -B scripts/verify.py --inputs
python3 -B scripts/a2/run.py "$out/a2"
python3 -B "$d/wait.py" "$out/wait"
python3 -B "$d/build.py"
python3 -B "$d/build.py" retain
python3 -B "$d/collect.py" "$out"
python3 -B "$d/report.py" "$out" >"$out/summary.txt"
cat "$out/summary.txt"
