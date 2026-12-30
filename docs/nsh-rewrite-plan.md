# ClipStack → Native Shell (nsh) TSX 重写 · 可行性规划

> 依据：nsh.dev 文档（2026-12-30 抓取，nsh-core 0.11.1 为 crates.io 最新版）
> 结论先写前面：**功能基本都能移植**。nsh 的 TSX 层直接覆盖 UI、窗口、托盘、全局热键、输入、虚拟化列表、图片；缺口集中在**剪贴板的高级能力**（变更监听、HTML 读、文件写回、隐私标记）和**屏幕坐标**（光标/插入点锚定），这几项 nsh 没有 API，需要一个很小的原生扩展补齐（或砍掉）。

---

## 1. 现状功能清单 & nsh 对照

| # | 功能（现状 Go/mygo 版） | nsh TSX 对应 | 判定 |
|---|---|---|---|
| 1 | 托盘图标常驻，左键呼出，右键菜单（显示面板 / 退出） | `Tray.set({ icon, tooltip, onClick, menu })`，`onClick({bounds})`，菜单项 `{ label, onSelect }` / `{ role: "quit" }` | ✅ 直接移植 |
| 2 | 全局热键 Option+V / Alt+V | `GlobalShortcut.register("alt+v", fn)` → `Promise<boolean>` | ✅ 直接移植 |
| 3 | 面板窗口：无边框、置顶、透明材质、失焦隐藏、Esc 隐藏、不占任务栏 | `<Window kind="popup" ...>`：无框、不可缩放、Escape / 失焦自动关闭、不占任务栏、浮于所有工作区；属性 `transparent` / `backdrop` / `level` / `focusable` / `activate` / `closeOnBlur` / `closeOnEscape` | ✅ 直接移植（焦点细节要实机验证） |
| 4 | 剪贴板变更自动捕获 | ❌ **无 API**（没有 onChanged / watch） | ⚠️ 需轮询或原生扩展 |
| 5 | 文本捕获 + 写回 | `Clipboard.readText()` / `writeText()`，`hasText()` | ✅ |
| 6 | HTML 多表示（读 HTML、text+html 一起写回） | 写：`Clipboard.write({ text, html })` ✅；**读 HTML：无 API**（只有 readText） | ⚠️ 读 HTML 需扩展，或砍（只存纯文本） |
| 7 | 图片捕获 / 缩略图 / 大图预览 / 写回 | `Clipboard.readImage()` → `{ url, size }`（`Image` 可直接显示、`fetch(url)` 取字节）；`writeImage(src)`；`hasImage()` | ✅ |
| 8 | 文件列表捕获 | `Clipboard.readFiles()` → `file:` URL 数组 | ✅ |
| 9 | 文件列表写回（CF_HDROP / file-url） | ❌ **无 writeFiles**（只有 readFiles） | ⚠️ 需扩展，或砍（文件条目只能看不能"粘贴回"） |
| 10 | 去重 bump / 置顶 / 500 上限 / 10MB 上限 | 自己实现；`Storage` 只有 **5MB** kv 字符串 → 用 `fs/promises` 在 `${dataDir}` 里落盘（注意单次 `writeFile` 上限 8MiB） | ✅ 需重写存储层 |
| 11 | 激活即写回 + bump + 隐藏面板 | 调 `Clipboard.write*` / `writeImage` → 更新 signal → 关窗 | ✅ |
| 12 | 面板锚定到光标插入点（AX / Win32） | ❌ 无 API | ⚠️ 需扩展（GetGUIThreadInfo），或砍 |
| 13 | 回退到鼠标位置锚定 | ❌ 无 cursor position API | ⚠️ 需扩展（GetCursorPos），或砍 |
| 14 | 屏幕工作区 clamp、多显示器 | `displays()` → `bounds` / `visibleBounds` / `scaleFactor`（单位 points）；`setBounds({origin})` | ✅ |
| 15 | 搜索过滤 | signal + computed 过滤数组 | ✅ |
| 16 | 键盘：↑↓ / Enter / Esc / Ctrl+1..9 / Ctrl+Backspace | `keymap.bind(...)`；输入框聚焦时默认不吃箭头/Enter → 用 `when: "always"` | ✅ |
| 17 | 列表虚拟化（List） | `List`（虚拟化+复用单元格、`scrollToIndex`、`keyExtractor`） | ✅ |
| 18 | 行内缩略图 | `Image`（`src` 用 data URL） | ✅ |
| 19 | 详情预览窗（面板旁、不抢键盘、可滚动） | 第二个 `<Window kind="panel" focusable={false} activate={false}>` + `setBounds` + `Scroll` | ✅ 需验证不抢焦点 |
| 20 | 隐私跳过（nspasteboard concealed；Windows `ExcludeClipboardContentFromMonitorProcessing`） | ❌ nsh 的 Clipboard API 不暴露"剪贴板有哪些格式" | ⚠️ 需扩展，或砍 |
| 21 | 超过 10MB 不入库 / 过大错误日志 | 自己实现（配合存储层的 8MiB 上限调整阈值） | ✅ |
| 22 | 相对时间显示 | 自己写（几行） | ✅ |
| 23 | 启动导入 CLIPSTACK_IMPORT 迁移导出 JSON | `fs/promises` + `JSON.parse` 重做 | ✅（低优先级） |
| 24 | 调试钩子（CLIPSTACK_DUMP / AUTOSHOW / SEARCH） | 可用 `process.env` 或砍 | ✅ 可选 |
| 25 | e2e 自动化（mygo-automation） | nsh 自己的 `nsh test`（headless：press / type / scroll / wait） | 🔁 重写测试 |
| 26 | 打包：macOS .app / Windows exe | `nsh package --target windows`（Windows 上）、`--target macos`（**只能在 macOS 上跑**） | ✅ 换工具链 |
| 27 | 程序生成托盘图标 PNG | 换成 SVG / PNG 资源（SVG 在 macOS/Windows 会当模板自动着色） | ✅ 换实现 |
| 28 | IME 中文输入 | nsh 文档明确处理了 IME composition（提交回车不触发提交） | ✅ |

