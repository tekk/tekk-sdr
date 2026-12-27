#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
echo "[TekkSDR] Building static WebAssembly bundle into web/pkg..."
wasm-pack build --target web --release --out-dir web/pkg
rm -f web/pkg/.gitignore
echo "[TekkSDR] Build complete. Run './server.py' (or serve './web' with any static HTTP server)."
