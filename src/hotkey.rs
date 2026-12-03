//! 全局快捷键(Option+V)的**主进程侧**:spawn Swift helper 子进程 + 监听其通知。
//!
//! 2026-12-02 二分实证:Rust 二进制里 Carbon 热键注册返回 0 但 handler 永不
//! 派发(纯 Rust/objc2 原生 NSApplication、Rust+gpui 均如此),而等价的 Swift
//! 进程(紧邻时刻 A/B 对照)稳定触发。Swift helper 是已验证的解法,代码见
//! `helper/hotkey.swift`;完整矩阵见 memory/gpui-pasteboard-hotkey-conflict.md
//!
//! 协议:helper 触发时向 Unix socket `/tmp/dev.kms.clipstack.hotkey.sock`
//! 写一个字节;主进程监听线程收到即转发给 gpui 轮询。
//!
//! 单实例:主进程由 redb 锁保证唯一;helper 注册失败(-9878,已有旧 helper
//! 在跑)时直接退出——旧 helper 会向同一 socket 路径发消息,功能自愈。

use std::sync::Mutex;

/// helper → 主进程的通知通道
const SOCKET_PATH: &str = "/tmp/dev.kms.clipstack.hotkey.sock";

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

/// 定位 Swift helper 可执行文件:
/// 1. `CLIPSTACK_HOTKEY_HELPER` 环境变量(显式覆盖)
/// 2. 与主二进制同目录的 `ClipStackHotkey`(bundle Contents/MacOS)
/// 3. 同目录的 `clipstack-hotkey`(dev 构建,bundle.sh 会拷到 target/{debug,release})
fn helper_path() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("CLIPSTACK_HOTKEY_HELPER") {
        let p = std::path::PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
        eprintln!("[ClipStack] CLIPSTACK_HOTKEY_HELPER 指向的文件不存在: {}", p.display());
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    for name in ["ClipStackHotkey", "clipstack-hotkey"] {
        let cand = dir.join(name);
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

/// 主进程启动时 spawn Swift helper
pub fn spawn_helper() {
    let Some(path) = helper_path() else {
        eprintln!("[ClipStack] 未找到热键 helper(ClipStackHotkey),热键不可用;可用状态栏图标打开面板");
        return;
    };
    match std::process::Command::new(&path).spawn() {
        Ok(child) => {
            eprintln!("[ClipStack] hotkey helper 已启动 pid={} ({})", child.id(), path.display());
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
