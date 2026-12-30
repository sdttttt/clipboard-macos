//! ClipStack 原生能力的 macOS 实现(NSPasteboard / AX / CoreGraphics)。
//! 由 lib.rs 按 `cfg(target_os = "macos")` + `#[path]` 引入为 `imp` 模块。

use std::ffi::c_void;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeHTML, NSPasteboardWriting};
use objc2_foundation::{ns_string, NSArray, NSString, NSURL};

// objc2 系 crate 不自动链接系统 framework,这里补上(类符号与 AX/CG C 符号都在这些库里)。
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

// ---------------------------------------------------------------------
// 剪贴板(NSPasteboard)
// ---------------------------------------------------------------------

pub(super) fn clipboard_seq() -> u32 {
    let pb = NSPasteboard::generalPasteboard();
    // SAFETY: 纯查询,ObjC 消息发送由 objc2 处理。
    pb.changeCount() as u32
}

pub(super) fn clipboard_extra() -> String {
    let pb = NSPasteboard::generalPasteboard();
    let mut concealed = false;
    let mut html: Option<String> = None;

    // 隐私标记:https://nspasteboard.org 约定(密码管理器/临时内容),
    // 对齐 Windows 版识别 ExcludeClipboardContentFromMonitorProcessing 的行为。
    if let Some(types) = pb.types() {
        for t in types.iter() {
            let name = t.to_string();
            if name == "org.nspasteboard.ConcealedType"
                || name == "org.nspasteboard.TransientType"
            {
                concealed = true;
                break;
            }
        }
    }

    // public.html 的数据即 HTML 原文(Windows 版 CF_HTML 只留 StartFragment..EndFragment,
    // 这里已经是片段级内容,直接用)。
    if let Some(data) = pb.dataForType(unsafe { NSPasteboardTypeHTML }) {
        let mut bytes = data.to_vec();
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        if !bytes.is_empty() {
            html = Some(String::from_utf8_lossy(&bytes).into_owned());
        }
    }

    json_extra(html.as_deref(), concealed)
}

pub(super) fn write_files(paths: &[String]) -> bool {
    if paths.is_empty() {
        return false;
    }
    let pb = NSPasteboard::generalPasteboard();
    // clearContents 返回新的 change count,失败(拿不到剪贴板)返回 0。
    if pb.clearContents() == 0 {
        return false;
    }
    let objects: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
        .iter()
        .map(|p| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(p));
            // SAFETY: NSURL 符合 NSPasteboardWriting(objc2-app-kit 提供 conformance),
            // 具体类 → protocol 对象是指针重解释,无运行时检查需要。
            unsafe { Retained::cast_unchecked::<ProtocolObject<dyn NSPasteboardWriting>>(url) }
        })
        .collect();
    pb.writeObjects(&NSArray::from_retained_slice(&objects))
}

// ---------------------------------------------------------------------
// 光标 / 鼠标位置(AX + CoreGraphics)
//
// macOS 的全局屏幕坐标本身就是 top-left origin points,与 nsh displays()/setBounds
// 同一坐标系,无需换算(Windows 版需要的那套显示器布局换算在 macOS 上不存在)。
// ---------------------------------------------------------------------

type CFTypeRef = *const c_void;
type AXUIElementRef = *mut c_void;
type AXValueRef = *mut c_void;

#[repr(C)]
struct CFRange {
    location: isize,
    length: isize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

const K_AX_ERROR_SUCCESS: i32 = 0;
/// AXValueType:kAXValueCFRangeType。
const K_AX_VALUE_CF_RANGE: u32 = 3;
/// AXValueType:kAXValueCGRectType。
const K_AX_VALUE_CG_RECT: u32 = 4;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    /// `Boolean AXIsProcessTrusted(void)`。
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFTypeRef,
        value: *mut *mut c_void,
    ) -> i32;
    // 老名字 `AXUIElementCopyAttributeValueWithParameter` 不在任何 tbd 里(链接失败),
    // 用同签名的现代名(10.3 起)。
    fn AXUIElementCopyParameterizedAttributeValue(
        element: AXUIElementRef,
        attribute: CFTypeRef,
        parameter: AXValueRef,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXValueCreate(value_type: u32, value_ptr: *const c_void) -> AXValueRef;
    fn AXValueGetValue(value: AXValueRef, value_type: u32, value_ptr: *mut c_void) -> u8;
}
// 注意:kAX*Attribute 常量在 AXAttributeConstants.h 里是 `#define ... CFSTR("AX…")` 宏,
// 不是任何 framework 的导出符号(全 SDK 的 tbd 都没有),不能 extern static 引用,
// 要用 ns_string! 生成等价的编译期 CFString 常量(NSString 与 CFStringRef 同布局)。

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
}

