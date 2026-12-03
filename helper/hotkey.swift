// ClipStack 热键 helper —— Carbon 全局热键(Option+V),触发时经 Unix socket 通知主进程。
//
// 为什么是独立 Swift 进程:
//   2026-12-02 二分实证,Rust 二进制(无论 objc2 原生 NSApplication 还是 gpui)
//   里同样的 Carbon 调用注册返回 0 却永不派发 handler;Swift 进程稳定工作。
//   详见 src/hotkey.rs 头注释与 memory/gpui-pasteboard-hotkey-conflict.md
//
// 本进程绝不访问 NSPasteboard、不初始化 gpui,只做:注册热键 → app.run() 泵事件。

import AppKit
import Carbon
import Darwin

let socketPath = "/tmp/dev.kms.clipstack.hotkey.sock"
let hotKeyID: UInt32 = 1
let signature: OSType = 0x4353_544B // 'CSTK'

func log(_ s: String) {
    fputs("[ClipStackHotkey] \(s)\n", stderr)
}

/// 向主进程的 Unix socket 写一个字节 't'(微秒级,不阻塞)
func notifyMain() {
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else {
        log("socket() 失败")
        return
    }
    defer { close(fd) }

    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    _ = socketPath.withCString { cstr in
        withUnsafeMutablePointer(to: &addr.sun_path) { p in
            p.withMemoryRebound(to: CChar.self, capacity: 104) { dst in
                strncpy(dst, cstr, 103)
            }
        }
    }
    let len = socklen_t(MemoryLayout<sockaddr_un>.size)
    let ok = withUnsafePointer(to: &addr) { ap -> Bool in
        ap.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
            connect(fd, sa, len) == 0
        }
    }
    guard ok else {
        log("connect 失败(主进程未监听?)")
        return
    }
    let one: UInt8 = 0x74 // 't'
    _ = withUnsafeBytes(of: one) { write(fd, $0.baseAddress, 1) }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

// 热键按下 → 校验 id → 通知主进程
let callback: EventHandlerUPP = { _, event, _ -> OSStatus in
    guard let event else { return noErr }
    var hkID = EventHotKeyID()
    let st = GetEventParameter(
        event,
        EventParamName(kEventParamDirectObject),
        EventParamType(typeEventHotKeyID),
        nil,
        MemoryLayout<EventHotKeyID>.size,
        nil,
        &hkID
    )
    if st == noErr && hkID.id == hotKeyID {
        notifyMain()
    }
    return noErr
}
var spec = EventTypeSpec(
    eventClass: OSType(kEventClassKeyboard),
    eventKind: UInt32(kEventHotKeyPressed)
)
InstallEventHandler(GetApplicationEventTarget(), callback, 1, &spec, nil, nil)

var hkRef: EventHotKeyRef?
let hkID = EventHotKeyID(signature: signature, id: hotKeyID)
let status = RegisterEventHotKey(
    9, // kVK_ANSI_V
    UInt32(optionKey),
    hkID,
    GetApplicationEventTarget(),
    0,
    &hkRef
)
if status != noErr {
    // -9878 = 同一热键已被旧实例注册;旧实例会服务同一 socket 路径,自愈
    log("RegisterEventHotKey 失败: \(status),退出")
    exit(0)
}
log("Option+V 已注册,等待按键")
app.run()
