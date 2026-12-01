//! ClipStack — 纯 Rust + AppKit 的 macOS 剪贴板历史工具
//!
//! 模块划分:
//! - `model`  数据模型与 UTI 常量
//! - `store`  redb 持久层 + 内存权威索引
//! - `clipboard`  NSPasteboard 轮询 / 读取 / 写回
//! - `ui`     状态栏图标、nonactivating 面板、列表

mod clipboard;
mod model;
mod store;
mod ui;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use objc2::{ClassType, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSMenu, NSMenuItem, NSStatusBar,
};
use objc2_foundation::{NSString, NSTimer};

use clipboard::Clipboard;
use store::{InsertOutcome, Store};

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

    unsafe {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        // ---- 持久层 ----
        let store = Rc::new(RefCell::new(match Store::open(&db_path()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[ClipStack] 打开存储失败: {e}");
                std::process::exit(1);
            }
        }));
        let reader = Rc::new(RefCell::new(Clipboard::new()));

        if std::env::var_os("CLIPSTACK_DUMP").is_some() {
            let s = store.borrow();
            eprintln!("[ClipStack] 共 {} 条历史记录(新 → 旧):", s.all().len());
            for m in s.all().iter().take(20) {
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

        // ---- 菜单栏图标(M0:文字占位,M2 换 SF Symbol + 弹出面板)----
        let menu = NSMenu::new(mtm);
        let quit = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str("退出 ClipStack"),
            Some(objc2::sel!(terminate:)),
            &NSString::from_str("q"),
        );
        quit.setTarget(Some(&app));
        menu.addItem(&quit);

        let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(-2.0);
        let button = status_item.button(mtm).expect("status item 必须有 button");
        button.setTitle(&NSString::from_str("📋"));
        button.setMenu(Some(&menu));

        // ---- 轮询:0.5s 检查 changeCount,变化则读取入库 ----
        // timer 持有 block、block 持有 Rc,随 app 存活,生命周期一致
        let timer_block = {
            let store = store.clone();
            let reader = reader.clone();
            block2::RcBlock::new(move |_timer: std::ptr::NonNull<NSTimer>| {
                if let Some(captured) = reader.borrow_mut().poll() {
                    let kind = captured.kind;
                    let preview = captured.preview.clone();
                    match store.borrow_mut().insert_or_bump(
                        captured.hash,
                        captured.kind,
                        captured.preview,
                        captured.reps,
                    ) {
                        Ok(outcome) => {
                            if std::env::var_os("CLIPSTACK_DUMP").is_some() {
                                match outcome {
                                    InsertOutcome::New(id) => {
                                        eprintln!("[ClipStack] 新条目 #{id} {kind:?} {preview:?}")
                                    }
                                    InsertOutcome::Bumped(id) => {
                                        eprintln!("[ClipStack] 置顶 #{id} {kind:?} {preview:?}")
                                    }
                                }
                            }
                        }
                        Err(e) => eprintln!("[ClipStack] 入库失败: {e}"),
                    }
                }
            })
        };
        let _timer = NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            0.5,
            true,
            &timer_block,
        );
        // 保持 timer 存活(app.run() 永不返回,leak-by-design)
        std::mem::forget(_timer);

        app.run();
    }
}
