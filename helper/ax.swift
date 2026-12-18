// ClipStackHelper — ClipStack mygo 版的辅助进程。
//
// 职责(mygo 纯 Go 做不了的系统级操作):
//   1. AX 光标定位:焦点文本控件插入点的屏幕坐标(面板锚定用)
//   2. 模拟 Cmd+V:选中条目后直接粘贴回原前台 app
//   3. 辅助功能权限引导:未授权时弹系统授权弹窗(每进程一次)
//
// 两者共用「辅助功能」权限(ad-hoc 重建后授权可能失效需重勾)。
// 协议:Unix socket /tmp/dev.kms.clipstack.helper.sock,JSON 行:
//   → {"op":"caret"}    ← {"ok":true,"x":123.0,"y":456.0} / {"ok":false}
//   → {"op":"paste"}    ← {"ok":true} / {"ok":false,"error":"..."}
//   → {"op":"trusted"}  ← {"ok":true,"trusted":true}
// 已有实例监听同一 socket 时(bind 失败)直接退出,旧实例继续服务。

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

let kSocketPath = "/tmp/dev.kms.clipstack.helper.sock"

// MARK: - AX 权限

var askedTrust = false

func isTrusted() -> Bool {
    AXIsProcessTrusted()
}

/// 未授权时弹系统授权引导(每进程一次)
func requestTrustIfNeeded() -> Bool {
    if isTrusted() { return true }
    if askedTrust { return false }
    askedTrust = true
    let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
    let trusted = AXIsProcessTrustedWithOptions(opts)
    FileHandle.standardError.write(Data(
        "[ClipStackHelper] 辅助功能未授权:已弹系统授权引导(trusted=\(trusted))\n".utf8))
    return trusted
}

// MARK: - AX 光标定位

/// 焦点文本控件插入点屏幕坐标(CG 全局坐标,主屏左上原点 y 向下)
func caretScreenPoint() -> (Double, Double)? {
    guard isTrusted() else { return nil }
    let system = AXUIElementCreateSystemWide()
    // 目标 app 卡顿时限制等待,避免拖慢呼出
    AXUIElementSetMessagingTimeout(system, 0.5)

    guard let focused: AXUIElement = copyAttr(system, "AXFocusedUIElement") else { return nil }
    guard let rangeVal: CFTypeRef = copyAttr(focused, "AXSelectedTextRange") else {
        return nil
    }

    var range = CFRange()
    guard AXValueGetValue(rangeVal as! AXValue, .cfRange, &range) else { return nil }

    guard let boundsVal: CFTypeRef = copyParamAttr(
        focused, "AXBoundsForRange", rangeVal) else { return nil }

    var rect = CGRect()
    guard AXValueGetValue(boundsVal as! AXValue, .cgRect, &rect) else { return nil }
    // 插入点底边(光标所在行下沿)
    return (Double(rect.origin.x), Double(rect.origin.y + rect.size.height))
}

func copyAttr<T>(_ element: AXUIElement, _ name: String) -> T? {
    var val: CFTypeRef?
    let err = AXUIElementCopyAttributeValue(element, name as CFString, &val)
    guard err == .success, val != nil else { return nil }
    return val as? T
}

func copyParamAttr(_ element: AXUIElement, _ name: String, _ param: CFTypeRef) -> CFTypeRef? {
    var val: CFTypeRef?
    let err = AXUIElementCopyParameterizedAttributeValue(element, name as CFString, param, &val)
    guard err == .success, val != nil else { return nil }
    return val
}

// MARK: - 模拟 Cmd+V

func sendCmdV() -> String? {
    guard requestTrustIfNeeded() else {
        return "无辅助功能权限(已弹授权引导);内容已写回剪贴板,可手动 Cmd+V"
    }
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 9, keyDown: down) else {
            continue
        }
        event.flags = .maskCommand
        event.post(tap: .cghidEventTap)
    }
    return nil
}

// MARK: - Socket 服务

func respond(_ fd: Int32, _ dict: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: dict) else { return }
    var line = data
    line.append(0x0A)
    line.withUnsafeBytes { raw in
        var sent = 0
        while sent < line.count {
            let n = send(fd, raw.baseAddress!.advanced(by: sent), line.count - sent, 0)
            if n <= 0 { break }
            sent += n
        }
    }
}

func handle(_ line: String, _ fd: Int32) {
    guard let data = line.data(using: .utf8),
          let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let op = obj["op"] as? String else {
        respond(fd, ["ok": false, "error": "bad request"])
        return
    }
    switch op {
    case "caret":
        if let (x, y) = caretScreenPoint() {
            respond(fd, ["ok": true, "x": x, "y": y])
        } else {
            respond(fd, ["ok": false])
        }
    case "paste":
        if let err = sendCmdV() {
            respond(fd, ["ok": false, "error": err])
        } else {
            respond(fd, ["ok": true])
        }
    case "trusted":
        respond(fd, ["ok": true, "trusted": isTrusted()])
    default:
        respond(fd, ["ok": false, "error": "unknown op"])
    }
}

func serveSocket() -> Bool {
    unlink(kSocketPath)
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return false }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    let pathBytes = Array(kSocketPath.utf8)
    withUnsafeMutableBytes(of: &addr.sun_path) { dst in
        let n = min(pathBytes.count, dst.count - 1)
        dst.copyBytes(from: pathBytes[..<n])
        dst[n] = 0
    }
    let r = withUnsafePointer(to: &addr) { p in
        p.withMemoryRebound(to: sockaddr.self, capacity: 1) { sp in
            bind(fd, sp, socklen_t(MemoryLayout<sockaddr_un>.size))
        }
    }
    guard r == 0 else { return false } // 已有实例在跑
    guard listen(fd, 8) == 0 else { return false }

    let queue = DispatchQueue(label: "dev.kms.clipstack.helper")
    queue.async {
        while true {
            let client = accept(fd, nil, nil)
            guard client >= 0 else { break }
            var buf = [UInt8](repeating: 0, count: 4096)
            var acc = ""
            loop: while true {
                let n = recv(client, &buf, buf.count, 0)
                if n <= 0 { break }
                acc += String(decoding: buf[..<n], as: UTF8.self)
                while let nl = acc.firstIndex(of: "\n") {
                    let line = String(acc[..<nl])
                    acc.removeSubrange(...nl)
                    if !line.isEmpty { handle(line, client) }
                }
                if acc.contains("}") { break loop } // 单请求协议,读完即走
            }
            close(client)
        }
    }
    return true
}

// MARK: - main

// AX 调用需要 NSApplication 上下文的部分场景(权限弹窗由系统代理,这里仅保活 runloop)
let ok = serveSocket()
if !ok {
    // bind 失败 = 已有 helper 实例,静默退出
    exit(0)
}
FileHandle.standardError.write(Data("[ClipStackHelper] 就绪 pid=\(getpid())\n".utf8))
dispatchMain()
