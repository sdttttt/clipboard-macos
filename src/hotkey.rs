//! Carbon 全局快捷键(Option+V)——**在 helper 子进程运行**
//!
//! 2026-12-02 二分实证:gpui 0.2.2 进程内只要访问过 NSPasteboard(任意
//! 线程/时机),Carbon 热键 handler 就永久不再派发(注册返回 0、按键被
//! 吃、handler 静默丢失);同样的代码在纯 AppKit 进程完全正常。
//!
//! 因此热键由独立 helper 进程(同一二进制 `--hotkey-helper`)承担:
//! - helper:不碰剪贴板/不初始化 gpui,注册热键;触发时向 Unix socket
//!   写一个字节
//! - 主进程:监听 socket,在 gpui async 循环里轮询 receiver 触发 toggle
//!
//! 单实例:主进程由 redb 锁保证唯一;helper 注册失败(-9878,已有旧
//! helper 在跑)时直接退出——旧 helper 会向同一 socket 路径发消息,
//! 功能自愈。

use std::ffi::c_void;
use std::io::Write;
use std::sync::Mutex;

use objc2::MainThreadMarker;

use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

type OSStatus = i32;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHotKeyRef = *mut c_void;

// FourCC 常量(见 Carbon Events.h)
const K_EVENT_CLASS_KEYBOARD: u32 = 0x6b657963; // 'keyc'
const K_EVENT_HOT_KEY_PRESSED: u32 = 5; // kEventHotKeyPressed
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = 0x64697263; // 'dire'
const K_TYPE_EVENT_HOT_KEY_ID: u32 = 0x686b6964; // 'hkid'

/// Carbon modifier 位掩码
const OPTION_KEY: u32 = 0x0800; // optionKey

/// macOS virtual key code:V
const KEY_V: u32 = 9;

/// 本 app 热键的 id
const HOTKEY_ID: u32 = 1;

/// helper → 主进程的通知通道
const SOCKET_PATH: &str = "/tmp/dev.kms.clipstack.hotkey.sock";

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_handler: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        hot_key_id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        param_name: u32,
        desired_type: u32,
        out_actual_type: *mut u32,
        in_size: usize,
        out_actual_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
}

/// 把"热键按下"告诉主进程(本地 Unix socket,微秒级)
fn notify_main() {
    match std::os::unix::net::UnixStream::connect(SOCKET_PATH) {
        Ok(mut s) => {
            let _ = s.write_all(b"t");
            eprintln!("[ClipStack-helper] 已通知主进程");
        }
        Err(e) => eprintln!("[ClipStack-helper] socket connect 失败: {e}"),
    }
}

/// Carbon → 通知主进程
unsafe extern "C" fn hotkey_handler(
    _call: EventHandlerCallRef,
    event: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    eprintln!("[ClipStack-helper] hotkey handler 触发");
    let mut id = EventHotKeyID::default();
    let st = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            K_TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut id as *mut EventHotKeyID as *mut c_void,
        )
    };
    if st == 0 && id.id == HOTKEY_ID {
        notify_main();
    }
    0 // noErr
}

/// 注册 Option+V;成功返回 true
fn register_globally() -> bool {
    unsafe {
        let mut handler: EventHandlerRef = std::ptr::null_mut();
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let st = InstallEventHandler(
            GetApplicationEventTarget(),
            hotkey_handler,
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler,
        );
        if st != 0 {
            eprintln!("[ClipStack-helper] InstallEventHandler 失败: {st}");
            return false;
        }
        let hot_key_id = EventHotKeyID {
            signature: 0x4353544b, // 'CSTK'
            id: HOTKEY_ID,
        };
        let mut hotkey_ref: EventHotKeyRef = std::ptr::null_mut();
        let st = RegisterEventHotKey(
            KEY_V,
            OPTION_KEY,
            hot_key_id,
            GetApplicationEventTarget(),
            0, // 不独占;out_ref 必须是有效指针(传 NULL 返回 -50)
            &mut hotkey_ref,
        );
        if st != 0 {
            // -9878 = 已注册(旧 helper 在跑),交由旧 helper 服务
            eprintln!("[ClipStack-helper] RegisterEventHotKey: {st},退出");
            return false;
        }
        true
    }
}

/// helper 进程入口(main 在初始化 gpui 之前调用;本进程绝不访问 NSPasteboard)
pub fn run_helper() {
    unsafe {
        let mtm = MainThreadMarker::new_unchecked();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        if !register_globally() {
            std::process::exit(0);
        }
        eprintln!("[ClipStack-helper] Option+V 已注册,等待按键");
        app.run();
    }
}

// ---------------- 主进程侧 ----------------

/// 起 socket 监听线程,返回热键事件 receiver
pub fn start_listener() -> std::sync::mpsc::Receiver<()> {
    let _ = std::fs::remove_file(SOCKET_PATH);
    let listener = std::os::unix::net::UnixListener::bind(SOCKET_PATH)
        .expect("hotkey socket bind 失败");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut c) = conn else { continue };
            let mut buf = [0u8; 1];
            use std::io::Read;
            let _ = c.read(&mut buf);
            eprintln!("[ClipStack] 收到热键通知");
            let _ = tx.send(());
        }
    });
    rx
}

static HELPER: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// 主进程启动时 spawn helper(同二进制 `--hotkey-helper`)
pub fn spawn_helper() {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("[ClipStack] 无法定位自身路径,热键不可用");
        return;
    };
    match std::process::Command::new(exe).arg("--hotkey-helper").spawn() {
        Ok(child) => {
            eprintln!("[ClipStack] hotkey helper 已启动 pid={}", child.id());
            *HELPER.lock().unwrap() = Some(child);
        }
        Err(e) => eprintln!("[ClipStack] hotkey helper 启动失败: {e}"),
    }
}

/// 退出时回收 helper(避免残留注册垄断热键)
pub fn kill_helper() {
    if let Some(mut child) = HELPER.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}
