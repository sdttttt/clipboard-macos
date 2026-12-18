# ClipStack(Go/mygo 版)构建入口。无参数时列出任务:just
set shell := ["bash", "-c"]
set dotenv-load := false

# 列出所有任务
default:
    @just --list

# Swift helper 单独编译(AX 光标定位 + 模拟 Cmd+V)
helper:
    mkdir -p build
    xcrun swiftc -O -o build/ClipStackHelper helper/ax.swift

# dev 二进制(前台快速迭代用;helper 一并备好)
build: helper
    go build -o build/clipstack-dev .
    @echo "build/clipstack-dev ✓"

# 完整构建:.app(release + Swift helper + ad-hoc 签名)
bundle:
    ./scripts/bundle.sh

# e2e 构建(带 automation 插件,配 mygo-automation 驱动验证)
bundle-e2e:
    ./scripts/bundle.sh --e2e

# dev 版前台运行(日志直接可见;helper 经 CLIPSTACK_HELPER 就地取用)
run-dev: build
    CLIPSTACK_HELPER=build/ClipStackHelper ./build/clipstack-dev

# 构建并前台运行 .app(与真实 bundle 行为一致;Ctrl-C 退出)
run: bundle
    ./build/ClipStack.app/Contents/MacOS/clipstack

# 清场:杀掉所有 ClipStack 进程(bbolt 锁释放需 ~1.5s,再启动前等一下)
kill:
    -pkill -f "ClipStack.app"
    -pkill -f clipstack-dev
    -pkill -f ClipStackHelper

# 构建并后台重启(LaunchServices 启动 = 与 Finder 双击同路径;日志 /tmp/clipstack.log)
restart: bundle
    -just kill
    sleep 1.5
    @open -n --stderr /tmp/clipstack.log build/ClipStack.app
    @sleep 2 && tail -5 /tmp/clipstack.log

# 同 restart,但带调试开关(捕获日志)
debug: bundle
    -just kill
    sleep 1.5
    @CLIPSTACK_DUMP=1 open -n --stderr /tmp/clipstack.log build/ClipStack.app
    @sleep 2 && tail -5 /tmp/clipstack.log

# e2e 后台启动 + automation CLI 就绪(自动化验证面板交互)
e2e: bundle-e2e
    -just kill
    sleep 1.5
    @MYGO_AUTOMATION=/tmp/cs.sock nohup ./build/ClipStack.app/Contents/MacOS/clipstack > /tmp/clipstack-e2e.log 2>&1 &
    @sleep 3 && mygo-automation open --socket /tmp/cs.sock && mygo-automation snapshot

# 查看运行日志
log:
    @tail -f /tmp/clipstack.log

# 单元测试(store 层等)
test:
    go test ./...

# 静态检查
lint:
    go vet ./...

# 格式化
fmt:
    gofmt -w .

# fmt + lint + test 一把过(提交前)
check: fmt lint test
    @echo "全部通过 ✓"

# 旧版 redb 历史导出为 JSON(供 CLIPSTACK_IMPORT 迁移;会先杀运行中的实例释放库锁)
export-history out="/tmp/history-export.json":
    cd tools/redb-export && DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo build
    -just kill
    sleep 1
    ./tools/redb-export/target/debug/redb-export "$HOME/Library/Application Support/ClipStack/history.redb" {{out}}
    @echo "导入: CLIPSTACK_IMPORT={{out}} open -n build/ClipStack.app(仅当 history.bolt 为空时生效)"

# 清理构建产物(含 .app 与 helper;不动历史数据)
clean:
    rm -rf build
    -rm -rf tools/redb-export/target
