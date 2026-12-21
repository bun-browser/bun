#!/usr/bin/env bash
# Builds Bam for Linux (X11/XWayland) and packages the installers.
#
# Prerequisites on the build machine (Ubuntu/Debian example):
#   sudo apt install build-essential cmake ninja-build pkg-config \
#     libgtk-3-dev libnss3-dev libx11-dev libxcb1-dev libxcomposite-dev \
#     libxdamage-dev libxrandr-dev libxkbcommon-dev libgbm-dev libasound2-dev \
#     libatk1.0-dev libatk-bridge2.0-dev libcups2-dev libpango1.0-dev \
#     libcairo2-dev libdrm-dev libexpat1-dev libxfixes-dev libxext-dev \
#     libxshmfence-dev dpkg-dev rpm curl tar nodejs npm
# Rust stable (rustup) is also required. The first build downloads the CEF
# 156 Linux binary distribution and compiles its C++ wrapper (needs ~10 GB
# free disk and network access).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

for tool in cargo node npm tar curl; do
  if ! command -v "${tool}" >/dev/null 2>&1; then
    echo "missing required tool: ${tool}" >&2
    exit 1
  fi
done

echo "==> Tor Expert Bundle"
bash scripts/fetch-tor.sh

if [[ "${SKIP_UI:-0}" != "1" ]]; then
  echo "==> UI build"
  (cd ui && npm install --no-audit --no-fund && npm run build)
fi

echo "==> Rust + bundle (CEF Linux, X11)"
cargo run -p bam-xtask -- bundle --release

echo "==> Packaging (run / deb / rpm / AppImage)"
bash scripts/package-linux.sh

echo "Done. Installers are in ${ROOT}/dist/linux"