**合计**：直接能移植 ~19 项；需要新写/换实现的 ~5 项（存储、测试、打包、图标、键盘绑定细节）；**真正需要原生扩展的 6 项**：剪贴板变更监听、HTML 读、文件写回、插入点、鼠标位置、隐私标记。

---

## 2. 缺口怎么补：三条路

### 方案 A：纯 TSX（零原生代码）——先跑起来
- **变更监听 → 轮询**：`setInterval` 每 300ms 调 `hasText()/hasImage()/readFiles()`，变了才 `readText()/readImage()`。文本可用「读出来比 sha256」判重；每 300ms 读一次大文本/大图开销大，需要节流（比如 hasText→readText 仅在文本态，图片/文件用轻量判断）。
- **HTML 读 → 砍**：只存纯文本（富文本复制过来也只剩文字）。`write({text, html})` 仍可用于写回。
- **文件写回 → 砍**：文件条目只展示、可看列表，不能写回剪贴板（或只把路径当文本写回）。
- **锚定 → 砍**：面板居中 / 固定在主显示器中间；或托盘点击时用 `onClick` 给的 `bounds` 贴图标弹。
- **隐私标记 → 砍**（或只依赖轮询内容判断）。
- 优点：零额外工具链，`nsh init --template ts` 一个项目搞定。
- 缺点：功能打折（4 项被砍）、轮询耗电。

### 方案 B：TSX + 一个 Rust nshm（`ext/`，推荐）
nsh 官方扩展方式：`ext/<name>/` 一个 Cargo 库，`#[native_module("...")]` + `#[module] impl`，TSX 直接 `import { ClipStackNative } from "clipstack-native"`，同步/async 都能调。nsh 文档专门给了 `ext/` 布局（`nsh init --template mixed`）。
一个 ~200 行的 `clipstack-native` 模块即可补全部缺口：

| 扩展函数（示意） | 实现（Win32 / macOS 各一套） |
|---|---|
| `clipboard_seq() -> u32` | Windows `GetClipboardSequenceNumber()`；macOS `NSPasteboard.changeCount` |
| `clipboard_snapshot() -> Json` | 读 CF_UNICODETEXT / CF_HTML（拆 `StartFragment/EndFragment`）/ 图片 PNG / CF_HDROP 文件列表；同时返回有没有 `ExcludeClipboardContentFromMonitorProcessing`（隐私标记） |
| `write_files(paths: Vec<String>) -> bool` | Windows: CF_HDROP；macOS: file URL |
| `caret_position() -> Option<(f64,f64)>` | Windows: `GetGUIThreadInfo` + `ClientToScreen`；macOS: AXUIElement（把原 Swift helper 的逻辑搬进 Rust） |
| `cursor_position() -> Option<(f64,f64)>` | Windows: `GetCursorPos`；macOS: NSEvent.mouseLocation |
| 坐标换算 | 物理像素 → nsh 的 points 坐标系（拿 `displays()` 的 bounds/scaleFactor 换算） |

