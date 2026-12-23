#!/bin/sh
# 一次跑完全部測試：Rust、前端、Python。在 repo 根目錄執行。
set -e
cd "$(dirname "$0")/.."
npm run check
npm test
cargo test --workspace
cargo build --release -p pastes-core --bin pastes-cli
PASTES_CLI="${CARGO_TARGET_DIR:-target}/release/pastes-cli" python3 -m unittest scripts/test_pastes_daily.py
echo "全部通過"
