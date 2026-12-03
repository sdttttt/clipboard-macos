#!/bin/bash
# 构建 ClipStack.app:release 编译 + Swift 热键 helper + 组装 bundle + ad-hoc 签名
set -euo pipefail
cd "$(dirname "$0")/.."

APP_NAME="ClipStack"
BIN="clipstack"
APP="build/${APP_NAME}.app"
HELPER="ClipStackHotkey"

# 与 .cargo/config.toml 保持一致,gpui build.rs 与 swiftc 都需要完整 Xcode
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"

cargo build --release

# 热键 helper(Swift;Rust 进程中 Carbon handler 不派发,详见 helper/hotkey.swift)
swiftc -O -o "build/$HELPER" helper/hotkey.swift

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/"$BIN" "$APP/Contents/MacOS/$BIN"
cp "build/$HELPER" "$APP/Contents/MacOS/$HELPER"
cp Info.plist "$APP/Contents/Info.plist"

# dev 运行(target/{debug,release}/clipstack)时同目录也能找到 helper
mkdir -p target/debug target/release
cp "build/$HELPER" target/release/"$HELPER"
cp "build/$HELPER" target/debug/"$HELPER"

codesign --force --deep --sign - "$APP" 2>/dev/null || echo "warning: ad-hoc 签名失败"

echo "✅ $APP"
