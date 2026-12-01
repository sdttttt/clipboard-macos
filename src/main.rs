//! ClipStack — 纯 Rust + AppKit 的 macOS 剪贴板历史工具
//!
//! 模块划分:
//! - `model`  数据模型与 UTI 常量
//! - `store`  redb 持久层 + 内存权威索引
//! - `clipboard`  NSPasteboard 轮询 / 读取 / 写回
//! - `ui`     状态单例 + nonactivating 面板 + 列表 + 状态栏图标

mod clipboard;
mod model;
mod store;
mod ui;

use std::path::PathBuf;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSString, NSTimer};

use clipboard::Clipboard;
use store::Store;
use ui::AppState;

/// 数据文件:$HOME/Library/Application Support/ClipStack/history.redb
/// (Application Support 路径用 HOME 手拼,避免引入 NSFileManager 绑定)
fn db_path() -> PathBuf {
    let home = std::env::var_os("HOME").expect("HOME 未设置");
    PathBuf::from(home)
        .join("Library/Application Support/ClipStack")
        .join("history.redb")
}

fn main() {
    let mtm = MainThreadMarker::new().expect("ClipStack 必须在主线程启动");
    let dump = std::env::var_os("CLIPSTACK_DUMP").is_some();

    unsafe {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        // ---- 持久层 ----
        let store = match Store::open(&db_path()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[ClipStack] 打开存储失败: {e}");
                std::process::exit(1);
            }
        };
        if dump {
            eprintln!("[ClipStack] 共 {} 条历史记录(新 → 旧):", store.all().len());
            for m in store.all().iter().take(20) {
                eprintln!(
                    "  #{} {} {} use={} preview={:?}",
                    m.id,
                    m.kind.label(),
                    m.hash.get(..8).unwrap_or(&m.hash),
                    m.use_count,
                    m.preview
                );
            }
        }

        // ---- UI 组装(状态机接管 store/reader)----
        let mut state = AppState::create(mtm, store, Clipboard::new());
        state.refresh(true);
        ui::APP.with(|cell| *cell.borrow_mut() = Some(std::rc::Rc::new(state)));

        // ---- 轮询:0.5s 检查 changeCount,变化则读取入库 ----
        // timer 持有 block,block 经 APP 单例访问状态,不捕获 Rust 数据
        let timer_block = block2::RcBlock::new(move |_timer: std::ptr::NonNull<NSTimer>| {
            ui::with_borrow(|st| {
                if let Some(st) = st {
                    if let Some(outcome) = st.poll_capture() {
                        if dump {
                            eprintln!("[ClipStack] 捕获入库 {outcome:?}");
                        }
                    }
                }
            });
        });
        let timer = NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.5, true, &timer_block);
        // 保持 timer 存活(app.run() 永不返回,leak-by-design)
        std::mem::forget(timer);

        // 调试开关:CLIPSTACK_AUTOSHOW=1 时启动 1 秒后自动弹出面板并打印 UI 状态
        if std::env::var_os("CLIPSTACK_AUTOSHOW").is_some() {
            let show_block = block2::RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| {
                ui::with_borrow(|s| {
                    if let Some(s) = s {
                        s.show_panel();
                    }
                });
                ui::with_borrow(|s| {
                    if let Some(s) = s {
                        unsafe {
                            eprintln!(
                                "[ClipStack] AUTOSHOW: panel_visible={} rows={} selected={:?} key={:?} frame={:?}",
                                s.panel_visible(),
                                s.table.numberOfRows(),
                                s.selected_row(),
                                s.panel.isKeyWindow(),
                                s.panel.frame(),
                            );
                        }
                    }
                });
            });
            let show_timer =
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.2, false, &show_block);
            std::mem::forget(show_timer);
        }

        app.run();
    }
}
