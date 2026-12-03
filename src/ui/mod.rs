//! UI 状态桥:AppGlobals(Global,权威数据)+ PanelUi(Entity,视图)
//!
//! 架构(gpui 混合,2026-12 迁移):
//! - 权威数据(store/reader)放 gpui Global;视图快照(items/selected)放
//!   `Entity<PanelUi>`,唯一写入点 `refresh_panel`;
//! - 所有 ObjC 回调(Carbon 热键、NSTimer、target/action、global monitor)
//!   经 `BRIDGE`(thread_local `AsyncApp` + `Entity`)回 gpui 世界;
//!   这些回调都在主线程触发,AsyncApp.update 安全。

pub mod panel_ui;
pub mod search_field;
mod status_item;
pub mod tip_window;
pub mod window_ctl;

pub use status_item::create_status_item;

use std::cell::RefCell;

use gpui::{App, AsyncApp, Entity, Focusable, Global};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::NSStatusItem;

use crate::clipboard::Clipboard;
use crate::model::ItemMeta;
use crate::store::{InsertOutcome, Store};

/// 权威数据(gpui Global;写操作经 global_mut)
pub struct AppGlobals {
    pub store: Store,
    pub reader: Clipboard,
}
impl Global for AppGlobals {}

/// gpui 世界与 ObjC 回调之间的桥(主线程专用)
pub struct Bridge {
    pub app: AsyncApp,
    pub panel: Entity<panel_ui::PanelUi>,
}

thread_local! {
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
    static PANEL_ENTITY: RefCell<Option<Entity<panel_ui::PanelUi>>> = const { RefCell::new(None) };
    static PANEL_HANDLE: RefCell<Option<gpui::WindowHandle<panel_ui::PanelUi>>> =
        const { RefCell::new(None) };
    /// NSStatusBar 不持有 status item,必须自己保活
    pub static STATUS_ITEM: RefCell<Option<Retained<NSStatusItem>>> = const { RefCell::new(None) };
}

/// open_window 的 build 闭包内调用(Entity 生成的唯一通道;
/// WindowHandle 的 root() 是 test-only API,不能用于运行时)
pub fn set_panel_entity(e: Entity<panel_ui::PanelUi>) {
    PANEL_ENTITY.with(|c| *c.borrow_mut() = Some(e));
}

pub fn take_panel_entity() -> Option<Entity<panel_ui::PanelUi>> {
    PANEL_ENTITY.with(|c| c.borrow_mut().take())
}

pub fn set_panel_handle(h: gpui::WindowHandle<panel_ui::PanelUi>) {
    PANEL_HANDLE.with(|c| *c.borrow_mut() = Some(h));
}

pub fn set_bridge(b: Bridge) {
    BRIDGE.with(|c| *c.borrow_mut() = Some(b));
}

fn with_bridge<T>(f: impl FnOnce(Option<&Bridge>) -> T) -> T {
    BRIDGE.with(|c| f(c.borrow().as_ref()))
}

// ---- ObjC 回调入口 ----

/// 仅显示面板(AUTOSHOW / 热键 show 分支用):清空搜索 → 刷新 → 前置 → 聚焦搜索框
/// App 上下文版(async/已有 &mut App 的调用方用;
/// **不可**再经 AsyncApp::update 包装——AppCell 不可重入)
pub fn show_panel_in(cx: &mut App) {
    if window_ctl::panel_visible() {
        return;
    }
    // 光标定位与自动粘贴都依赖辅助功能权限。未授权时在首次呼出弹系统
    // 引导——从 Finder/LaunchServices 启动的 app 不会继承终端权限,
    // 若不提示,用户只会看到"选中后没反应"(详见 input_cursor)。
    if !crate::input_cursor::is_trusted() {
        crate::input_cursor::request_trust_once();
    }
    // 重置搜索框内容
    PANEL_ENTITY.with(|c| {
        if let Some(panel) = c.borrow().as_ref() {
            let _ = panel.update(cx, |ui, _cx| ui.search.update(_cx, |s, _| s.reset()));
        }
    });
    refresh_panel(cx, true);
    // 聚焦搜索框(键盘/IME 输入进搜索框)
    PANEL_HANDLE.with(|c| {
        if let Some(handle) = c.borrow().as_ref() {
            let _ = handle.update(cx, |ui, window, _cx| {
                let fh = ui.search.read(_cx).focus_handle(_cx);
                window.focus(&fh);
            });
        }
    });
    window_ctl::show();
}

/// App 上下文版 toggle(热键 socket 轮询等 async 场景用)
pub fn toggle_panel_in(cx: &mut App) {
    if window_ctl::panel_visible() {
        window_ctl::hide();
    } else {
        show_panel_in(cx);
    }
}

