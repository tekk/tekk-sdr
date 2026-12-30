#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
echo "[TekkSDR] Building static WebAssembly bundle into web/pkg..."
rm -rf web/pkg/snippets
wasm-pack build --target web --release --out-dir web/pkg
rm -f web/pkg/.gitignore

BUILD_HASH="$(sha256sum web/pkg/tekksdr_bg.wasm web/pkg/tekksdr.js web/pkg/snippets/*/inline0.js | sha256sum | cut -c1-12)"
sed -E -i \
    -e "s|(from ['\"]\.\/snippets\/[^'\"]+\/inline0\.js)(\?v=[0-9a-f]+)?(['\"])|\1?v=${BUILD_HASH}\3|g" \
    -e "s|(new URL\(['\"]tekksdr_bg\.wasm)(\?v=[0-9a-f]+)?(['\"])|\1?v=${BUILD_HASH}\3|g" \
    web/pkg/tekksdr.js
sed -E -i \
    -e "s|(\./pkg/tekksdr\.js)(\?v=[0-9a-f]+)?|\1?v=${BUILD_HASH}|g" \
    web/index.html

echo "[TekkSDR] Build complete (asset revision v=${BUILD_HASH}). Run './server.py' (or serve './web' with any static HTTP server)."
