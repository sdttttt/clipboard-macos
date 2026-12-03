//! 模拟 Cmd+V:把刚写回剪贴板的内容直接"输入"到原前台 app 的插入点。
//!
//! 用 CoreGraphics 合成键盘事件(HID 层)发送 Cmd+V——需要「辅助功能」
//! 权限(与 input_cursor 的光标查询共用同一授权);未授权时 CGEventPost
//! 会被系统静默丢弃,本函数直接返回,行为退化为仅写回剪贴板。

use std::ffi::c_void;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CFRelease(cf: *const c_void);
}

/// kCGEventFlagMaskCommand
const FLAG_COMMAND: u64 = 0x0010_0000;
/// kVK_ANSI_V
const KEY_V: u16 = 9;
/// kCGHIDEventTap
const HID_TAP: u32 = 0;

/// 发送一次 Cmd+V(主线程调用;需辅助功能权限)
///
/// 未授权时不静默失败:首次调用会弹系统授权引导,并在 stderr 留痕。
/// 重新构建后 cdhash 变化会导致旧授权失效——这是最常见的"突然不能粘贴"原因。
pub fn send_cmd_v() {
    if !crate::input_cursor::is_trusted() {
        crate::input_cursor::request_trust_once();
        eprintln!(
            "[ClipStack] 无辅助功能权限,跳过自动粘贴(内容已写回剪贴板,可手动 Cmd+V);\
             请在 系统设置 → 隐私与安全性 → 辅助功能 中允许 ClipStack"
        );
        return;
    }
    unsafe {
        for down in [true, false] {
            let event = CGEventCreateKeyboardEvent(std::ptr::null(), KEY_V, down);
            if event.is_null() {
                continue;
            }
            CGEventSetFlags(event, FLAG_COMMAND);
            CGEventPost(HID_TAP, event);
            CFRelease(event as *const c_void);
        }
    }
}