/// 桥版(ObjC 直调场景:Carbon 热键/状态栏点击——无外层 update)
pub fn show_panel() {
    with_bridge(|b| {
        let Some(b) = b else { return };
        if let Err(e) = b.app.update(show_panel_in) {
            eprintln!("[ClipStack] show_panel: {e}");
        }
    });
}

/// Carbon 热键 / 状态栏点击:toggle 面板
pub fn on_toggle_hotkey() {
    with_bridge(|b| {
        if b.is_none() {
            eprintln!("[ClipStack] toggle: BRIDGE 为空");
            return;
        }
        if window_ctl::panel_visible() {
            window_ctl::hide();
        } else {
            show_panel();
        }
    });
}

/// NSTimer 轮询:读剪贴板 → 入库;有变更则刷新列表
/// async/NSTimer 共用的轮询体(App 上下文版;调用方需已持有 &mut App)
pub fn poll_capture_in(cx: &mut App) -> Option<InsertOutcome> {
    let outcome = {
        let g = cx.global_mut::<AppGlobals>();
        match g.reader.poll() {
            Some(captured) => {
                match g.store.insert_or_bump(captured.hash, captured.kind, captured.preview, captured.reps)
                {
                    Ok(o) => Some(o),
                    Err(e) => {
                        eprintln!("[ClipStack] 入库失败: {e}");
                        None
                    }
                }
            }
            None => None,
        }
    }; // global_mut 借用在此结束
    if outcome.is_some() {
        refresh_panel(cx, false);
    }
    outcome
}

/// 数据刷新(唯一把 store 状态推给视图的入口):
/// 读搜索词 → 重算 filtered → 写入 PanelUi → notify 触发重绘
pub fn refresh_panel(cx: &mut App, reset_selection: bool) {
    let query = with_bridge(|b| {
        b.map(|b| b.panel.read(cx).search.read(cx).text().to_string())
    })
    .unwrap_or_default();
    let items: Vec<ItemMeta> = cx
        .global::<AppGlobals>()
        .store
        .all()
        .iter()
        .filter(|m| query.is_empty() || m.preview.to_lowercase().contains(&query))
        .cloned()
        .collect();
    let items_len = items.len();

    with_bridge(|b| {
        let Some(b) = b else { return };
        let panel = b.panel.clone();
        let _ = panel.update(cx, |ui, cx| {
            let n = items.len();
            ui.dismiss_hover(); // 条目集合变化,悬停 index 语义失效
            ui.items = items;
            ui.sync_thumbs(cx); // 补齐/清理图片缩略图缓存
            ui.selected = match (reset_selection, ui.selected) {
                (true, _) => (n > 0).then_some(0),
                (false, Some(i)) if i < n => Some(i),
                (_, _) => (n > 0).then_some(0),
            };
            cx.notify();
        });
        // 面板高度随行数自适应。setFrame_display 会同步触发 gpui 的窗口
        // resize 回调(内部走 AsyncApp::update),若在 AsyncApp::update 的
        // 借用期内执行会 RefCell 双重借用 panic——defer 到本周期结束后。
        let n = items_len;
        cx.defer(move |_cx| window_ctl::resize_to_rows(n));
    });
}

/// 注入搜索词(调试:CLIPSTACK_SEARCH=词;经 set_content 触发过滤)
pub fn set_search_query(term: String, cx: &mut App) {
    PANEL_ENTITY.with(|c| {
        if let Some(panel) = c.borrow().as_ref() {
            let _ = panel.update(cx, |ui, cx| {
                ui.search.update(cx, |s, cx| s.set_text(&term, cx));
            });
        }
    });
}

// ---- 监视器 ----

/// 点外关闭:监听其他 app 被激活(用户点击面板外 = 对方 app 激活)。
/// **不要用 NSEvent addGlobalMonitorForEventsMatchingMask**——它内部改动
/// Carbon 事件路由,会让 RegisterEventHotKey 的 handler 不再被派发
/// (2026-12-02 二分定位,注册返回 0 但按键事件丢失)。
pub fn install_app_switch_watcher() -> Retained<objc2::runtime::AnyObject> {
    use objc2_app_kit::NSWorkspaceDidActivateApplicationNotification;
    use objc2_foundation::{NSNotificationCenter, NSNotification};

    let block = block2::RcBlock::new(|_note: std::ptr::NonNull<NSNotification>| {
        with_bridge(|b| {
            if b.is_some() && window_ctl::panel_visible() {
                window_ctl::hide();
            }
        });
    });
    unsafe {
        let token = NSNotificationCenter::defaultCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                None,
                &block,
            );
        Retained::cast_unchecked::<objc2::runtime::AnyObject>(token)
    }
}

// ---- 杂项 ----

/// 主屏 frame(初始窗口定位用)
pub fn main_screen_frame(mtm: MainThreadMarker) -> objc2_foundation::NSRect {
    objc2_app_kit::NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame())
        .unwrap_or(objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(0.0, 0.0),
            objc2_foundation::NSSize::new(1440.0, 900.0),
        ))
}
