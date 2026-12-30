//! ClipStack 原生能力的其它平台占位(返回空/0/false,TSX 回退轮询/居中)。
//! 由 lib.rs 按 `cfg(not(any(windows, target_os = "macos")))` + `#[path]` 引入为 `imp` 模块。

// 其它平台占位:TSX 在这些平台回退 PollingClipboardSource / 居中定位。

pub(super) fn clipboard_seq() -> u32 {
    0
}

pub(super) fn clipboard_extra() -> String {
    r#"{"html":null,"concealed":false}"#.to_owned()
}

pub(super) fn write_files(_paths: &[String]) -> bool {
    false
}

pub(super) fn caret_position() -> Option<Vec<f64>> {
    None
}

pub(super) fn cursor_position() -> Option<Vec<f64>> {
    None
}
