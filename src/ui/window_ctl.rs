//! GPUI 面板窗口管理(AppKit 侧操作 NSPanel 指针)
//!
//! GPUI 的 PopUp 窗口是 NSPanel 子类 GPUIPanel(见 gpui mac/window.rs),
//! 经 NSApp.windows() 按类名找到实例后,直接用 NSPanel API 管理
//! 显隐/定位/材质——spike 已验证可行。

use objc2::rc::Retained;
use objc2::{msg_send, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSPanel, NSView, NSVisualEffectMaterial, NSVisualEffectView};
use objc2_foundation::{NSObjectNSScriptClassDescription, NSPoint, NSRect, NSSize};

use super::STATUS_ITEM;

pub const PANEL_WIDTH: f64 = 400.0;
pub const PANEL_HEIGHT: f64 = 500.0;
const ROW_HEIGHT: f64 = 44.0;
const SEARCH_AREA: f64 = 46.0;
const MIN_VISIBLE_ROWS: usize = 4;
const MAX_VISIBLE_ROWS: usize = 12;

/// 高度随行数自适应(顶边固定;沿用原 AppKit 版公式与上下限)
pub fn resize_to_rows(rows: usize) {
    let Some(p) = find_gpui_panel() else { return };
    let rows = rows.clamp(MIN_VISIBLE_ROWS, MAX_VISIBLE_ROWS) as f64;
    let h = (SEARCH_AREA + rows * ROW_HEIGHT + 12.0).min(screen_max_height());
    let frame = p.frame();
    let top = frame.origin.y + frame.size.height;
    p.setFrame_display(
        NSRect::new(
            NSPoint::new(frame.origin.x, top - h),
            NSSize::new(PANEL_WIDTH, h),
        ),
        true,
    );
}

fn screen_max_height() -> f64 {
    let Some(mtm) = MainThreadMarker::new() else { return 600.0 };
    objc2_app_kit::NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height * 0.6)
        .unwrap_or(600.0)
}

fn find_gpui_panel() -> Option<Retained<NSPanel>> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    for window in app.windows().iter() {
        let name = window.className().to_string();
        if std::env::var_os("CLIPSTACK_DUMP").is_some() {
            eprintln!("[ClipStack] 窗口类名: {name}");
        }
        if name == "GPUIPanel" {
            let panel: *mut NSPanel = Retained::into_raw(window) as *mut NSPanel;
            return Some(unsafe { Retained::from_raw(panel) }?);
        }
    }
    None
}

/// 面板当前是否可见
pub fn panel_visible() -> bool {
    find_gpui_panel().map(|p| p.isVisible()).unwrap_or(false)
}

/// 隐藏面板(顺带隐藏悬停浮窗)
pub fn hide() {
    super::tip_window::hide();
    let Some(p) = find_gpui_panel() else { return };
    unsafe {
        let _: () = msg_send![&p, orderOut: std::ptr::null::<objc2::runtime::AnyObject>()];
    }
}

/// 面板窗口的屏幕 frame(AppKit 左下原点;浮窗定位用)
pub fn panel_frame() -> Option<NSRect> {
    find_gpui_panel().map(|p| p.frame())
}

/// 显示面板:优先锚定输入光标附近(AX 辅助功能),取不到回退状态栏按钮下方
pub fn show() {
    let Some(p) = find_gpui_panel() else { return };
    if let Some(frame) = anchored_frame(&p) {
        p.setFrame_display(frame, true);
    }
    unsafe {
        let _: () = msg_send![&p, makeKeyAndOrderFront: std::ptr::null::<objc2::runtime::AnyObject>()];
    }
}

/// 面板定位 frame:光标优先,状态栏兜底
fn anchored_frame(p: &NSPanel) -> Option<NSRect> {
    if let Some((cx, cy)) = crate::input_cursor::caret_screen_point() {
        if let Some(frame) = frame_near_caret(p, cx, cy) {
            return Some(frame);
        }
    }
    let bf = status_button_frame()?;
    let (w, h) = (PANEL_WIDTH, PANEL_HEIGHT);
    let x = bf.origin.x + bf.size.width / 2.0 - w / 2.0;
    let y = bf.origin.y - h - 8.0;
    Some(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)))
}

/// 以插入点(CG 全局坐标,主屏左上原点,y 向下)为基准定位面板:
/// 水平居中对齐光标,顶部在光标下方 12px,clamp 到主屏内
fn frame_near_caret(p: &NSPanel, cg_x: f64, cg_y: f64) -> Option<NSRect> {
    let mtm = MainThreadMarker::new()?;
    let screen = objc2_app_kit::NSScreen::screens(mtm).firstObject()?.frame();
    // 用当前实际尺寸(高度随行数自适应后的值)
    let cur = p.frame().size;
    let w = if cur.width > 0.0 { cur.width } else { PANEL_WIDTH };
    let h = if cur.height > 0.0 { cur.height } else { PANEL_HEIGHT };
    let x = (cg_x - w / 2.0).clamp(
        screen.origin.x + 8.0,
        (screen.origin.x + screen.size.width - w - 8.0).max(screen.origin.x + 8.0),
    );
    // 视觉 top(主屏顶为 0)
    let top = (cg_y + 12.0).clamp(8.0, (screen.size.height - h - 8.0).max(8.0));
    let y = screen.origin.y + screen.size.height - top - h; // 转 AppKit 左下原点
    Some(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)))
}

/// toggle 面板显隐(目前 hotkey 路径在 mod.rs 组合 panel_visible+show/hide;
/// 保留给后续单入口使用)
#[allow(dead_code)]
pub fn toggle() {
    if panel_visible() {
        hide();
    } else {
        show();
    }
}

/// 状态栏按钮窗口的真实 frame(布局完成后调用)
fn status_button_frame() -> Option<NSRect> {
    STATUS_ITEM.with(|c| {
        let item = c.borrow().as_ref()?.clone();
        let mtm = MainThreadMarker::new()?;
        let btn = item.button(mtm)?;
        let w = btn.window()?;
        Some(w.frame())
    })
}

/// gpui 的 Blurred 背景是 BlurredView(NSVisualEffectView 子类)硬编码
/// Selection 材质(很淡);换成 HUDWindow(浓深色,与原 AppKit 面板一致)
pub fn retune_blur_material() {
    let Some(panel) = find_gpui_panel() else { return };
    // edition 2024:unsafe fn 内部操作仍需显式 unsafe 块
    unsafe fn apply(view: &NSView) {
        unsafe {
            if view.className().to_string() == "BlurredView" {
                let v = (view as *const NSView) as *const NSVisualEffectView;
                NSVisualEffectView::setMaterial(&*v, NSVisualEffectMaterial::HUDWindow);
                return;
            }
            for sub in view.subviews().iter() {
                apply(&sub);
            }
        }
    }
    unsafe {
        if let Some(content) = panel.contentView() {
            apply(&content);
        }
    }
}
