# CLAUDE.md

本文件提供 Claude Code 在此仓库工作时所需的项目背景。

## 项目概述

ClipStack — 剪贴板历史工具,**nsh (nsh.dev) TSX 原生应用**,支持 Windows / macOS(旧 Go/mygo 实现已删除)。

- bundle id `dev.kms.clipstack`;托盘常驻,全局热键 **Alt+V**(macOS Option+V)呼出/收起 popup 面板
- 面板:搜索 Input + 虚拟化 List + 键盘(`↑↓`/Enter/Esc/`mod+1..9`/`mod+Backspace`);失焦关闭,`quitMode: "explicit"`(窗口关闭不退出)
- 第二个窗口 `tip`(`kind="panel"`, `focusable={false}` `activate={false}`):选中图片或 >80 字长文本时在面板旁显示大图/全文预览,不抢焦点
- 存储:`fs/promises` 落 `${dataDir}/history/`(index.json + blobs/<hash>.<ext>);sha256 去重 bump、pinned、500 条上限、8MB 单条上限
- 剪贴板:Windows / macOS 用 `ext/clipstack-native` 的剪贴板序号做变更判断(`NativeClipboardSource`),其它平台回退纯 TSX 300ms 轮询(`PollingClipboardSource`);文本(含 HTML 双表示)/ 图片 / 文件列表捕获与写回;识别隐私剪贴板并跳过(Windows 云剪贴板约定 / macOS nspasteboard.org 约定)
- 面板锚定:打开前算位置(caret → cursor → 居中),`px = x-80, py = y+10`,clamp 到所在显示器 `visibleBounds`(8px);`<Window defaultPosition={panelPos()}>` 在打开那一刻取值
- `ext/clipstack-native`(Rust nshm,nsh-core 0.11.1):clipboard_seq / clipboard_extra / write_files / caret_position / cursor_position;**Windows 与 macOS 已实现,其它平台分支是占位**(TSX 在其上回退轮询/居中)

## 常用命令

```bash
nsh run                          # 开发模式(热更新)
nsh check                        # 类型检查(首次下载 TS7);同时 cargo check ext/clipstack-native;生成 .nsh/types
nsh build                        # 打包到 .nsh/out
nsh test                         # headless 测试(首次构建带 Rust crate 的测试宿主,较久;默认 iOS 平台;窗口用例显式 platform:"windows")
nsh package --target windows     # Windows 产物 .nsh/out/ClipStack/ + ClipStack.zip
nsh package --target macos       # 只能在 macOS 上执行(可加 --sign -)
nsh add --path ext/clipstack-native  # 已在 nsh.json dependencies / nsh.lock 里,一般不用再跑
```

- nshm crate 也可单独 `cargo check` / `cargo test`(在 `ext/clipstack-native/` 里);版本必须与 nsh 匹配(`nsh-core = "0.11.1"`,edition 2024)
- Windows 上 nsh 在 `%LOCALAPPDATA%\nsh\bin`;Git Bash 里没进 PATH 时先 `export PATH="$PATH:$LOCALAPPDATA/nsh/bin"`(或 `/c/Users/<user>/AppData/Local/nsh/bin`)
- `nsh package --target windows` 在有 cargo 的机器上会从源码编译 release runner(首次约 20+ 分钟,缓存到 `target/`,之后每次几秒);打包前先退出运行中的 `ClipStack.exe`,否则 `.nsh/out/ClipStack` 被锁覆盖失败
- Inno Setup 6 未安装时只生成 `ClipStack.iss`,没有 `-setup.exe`
- `.nsh/` 为生成目录(types / out / rust),已 gitignore

## 关键约定与踩过的坑

### capabilities 与 fs(重要)
- nsh 0.11.1 实测:不声明 `capabilities` 时 clipboard / Tray / Window / GlobalShortcut 正常,但 **`fs/promises` 访问 `${dataDir}` 被拒**(`ERR_ACCESS_DENIED`, `not granted by capabilities.fs.write`),虽文档写 "without capabilities may do everything"。
- 因此 `nsh.json` 声明了 `capabilities`: `fs.read/write: ["${dataDir}"]`、`clipboard: true`、`application: true`、`windows: true`。声明后未列出的能力一律被拒——加功能用到新能力时要补列全(如以后用 `process.env` 调试需 `process.env` 授权)。
- `process.env` 默认读不到自定义环境变量(只暴露宿主元数据),旧版 `CLIPSTACK_*` 调试开关因此没搬。

