//! ClipStack 的原生补齐 nshm:只做 nsh 没有 API 的系统能力。
//!
//! 导出到 TSX 模块 `clipstack-native`:
//! - `clipboard_seq()`:剪贴板变更序号(Windows `GetClipboardSequenceNumber`,macOS
//!   `NSPasteboard.changeCount`)。
//! - `clipboard_extra()`:附加信息 JSON `{"html": string|null, "concealed": bool}`。
//! - `write_files(paths)`:把本地路径列表写入剪贴板为文件(Windows `CF_HDROP`,macOS 文件 URL)。
//! - `caret_position()` / `cursor_position()`:光标/鼠标位置,已换算成 nsh 屏幕 point 坐标。
//!
//! Windows 与 macOS 已实现;其它平台分支暂为占位(编译通过,返回空/0/false,由 TSX 回退)。
//!
//! 文件布局:各平台的 `imp` 实现拆在 `src/macos.rs` / `src/windows.rs` / `src/fallback.rs`,
//! 由本文件按 `cfg` + `#[path]` 引入(实现里的 `pub(super)` 的 super 即本文件,调用侧不变)。

use nsh_core::prelude::*;

/// ClipStack 原生能力集合。
#[module]
pub struct ClipStackNative;

#[module]
impl ClipStackNative {
    /// 剪贴板变更序号(每次系统剪贴板内容变化递增)。
    pub fn clipboard_seq() -> u32 {
        imp::clipboard_seq()
    }

    /// 附加剪贴板信息,JSON:`{"html": string | null, "concealed": bool}`。
    /// `html` 是 HTML 片段(CF_HTML 的 StartFragment..EndFragment);`concealed` 表示隐私标记。
    pub fn clipboard_extra() -> String {
        imp::clipboard_extra()
    }

    /// 把本地路径列表作为文件写入剪贴板;成功返回 true。
    pub fn write_files(paths: Vec<String>) -> bool {
        imp::write_files(&paths)
    }

    /// 当前文本光标位置 `[x, y]`(nsh 屏幕 point 坐标,从主屏左上角起);取不到返回 null。
    pub fn caret_position() -> Option<Vec<f64>> {
        imp::caret_position()
    }

    /// 鼠标指针位置 `[x, y]`(nsh 屏幕 point 坐标);取不到返回 null。
    pub fn cursor_position() -> Option<Vec<f64>> {
        imp::cursor_position()
    }
}

#[native_module("clipstack-native")]
fn native(registry: &mut Registry) {
    registry.module::<ClipStackNative>();
}

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;

#[cfg(windows)]
#[path = "windows.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "macos")))]
#[path = "fallback.rs"]
mod imp;
