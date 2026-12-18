# ClipStack (mygo 版)

macOS 剪贴板历史工具,以 [egoist/mygo](https://github.com/egoist/mygo)(Go 桌面框架,原生 UI GPU 绘制)完全重写。旧版(Rust + gpui 混合架构)见 `clipboard-macos` 仓库,重写规划与决策记录见 `REWRITE-MYGO.md`。

## 功能

- 菜单栏常驻(LSUIElement/accessory),全局热键 **Option+V** 呼出毛玻璃面板
- 剪贴板变更自动捕获:文本/HTML/图片/文件列表;blake→sha256 内容去重 bump
- **选中即粘贴**:写回剪贴板后经 Swift helper 模拟 Cmd+V 直接粘贴回原前台 app
- 面板锚定:AX 光标插入点附近(需辅助功能权限),回退鼠标位置
- 搜索过滤、键盘导航(`↑↓`/`Enter`/`Esc`/`Cmd+1..9`/`Cmd+Backspace`/`Cmd+↑↓`)
- 500 条上限、10MB 单条上限、Concealed/Transient 保护内容跳过、pinned
- 旧版 redb 历史一键迁移

## 构建

```bash
./scripts/bundle.sh          # release + Swift helper + ad-hoc 签名 → build/ClipStack.app
./scripts/bundle.sh --e2e    # 带 automation 插件(调试)
go build -o build/clipstack-dev .   # dev 二进制(需 CLIPSTACK_HELPER 指向 helper 或用 bundle)
go test ./store/             # 存储层单测
```

依赖:Go 1.27.3+、Xcode CommandLineTools(swiftc)。纯 Go 无 cgo。

## 运行与授权

```bash
open -n --stderr /tmp/clipstack.log build/ClipStack.app
```

- **辅助功能权限**(系统设置 → 隐私与安全性 → 辅助功能):光标锚定与自动粘贴需要;未授权时首次使用自动弹授权引导,行为退化为仅写回剪贴板
- ad-hoc 签名每次重建 cdhash 变化,旧授权可能静默失效——「突然不能粘贴」先重勾权限
- 经 LaunchServices(`open`)启动与 Finder 双击行为一致;终端直跑会继承终端权限,掩盖未授权问题

数据:`~/Library/Application Support/ClipStack/history.bolt`(与旧版 `history.redb` 并存)。

## 旧版数据迁移

```bash
# 旧版库 → JSON(工具在 tools/redb-export,纯 Rust 无 gpui 依赖)
(cd tools/redb-export && cargo build)
pkill -f ClipStack   # 先退出占用库的实例
tools/redb-export/target/debug/redb-export \
  ~/Library/Application\ Support/ClipStack/history.redb /tmp/history-export.json

# 新版首启导入(仅当 bolt 库为空)
CLIPSTACK_IMPORT=/tmp/history-export.json open -n build/ClipStack.app
```

hash 统一重算为新算法,时间戳/使用计数/置顶保留;旧 TIFF 图片导入时转 PNG。

## 调试开关(平移旧版)

```bash
CLIPSTACK_DUMP=1        # 启动 dump 条目 + 捕获时打印格式/结果
CLIPSTACK_AUTOSHOW=1    # 启动 1.2s 后自动弹面板
CLIPSTACK_SEARCH=词     # 启动 2.5s 后注入搜索词
CLIPSTACK_HELPER=path   # helper 二进制路径(默认 bundle 内)
```

e2e 构建 + automation CLI:

```bash
./scripts/bundle.sh --e2e
MYGO_AUTOMATION=/tmp/cs.sock ./build/ClipStack.app/Contents/MacOS/clipstack &
go install github.com/egoist/mygo/plugins/automation/cmd/mygo-automation@v1.0.0-beta.14
mygo-automation open --socket /tmp/cs.sock
mygo-automation snapshot    # 元素树(选中/焦点/内容)
mygo-automation fill '@e1' '词'; mygo-automation key Return
```

## 架构

```
main.go              app 生命周期、热键注册、托盘、调试钩子
capture.go           Clipboard.OnChanged → 读格式 → 构造条目 → 入库
panel.go             面板视图(SearchField + 虚拟化 List + 键盘/锚定/写回)
trayicon.go          程序生成托盘图标 + 托盘菜单
store/               bbolt 持久层(hash 去重 bump、pinned、淘汰、迁移导入)
helper/ax.swift      Swift 辅助进程:AX 光标定位、模拟 Cmd+V、授权引导
helper/client.go     Go 侧 socket 客户端 + spawn
tools/redb-export/   旧版 redb → JSON 一次性迁移工具(Rust)
```

线程模型(mygo 与旧版 gpui 的根本差异):任意 goroutine 调框架 API 自动转发主线程等待,无 AppCell 重入/defer 时序陷阱;UI 状态用 signal,视图函数只跑一次。

## 与旧版的架构差异

| 旧版(Rust/gpui) | 新版(Go/mygo) |
|---|---|
| Swift 热键 helper + Unix socket 双进程 | `GlobalShortcut.Register`,进程消灭 |
| 手写 EntityInputHandler/IME(628 行) | `ui.SearchField` 原生 IME |
| window_ctl 手调 NSVisualEffectView/几何 | `WindowOptions{Panel, Frameless, Vibrancy}` |
| redb + bincode | bbolt + JSON(接口在 `store/` 内,M3 可换 sqlite+FTS) |
| 0.5s changeCount 轮询 | `Clipboard.OnChanged`(框架内部 250ms 轮询,等价) |
| Carbon 热键(swift helper)+ AX + CGEvent 三个 helper 职责 | helper 只剩 AX 定位 + Cmd+V 粘贴 |