### nsh TSX 写法
- 组件只跑一次;读 signal 放在 JSX/style 表达式里(编译器对调用/属性读取做响应式绑定);**不要解构 props**(会被读一次),用 `props.x` 在使用处读。
- `List` 行按 cell 复用:行函数不是每项调一次;`entry()`/`index()` 必须在使用处读,按条目种类分支用 `computed` + `<If>`(缩略图 `thumbSrc` 即此模式);换条目要产生新对象,List 才会更新该行。
- `numberOfLines` / `textOverflow` 是 `TextStyle` 的 style 键,**不是 `<Text>` 的 prop**(写成 prop 会 TS 报错)。
- 多个顶层窗口:App 根返回 fragment `<> <Window/> <Window/> </>`。
- `keymap`:面板键盘绑定必须 `{ when: "always" }` 才能在输入框聚焦时生效(`↑↓` 另加 `repeat: true`);绑定写在 Panel 组件体里,窗口关闭随 owner 自动清理;`mod` 在 Windows=Ctrl、macOS=Cmd。popup 的 `closeOnEscape` 显式设 `false`,Esc 由 Panel 的 keymap 处理(搜索词非空先清空,为空才关面板)。
- 旧的 ad-hoc 签名/权限类坑已随 Go 版删除,不再适用。

### 窗口与材质
- 圆角 + 系统材质:material 放在**圆角根 View** 上(`windows={{ backdrop: { material: "blur" } }}`、`macos={{ backdrop: { material: "hudWindow", blending: "behindWindow" } }}`),窗口保持 `transparent={true}` 且不要设 Window 级 `backdrop`。nsh Windows 后端对 `transparent` 无框窗设 `DWMWA_WINDOW_CORNER_PREFERENCE = DONOTROUND`,窗口级 backdrop 会铺满整个方形窗口,四角露出直角。
- 面板受控 `open={panelOpen()}` + `onOpenChange`;窗口关闭即销毁窗口树,重开时 Input autoFocus / List 从头。
- 预览窗定位:必须等 `panelWin().state()` 为 visible 才准(`state()` 是响应式的;之前为 null);`position` computed 算好后 `open = target && position` 才打开,`defaultPosition` 直接用算好的点,已打开后位置变化用 `setBounds`。`state().bounds` 是 nsh 已换算的 points(无框窗外框=内容),与 `displays().visibleBounds` 同坐标系。
- tip 不抢焦点:`kind="panel"` + `focusable={false}`(Windows 加 `WS_EX_NOACTIVATE`)+ `activate={false}`;`closeOnBlur={false}`、`closeOnEscape={false}`;panel 失焦/关闭时 `tipTarget` 变 null 一起关。
- 面板锚定:App `openPanel()` 里先 `currentAnchor()`(ext caret → cursor)再 `computePanelPosition` 存入 `panelPos` signal,然后才 `panelOpen.set(true)`;`<Window defaultPosition={panelPos()}>` 用响应式 prop getter,在打开那一刻取最新值,先定位再显示不闪(`tests/anchor-harness.tsx` 验证)。

