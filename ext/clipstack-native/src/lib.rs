//! ClipStack 的原生补齐 nshm:只做 nsh 没有 API 的系统能力。
//!
//! 导出到 TSX 模块 `clipstack-native`:
//! - `clipboard_seq()`:剪贴板变更序号(Windows `GetClipboardSequenceNumber`)。
//! - `clipboard_extra()`:附加信息 JSON `{"html": string|null, "concealed": bool}`。
//! - `write_files(paths)`:把本地路径列表写入剪贴板为文件(Windows `CF_HDROP`)。
//! - `caret_position()` / `cursor_position()`:光标/鼠标位置,已换算成 nsh 屏幕 point 坐标。
//!
//! Windows 已实现;macOS 分支暂为占位(编译通过,返回空/0/false,由 TSX 回退)。

use nsh_core::prelude::*;

/// ClipStack 原生能力集合。
#[module]
pub struct ClipStackNative;

#[module]
impl ClipStackNative {
    /// 剪贴板变更序号(每次系统剪贴板内容变化递增;macOS 暂未实现,返回 0)。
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

#[cfg(not(windows))]
mod imp {
    // macOS 占位:TSX 在非 Windows 平台回退 PollingClipboardSource / 居中定位。
    // 后续可在 macOS 上用 NSPasteboard.changeCount / AXUIElement / NSEvent / CF_HTML 等价实现。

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
}

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;
    use std::time::Duration;

    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors,
        GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
        IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, EDD_GET_DEVICE_INTERFACE_NAME, GetCursorPos, GetGUIThreadInfo,
        GUITHREADINFO, MONITORINFOF_PRIMARY, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    // ---------------------------------------------------------------------
    // 剪贴板
    // ---------------------------------------------------------------------

    pub(super) fn clipboard_seq() -> u32 {
        // SAFETY: 纯查询,无参数。
        unsafe { GetClipboardSequenceNumber() }
    }

