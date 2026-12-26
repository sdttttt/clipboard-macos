# CLAUDE.md

本文件提供 Claude Code 在此仓库工作时所需的项目背景。

## 项目概述

ClipStack — macOS 剪贴板历史工具,**Go + mygo 框架**(egoist/mygo v1.0.0-beta.14,纯 Go 无 cgo)实现。

- 菜单栏常驻(`ActivationPolicyAccessory` 语义),全局热键 **Option+V**(mygo `GlobalShortcut`,框架内注册,无 helper 双进程)
- 剪贴板监听:`Clipboard.OnChanged`(macOS 内部 250ms 轮询 changeCount)
- 面板:`WindowOptions{Panel, Frameless, VibrancyHUD, CornerRadius}`;失焦隐藏 `OnBlur(Hide)`
- UI:原生 UI(views + signals),`ui.SearchField` + `ui.List` 虚拟化,signal 驱动
- 存储:bbolt(`store/`,纯 Go 零原生依赖;FTS 等未来需求走纯 Go 方案,接口已隔离)
- **Swift helper**(`helper/ax.swift` → `ClipStackHelper`):mygo 纯 Go 做不了的事——AXUIElement 光标定位(面板锚定);Unix socket JSON 行协议;授权引导(每进程一次)
- bundle id `dev.kms.clipstack`;数据 `~/Library/Application Support/ClipStack/history.bolt`

## 常用命令

```bash
./scripts/bundle.sh          # release + swiftc helper + ad-hoc 签名 → build/ClipStack.app
./scripts/bundle.sh --e2e    # 带 automation 插件(调试)
go test ./store/             # 存储层单测
open -n --stderr /tmp/clipstack.log build/ClipStack.app   # LaunchServices 启动(权限验证必须走这个)

# 调试开关
CLIPSTACK_DUMP=1 …       # 启动 dump 条目 + 捕获时打印剪贴板格式
CLIPSTACK_AUTOSHOW=1 …   # 启动 1.2s 后自动弹面板
CLIPSTACK_SEARCH=词 …    # 启动 2.5s 后注入搜索词
CLIPSTACK_HELPER=path    # helper 二进制路径

# e2e 自动化(框架自带)
MYGO_AUTOMATION=/tmp/cs.sock ./build/ClipStack.app/Contents/MacOS/ClipStack &
mygo-automation open --socket /tmp/cs.sock   # snapshot / fill / key / press / screenshot
```

## mygo 关键约定(beta.14 实测,改代码必读)

- **任意 goroutine 可调框架 API**(自动转发主线程等待);跨 goroutine 改 signal 必须经 `win.Update(fn)`
- UI 状态用 signal;视图函数只跑一次;结构变化用 `Show`/`For`/`Dynamic`
- `Signal[T comparable]`:slice 用 `ui.NewSignalFunc` + 相等函数
- 样式属性接受函数值(`s.Background(func() s.Color {...})`);组件体直接读 signal(如 `r.Selected()`)会告警 "reads once"
- `s.Ellipsis("…")` 参数是省略字符;`SingleLine/NoShrink` 收 BoolValue
- `MenuItem.Click = func(item *MenuItem, win *Window)`;`Tray.OnClick`/`OnRightClick` 分离
- 热键 accelerator `"Alt+V"` = Option+V;无修饰键传 `0`
- `AvailableFormats()` 返回原生 UTI(Concealed/Transient 检测靠它);`ReadImage()` 返回 PNG
- 键盘:`ui.Shortcut` 窗口级、焦点元素优先吃键;焦点在 List 行时 Enter 走 `OnActivate`,在搜索框时走面板级 Shortcut——两路都绑

## 实操坑(踩过的)

1. bbolt 文件锁:杀旧进程后等 ~1.5s 再启动,否则 `打开历史库失败: timeout`
2. 超大内容捕获:错误必须显式传播打日志,不能吞成 nil
3. 本机**没有完整 Xcode**(只有 CommandLineTools):`swiftc`/`go` 均走 CLT 正常可用
4. ad-hoc 签名每次重建 cdhash 变化 → 辅助功能授权静默失效,「光标锚定不生效」先重勾权限
5. git 推送:GitHub 开了邮箱隐私限制,提交邮箱必须用 noreply(`{id}+sdttttt@users.noreply.github.com`)

## 提交规范

所有提交(含委派 agent 的提交)遵守 **Conventional Commits**,格式 `type(scope): 中文描述`。

- 常用 type:`feat` / `fix` / `docs` / `style` / `refactor` / `perf` / `test` / `build` / `ci` / `chore` / `revert`
- scope 用模块名:`panel` / `trayicon` / `helper` / `store` / `bundle` 等,不适用可省略
- 破坏性变更在 type 后加 `!`(如 `feat!:`)
- 主题行中文即可;正文写要点:根因、改动、验证结果
- 提交前确认仓库本地 git email 为 noreply:`42728902+sdttttt@users.noreply.github.com`——**ID 必须是 42728902**(与账号 sdttttt 匹配;历史曾抄错 ID 导致提交归属陌生账号)
- 正例:`fix(panel): 热键关闭面板时 Tip 预览窗遗留`;反例:`修复了一些bug`(无 type/scope,不可检索)

## 未实施(后续里程碑)

图片缩略图行内渲染、FTS 全文搜索(sqlite 插件)、热键可配置(shortcut-recorder)、开机启动、pinned 交互 UI、IME 合成串真实键盘确认、Cmd+↑↓ 列表首尾。
