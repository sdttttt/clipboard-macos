//! 全局输入光标(插入点)位置查询(AXUIElement / ApplicationServices)。
//!
//! Option+V 呼出面板时,若目标 app 存在焦点文本控件,把面板锚定到插入点
//! 附近;**需要「辅助功能」权限**;未授权、无焦点文本、或控件不支持 AX
//! 时返回 None,调用方回退到状态栏图标下方的默认位置。

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2_foundation::NSString;

type CFTypeRef = *const c_void;
type AXUIElementRef = *mut c_void;
type AXValueRef = *const c_void;

/// AXValue 类型:CFRange
const AX_VALUE_CF_RANGE: u32 = 4;
/// AXValue 类型:CGRect
const AX_VALUE_CG_RECT: u32 = 3;

#[repr(C)]
#[derive(Default)]
struct CFRange {
    location: isize,
    length: isize,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: AXUIElementRef,
        attribute: CFTypeRef,
        parameter: CFTypeRef,
        result: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout: f32) -> i32;
    fn AXValueGetValue(value: AXValueRef, the_type: u32, value_ptr: *mut c_void) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
}

/// 是否已获「辅助功能」权限(光标查询与模拟 Cmd+V 共用)
pub fn is_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// 当前焦点文本控件插入点的屏幕坐标(CG 全局坐标:主屏左上原点,y 向下)。
/// 需要辅助功能权限;任何一步失败返回 None。
pub fn caret_screen_point() -> Option<(f64, f64)> {
    unsafe {
        if AXIsProcessTrusted() == 0 {
            return None;
        }
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return None;
        }
        // 目标 app 卡顿时避免长时间阻塞(秒)
        AXUIElementSetMessagingTimeout(system, 0.5);

        let focused = copy_attr(system, "AXFocusedUIElement");
        CFRelease(system as CFTypeRef);
        let Some(focused) = focused else { return None };

        // 焦点元素的选中范围(AXValue<CFRange>)
        let Some(range_val) = copy_attr(focused as AXUIElementRef, "AXSelectedTextRange") else {
            CFRelease(focused);
            return None;
        };
        let mut range = CFRange::default();
        let ok = AXValueGetValue(
            range_val as AXValueRef,
            AX_VALUE_CF_RANGE,
            &mut range as *mut CFRange as *mut c_void,
        );
        if ok == 0 {
            CFRelease(range_val);
            CFRelease(focused);
            return None;
        }

        // 该范围的屏幕矩形(AXValue<CGRect>)
        let attr = NSString::from_str("AXBoundsForRange");
        let mut bounds_val: CFTypeRef = std::ptr::null();
        let err = AXUIElementCopyParameterizedAttributeValue(
            focused as AXUIElementRef,
            Retained::as_ptr(&attr) as CFTypeRef,
            range_val,
            &mut bounds_val,
        );
        CFRelease(range_val);
        CFRelease(focused);
        if err != 0 || bounds_val.is_null() {
            return None;
        }
        let mut rect = CGRect::default();
        let ok = AXValueGetValue(
            bounds_val as AXValueRef,
            AX_VALUE_CG_RECT,
            &mut rect as *mut CGRect as *mut c_void,
        );
        CFRelease(bounds_val);
        if ok == 0 {
            return None;
        }
        // 用插入点底边(光标所在行下沿)
        Some((rect.origin.x, rect.origin.y + rect.size.height))
    }
}

/// 读 AX 属性;成功返回 CF 对象(调用方负责 CFRelease)
unsafe fn copy_attr(element: AXUIElementRef, name: &str) -> Option<CFTypeRef> {
    let key = NSString::from_str(name);
    let mut val: CFTypeRef = std::ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValue(element, Retained::as_ptr(&key) as CFTypeRef, &mut val)
    };
    if err == 0 && !val.is_null() {
        Some(val)
    } else {
        None
    }
}
