# CLAUDE.md

本文件提供 Claude Code 在此仓库工作时所需的项目背景。

## 项目概述

ClipStack — 剪贴板历史工具,**nsh (nsh.dev) TSX 原生应用**,支持 Windows / macOS(旧 Go/mygo 实现已删除)。

- bundle id `dev.kms.clipstack`;托盘常驻,全局热键 **Alt+V**(macOS Option+V)呼出/收起 popup 面板
- 面板:搜索 Input + 虚拟化 List + 键盘(`↑↓`/Enter/Esc/`mod+1..9`/`mod+Backspace`);失焦关闭,`quitMode: "explicit"`(窗口关闭不退出)
- 第二个窗口 `tip`(`kind="panel"`, `focusable={false}` `activate={false}`):选中图片或 >80 字长文本时在面板旁显示大图/全文预览,不抢焦点
- 存储:`fs/promises` 落 `${dataDir}/history/`(index.json + blobs/<hash>.<ext>);sha256 去重 bump、pinned、500 条上限、8MB 单条上限
- 剪贴板:纯 TSX 300ms 轮询(`ClipboardSource` 接口已留好,后续可换 Rust ext 的 seq 判断);文本 / 图片 / 文件列表捕获与写回
- 无 Rust 代码(ext/clipstack-native 尚未做);macOS 端未实机验证

## 常用命令

```bash
nsh run                          # 开发模式(热更新)
nsh check                        # 类型检查(首次下载 TS7);生成 .nsh/types
nsh build                        # 打包到 .nsh/out
nsh test                         # headless 测试(默认 iOS 平台;窗口用例显式 platform:"windows")
nsh package --target windows     # Windows 产物 .nsh/out/ClipStack/ + ClipStack.zip
nsh package --target macos       # 只能在 macOS 上执行(可加 --sign -)
```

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

### 剪贴板与存储
- nsh Clipboard 没有变更事件 / 序列号 / 读 HTML / 写文件列表。`src/clipboard.ts` 的 `ClipboardSource`(`poll()` + `resync()`)是接口层,当前 `PollingClipboardSource` 每 300ms 按 `hasText→readText`(有文本不调 readImage)→ `hasImage→readImage` → `readFiles` 探测,token 变了才取图片字节;写回后 `resync()` 防自捕获。
- **`Clipboard.readImage()` 的 `url` 是 `data:image/<fmt>;base64,...` 完整 data URL**(实测 Windows 位图是 bmp,不一定是 PNG),`fetch(url)` 可取字节且不需 network 能力。`size` 是像素宽高。按字节魔数嗅探格式存 rep(`public.bmp/jpeg/gif/webp/png`),写回时重新拼 data URL 给 `writeImage`。
- 历史落盘:`${dataDir}/history/index.json` + `blobs/<hash>.<ext>`;`writeFile` 单次上限 8MiB,故单条上限 8MB;500 条淘汰最旧非 pinned。headless 无 dataDir 时 `HistoryStore` 退化为纯内存。
- 图片行内缩略图 / 预览窗 `Image` 直接用 blob 的 `file:` URL(`pathToFileURL`,按 hash 缓存)→ 落在 `${dataDir}` 下,已被 `fs.read` 授权。

### 测试
- `nsh test` 默认平台是 `ios`,窗口/键盘相关用例要 `open("./tests/panel-harness.tsx", { platform: "windows", width, height })`(headless 桌面会模拟窗口、display、焦点)。
- headless 可测:`windowIds()` / `window(id).state()`(bounds/focused/visible)、`keyboard.press`、`type`、`shows/texts/accessibility/value`、`Storage`;不加载图片(测试里用 `data:` URL 假图,别用未授权的 `file:` URL 会触发能力警告/onError),不测真实剪贴板图片与真实 fs。
- `tests/panel-harness.tsx` 是测试载体(假数据 + Panel + TipWindow),不要被 `App.tsx` 引用;`App.test.tsx` 里 13 个用例覆盖纯逻辑与面板/预览窗交互。

## 提交规范

所有提交(含委派 agent 的提交)遵守 **Conventional Commits**,格式 `type(scope): 中文描述`。

- 常用 type:`feat` / `fix` / `docs` / `style` / `refactor` / `perf` / `test` / `build` / `ci` / `chore` / `revert`
- scope 用模块名:`panel` / `tip` / `clipboard` / `store` / `tray` / `ci` 等,不适用可省略
- 破坏性变更在 type 后加 `!`(如 `feat!:`)
- 主题行中文即可;正文写要点:根因、改动、验证结果
- 提交前确认仓库本地 git email 为 noreply:`42728902+sdttttt@users.noreply.github.com`——**ID 必须是 42728902**(与账号 sdttttt 匹配;历史曾抄错 ID 导致提交归属陌生账号)
- 正例:`fix(panel): 热键关闭面板时预览窗遗留`;反例:`修复了一些bug`(无 type/scope,不可检索)
