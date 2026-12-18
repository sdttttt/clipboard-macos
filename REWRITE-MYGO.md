# ClipStack 重写:Rust/gpui → Go/mygo — 执行记录

> 2026-12-18 立项并当日完成 M0/M1/M2 主线。本文件是原规划的执行后回填版,
> spike 结论、坑与偏差都在这里。旧版仓库的规划原文已归档。

## 结果概览

- **闭环达成**:捕获(文本/HTML/图片/文件)→ bbolt 持久化 → Option+V 毛玻璃面板 → 搜索过滤 → Enter 写回剪贴板 → helper 模拟 Cmd+V 自动粘贴 → 失焦隐藏。
- **真实历史迁移**:208 条旧版 redb 数据经 `tools/redb-export`(独立 Rust 工具,绕开 gpui 的 Metal 依赖)→ JSON → 新版导入,时间戳/排序/搜索全对。
- 旧版三大硬骨头(热键双进程、手写 IME、窗口材质)由框架吸收,helper 只剩 AX 定位 + 粘贴。

## Spike 结论(M0,全部通过)

| 项 | 结论 |
|---|---|
| M0-1 面板窗口 | `Panel:true` 官方语义即 Spotlight/Raycast(悬浮全屏之上、不进 Dock、显示时不激活 app);`VibrancyHUD` + `Frameless` + `CornerRadius` 一步到位;`OnBlur(Hide)` 失焦隐藏可靠 |
| M0-2 IME | `ui.SearchField` 文本输入/清除按钮原生(automation fill 验证);**IME 合成串待真实键盘最终确认**(唯一遗留) |
| M0-3 剪贴板 | `OnChanged` 即旧版轮询等价物;`AvailableFormats()` 返回原生 UTI,Concealed/Transient 检测可用;图片走 PNG |
| M0-4 列表+键盘 | `ui.List(func() []T, key, row).Select(sig).OnActivate` 虚拟化正确;`ui.Shortcut` 窗口级键位 + 焦点元素优先,天然实现旧版键位分流 |

## 关键 API 笔记(beta.14 实测)

- `Signal[T comparable]`:slice 用 `NewSignalFunc` + 相等函数
- 属性接受函数值:`s.Background(func() s.Color {...})`;组件体直接 `r.Selected()` 会告警(reads once)
- `s.Ellipsis("…")` 参数是省略号字符;`s.SingleLine(true)`/`s.NoShrink(true)` 是 BoolValue
- `MenuItem.Click` 签名 `func(item *MenuItem, win *Window)`
- `Tray.OnClick` / `OnRightClick` 分离;`SetMenu` + `PopUpMenu` 做右键菜单
- 热键 accelerator `"Alt+V"` = macOS Option+V;无修饰键传 `0`
- 跨 goroutine 改 signal 须经 `win.Update(fn)`
- `AvailableFormats() []string` 是原生 UTI;`Formats()` 才是可移植格式

## 实现偏差与坑

1. **超大内容静默跳过**:readEntry 曾把 `ErrTooLarge` 吞成 nil——捕获路径必须显式传播错误并打日志。
2. **bbolt 文件锁**:旧进程未退净时新进程 `Timeout` 超时 Fatal。Timeout=2s,杀进程要等 1.5s 再启。
3. **焦点在 listItem 时 Enter 走 `OnActivate`,焦点在搜索框时 Return 走面板级 Shortcut**——两路都绑了,行为统一为"激活选中条目"。
4. **Esc 隐藏实际走 blur 路径**(SearchField 空时放行/系统失焦),最终效果一致,Shortcut Escape 未直接命中——可接受,待真实键盘复核。
5. **开发期 Xcode.app 缺失**:本机只有 CommandLineTools,gpui(Rust 旧版)编不了;Go/mygo 与 Swift helper 均无此依赖。
6. mygo 预编译产物加载的 IMK 噪音日志(`IMKCFRunLoopWakeUpReliable`)无害。

## 遗留(M3)

- [ ] IME 合成串真实键盘确认
- [ ] 图片缩略图在列表行内渲染(`ui.Image` + 缩放缓存;当前显示"图片 WxH"徽标)
- [ ] FTS 全文搜索(sqlite 插件替换 bbolt,接口已隔离)
- [ ] 热键可配置(`ui.shortcut-recorder`)、开机启动、pinned 交互 UI
- [ ] 自动粘贴的 80ms 延迟经真实前台 app 校准
- [ ] Cmd+↑↓ 列表首尾(代码未写;当前 Cmd+1..9 直选已可用)
