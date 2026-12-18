#!/bin/bash
# 组装 ClipStack.app:go build release + Swift helper + Info.plist + ad-hoc 签名
# 用法: ./scripts/bundle.sh [--e2e]   (--e2e 带 automation 插件,仅调试)
set -euo pipefail
cd "$(dirname "$0")/.."

TAGS=""
[[ "${1:-}" == "--e2e" ]] && TAGS="-tags e2e"

echo "==> go build ${TAGS:+$TAGS }release"
go build ${TAGS} -trimpath -ldflags "-s -w" -o build/clipstack .

echo "==> swiftc helper"
xcrun swiftc -O -o build/ClipStackHelper helper/ax.swift

APP=build/ClipStack.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp Info.plist "$APP/Contents/"
cp build/clipstack "$APP/Contents/MacOS/clipstack"
cp build/ClipStackHelper "$APP/Contents/MacOS/ClipStackHelper"
# dev 调试:helper 也放 target 同级目录,便于脱离 bundle 运行
cp build/ClipStackHelper build/clipstack-helper-standalone 2>/dev/null || true

echo "==> codesign (ad-hoc)"
codesign --force --deep --sign - "$APP"

echo "==> 完成: $APP"
