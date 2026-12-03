//! 悬停完整内容浮窗:独立无边框 NSPanel,显示在主面板外侧(左侧优先)。
//!
//! gpui 只能在自身窗口内绘制,"面板外侧"只能用第二个 AppKit 窗口:
//! - NSPanel(Borderless | NonactivatingPanel):不激活、不抢 key,搜索框输入
//!   不中断;floating level 恒在面板之上
//! - HUDWindow 材质 + 圆角 + NSTextView(只读/可选中/可滚动)
//! - 鼠标离开列表行时行 hover 结束,但指针可能已落在浮窗上继续阅读:用
//!   `mouse_over_tip()`(NSEvent::mouseLocation + 浮窗 frame)实时判断
//! - TipView 的 tracking area 在指针离开浮窗时隐藏浮窗(否则鼠标移去桌面会残留)

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBorderType, NSColor, NSEvent, NSFont, NSFloatingWindowLevel, NSPanel,
    NSScrollView, NSTextView, NSTrackingArea, NSTrackingAreaOptions, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

/// 浮窗宽度
pub const TIP_WIDTH: f64 = 340.0;
/// 文本四周内边距
const TIP_PADDING: f64 = 10.0;
/// 浮窗外缘到面板间隙(0 = 紧贴,鼠标移入浮窗时行 hover 结束的时序更稳)
const TIP_GAP: f64 = 0.0;

thread_local! {
    static TIP: RefCell<Option<TipWindow>> = const { RefCell::new(None) };
}

struct TipWindow {
    panel: Retained<NSPanel>,
    text_view: Retained<NSTextView>,
}

define_class!(
    /// 浮窗内容视图:指针离开浮窗 → 隐藏
    #[unsafe(super(NSVisualEffectView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipStackTipView"]
    struct TipView;

    impl TipView {
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            hide();
        }
    }
);

impl TipView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let view: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        unsafe {
            let owner: &AnyObject = &*(Retained::as_ptr(&view) as *const AnyObject);
            let area = NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                frame,
                options,
                Some(owner),
                None::<&NSDictionary<AnyObject, AnyObject>>,
            );
            view.addTrackingArea(&area);
        }
        view
    }
}

/// 在面板外侧显示浮窗(text 为完整内容;frame 为屏幕坐标,AppKit 左下原点)
pub fn show(text: &str, frame: NSRect) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    TIP.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = build(mtm);
        }
        let guard = slot.borrow();
        let Some(tip) = guard.as_ref() else { return };
        tip.text_view.setString(&NSString::from_str(text));
        tip.panel.setFrame_display(frame, false);
        tip.panel.orderFront(None);
    });
}

/// 隐藏浮窗(悬停结束/面板关闭)
pub fn hide() {
    TIP.with(|slot| {
        if let Some(tip) = slot.borrow().as_ref() {
            tip.panel.orderOut(None);
        }
    });
}

/// 鼠标(屏幕坐标)当前是否落在可见浮窗内(±4px 容差)
pub fn mouse_over_tip() -> bool {
    TIP.with(|slot| {
        let guard = slot.borrow();
        let Some(tip) = guard.as_ref() else { return false };
        if !tip.panel.isVisible() {
            return false;
        }
        let loc = NSEvent::mouseLocation();
        let f = tip.panel.frame();
        loc.x >= f.origin.x - 4.0
            && loc.x <= f.origin.x + f.size.width + 4.0
            && loc.y >= f.origin.y - 4.0
            && loc.y <= f.origin.y + f.size.height + 4.0
    })
}

/// 按文本粗略估算浮窗高度(12pt,宽 TIP_WIDTH - 2*padding),clamp 到屏幕可用高
fn est_tip_height(text: &str, screen_max: f64) -> f64 {
    let usable = TIP_WIDTH - TIP_PADDING * 2.0 - 12.0; // 再留滚动条余量
    let mut lines = 0.0_f64;
    for para in text.split('\n') {
        let w: f64 = para
            .chars()
            .map(|c| if c as u32 >= 0x2E80 { 12.0 } else { 6.8 })
            .sum();
        lines += (w / usable).ceil().max(1.0);
    }
    (lines * 17.0 + TIP_PADDING * 2.0 + 8.0).clamp(56.0, screen_max)
}

/// 在主面板外侧(优先左侧,放不下则右侧)显示完整内容;
/// `mouse` 为面板窗口内鼠标坐标(左上原点)
pub fn show_beside_panel(text: &str, mouse: NSPoint, panel_frame: NSRect) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let screen = objc2_app_kit::NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame())
        .unwrap_or(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(1440.0, 900.0),
        ));
    let max_h = (screen.size.height - 24.0).max(120.0);
    let tip_h = est_tip_height(text, max_h);

    // 水平:面板左侧优先,空间不足放右侧
    let mut x = panel_frame.origin.x - TIP_WIDTH - TIP_GAP;
    if x < screen.origin.x + 8.0 {
        x = panel_frame.origin.x + panel_frame.size.width + TIP_GAP;
    }
    // 垂直:浮窗顶部对齐鼠标上方 24px(视觉坐标 = 以主屏顶为 0)
    let panel_visual_top = screen.size.height - (panel_frame.origin.y + panel_frame.size.height);
    let tip_visual_top = panel_visual_top + mouse.y - 24.0;
    let mut y = screen.size.height - (tip_visual_top + tip_h);
    // clamp 到屏幕内
    let min_y = screen.origin.y + 8.0;
    let max_y = screen.origin.y + screen.size.height - tip_h - 8.0;
    y = y.max(min_y).min(max_y.max(min_y));

    show(
        text,
        NSRect::new(NSPoint::new(x, y), NSSize::new(TIP_WIDTH, tip_h)),
    );
}

fn build(mtm: MainThreadMarker) -> Option<TipWindow> {
    unsafe {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(TIP_WIDTH, 160.0));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setLevel(NSFloatingWindowLevel);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setReleasedWhenClosed(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        // 内容视图:HUD 材质 + 8pt 圆角
        let view = TipView::new(mtm, frame);
        view.setMaterial(NSVisualEffectMaterial::HUDWindow);
        view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        view.setState(NSVisualEffectState::Active);
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(8.0);
            layer.setMasksToBounds(true);
        }

        // 文本:NSTextView(只读、可选中、可滚动)
        let inset = TIP_PADDING;
        let scroll_frame = NSRect::new(
            NSPoint::new(inset, inset),
            NSSize::new(TIP_WIDTH - inset * 2.0, 160.0 - inset * 2.0),
        );
        let text_view = NSTextView::initWithFrame(NSTextView::alloc(mtm), scroll_frame);
        text_view.setEditable(false);
        text_view.setSelectable(true);
        text_view.setDrawsBackground(false);
        text_view.setTextColor(Some(&NSColor::labelColor()));
        text_view.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        text_view.setVerticallyResizable(true);
        text_view.setHorizontallyResizable(false);
        text_view.setTextContainerInset(NSSize::new(2.0, 2.0));
        if let Some(tc) = text_view.textContainer() {
            tc.setWidthTracksTextView(true);
        }

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), scroll_frame);
        scroll.setDrawsBackground(false);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setHasVerticalScroller(true);
        scroll.setAutoresizingMask(
            objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        scroll.setDocumentView(Some(&text_view));
        view.addSubview(&scroll);
        panel.setContentView(Some(&view));

        Some(TipWindow { panel, text_view })
    }
}