### ext/clipstack-native(最小 Rust nshm)
- TS 侧导入 `import { ClipStackNative } from "clipstack-native"`;Rust `#[module] impl` 方法在 TS 里是 **camelCase**:`clipboardSeq()` / `clipboardExtra()` / `writeFiles(paths)` / `caretPosition()` / `cursorPosition()`。Rust `Option<Vec<f64>>` → TS `number[] | null`;JSON 用 `String` 手工拼(避免额外依赖)。
- 依赖:`nsh-core = "0.11.1"`;Windows 下 `windows = "0.62"`(最小 features:Foundation/Graphics_Gdi/System_DataExchange/System_Memory/UI_HiDpi/UI_WindowsAndMessaging)。注意 `GlobalFree` 在 `Win32::Foundation`,不在 `Win32::System::Memory`。macOS 下 objc2 系官方 crate(`objc2` + `objc2-app-kit` feature `NSPasteboard` + `objc2-foundation` 最小 features);**objc2 系不自动链接系统 framework**,自己的 crate 要补 `#[link(name = "AppKit/ApplicationServices/CoreGraphics", kind = "framework")]` 空块。
- **写剪贴板需要本任务的 HWND owner**:`OpenClipboard(None) + EmptyClipboard` 会把 owner 置空,导致 `SetClipboardData` 失败;所以懒创建一个不可见的 `"STATIC"` 窗口(`CreateWindowExW`,WS_POPUP,不显示)作为 owner。`write_files` 构造 20 字节 DROPFILES(pFiles=20, fWide=1)+ UTF-16 路径(每项 NUL 结尾再补一个 NUL),`SetClipboardData(CF_HDROP=15)` 成功后所有权归系统,不能再 `GlobalFree`。
- CF_HTML 读 `"HTML Format"` 格式数据:头部 `Key:Value` 行以空行结束,偏移是**字节位置**;优先 `StartFragment..EndFragment`,退回 `StartHTML..EndHTML`;去掉尾部 NUL,UTF-8 lossy 解码。隐私:`ExcludeClipboardContentFromMonitorProcessing` 存在即 concealed;`CanIncludeInClipboardHistory` 存在且前 4 字节 DWORD==0 也 concealed。
- **坐标换算(关键,别猜)**:nsh Windows 进程是 per-monitor DPI aware(`app.rs` 里 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`),`displays()`/`setBounds` 的 point 坐标:以主屏左上角为原点、每个显示器按自身 `scaleFactor = dpi/96` 除;显示器在 point 空间的布局镜像 `nsh-platform-windows/src/window_state/screens.rs` 的 `Screens::layout`(主屏在原点,其余按物理相邻关系摆放,混合 DPI 重叠时沿相邻边推移;排序键 `(!primary, native.left, native.top, DisplayId)`)。ext 的 `to_points(px, py)` 用 `EnumDisplayMonitors` + `GetDpiForMonitor` 重算同一布局,再 `origin + (pixel - native.left/top)/scale`。获取光标/caret/枚举显示器都包在 `with_monitor_awareness`(`SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2)`,结束恢复)里,headless/cargo test 等非 aware 进程也返回物理像素。注意不要直接用物理像素/主屏缩放,150% 主屏 + 100% 副屏会偏;本机实测:主屏 2560×1440@150%(point 1706.67×960)+ 左副屏 native(-1920,357)-(0,1437)@100% → 副屏 nsh 原点(-1920,238);物理点 (-283,1306) → point (-283,1187)。
- caret:`GetGUIThreadInfo(0)` → `hwndCaret` 非空且 `rcCaret` 非全 0 → `ClientToScreen(hwndCaret, POINT{left, bottom})`。cursor:`GetCursorPos`。两者都经 `to_points`。
- macOS 实现要点:NSPasteboard.generalPasteboard(`changeCount` 做 seq;`NSPasteboardTypeHTML`(public.html)数据即 HTML 原文,去尾部 NUL 后 UTF-8 lossy;`org.nspasteboard.ConcealedType` / `org.nspasteboard.TransientType` 即 concealed;`clearContents()` 返回 0 视为失败,然后 `writeObjects` 写 NSURL 数组)。caret 走纯 C 的 AX API(C 函数 `unsafe extern` 声明,链 ApplicationServices):`AXIsProcessTrusted` 无权限直接 None(TSX 降级 cursor)→ `AXUIElementCreateSystemWide` → `kAXFocusedUIElementAttribute` → `kAXSelectedTextRangeAttribute` → `kAXBoundsForRange`(bounds)→ 返回 origin;所有 CF 引用要 `CFRelease`。**AX 踩坑(别猜)**:①`kAX*Attribute` 常量在 `AXAttributeConstants.h` 里是 `#define … CFSTR("AX…")` **宏**,不是任何 framework 的导出符号(全 SDK tbd 都没有,加 Accessibility framework 也救不了),必须用 `objc2_foundation::ns_string!` 生成等价编译期常量;②`AXUIElementCopyAttributeValueWithParameter` 老名同样不在任何 tbd 里,用同签名的 `AXUIElementCopyParameterizedAttributeValue`(10.3 起);③HIServices(ApplicationServices re-export)只导出 AX 函数不含 kAX 常量,这就是函数过了、常量链接炸的原因。cargo test 的测试宿主链接宽松能放过未定义符号,**nsh check 的 describe 链接严格才暴露**。cursor 用 `CGEventCreate(NULL)` + `CGEventGetLocation`(**不要用 NSEvent.mouseLocation,y 轴相反**)。macOS 全局坐标本身就是 top-left origin points,与 nsh displays() 同坐标系,**无需换算**。其它平台仍是 `#[cfg(not(any(windows, target_os = "macos")))]` 占位;TSX 选 `NativeClipboardSource`(windows/darwin)否则 `PollingClipboardSource`;`writeEntryToClipboard` 文件分支先试 `writeFiles`,失败退化文本路径。

