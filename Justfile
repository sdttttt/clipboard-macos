# ClipStack 构建入口。无参数时列出任务:just
set shell := ["bash", "-c"]
set dotenv-load := false

# 列出所有任务
default:
    @just --list

# 完整构建:.app(release + Swift 热键 helper + ad-hoc 签名)
bundle:
    ./scripts/bundle.sh

# 构建并前台运行(日志直接可见;Cmd+Q 退出)
run: bundle
    ./build/ClipStack.app/Contents/MacOS/clipstack

# 构建并后台重启(日志 /tmp/clipstack.log,旧实例先清场)
restart: bundle
    -pkill -f "ClipStack.app/Contents/MacOS/clipstack"
    -pkill -f ClipStackHotkey
    sleep 0.3
    @nohup ./build/ClipStack.app/Contents/MacOS/clipstack > /tmp/clipstack.log 2>&1 &

# 仅编译 debug 版
build:
    cargo build

# 单元测试
test:
    cargo test

# 静态检查
lint:
    cargo clippy

# 格式化
fmt:
    cargo fmt

# 清理构建产物(含 .app 与 helper)
clean:
    cargo clean
    rm -rf build