pub(super) fn caret_position() -> Option<Vec<f64>> {
    // SAFETY: AX C 函数按声明调用,所有返回的 CF 引用都用 CFRelease 释放。
    unsafe {
        // 没有辅助功能(Accessibility)权限时直接放弃,TSX 会降级到鼠标位置。
        if AXIsProcessTrusted() == 0 {
            return None;
        }
        let syswide = AXUIElementCreateSystemWide();
        if syswide.is_null() {
            return None;
        }
        // 系统级焦点元素(当前正在输入的应用)。
        let mut focused: *mut c_void = ptr::null_mut();
        let mut err = AXUIElementCopyAttributeValue(
            syswide,
            ptr::from_ref(ns_string!("AXFocusedUIElement")).cast(),
            &mut focused,
        );
        CFRelease(syswide);
        if err != K_AX_ERROR_SUCCESS || focused.is_null() {
            return None;
        }
        // 选区范围(CFRange 的 AXValue)。
        let mut range_value: *mut c_void = ptr::null_mut();
        err = AXUIElementCopyAttributeValue(
            focused,
            ptr::from_ref(ns_string!("AXSelectedTextRange")).cast(),
            &mut range_value,
        );
        if err != K_AX_ERROR_SUCCESS || range_value.is_null() {
            CFRelease(focused);
            return None;
        }
        let mut range = CFRange { location: 0, length: 0 };
        let ok = AXValueGetValue(
            range_value,
            K_AX_VALUE_CF_RANGE,
            (&mut range as *mut CFRange).cast(),
        );
        CFRelease(range_value);
        if ok == 0 {
            CFRelease(focused);
            return None;
        }
        // 用选区范围查文字边界矩形(kAXBoundsForRange)。
        let parameter = AXValueCreate(K_AX_VALUE_CF_RANGE, (&range as *const CFRange).cast());
        if parameter.is_null() {
            CFRelease(focused);
            return None;
        }
        let mut bounds_value: *mut c_void = ptr::null_mut();
        err = AXUIElementCopyParameterizedAttributeValue(
            focused,
            ptr::from_ref(ns_string!("AXBoundsForRange")).cast(),
            parameter,
            &mut bounds_value,
        );
        CFRelease(parameter);
        CFRelease(focused);
        if err != K_AX_ERROR_SUCCESS || bounds_value.is_null() {
            return None;
        }
        let mut rect = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 0.0, height: 0.0 },
        };
        let ok = AXValueGetValue(
            bounds_value,
            K_AX_VALUE_CG_RECT,
            (&mut rect as *mut CGRect).cast(),
        );
        CFRelease(bounds_value);
        if ok == 0 {
            return None;
        }
        // 插入点(空选区)bounds 宽高为 0,origin 即插入点位置,同样有效。
        Some(vec![rect.origin.x, rect.origin.y])
    }
}

pub(super) fn cursor_position() -> Option<Vec<f64>> {
    // SAFETY: CGEventCreate(NULL) 返回的事件自带当前鼠标位置,取完即释放。
    unsafe {
        let event = CGEventCreate(ptr::null());
        if event.is_null() {
            return None;
        }
        let point = CGEventGetLocation(event);
        CFRelease(event);
        Some(vec![point.x, point.y])
    }
}

// 与 Windows 版完全一致的 JSON 手工拼接(避免额外依赖)。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_extra_matches_windows_format() {
        assert_eq!(json_extra(None, false), r#"{"html":null,"concealed":false}"#);
        assert_eq!(
            json_extra(Some("<b>hi</b>"), true),
            r#"{"html":"<b>hi</b>","concealed":true}"#
        );
    }

    #[test]
    fn json_string_escapes_control_chars() {
        assert_eq!(json_string("a\"b\\c\nd\te"), "\"a\\\"b\\\\c\\nd\\te\"");
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }
}