- 监听不用轮询：TSX 定时器只调 `clipboard_seq()`（一次极轻的系统调用）→ 变了再 `clipboard_snapshot()`。
- 本机已装 rustc 1.99 + cargo，刚验证 `cargo build` 能编能链接能跑；nsh CLI 需要装。
- 缺点：多一个 Rust 工具链依赖，nsh 的 `nsh-core` crate 会引入一些编译时间；Windows 的 `nsh package` 带 Rust nshm 要用 Rust 编译（文档说纯 TSX 走预编译 runner 不需要 Rust，加了 ext 就需要）。

### 方案 C：TSX + Go helper 子进程（折中，不想写 Rust 的备选）
`process.spawn("asset:/helper/cliphelper.exe", [], {stdin:"pipe", lines:true})`，nsh 允许**应用自带程序无需授权**；helper 还是个 Go 小程序（Win32 `x/sys/windows` 调 API），用 stdin/stdout 的 JSON 行通信——跟原版 Swift helper 一个思路。
- 优点：Go 工具链已有，跨平台交叉编译方便（`GOOS=darwin` 也能编）。
- 缺点：跨进程 IPC + 生命周期管理（子进程崩溃/重启/退出要处理）；nsh 的 `process` 模块 stdout 是 UTF-8 行流，传图片 base64 要大块切行（有 8MiB 单行限制）。

**推荐**：先 A 起骨架验证 nsh 能不能满足 UI/窗口/焦点这些硬需求（spike），确认没问题后按 B 补原生能力。

---

## 3. 目标架构（方案 B）

```
clipstack/                      (新分支, 如 feat/nsh-rewrite)
├── nsh.json                    name/id(dev.kms.clipstack)/version/icon/application.quitMode="explicit"/window 默认值
├── App.tsx                     根组件: 全局 signal、Tray、GlobalShortcut、两个 Window、keymap
├── src/
│   ├── store.ts                历史存储: fs(dataDir) 落盘, sha256 去重, bump, pinned, 500 条/8MB 上限淘汰
│   ├── clipboard.ts            剪贴板桥: 调 ext 的 seq/snapshot/write_files; 回退方案(纯 TSX 轮询)
│   ├── anchor.ts               锚定计算: caret/cursor → 屏幕 points → clamp 到 visibleBounds
│   ├── Panel.tsx               <Window kind="popup">: Input 搜索 + List + 行组件
│   ├── Row.tsx                 行: 缩略图 + 种类徽标 + 预览(单行省略) + 相对时间
│   ├── TipWindow.tsx           预览窗: <Window kind="panel" focusable={false} activate={false}>
│   └── keymap.ts               ↑↓ / Enter / Esc / mod+1..9 / mod+Backspace
├── ext/clipstack-native/       Rust nshm: clipboard_seq / snapshot / write_files / caret / cursor
└── tests/                      nsh test (headless)
```

关键设计点：
- **窗口生命周期**：面板 `open` signal 驱动；`onOpenChange` 回写（失焦 / Esc 关闭时收到 reason）。每次打开：`setBounds`(锚点) → 打开 → `Input` autoFocus → 选中第一行 → 列表滚回顶部。
- **键盘**：`keymap.bind("up"/"down"/"enter"/"escape", fn, { when: "always" })`（否则输入框聚焦时会被输入框吃掉）；`mod+1..9`、`mod+backspace` 默认就生效。
- **等待写回**：`await Clipboard.write(...)` / `writeImage` → `store.bump` → 隐藏面板。不模拟 Ctrl+V（与现状一致）。
- **存储**：`${dataDir}` 下 `index.json` + 每条一份文件（大内容）或单 JSON 分片；写盘 `writeFile` 8MiB 上限 → 单条上限从 10MB 调到 8MB（或分块）。
- **退出**：`Application.setQuitMode("explicit")`（窗口隐藏不退出）；托盘菜单「退出」→ `Application.quit()`。
- **窗口透明/材质**：`kind="popup"` + `transparent` + `backdrop: "hud"`（Win11 = Acrylic，macOS = HUD 材质）能拿回大部分毛玻璃观感；拿不到就退纯色圆角（可砍）。

