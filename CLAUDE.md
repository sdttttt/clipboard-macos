# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 项目概述

ClipStack — macOS 剪贴板历史工具,**gpui 混合架构**:AppKit(经 objc2)保留捕获/存储/写回/状态栏图标/Carbon 热键,面板 UI 用 gpui 0.2.2(PopUp 毛玻璃窗口 + uniform_list 虚拟化列表 + 带 IME 的搜索框)。菜单栏常驻(LSUIElement 语义),Option+V 呼出面板搜索历史并写回剪贴板。bundle id `dev.kms.clipstack`。

## 常用命令

```bash
# 构建并组装 .app(release + ad-hoc 签名)——一切运行验证都用这个产物
./scripts/bundle.sh

# 全量测试(store 单测)
cargo test

# 前台运行(可见 stdout/stderr,调试用;dev 或 bundle 产物均可)
./build/ClipStack.app/Contents/MacOS/clipstack

# 调试开关
CLIPSTACK_DUMP=1 …       # 启动 dump 条目 + 捕获时打印 + 打印全部窗口类名
CLIPSTACK_AUTOSHOW=1 …   # 启动 1.2s 后自动弹面板并打印状态
CLIPSTACK_SEARCH=词 …    # 启动 2.5s 后注入搜索词(自动化验证过滤)

# UI 运行态下模拟复制(触发 changeCount 轮询入库)
echo "content" | pbcopy
```

数据文件:`~/Library/Application Support/ClipStack/history.redb`。删除该文件即重置历史。

## 架构(gpui 混合)

### 分层

- **AppKit 保留**:`clipboard.rs`(NSPasteboard 轮询/读取/write_back)、`store.rs`(redb)、`model.rs`、`hotkey.rs`(Carbon RegisterEventHotKey)、状态栏(NSStatusBar + NSStatusItem,target/action)
- **gpui 承担**:`panel_ui.rs`(面板视图 Entity)、`search_field.rs`(单行搜索框,input.rs 裁剪,**含完整 EntityInputHandler/IME**)、`window_ctl.rs`(经 NSApp.windows 找 GPUIPanel 指针做显隐/锚定/材质/高度)
- **状态桥**(`ui/mod.rs`):`AppGlobals`(gpui Global,权威数据 store+reader)+ `Entity<PanelUi>`(视图快照 items/selected)。**`refresh_panel` 是唯一把 store 状态推给视图的入口**

### gpui 世界的铁律(高频 panic 源,改代码必读)

1. **所有 AppKit 调用必须在 `Application::new().run(move |cx|…)` 闭包内**。更早调用 `NSStatusBar::systemStatusBar()` 等会提前创建**原生** NSApplication shared 实例,gpui 之后 `[GPUIApplication sharedApplication]` 拿到它挂 `platform` ivar 时 panic("Ivar platform not found on class NSApplication")。
2. **AppCell(gpui 的 App 内部 RefCell)不可重入**:`AsyncApp::update` 与其闭包内任何路径再次触发 `AsyncApp::update` = `RefCell already borrowed` panic。因此:
   - 业务函数提供 **App 上下文版**(`show_panel_in(cx)`、`poll_capture_in(cx)`、`set_search_query(term, cx)`),async/NSTimer 场景各用一层 update 包装,**绝不在 update 闭包里再调桥版**;
   - `setFrame_display`(窗口 resize)会同步触发 gpui 的 on_resize 回调(内部走 AsyncApp::update)——**窗口几何操作必须 `cx.defer` 推迟**到 update 周期外(`refresh_panel` 里的 `resize_to_rows` 即如此)。
3. **gpui 0.2.2 的 `cx.observe` 回调跑在本 Entity 的 update 上下文里**:回调里读/写同一 Entity 会 double-lease;要刷新时用 `cx.defer`。
4. `WindowHandle::root()` 是 test-only API;Entity 只能在 open_window 的 build 闭包里生成后存 thread_local(`set_panel_entity`)。
5. gpui 的 `Modifiers`:macOS 的 Command = `modifiers.secondary()`(字段 `platform`)。
6. 搜索框键盘键位绑定 context `"SearchField"`;面板级导航(↑↓/Enter/Esc/Cmd+1..9/Cmd+Backspace)在 PanelUi 根 div `on_key_down`(context `"Panel"`)统一处理,未匹配按键放行给搜索框。**Home/End 归属搜索框光标移动**;列表首/尾用 Cmd+↑/Cmd+↓。搜索框**禁止**绑定 Cut/Copy(写剪贴板 = 污染历史)。

### 数据流

```
gpui async 轮询(0.5s,foreground executor = 主线程)
  → poll_capture_in: reader.poll() → store.insert_or_bump() → refresh_panel
refresh_panel: 读搜索词(Entity)→ 过滤 store.all() → panel.update{items,selected} + cx.notify
搜索输入: SearchField set_content → cx.notify → observe(defer) → refresh_panel
热键/状态栏: Carbon handler / target-action → on_toggle_hotkey → show_panel_in / hide
面板键盘: PanelUi on_key_down → move/paste/delete(写操作后 cx.defer 刷新)
```

### 关键约束:gpui 主线程 + redb 写入

轮询在 gpui foreground executor(主线程)执行;redb 写事务 fsync 约几毫秒,0.5s 轮询无感,无需 worker。`BackgroundExecutor::timer` 跑在**后台线程**,绝不能在里面碰 NSPasteboard/NSPanel。

## objc2 / AppKit 关键约定

- 宏是 `define_class!`(属性放 struct 前,`#[unsafe(method(..))]`,协议父链全部显式 impl)。**方法必须挂在它声明的协议上**:`tableView:viewForTableColumn:row:` 属 NSTableViewDelegate(放 DataSource 的 impl 运行时 panic)、`controlTextDidChange:` 属 NSControlTextEditingDelegate(挂 NSSearchFieldDelegate panic)。
- `NSStatusBar::systemStatusBar()` 不带 mtm;`NSStatusBarButton::window()` 也不带;以编译错误为准。objc2-app-kit 源码在 `~/.cargo/registry/src/*/objc2-app-kit-0.3.2/src/generated/`,直接 grep 最快。
- `NSStatusBar` 不持有 status item,`NSStatusItem` 存 `ui::STATUS_ITEM`(thread_local)保活;NSButton 的 target 是 unsafe unretained,controller `mem::forget`。
- edition 2024:`unsafe fn` 内部的 unsafe 操作仍需显式 `unsafe {}` 块(unsafe_op_in_unsafe_fn)。

## Carbon 热键

`RegisterEventHotKey` **`out_ref` 必须是有效指针**(传 NULL 返回 -50);options 用 0(不独占);handler 经 `InstallEventHandler(GetApplicationEventTarget())` 装在注册之前。重复注册同一组合键返回 -9878(属预期)。

## 构建

- gpui 的 build.rs 需要 Metal Toolchain:`.cargo/config.toml` 已设 `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`(完整 Xcode 26+ 需一次性 `xcodebuild -downloadComponent MetalToolchain`,约 30–60 分钟)。
- release profile:lto=thin + strip。**release 与 dev 的异步时序不同——修复重入类 bug 后必须双跑验证**(dev 不 panic ≠ release 不 panic,AUTOSHOW 三连是标准回归)。

## 未实施(后续里程碑)

M4+:图片缩略图、来源 app 图标(私有 API)、模拟 Cmd+V 粘贴(需辅助功能权限引导)、pinned 交互、偏好设置(热键可配置)、开机启动(SMAppService)、状态栏右键菜单(退出入口的规范化;当前 Cmd+Q)。回贴决策:仅写回剪贴板,不做模拟粘贴。
