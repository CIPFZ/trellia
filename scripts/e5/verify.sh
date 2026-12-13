#!/bin/zsh
set -eu
cd "${0:A:h}/../.."
python3 -B scripts/e5/test_report.py
python3 -B scripts/e5/test_retry.py
rustfmt --edition 2024 --check scripts/e5/probe.rs