## 4. 明确可以砍掉的 UI 效果
- 自定义 `VibrancyGlass` 液态玻璃 / 发光边缘：改用 nsh `backdrop`，效果不如原版直接接受或纯色。
- 面板 12px 自定义圆角：用 `borderRadius` 样式（或 Windows 11 popup 自带圆角）。
- 程序化生成托盘图标：改成手写 SVG。
- 行内细节（徽标底色、Hover 态）简化。
- 保留：行内缩略图、选中高亮、相对时间、预览窗大图/长文。

## 5. 分阶段

| 阶段 | 内容 | 验证 |
|---|---|---|
| 0. 环境 | 装 `nsh` CLI（`irm https://nsh.dev/install.ps1 | iex` 或 `mise use nsh`）；`nsh init` 确认 `nsh run` 在 Windows 起窗口 | `nsh --version`、hello window |
| 1. Spike（先证风险） | ① popup 窗口 + 全局热键 + 失焦关 ② 托盘 icon/menu/click ③ Input+List+keymap ④ 第二窗不抢焦点 ⑤ Clipboard 读写/轮询 ⑥ ext/nshm 能不能编 | 每项一个最小 demo，跑在 Windows 实机 |
| 2. 骨架 | nsh.json、App.tsx、signal 数据结构、store.ts（fs 持久化）、Panel + Row + 搜索 + 键盘 + 写回 | 文本/图片条目手工通路 |
| 3. 原生补全 | ext/clipstack-native：seq/snapshot/HTML/文件写回/caret/cursor/隐私标记 | Windows 实测各种复制源（文本、浏览器富文本、截图、资源管理器文件、密码管理器） |
| 4. 打磨 | 预览窗、锚定 clamp、空态、错误提示、日志 | 手工 + nsh test |
| 5. 打包 | `nsh package --target windows`；macOS 包留给 Mac 上跑 `nsh package --target macos` | exe 跑得起来、图标/名称正确 |
| 6. 收尾 | CI（setup-nsh）、文档、旧数据迁移（可选） | |

## 6. 风险 / 待验证（spike 清单）
1. Windows 上 `popup` + 全局热键唤出后，键盘焦点是否直接进 `Input`（能不能马上打字、IME 正常）。
2. `closeOnBlur` 在 Windows 点其他窗口/任务栏/其他屏时是否可靠触发；与热键切换的竞态。
3. `focusable:false` 的第二窗口在 Windows 上是否真的不抢焦点。
4. 透明 + `backdrop` 的真实观感；`pointerEvents:"box-none"` 是否顺滑。
5. `Clipboard.readImage()` 的 `url` 形态（data URL?）与 48MB 上限；大图写盘。
6. `List` 复用单元格里 `Image`（data URL）性能，缩略图怎么缓存。
7. nsh 版本新（0.11.x，0.11.1 上周才发）：API 可能还会变，`nsh.json` 里锁 `nsh` 版本范围。
8. `nsh test` 在 Windows 上的无头测试能做到什么程度。
9. macOS 上 `nsh run/package --target macos` 只能在 Mac 上做 → Mac 端要与 Windows 端同步发包。
10. nsh 未声明的 capabilities = 不限制（个人应用可以整个不写 capabilities；要写的话 clipboard/application/windows/fs 都得列全）。

## 7. 与当前工作区的关系
- `master` 工作区里有上一轮「Windows 适配」（herdr 的 Claude Code 被中断）：9 个文件修改 + `helper/client_windows.go`、`helper/client_other.go` 未跟踪，**未提交**。
- 建议：先决定这批改动是提交 / 丢弃 / 留着（stash），再开新分支（如 `feat/nsh-rewrite`）——新分支从 master 拉，工作区未提交改动会跟着带过去。
- 新重写项目若沿用 `dev.kms.clipstack` 这个 id，nsh 的数据目录（`${dataDir}`：macOS `~/Library/Application Support/<id>`、Windows `%APPDATA%\<id>`）与旧 Go 版数据不冲突（旧的是 `ClipStack/history.bolt`）。
