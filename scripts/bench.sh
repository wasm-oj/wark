#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if ! command -v hyperfine >/dev/null 2>&1; then
  echo "hyperfine is required but was not found in PATH"
  exit 1
fi

mkdir -p target/bench

if [[ ! -x target/release/wark ]]; then
  cargo build --release --features cli --locked
fi

RUNS="${RUNS:-20}"

hyperfine \
  --warmup 3 \
  --runs "$RUNS" \
  --export-markdown target/bench/hyperfine.md \
  'target/release/wark run --no-report -i "" wasm/empty.wasm' \
  'target/release/wark run --no-report -i "" wasm/random.wasm' \
  'target/release/wark run --no-report -i "" -c 10 wasm/sle.wasm || true'

echo "hyperfine results written to target/bench/hyperfine.md"