    pub(super) fn clipboard_extra() -> String {
        let mut html: Option<String> = None;
        let mut concealed = false;

        if open_clipboard(None) {
            // SAFETY: 剪贴板由本函数打开,下面只读取数据并在末尾 CloseClipboard。
            unsafe {
                let html_format = RegisterClipboardFormatW(w!("HTML Format"));
                if html_format != 0 && IsClipboardFormatAvailable(html_format).is_ok() {
                    if let Ok(handle) = GetClipboardData(html_format) {
                        html = handle_bytes(handle).and_then(|bytes| parse_cf_html(&bytes));
                    }
                }

                // 隐私标记:Windows 云剪贴板/密码管理器约定。
                let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
                if exclude != 0 && IsClipboardFormatAvailable(exclude).is_ok() {
                    concealed = true;
                }
                if !concealed {
                    let can_include = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
                    if can_include != 0 && IsClipboardFormatAvailable(can_include).is_ok() {
                        if let Ok(handle) = GetClipboardData(can_include) {
                            if let Some(bytes) = handle_bytes(handle) {
                                if bytes.len() >= 4 {
                                    let flag = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                                    if flag == 0 {
                                        concealed = true;
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = CloseClipboard();
            }
        }

        json_extra(html.as_deref(), concealed)
    }

    pub(super) fn write_files(paths: &[String]) -> bool {
        if paths.is_empty() {
            return false;
        }
        // CF_HDROP 数据:DROPFILES(20 字节)+ UTF-16 路径列表(每个 NUL 结尾,最后再补 NUL)。
        let mut units: Vec<u16> = Vec::new();
        for path in paths {
            units.extend(path.encode_utf16());
            units.push(0);
        }
        units.push(0);
        const DROPFILES_SIZE: usize = 20; // DWORD pFiles + POINT pt + BOOL fNC + BOOL fWide
        const CF_HDROP: u32 = 15;
        let bytes_len = DROPFILES_SIZE + units.len() * 2;

        let Some(owner) = owner_hwnd() else {
            return false;
        };
        if !open_clipboard(Some(owner)) {
            return false;
        }
        let mut ok = false;
        // SAFETY: 本函数持有打开的剪贴板;HGLOBAL 由 GlobalAlloc 分配并在成功后交给系统。
        unsafe {
            if EmptyClipboard().is_ok() {
                if let Ok(hglobal) = GlobalAlloc(GMEM_MOVEABLE, bytes_len) {
                    let ptr = GlobalLock(hglobal) as *mut u8;
                    if !ptr.is_null() {
                        std::ptr::write_bytes(ptr, 0, DROPFILES_SIZE);
                        (ptr as *mut u32).write_unaligned(DROPFILES_SIZE as u32); // pFiles
                        ptr.add(16).cast::<i32>().write_unaligned(1); // fWide = TRUE
                        let dst = ptr.add(DROPFILES_SIZE).cast::<u16>();
                        std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
                        let _ = GlobalUnlock(hglobal);
                        if SetClipboardData(CF_HDROP, Some(HANDLE(hglobal.0))).is_ok() {
                            ok = true; // 所有权已移交剪贴板,不能再 GlobalFree
                        } else {
                            let _ = GlobalFree(Some(hglobal));
                        }
                    } else {
                        let _ = GlobalFree(Some(hglobal));
                    }
                }
            }
            let _ = CloseClipboard();
        }
        ok
    }

    fn open_clipboard(owner: Option<HWND>) -> bool {
        for _ in 0..8 {
            // SAFETY: owner 为 None 或本进程窗口句柄。
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        false
    }

    /// 写剪贴板需要一个本任务的窗口作为 owner(OpenClipboard(NULL) 后 EmptyClipboard 会把 owner 置空,
    /// 导致 SetClipboardData 失败)。懒创建一个不可见的 STATIC 窗口。
    fn owner_hwnd() -> Option<HWND> {
        static OWNER: OnceLock<usize> = OnceLock::new();
        let raw = *OWNER.get_or_init(|| {
            // SAFETY: 使用系统内置 "STATIC" 窗口类,不注册自定义类;创建后从不显示。
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("clipstack-native"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .map(|h| h.0 as usize)
            .unwrap_or(0)
        });
        if raw == 0 {
            None
        } else {
            Some(HWND(raw as *mut core::ffi::c_void))
        }
    }

    /// SAFETY: 调用方必须已打开剪贴板,且 handle 是该剪贴板里的 HGLOBAL 数据。
    unsafe fn handle_bytes(handle: HANDLE) -> Option<Vec<u8>> {
        if handle.0.is_null() {
            return None;
        }
        let hglobal = HGLOBAL(handle.0);
        // SAFETY: HGLOBAL 来自 GetClipboardData,GlobalLock 返回可读指针。
        let ptr = unsafe { GlobalLock(hglobal) };
        if ptr.is_null() {
            return None;
        }
        let size = unsafe { GlobalSize(hglobal) };
        let bytes = if size == 0 {
            None
        } else {
            Some(unsafe { std::slice::from_raw_parts(ptr as *const u8, size) }.to_vec())
        };
        let _ = unsafe { GlobalUnlock(hglobal) };
        bytes
    }

    /// 解析 CF_HTML:头部 `Key:Value` 行(字节偏移),取 StartFragment..EndFragment(退回 StartHTML..EndHTML)。
    fn parse_cf_html(data: &[u8]) -> Option<String> {
        let header_end = find_header_end(data)?;
        let header = String::from_utf8_lossy(&data[..header_end]);
        let mut start_fragment = None;
        let mut end_fragment = None;
        let mut start_html = None;
        let mut end_html = None;
        for line in header.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let parsed = value.trim().parse::<usize>().ok();
            match key.trim().to_ascii_lowercase().as_str() {
                "startfragment" => start_fragment = parsed,
                "endfragment" => end_fragment = parsed,
                "starthtml" => start_html = parsed,
                "endhtml" => end_html = parsed,
                _ => {}
            }
        }
        let (start, end) = match (start_fragment, end_fragment) {
            (Some(s), Some(e)) if s < e => (s, e),
            _ => match (start_html, end_html) {
                (Some(s), Some(e)) if s < e => (s, e),
                _ => return None,
            },
        };
        if end > data.len() {
            return None;
        }
        let mut fragment = &data[start..end];
        while fragment.last() == Some(&0) {
            fragment = &fragment[..fragment.len() - 1];
        }
        if fragment.is_empty() {
            return None;
        }
        Some(String::from_utf8_lossy(fragment).into_owned())
    }

    fn find_header_end(data: &[u8]) -> Option<usize> {
        let limit = data.len().min(8192);
        let mut i = 0;
        while i < limit {
            if data[i] == b'\n' {
                if i + 1 < limit && data[i + 1] == b'\n' {
                    return Some(i + 2);
                }
                if i + 2 < limit && data[i + 1] == b'\r' && data[i + 2] == b'\n' {
                    return Some(i + 3);
                }
            }
            i += 1;
        }
        None
    }

    fn json_extra(html: Option<&str>, concealed: bool) -> String {
        match html {
            Some(html) => format!(
                "{{\"html\":{},\"concealed\":{concealed}}}",
                json_string(html)
            ),
            None => format!("{{\"html\":null,\"concealed\":{concealed}}}"),
        }
    }

    fn json_string(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    // ---------------------------------------------------------------------
    // 光标 / 鼠标位置 + 物理像素 → nsh 屏幕 point 坐标
    // ---------------------------------------------------------------------

    pub(super) fn caret_position() -> Option<Vec<f64>> {
        with_monitor_awareness(|| {
            // SAFETY: GUITHREADINFO 按结构体大小初始化;GetGUIThreadInfo(0) 查前台线程。
            unsafe {
                let mut info = GUITHREADINFO {
                    cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                if GetGUIThreadInfo(0, &mut info).is_err() {
                    return None;
                }
                if info.hwndCaret.0.is_null() {
                    return None;
                }
                let rc = info.rcCaret;
                if rc.left == 0 && rc.top == 0 && rc.right == 0 && rc.bottom == 0 {
                    return None;
                }
                let mut pt = POINT {
                    x: rc.left,
                    y: rc.bottom,
                };
                if !ClientToScreen(info.hwndCaret, &mut pt).as_bool() {
                    return None;
                }
                to_points(pt.x, pt.y)
            }
        })
    }

    pub(super) fn cursor_position() -> Option<Vec<f64>> {
        with_monitor_awareness(|| {
            // SAFETY: POINT 是输出参数。
            unsafe {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_err() {
                    return None;
                }
                to_points(pt.x, pt.y)
            }
        })
    }

    /// 在 per-monitor DPI aware 线程上下文里执行(真实 app 进程已全局设置;headless 测试等场景兜底),
    /// 保证 Win32 返回的是物理像素、与 nsh 的显示器枚举一致。
    fn with_monitor_awareness<T>(f: impl FnOnce() -> T) -> T {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        // SAFETY: 仅临时切换当前线程的 DPI awareness,结束时恢复。
        let previous = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let result = f();
        if !previous.0.is_null() {
            // SAFETY: previous 是 SetThreadDpiAwarenessContext 返回的合法 context。
            unsafe {
                SetThreadDpiAwarenessContext(previous);
            }
        }
        result
    }

    /// 一个显示器的原生像素区域、缩放与在 nsh 坐标中的布局(与 nsh-platform-windows 一致)。
    #[derive(Clone)]
    struct Monitor {
        native: RECT,
        scale: f32,
        primary: bool,
        id: u64,
        origin_x: f32,
        origin_y: f32,
        width_pt: f32,
        height_pt: f32,
    }

    #[derive(Clone, Copy)]
    enum Side {
        Right,
        Left,
        Below,
        Above,
    }

    fn read_monitors() -> Vec<Monitor> {
        unsafe extern "system" fn collect(
            monitor: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> windows::core::BOOL {
            // SAFETY: data 指向 collect 调用期间的 Vec<Monitor>(EnumDisplayMonitors 同步回调)。
            unsafe {
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                if !GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO).as_bool() {
                    return true.into();
                }
                let native = info.monitorInfo.rcMonitor;
                if native.right <= native.left || native.bottom <= native.top {
                    return true.into();
                }
                let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
                let scale = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                    .is_ok()
                    && dpi_x > 0
                {
                    dpi_x as f32 / 96.0
                } else {
                    1.0
                };
                let device_name = PCWSTR(info.szDevice.as_ptr());
                // 与 nsh 相同的稳定显示器标识(接口路径优先,退回 \\.\DISPLAYn)。
                let mut device = DISPLAY_DEVICEW {
                    cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                let stable = if EnumDisplayDevicesW(
                    device_name,
                    0,
                    &mut device,
                    EDD_GET_DEVICE_INTERFACE_NAME,
                )
                .as_bool()
                    && device.DeviceID[0] != 0
                {
                    utf16z(&device.DeviceID)
                } else {
                    utf16z(&info.szDevice)
                };
                let monitors = &mut *(data.0 as *mut Vec<Monitor>);
                monitors.push(Monitor {
                    native,
                    scale,
                    primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                    id: display_id(stable.as_bytes()),
                    origin_x: 0.0,
                    origin_y: 0.0,
                    width_pt: 0.0,
                    height_pt: 0.0,
                });
                true.into()
            }
        }

        let mut monitors: Vec<Monitor> = Vec::new();
        // SAFETY: collect 只在本次调用中运行,数据指针指向存活到调用返回的 vec。
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect),
                LPARAM(&mut monitors as *mut _ as isize),
            );
        }
        layout_monitors(monitors)
    }

    fn utf16z(units: &[u16]) -> String {
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    }

    /// 与 nsh 的 `DisplayId::from_name` 相同的 FNV-1a(用于排序 tie-break)。
    fn display_id(name: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in name {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// 镜像 nsh-platform-windows 的 `Screens::layout`:主屏在原点,其余屏幕按物理相邻关系排到 point 空间;
    /// 重叠时沿相邻边推移(混合 DPI 下 point 宽高与物理宽高不同)。
    fn layout_monitors(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
        let Some(primary_scale) = monitors
            .iter()
            .find(|m| m.primary)
            .map(|m| m.scale)
            .or_else(|| monitors.first().map(|m| m.scale))
        else {
            return monitors;
        };
        monitors.sort_by_key(|m| (!m.primary, m.native.left, m.native.top, m.id));
        for m in &mut monitors {
            // 初始位置:物理像素按主屏缩放换算(与 nsh 相同)。
            m.origin_x = m.native.left as f32 / primary_scale;
            m.origin_y = m.native.top as f32 / primary_scale;
            m.width_pt = (m.native.right - m.native.left) as f32 / m.scale;
            m.height_pt = (m.native.bottom - m.native.top) as f32 / m.scale;
        }
        let mut placed = vec![false; monitors.len()];
        placed[0] = true;
        loop {
            let mut changed = false;
            for child in 1..monitors.len() {
                if placed[child] {
                    continue;
                }
                let child_w = monitors[child].width_pt;
                let child_h = monitors[child].height_pt;
                let mut best: Option<(f32, (f32, f32))> = None;
                for parent in 0..monitors.len() {
                    if !placed[parent] {
                        continue;
                    }
                    let Some((start, side)) = adjacent(&monitors[parent], &monitors[child]) else {
                        continue;
                    };
                    let mut origin = start;
                    for _ in 0..monitors.len() {
                        let hit = (0..monitors.len())
                            .filter(|&other| placed[other])
                            .map(|other| {
                                (
                                    monitors[other].origin_x,
                                    monitors[other].origin_y,
                                    monitors[other].width_pt,
                                    monitors[other].height_pt,
                                )
                            })
                            .find(|&(ox, oy, ow, oh)| {
                                origin.0 < ox + ow
                                    && origin.0 + child_w > ox
                                    && origin.1 < oy + oh
                                    && origin.1 + child_h > oy
                            });
                        let Some((ox, oy, ow, oh)) = hit else {
                            break;
                        };
                        match side {
                            Side::Right => origin.0 = ox + ow,
                            Side::Left => origin.0 = ox - child_w,
                            Side::Below => origin.1 = oy + oh,
                            Side::Above => origin.1 = oy - child_h,
                        }
                    }
                    let moved = (origin.0 - start.0).abs() + (origin.1 - start.1).abs();
                    if best.is_none_or(|(least, _)| moved < least) {
                        best = Some((moved, origin));
                    }
                }
                if let Some((_, origin)) = best {
                    monitors[child].origin_x = origin.0;
                    monitors[child].origin_y = origin.1;
                    placed[child] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        monitors
    }

    fn adjacent(parent: &Monitor, child: &Monitor) -> Option<((f32, f32), Side)> {
        let p = parent.native;
        let c = child.native;
        let x = parent.origin_x + (c.left - p.left) as f32 / parent.scale;
        let y = parent.origin_y + (c.top - p.top) as f32 / parent.scale;
        if p.top.max(c.top) <= p.bottom.min(c.bottom) {
            if c.left == p.right {
                return Some(((parent.origin_x + parent.width_pt, y), Side::Right));
            }
            if c.right == p.left {
                return Some((
                    (parent.origin_x - child.width_pt, y),
                    Side::Left,
                ));
            }
        }
        if p.left.max(c.left) <= p.right.min(c.right) {
            if c.top == p.bottom {
                return Some(((x, parent.origin_y + parent.height_pt), Side::Below));
            }
            if c.bottom == p.top {
                return Some((
                    (x, parent.origin_y - child.height_pt),
                    Side::Above,
                ));
            }
        }
        None
    }

    /// 物理屏幕像素 → nsh 屏幕 point 坐标(与 displays()/setBounds 同一套)。
    fn to_points(px: i32, py: i32) -> Option<Vec<f64>> {
        with_monitor_awareness(|| {
            let monitors = read_monitors();
            if monitors.is_empty() {
                return None;
            }
            let monitor = monitors
                .iter()
                .find(|m| {
                    px >= m.native.left
                        && px < m.native.right
                        && py >= m.native.top
                        && py < m.native.bottom
                })
                .or_else(|| {
                    monitors.iter().min_by(|a, b| {
                        let da = dist_sq(px, py, &a.native);
                        let db = dist_sq(px, py, &b.native);
                        da.total_cmp(&db)
                    })
                })?;
            let x = monitor.origin_x + (px - monitor.native.left) as f32 / monitor.scale;
            let y = monitor.origin_y + (py - monitor.native.top) as f32 / monitor.scale;
            Some(vec![x as f64, y as f64])
        })
    }

    fn dist_sq(px: i32, py: i32, r: &RECT) -> f64 {
        let dx = if px < r.left {
            (r.left - px) as f64
        } else if px >= r.right {
            (px - r.right + 1) as f64
        } else {
            0.0
        };
        let dy = if py < r.top {
            (r.top - py) as f64
        } else if py >= r.bottom {
            (py - r.bottom + 1) as f64
        } else {
            0.0
        };
        dx * dx + dy * dy
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn screen(
            id: u64,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            scale: f32,
            primary: bool,
        ) -> Monitor {
            Monitor {
                native: RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
                scale,
                primary,
                id,
                origin_x: 0.0,
                origin_y: 0.0,
                width_pt: 0.0,
                height_pt: 0.0,
            }
        }

        #[test]
        fn layout_places_secondary_next_to_primary() {
            let monitors = layout_monitors(vec![
                screen(2, 1920, 0, 3840, 1080, 1.0, false),
                screen(1, 0, 0, 1920, 1080, 1.0, true),
            ]);
            assert!(monitors[0].primary);
            assert_eq!((monitors[0].origin_x, monitors[0].origin_y), (0.0, 0.0));
            assert_eq!((monitors[1].origin_x, monitors[1].origin_y), (1920.0, 0.0));
        }

        #[test]
        fn layout_mixed_dpi_stacked_matches_nsh() {
            // 与 nsh-platform-windows screens.rs 测试一致:200% 主屏(3840x2160 物理 → 1920x1080 point)
            // + 右侧上下两台 100% 显示器。
            let monitors = layout_monitors(vec![
                screen(1, 0, 0, 3840, 2160, 2.0, true),
                screen(2, 3840, 0, 5760, 1080, 1.0, false),
                screen(3, 3840, 1080, 5760, 2160, 1.0, false),
            ]);
            let upper = monitors.iter().find(|m| m.id == 2).unwrap();
            let lower = monitors.iter().find(|m| m.id == 3).unwrap();
            assert_eq!((upper.origin_x, upper.origin_y), (1920.0, 0.0));
            assert_eq!((lower.origin_x, lower.origin_y), (1920.0, 1080.0));
            assert_eq!((upper.width_pt, upper.height_pt), (1920.0, 1080.0));
        }

        #[test]
        fn layout_150_primary_with_100_secondary() {
            // 150% 主屏(2560x1440 物理 → 1706.67x960 point)+ 右侧 100% 副屏(1920x1080)
            let monitors = layout_monitors(vec![
                screen(2, 2560, 0, 4480, 1080, 1.0, false),
                screen(1, 0, 0, 2560, 1440, 1.5, true),
            ]);
            let primary = monitors.iter().find(|m| m.primary).unwrap();
            let secondary = monitors.iter().find(|m| !m.primary).unwrap();
            assert!(primary.width_pt - 2560.0 / 1.5 < 0.01);
            assert!((secondary.origin_x - 2560.0 / 1.5).abs() < 0.01);
            assert_eq!((secondary.width_pt, secondary.height_pt), (1920.0, 1080.0));
            // 物理 (1280, 720) 在主屏 → point (853.33, 480)
            let x = primary.origin_x + (1280 - primary.native.left) as f32 / primary.scale;
            let y = primary.origin_y + (720 - primary.native.top) as f32 / primary.scale;
            assert!((x - 1280.0 / 1.5).abs() < 0.01);
            assert!((y - 480.0).abs() < 0.01);
        }

        fn cf_html(start_html: usize, end_html: usize, start_frag: usize, end_frag: usize) -> String {
            format!(
                "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_frag:010}\r\nEndFragment:{end_frag:010}\r\n\r\n"
            )
        }

        fn build_cf_html(prefix: &str, fragment: &str, suffix: &str) -> Vec<u8> {
            let head_len = cf_html(0, 0, 0, 0).len();
            let start_html = head_len;
            let start_frag = head_len + prefix.len();
            let end_frag = start_frag + fragment.len();
            let end_html = head_len + prefix.len() + fragment.len() + suffix.len();
            let mut out =
                cf_html(start_html, end_html, start_frag, end_frag).into_bytes();
            out.extend_from_slice(prefix.as_bytes());
            out.extend_from_slice(fragment.as_bytes());
            out.extend_from_slice(suffix.as_bytes());
            out
        }

        #[test]
        fn parse_cf_html_extracts_fragment() {
            let prefix = "<html><body><!--StartFragment-->";
            let fragment = "<b>hello</b>";
            let suffix = "<!--EndFragment--></body></html>";
            let data = build_cf_html(prefix, fragment, suffix);
            assert_eq!(parse_cf_html(&data).as_deref(), Some("<b>hello</b>"));
        }

        #[test]
        fn parse_cf_html_falls_back_to_start_html() {
            let doc = "<html><body>plain</body></html>";
            let head_len = cf_html(0, 0, 0, 0).len();
            let data = format!("{}{}", cf_html(head_len, head_len + doc.len(), 0, 0), doc);
            assert_eq!(parse_cf_html(data.as_bytes()).as_deref(), Some(doc));
            assert_eq!(parse_cf_html(b"no header"), None);
        }
    }
}
