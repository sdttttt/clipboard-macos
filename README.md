# ClipStack

macOS 剪贴板历史工具:菜单栏常驻,**Option+V** 呼出毛玻璃面板,搜索、选历史、一键回贴。

## 功能

- 自动记录文本/富文本/HTML/图片/文件类剪贴板历史(redb 持久化,上限 500 条)
- **Option+V** 呼出面板;**↑↓** 导航、**Enter** 选中、**Esc** 关闭
- 选中条目(Enter/点击/Cmd+1..9)= 写回剪贴板 + 自动 Cmd+V 粘贴到原输入框光标处(需辅助功能权限;未授权则仅写回剪贴板)
- 实时搜索(支持中文/拼音 IME);**Cmd+1..9** 直选、**Cmd+Delete** 删除
- 鼠标悬停或键盘选中长条目,面板外侧浮窗显示**完整内容**(可滚动/选中)
- 鼠标点击条目 = 选中并粘贴;点击面板外自动关闭
- 面板优先出现在**输入光标附近**(需辅助功能权限),拿不到则显示在状态栏图标下方
- 深色毛玻璃 UI(gpui 0.2.2),列表虚拟化

## 构建与运行

需要完整 Xcode(含 Metal Toolchain)与 Rust:

```bash
./scripts/bundle.sh          # 编译 Rust + Swift helper,产出 build/ClipStack.app
open build/ClipStack.app
```

- 历史数据:`~/Library/Application Support/ClipStack/history.redb`(删除即重置)
- 单元测试:`cargo test`

## 可选权限

**辅助功能**(系统设置 → 隐私与安全性 → 辅助功能):允许 ClipStack 读取当前输入光标位置,让面板出现在光标附近。不授权也能用,面板会显示在状态栏图标下方。

## 架构

Rust + AppKit(objc2)业务层(剪贴板捕获/存储/写回/状态栏)+ gpui 渲染面板 + Swift 热键 helper 子进程(Option+V)。细节见 [CLAUDE.md](CLAUDE.md)。