### 剪贴板与存储
- nsh Clipboard 没有变更事件 / 读 HTML / 写文件列表。`src/clipboard.ts` 的 `ClipboardSource`(`poll()` + `resync()`)有两个实现:
  - `NativeClipboardSource`(Windows / macOS):`poll()` 先取 `ClipStackNative.clipboardSeq()`,首轮只建基线,序号没变直接返回 null;变了(或上次读失败把基线清 null)才读:先 `clipboardExtra`(concealed → 跳过;html 片段留下)→ `hasText/readText`(带 html 就存纯文本+`public.html` 两个 rep)→ 仅 html → `hasImage/readImage` → `readFiles`;写回后 App 调 `resync()` 更新序号基线。
  - `PollingClipboardSource`(其它平台回退):300ms 按 `hasText→readText`(有文本不调 readImage)→ `hasImage→readImage` → `readFiles` 探测,token 变了才取图片字节。
- **`Clipboard.readImage()` 的 `url` 是 `data:image/<fmt>;base64,...` 完整 data URL**(实测 Windows 位图是 bmp,不一定是 PNG),`fetch(url)` 可取字节且不需 network 能力。`size` 是像素宽高。按字节魔数嗅探格式存 rep(`public.bmp/jpeg/gif/webp/png`),写回时重新拼 data URL 给 `writeImage`。
- HTML 多表示:文本 + html 同时存在时存 `public.utf8-plain-text` + `public.html`,preview 取文本;仅 html 时 kind=`html`;写回 `Clipboard.write({text, html})` 已支持(store `loadPayload` 同时读 `blobs/<hash>.txt` 和 `.html`)。
- 历史落盘:`${dataDir}/history/index.json` + `blobs/<hash>.<ext>`;`writeFile` 单次上限 8MiB,故单条上限 8MB;500 条淘汰最旧非 pinned。headless 无 dataDir 时 `HistoryStore` 退化为纯内存。
- 图片行内缩略图 / 预览窗 `Image` 直接用 blob 的 `file:` URL(`pathToFileURL`,按 hash 缓存)→ 落在 `${dataDir}` 下,已被 `fs.read` 授权。

### 测试
- `nsh test` 默认平台是 `ios`,窗口/键盘相关用例要 `open("./tests/panel-harness.tsx", { platform: "windows", width, height })`(headless 桌面会模拟窗口、display、焦点)。
- headless 可测:`windowIds()` / `window(id).state()`(bounds/focused/visible)、`keyboard.press`、`type`、`shows/texts/accessibility/value`、`Storage`;不加载图片(测试里用 `data:` URL 假图,别用未授权的 `file:` URL 会触发能力警告/onError),不测真实剪贴板图片与真实 fs。
- 链接了 Rust nshm 后,headless 测试在宿主本机运行,扩展函数真实执行(可调 `ClipStackNative.cursorPosition()` 等做冒烟;`nsh test` 首次会构建带 crate 的测试宿主,较慢)。
- `tests/panel-harness.tsx`(假数据 + Panel + TipWindow)、`tests/anchor-harness.tsx`(defaultPosition 打开时取值)是测试载体,不要被 `App.tsx` 引用;`App.test.tsx` 覆盖纯逻辑、面板/预览窗/锚定交互与扩展可调用。

## 提交规范

所有提交(含委派 agent 的提交)遵守 **Conventional Commits**,格式 `type(scope): 中文描述`。

- 常用 type:`feat` / `fix` / `docs` / `style` / `refactor` / `perf` / `test` / `build` / `ci` / `chore` / `revert`
- scope 用模块名:`panel` / `tip` / `clipboard` / `store` / `tray` / `ci` 等,不适用可省略
- 破坏性变更在 type 后加 `!`(如 `feat!:`)
- 主题行中文即可;正文写要点:根因、改动、验证结果
- 提交前确认仓库本地 git email 为 noreply:`42728902+sdttttt@users.noreply.github.com`——**ID 必须是 42728902**(与账号 sdttttt 匹配;历史曾抄错 ID 导致提交归属陌生账号)
- 正例:`fix(panel): 热键关闭面板时预览窗遗留`;反例:`修复了一些bug`(无 type/scope,不可检索)
