# ClipStack

剪贴板历史工具,基于 [nsh](https://nsh.dev)(Native Shell)的 TSX 原生应用,支持 **Windows / macOS**。

**Alt+V(Option+V)呼出毛玻璃面板 → 搜索历史 → 回车写回剪贴板,再手动粘贴。**

## 功能

- 托盘常驻:左键开合面板,右键菜单(显示面板 / 退出 ClipStack)
- 全局热键 **Alt+V**(macOS 为 Option+V)呼出/收起面板
- popup 面板:无框、圆角、失焦自动关闭;顶部搜索框自动聚焦(大小写不敏感子串匹配)
- 键盘操作:输入框聚焦时同样生效——`↑/↓` 选择(可按住连发)、`Enter` 写回、`Esc`(搜索词非空先清空,为空再关面板)、`mod+1..9` 直选第 N 条、`mod+Backspace` 删除选中项(`mod` 在 Windows 是 Ctrl,macOS 是 Cmd)
- 虚拟化列表:每行 kind 徽标 + 预览(单行省略)+ 相对时间;选中项高亮;过滤后选中失效自动回落第一条,打开时选中第一条并回到顶部
- 历史存储:fs/promises 落盘;sha256 内容去重(重复复制 bump 并置顶)、`pinned` 排序与淘汰保护、500 条上限(超限淘汰最旧的非 pinned)、单条 8MB 上限、预览 200 字
- 剪贴板捕获与写回:文本、图片(按原始格式存 blob)、文件列表;图片写回支持 PNG/JPEG/GIF/WebP/BMP
- 详情预览窗:选中图片或超过 80 字符的长文本时在面板旁自动弹出(图片 contain 大图 / 文本全文可滚动,超 20KiB 截断),不抢键盘焦点;面板关闭(含失焦)时一起关闭
- 图片条目行内 40×40 缩略图
- 界面跟随系统明暗;Windows 用系统 blur / macOS 用 HUD 材质(视图级 backdrop,按圆角裁切)
- 退出:托盘右键「退出 ClipStack」(窗口关闭不退出应用,`application.quitMode: "explicit"`)

## 环境与安装

需要 [nsh](https://nsh.dev) CLI(本项目在 nsh 0.11.1 上开发):

- **Windows**:
  ```powershell
  irm https://nsh.dev/install.ps1 | iex
  ```
  安装到 `%LOCALAPPDATA%\nsh\bin`,装完重开终端(或把该目录加入 PATH)。
- **macOS**:
  ```sh
  curl -fsSL https://nsh.dev/install.sh | sh
  ```

验证:`nsh --version`。

## 命令

```bash
nsh run                          # 开发模式运行(热更新;首次用之前先确保 nsh 在 PATH 中)
nsh check                        # 类型检查(首次会下载 TypeScript 7)
nsh test                        # headless 测试(不弹窗口)
nsh build                       # 打包 JS/字节码到 .nsh/out
nsh package --target windows    # Windows 上:产出 .nsh/out/ClipStack/ 与 ClipStack.zip
nsh package --target macos      # macOS 上:产出 .nsh/out/ClipStack.app(只能在 macOS 上打)
```

说明:

- `nsh package --target windows`:产物 `.nsh/out/ClipStack/ClipStack.exe`(需和同目录 `nsh\` 一起分发)与 `.nsh/out/ClipStack.zip`;装了 Inno Setup 6 时还会生成 `.nsh/out/ClipStack-setup.exe` 安装器。纯 TSX 应用在本机装有 cargo 时,首次打包会从源码编译 release runner(约 20+ 分钟,之后缓存到 `target/`,再次打包很快)。
- `nsh package --target macos`:产物 `.nsh/out/ClipStack.app`;macOS 包只能在 macOS 上构建。可用 `nsh package --target macos --sign -` 做 ad-hoc 签名(本机可运行)。
- 运行中的 `ClipStack.exe` 会锁住 `.nsh/out/ClipStack` 目录,重新打包前先从托盘退出。

## 数据位置

历史数据保存在应用数据目录下的 `history/`:

- **Windows**:`%APPDATA%\dev.kms.clipstack\history\`
- **macOS**:`~/Library/Application Support/dev.kms.clipstack/history/`

目录内为 `index.json`(条目元信息:hash / kind / preview / createdAt / lastUsedAt / useCount / pinned / reps)和 `blobs/<hash>.<ext>`(每个表示一份原始字节:txt / html / png / jpg / gif / webp / bmp / uris)。旧 Go/mygo 版数据(`~/Library/Application Support/ClipStack/history.bolt`)不迁移、不冲突。

## 已知未迁移

- **面板居中,无光标锚定**:打开时固定居中(`defaultPosition: "center"`),没有旧版的 AX/光标插入点/鼠标位置锚定
- **不读 HTML**:nsh 的 Clipboard 没有读 HTML API,只有纯文本;富文本复制过来仅保留纯文本,无法得到 `text + html` 双表示
- **不识别隐私剪贴板**:无法读取 nspasteboard 类型或 Windows 的 `ExcludeClipboardContentFromMonitorProcessing`,密码管理器等标记内容不会被跳过
- **文件条目写回退化**:没有 `writeFiles`(CF_HDROP / file URL)API,写回时退化为把本地路径按文本写回
- **剪贴板 300ms 轮询**:没有变更通知/序列号,靠轮询探测(`hasText`→`readText`,否则 `hasImage`→`readImage`,否则 `readFiles`),有文本时每轮读一次文本、图片态每轮解码
- **无 pinned 交互 UI**:数据层支持 `pinned` 排序/淘汰保护与 `setPinned`,但面板没有置顶/取消置顶操作
- **调试开关未迁移**:旧版 `CLIPSTACK_DUMP` / `CLIPSTACK_AUTOSHOW` / `CLIPSTACK_SEARCH` 未做(`process.env` 默认读不到自定义环境变量),`CLIPSTACK_IMPORT` 旧 JSON 迁移不做
- **无应用图标**:`nsh.json` 暂未配置 `icon`(托盘图标已有 `assets/tray.svg`)
- **macOS 端未实机验证**:代码与打包配置按跨平台写,但本轮只在 Windows 实机验证过

## 架构

```
App.tsx                入口:信号(entries/query/selected/panelOpen)、Tray、GlobalShortcut、两个 Window、剪贴板轮询接线
nsh.json               应用元信息 + capabilities(fs read/write ${dataDir}、clipboard、application、windows)
src/
  store.ts             HistoryStore:fs 持久化(index.json + blobs/)、sha256 去重 bump、pinned、500 条淘汰、8MB 上限、imageSrc 缓存
  clipboard.ts         剪贴板桥:ClipboardSource 接口 + PollingClipboardSource(300ms 轮询)、snapshotToNewEntry、writeEntryToClipboard
  Panel.tsx            面板:搜索 Input + 虚拟化 List + keymap 键盘绑定 + 空态
  Row.tsx              列表行:缩略图 + kind 徽标 + 预览 + 相对时间 + 选中高亮
  TipWindow.tsx        详情预览窗:第二个 Window(kind=panel,不抢焦点)、图片 contain / 文本 Scroll、定位跟随
  tip.ts               预览纯逻辑:触发判断、全文截断、位置计算
  format.ts            kindLabel / truncate / relTime / file URL 工具
  theme.ts             明暗配色
  types.ts             数据模型(Entry / Rep / Payload 等)
tests/
  panel-harness.tsx    测试用面板 + 预览窗载体(假数据,不被 App 引用)
assets/
  tray.svg             托盘图标(笔记本线稿)
App.test.tsx           测试(纯逻辑 + headless 面板/预览窗交互)
```

CI(GitHub Actions):push / PR 在 windows-latest 与 macos-latest 上跑 `nsh check`、`nsh test`、`nsh package` 并上传产物;打 `v*` tag 自动创建 Release 附上各平台产物。
