#!/bin/zsh
# 独立的 E5 工具，所有产物均在 target/e5 新目录。
set -eu
cd "${0:A:h}/../.."
export CARGO_NET_OFFLINE=true
unset TRELLIA_BLESS
if [[ "$(uname -s)" != Darwin ]]; then
 echo "设备计数器入口仅支持 macOS。" >&2
 exit 1
fi
echo 'E5 将运行隔离的 Release 窗口，保留当前音量。自动组无需点击，请保持窗口在前台，不要最小化。'
python3 -B scripts/e5/run.py "$@"
