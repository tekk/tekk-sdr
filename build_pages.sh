#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

echo "[TekkSDR] Building WebAssembly release bundle..."
./build.sh

echo "[TekkSDR] Assembling Cloudflare Pages output in ./dist (product site at / + live app at /demo)..."
rm -rf dist
mkdir -p dist/demo

cp -a site/. dist/
cp -a web/. dist/demo/
cp -a site/favicon.svg dist/demo/favicon.svg

echo "[TekkSDR] Cloudflare Pages bundle ready in ./dist:"
du -sh dist dist/demo dist/demo/pkg
