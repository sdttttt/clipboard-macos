#!/bin/bash
# 组装 ClipStack.app:go build release + Swift helper + AppIcon + Info.plist + ad-hoc 签名
# 用法: ./scripts/bundle.sh [--e2e]   (--e2e 带 automation 插件,仅调试)
set -euo pipefail
cd "$(dirname "$0")/.."

TAGS=""
[[ "${1:-}" == "--e2e" ]] && TAGS="-tags e2e"

APP=build/ClipStack.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

echo "==> go build ${TAGS:+$TAGS }release"
# 直接产出进 bundle;可执行名与 Info.plist CFBundleExecutable 一致
go build ${TAGS} -trimpath -ldflags "-s -w" -o "$APP/Contents/MacOS/ClipStack" .

echo "==> swiftc helper(bundle 内同目录查找:helper.EnsureRunning)"
xcrun swiftc -O -o "$APP/Contents/MacOS/ClipStackHelper" helper/ax.swift

# AppIcon.icns:源 build/appicon-1024.png(scripts/make_icon.swift)→ iconset → iconutil。
# icns 属构建产物(gitignored),缺失时自动再生(CI fresh clone 同样走这里)。
if [[ ! -f build/AppIcon.icns ]]; then
    echo "==> 生成 AppIcon.icns(缺失,自动再生)"
    mkdir -p build
    xcrun swiftc -O -o build/make_icon scripts/make_icon.swift
    ./build/make_icon
    mkdir -p build/AppIcon.iconset
    sips -z 16 16     build/appicon-1024.png --out build/AppIcon.iconset/icon_16x16.png      >/dev/null
    sips -z 32 32     build/appicon-1024.png --out build/AppIcon.iconset/icon_16x16@2x.png   >/dev/null
    sips -z 32 32     build/appicon-1024.png --out build/AppIcon.iconset/icon_32x32.png      >/dev/null
    sips -z 64 64     build/appicon-1024.png --out build/AppIcon.iconset/icon_32x32@2x.png   >/dev/null
    sips -z 128 128   build/appicon-1024.png --out build/AppIcon.iconset/icon_128x128.png    >/dev/null
    sips -z 256 256   build/appicon-1024.png --out build/AppIcon.iconset/icon_128x128@2x.png >/dev/null
    sips -z 256 256   build/appicon-1024.png --out build/AppIcon.iconset/icon_256x256.png    >/dev/null
    sips -z 512 512   build/appicon-1024.png --out build/AppIcon.iconset/icon_256x256@2x.png >/dev/null
    sips -z 512 512   build/appicon-1024.png --out build/AppIcon.iconset/icon_512x512.png    >/dev/null
    sips -z 1024 1024 build/appicon-1024.png --out build/AppIcon.iconset/icon_512x512@2x.png >/dev/null
    iconutil -c icns build/AppIcon.iconset -o build/AppIcon.icns
fi
cp build/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp scripts/Info.plist "$APP/Contents/Info.plist"

echo "==> codesign (ad-hoc,--deep 连 helper 一并签)"
codesign --force --deep --sign - "$APP"

echo "==> 完成: $APP"
