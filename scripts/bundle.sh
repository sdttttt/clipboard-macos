#!/bin/bash
# 构建 ClipStack.app:release 编译 + 组装 bundle + ad-hoc 签名
set -euo pipefail
cd "$(dirname "$0")/.."

APP_NAME="ClipStack"
BIN="clipstack"
APP="build/${APP_NAME}.app"

cargo build --release

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/"$BIN" "$APP/Contents/MacOS/$BIN"
cp Info.plist "$APP/Contents/Info.plist"

codesign --force --sign - "$APP" 2>/dev/null || echo "warning: ad-hoc 签名失败"

echo "✅ $APP"
