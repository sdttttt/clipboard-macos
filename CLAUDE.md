# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 项目概述

ClipStack — macOS 剪贴板历史工具,**纯 Rust + objc2 调用 AppKit**,不写任何 Objective-C。菜单栏常驻(LSUIElement),弹出 nonactivating 面板搜索历史并写回剪贴板。bundle id `dev.kms.clipstack`。

## 常用命令

```bash
# 构建并组装 .app(release + ad-hoc 签名)——一切运行验证都用这个产物
./scripts/bundle.sh

# 全量测试
cargo test

# 运行单个测试(例)
cargo test insert_dedup_bump_evict_roundtrip

# 前台运行(可见 stdout/stderr,调试用;直跑二进制无需 bundle 也可工作)
build/ClipStack.app/Contents/MacOS/clipstack

# 调试开关
CLIPSTACK_DUMP=1 …      # 启动时 dump 全部条目 + 捕获时打印
CLIPSTACK_AUTOSHOW=1 …  # 启动 1.2s 后自动弹面板并打印 UI 状态(截图验证替代)

# UI 运行态下模拟复制(触发 changeCount 轮询入库)
echo "content" | pbcopy
```

数据文件:`~/Library/Application Support/ClipStack/history.redb`。删除该文件即重置历史。

## 架构

### 线程模型:单线程,无 worker

全部逻辑跑在主线程 `NSApplication::run` 的 runloop 上。轮询 NSTimer(0.5s)读 `NSPasteboard.changeCount` → 读条目 → redb 写入 → UI 刷新,全部同步完成。redb 写事务 fsync 约几毫秒,轮询场景无感;不需要 async / worker 线程。

### 状态机:`src/ui/mod.rs` 的 `AppState`

**所有** ObjC 回调(timer block、event monitor、target/action、table dataSource/delegate)经 `thread_local! APP: RefCell<Option<Rc<AppState>>>` 访问状态(入口函数 `with_borrow` / `on_*` / `poll_capture`)。

**重入安全是核心约束**:ObjC 方法会同步触发回调(`setStringValue` → `controlTextDidChange`、`reloadData` → `numberOfRows/viewForRow`、`selectRowIndexes` → `selectionDidChange`)。因此:
- `AppState` 用 `Rc` 共享 + **字段级** `RefCell`/`Cell`(store、reader、filtered 用 RefCell;selected 用 Cell),方法全部取 `&self`;
- 任何 ObjC 调用之前必须已释放内部 borrow。改代码时警惕:方法内先做完所有 `borrow_mut` 再调 AppKit,反之会 `RefCell already mutably borrowed` panic。

事件流:
```
NSTimer 0.5s ──→ AppState::poll_capture ──→ reader.poll() ─→ store.insert_or_bump() ─→ refresh()
NSEvent monitor(键盘/鼠标)──→ on_key_down / on_local_mouse_down ──→ AppState 动作
status item button / table 双击 ──→ AppController(target/action sel!togglePanel: / sel!pasteSelected:)
```

键盘经 **local event monitor** 拦截(Esc=53 关闭、↓=125/↑=126、Enter=36/76 粘贴、Cmd+Backspace=51 删除),搜索框可正常输入靠放行其余按键。点外关闭 = local monitor(面板外点击)+ global monitor(其他 app 点击)。

### 存储层:`src/store.rs`

redb 5.0 单文件双表,**内存是权威,redb 只持久化**:
- `items`: u64 id → JSON `ItemMeta`(小、高频改写)
- `contents`: u64 id → bincode `Reps`(大对象、写一次读多次;两表分离避免改时间戳重写图片)

启动时全量加载进 `Vec<ItemMeta>`(按 last_used_at 重建新→旧顺序)+ `HashMap<hash, id>` 去重索引。排序/搜索(小写子串)/去重/清理全在内存;每次变更一个写事务落盘。条目上限 500,从最旧端淘汰非 pinned;`compact(CompactionMode::Balanced)` 只在启动时调(要求独占无事务)。

schema 迁移靠 `ItemMeta.v` 字段 + serde `#[serde(default)]` 加字段;**不要**给条目类型用 redb-derive(其编码跟随 redb 版本破坏性变更)。

### 剪贴板读取:`src/clipboard.rs`

无公开变更通知 API,轮询 `changeCount` 是唯一方案。读取规则:
- 含 `org.nspasteboard.ConcealedType`(密码管理器)或 `TransientType` → 跳过
- 按已知 UTI 逐个 `dataForType:` 拉取完整 representation 集合(text+rtf+html / png / tiff / file-url)
- hash = blake3(主 representation);单条目总量 > 10MB 不记录
- 写回(`write_back`)= `clearContents` + 逐类型 `setData:forType:`;写回产生的 changeCount 变化由轮询自然捕获,hash 去重使其成为"置顶"而非重复行

### UI 构建:`src/ui/panel.rs`

`NSPanel` 子类 `ClipPanel`,styleMask = `NonactivatingPanel | Borderless`(不抢焦点),重写 `canBecomeKeyWindow → YES`(否则搜索框无法输入),level = 3(floating),毛玻璃 = `NSVisualEffectView`(HUDWindow)+ layer 圆角。**表格是 cell-based**:`viewForRow` 存在但 AppKit 校验只认 `objectValueForTableColumn`(返回 `preview\n副行` 字符串),删掉它会触发 "Illegal NSTableView data source" 且不渲染任何行。

## objc2 / AppKit 关键约定(高频坑)

- **宏是 `define_class!`**(objc2 0.6 起,`declare_class!` 已废弃只报错)。语法:属性(`#[unsafe(super(...))]`、`#[thread_kind = MainThreadOnly]`、`#[name = "..."]`)放在 `struct X;` **之前**;方法属性 `#[unsafe(method(selector:))]`;协议实现写在宏内且**父协议链必须全部显式 `unsafe impl`**(如 NSSearchFieldDelegate ← NSTextFieldDelegate ← NSControlTextEditingDelegate ← NSObjectProtocol)。
- **API 形状以编译错误为准**,不要按记忆猜:`NSStatusBar::systemStatusBar()` 不带 mtm,`NSView::window(mtm)` 带;`setData_forType(Some(&d), &ns)` 参数是 Option;`NSVisualEffectMaterial::HUDWindow`(大写);类方法如 `labelWithString(string, mtm)` 参数顺序各异。objc2 绑定源码在 `~/.cargo/registry/src/*/objc2-app-kit-0.3.2/src/generated/`,直接 grep 最快。
- objc2-app-kit 的 feature 按类开(Cargo.toml 列表按需追加);没有 `macos_11_0` 之类版本 feature,协议也没有独立 feature(跟随主类)。**NSNotification 属于 objc2-foundation 不是 app-kit**。
- edition 2024:AppKit 调用全部 `unsafe`,函数体内必须显式 `unsafe {}` 块。
- `NSStatusBar` 不持有 status item,`NSStatusItem` 必须自己保活(现存在 `AppState.status_item`)。

## 未实施(后续里程碑)

M3+:全局快捷键(RegisterEventHotKey,Carbon extern,无需权限)、模拟 Cmd+V 粘贴(需辅助功能权限引导)、图片缩略图、来源 app 图标(私有 API)、偏好设置、开机启动(SMAppService)。回贴决策:第一版仅写回剪贴板,不做模拟粘贴。
