# ClipStack

macOS 剪贴板历史工具。原生 UI(GPU 绘制)、单二进制 + 小型 Swift helper,基于 [egoist/mygo](https://github.com/egoist/mygo)(Go 桌面框架)实现。前身是 Rust/gpui 混合架构,2026-12 用 mygo 完全重写(旧版只在 git 历史)。

**Option+V 呼出毛玻璃面板 → 搜索历史 → 回车写回剪贴板并自动粘贴。**

## 功能

- 菜单栏常驻(不进 Dock/app 切换器),全局热键 **Option+V** 呼出面板
- 剪贴板变更自动捕获:文本 / HTML / 图片 / 文件列表;sha256 内容去重(重复复制置顶并计数)
- **选中即粘贴**:写回剪贴板后自动向前台 app 发送 Cmd+V,内容直接落到光标处
- 面板锚定:优先输入光标插入点附近(AX),回退鼠标位置;失焦自动隐藏
- 搜索过滤;键盘导航:`↑↓` 选择、`Enter` 粘贴、`Esc` 隐藏、`Cmd+1..9` 直选、`Cmd+Backspace` 删除
- 图片条目:行内缩略图;选中图片或长文本时,面板旁自动弹出**详情预览窗**(图片大图 / 文本全文可滚动,不抢键盘)
- 隐私与限额:Concealed/Transient(密码管理器等)内容跳过;500 条上限、单条 10MB 上限,超限自动淘汰最旧
- 托盘图标:左键呼出面板,右键菜单(显示面板 / 退出)

## 构建与运行

```bash
just            # 列出全部任务
just bundle     # 构建 build/ClipStack.app(release + helper + ad-hoc 签名)
just restart    # 构建并后台重启(LaunchServices 路径,日志 /tmp/clipstack.log)
just check      # gofmt + go vet + go test
just run-dev    # dev 二进制前台运行,快速迭代
just clean      # 清理构建产物
```

不使用 just 时:`./scripts/bundle.sh [--e2e]`、`go test ./...`。

依赖:Go 1.27.3+(纯 Go 无 cgo)、Xcode CommandLineTools(swiftc 编译 helper)。

首次使用请在 **系统设置 → 隐私与安全性 → 辅助功能** 中授权 ClipStack(光标锚定与自动粘贴需要;未授权时首次粘贴会弹出引导,行为退化为仅写回剪贴板)。注意 ad-hoc 签名每次重建后 cdhash 变化,旧授权可能静默失效——「突然不能粘贴」先重勾权限。

数据文件:`~/Library/Application Support/ClipStack/history.bolt`。

## 调试

```bash
just debug               # 后台重启 + CLIPSTACK_DUMP=1(启动 dump + 捕获日志)
just e2e                 # e2e 构建 + automation CLI 会话就绪
just log                 # 跟踪日志
```

环境变量:`CLIPSTACK_DUMP=1`(日志)、`CLIPSTACK_AUTOSHOW=1`(启动 1.2s 自动弹面板)、`CLIPSTACK_SEARCH=词`(注入搜索词)、`CLIPSTACK_HELPER=path`(helper 路径)。

e2e 构建带 [automation 插件](https://github.com/egoist/mygo/blob/main/docs/plugins/automation.md),可用 `mygo-automation` 驱动面板做自动化验证(snapshot / fill / key / screenshot)。

## 架构

```
main.go              app 生命周期、全局热键、托盘、调试钩子
capture.go           Clipboard.OnChanged → 读格式 → 构造条目 → 入库
panel.go             面板 + 详情预览窗(SearchField、虚拟化 List、缩略图、键盘、写回)
trayicon.go          程序生成托盘图标 + 托盘菜单
store/               bbolt 持久层(去重 bump、置顶、淘汰、旧版导入)
helper/ax.swift      Swift 辅助进程:AX 光标定位、模拟 Cmd+V、权限引导
helper/client.go     Go 侧 socket 客户端 + spawn
scripts/bundle.sh    组装 .app(go build + swiftc + codesign)
```

UI 状态全部用 signal,视图函数只跑一次;任意 goroutine 可调框架 API(自动转发主线程)。需要系统级 C API 的两件事(AX 定位、CGEvent 粘贴)隔离在 Swift helper,经 Unix socket JSON 行协议调用。

CI(GitHub Actions):push/PR 自动 `go test` + `go vet` + bundle 并上传产物;打 `v*` tag 自动创建 Release 附 macOS arm64 zip。

## 从旧版迁移数据

旧版(Rust/redb)历史已于重写时迁入 `history.bolt`。如需从旧库重新迁移,导出工具在 git 历史(`git show 3d67c1b:tools/redb-export/src/main.rs`),导出 JSON 后以 `CLIPSTACK_IMPORT=path.json` 启动即可(仅当 bolt 库为空时导入,时间戳/置顶/计数保留)。

## Roadmap

- [ ] 热键可配置(`ui.shortcut-recorder`)
- [ ] pinned 置顶交互 UI(存储层已支持)
- [ ] FTS 全文搜索(官方 sqlite 插件替换 bbolt,接口已隔离在 `store/`)
- [ ] `Cmd+↑↓` 列表首尾跳转、开机启动
