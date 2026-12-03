//! ClipStack — macOS 剪贴板历史工具(gpui 混合架构)
//!
//! 架构:AppKit 保留捕获/存储/写回/状态栏;面板 UI 用 gpui(PopUp 毛玻璃
//! 窗口 + uniform_list)。装配全部在 `Application::new().run` 闭包内——
//! 任何 AppKit 调用提前于 gpui 初始化,会先创建原生 NSApplication,导致
//! gpui 的 GPUIApplication ivar 挂载失败而 panic。
//!
//! **热键在 Swift helper 子进程**(`helper/hotkey.swift` → `ClipStackHotkey`):
//! Rust 二进制里 Carbon 热键 handler 不派发(2026-12-02 实证,Swift 正常),
//! 故主进程只 spawn helper 并监听其 Unix socket 通知。
//!
//! 单实例:redb 文件锁保证主进程唯一(Store::open 失败即退出)。

mod clipboard;
mod hotkey;
mod input_cursor;
mod model;
mod paste;
mod store;
mod ui;

use std::path::PathBuf;

use gpui::{
    actions, px, prelude::*, App, Application, Bounds, KeyBinding, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

use clipboard::Clipboard;
use store::Store;
use ui::{panel_ui::PanelUi, window_ctl, AppGlobals};

actions!(clipstack, [Quit]);

/// 数据文件:$HOME/Library/Application Support/ClipStack/history.redb
fn db_path() -> PathBuf {
    let home = std::env::var_os("HOME").expect("HOME 未设置");
    PathBuf::from(home)
        .join("Library/Application Support/ClipStack")
        .join("history.redb")
}

fn main() {
    let dump = std::env::var_os("CLIPSTACK_DUMP").is_some();
    let autoshow = std::env::var_os("CLIPSTACK_AUTOSHOW").is_some();

    Application::new().run(move |cx: &mut App| {
        // 键位:Cmd+Q 退出(顺带回收 helper)+ 搜索框编辑键
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| {
            hotkey::kill_helper();
            cx.quit();
        });
        ui::search_field::bind_keys(cx);

        let mtm = unsafe { MainThreadMarker::new_unchecked() };

        // ---- 状态栏 ----
        let status_item = ui::create_status_item(mtm);
        ui::STATUS_ITEM.with(|c| *c.borrow_mut() = Some(status_item));

        // ---- 全局快捷键:spawn helper 子进程 + 监听其 socket ----
        hotkey::spawn_helper();
        let hotkey_rx = hotkey::start_listener();

        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        // ---- 持久层(redb 文件锁兼作单实例保护)----
        let store = match Store::open(&db_path()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[ClipStack] 打开存储失败(已有实例在运行?): {e}");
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

        // ---- GPUI 面板窗口(show:false;首次呼出时精确锚定状态栏下方)----
        let screen = ui::main_screen_frame(mtm);
        let (w, h) = (window_ctl::PANEL_WIDTH, window_ctl::PANEL_HEIGHT);
        let bounds = Bounds {
            origin: gpui::point(
                px((screen.origin.x + screen.size.width) as f32 - w as f32 - 40.0),
                px((screen.origin.y + screen.size.height) as f32 - h as f32 - 60.0),
            ),
            size: gpui::size(px(w as f32), px(h as f32)),
        };
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    window_background: WindowBackgroundAppearance::Blurred,
                    ..Default::default()
                },
                |_, cx| {
                    let entity = cx.new(|pcx| PanelUi::new(pcx));
                    ui::set_panel_entity(entity.clone());
                    entity
                },
            )
            .expect("open panel window");

        // ---- 状态桥 ----
        ui::set_panel_handle(handle);
        let panel = ui::take_panel_entity().expect("panel root entity");
        cx.set_global(AppGlobals {
            store,
            reader: Clipboard::new(),
        });
        ui::set_bridge(ui::Bridge {
            app: cx.to_async(),
            panel,
        });
        ui::refresh_panel(cx, true);
        window_ctl::retune_blur_material();

        // ---- 点外关闭(app 激活通知)----
        let watcher = ui::install_app_switch_watcher();
        std::mem::forget(watcher);

        // ---- 热键通知轮询(50ms;helper socket → toggle)----
        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let mut toggled = false;
                while hotkey_rx.try_recv().is_ok() {
                    toggled = true;
                }
                if toggled {
                    let _ = cx.update(ui::toggle_panel_in);
                }
            }
        })
        .detach();

        // ---- 轮询:0.5s 检查 changeCount(gpui async 主循环,主线程执行)----
        cx.spawn({
            let dump = dump;
            async move |cx: &mut gpui::AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(500))
                        .await;
                    let outcome = cx.update(|cx| ui::poll_capture_in(cx));
                    if dump
                        && let Ok(Some(o)) = outcome
                    {
                        eprintln!("[ClipStack] 捕获入库 {o:?}");
                    }
                }
            }
        })
        .detach();

        // ---- 调试:CLIPSTACK_AUTOSHOW=1 启动 1.2s 后自动呼出面板 ----
        if autoshow {
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1200))
                    .await;
                let _ = cx.update(ui::show_panel_in);
                eprintln!(
                    "[ClipStack] AUTOSHOW: visible={}",
                    ui::window_ctl::panel_visible()
                );
            })
            .detach();
        }

        // ---- 调试:CLIPSTACK_SEARCH=词 启动 2.5s 后注入搜索词(验证过滤)----
        if let Some(term) = std::env::var_os("CLIPSTACK_SEARCH") {
            let term = term.to_string_lossy().to_string();
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2500))
                    .await;
                let _ = cx.update(|cx| ui::set_search_query(term, cx));
            })
            .detach();
        }

        eprintln!(
            "[ClipStack] 辅助功能权限: {}",
            if input_cursor::is_trusted() {
                "已授权(光标定位/自动粘贴可用)"
            } else {
                "未授权(光标定位回退状态栏;选中后仅写回剪贴板)"
            }
        );
        eprintln!("[ClipStack] 启动完成:Option+V 呼出面板,Cmd+Q 退出");
    });
}
