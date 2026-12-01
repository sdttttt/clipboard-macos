//! NSPanel 子类(nonactivating 面板)与视图组装
//!
//! `canBecomeKeyWindow` 必须重写为 YES,否则搜索框无法获得键盘输入——
//! 这是 nonactivating panel 最常见的坑。

use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSImage, NSPanel, NSScrollView, NSSearchField, NSStatusBar,
    NSStatusBarButton, NSStatusItem, NSTableColumn, NSTableView, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::{pin_edges, pin_top_height, style_mask, KeepAliveLike};
use crate::ui::{PANEL_WIDTH, ROW_HEIGHT, SEARCH_AREA};

define_class!(
    /// nonactivating panel:弹出不抢焦点,但允许成为 key window 接收键盘
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipStackPanel"]
    pub struct ClipPanel;

    impl ClipPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }
    }
);

impl ClipPanel {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe {
            let this: Retained<ClipPanel> = msg_send![Self::alloc(mtm),
                initWithContentRect: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PANEL_WIDTH, 520.0))
                styleMask: style_mask()
                backing: NSBackingStoreType::Buffered
                defer: false
            ];
            this.setLevel(3); // NSFloatingLevel:悬浮于普通窗口之上
            this.setHidesOnDeactivate(false);
            this.setReleasedWhenClosed(false);
            this.setOpaque(false);
            this
        }
    }
}

/// 组装面板 + 搜索框 + 列表 + 状态栏图标,返回状态机需要的句柄
#[allow(clippy::type_complexity)]
pub fn build(
    mtm: MainThreadMarker,
    keep: &dyn KeepAliveLike,
) -> (
    Retained<ClipPanel>,
    Retained<NSSearchField>,
    Retained<NSTableView>,
    Retained<NSStatusBarButton>,
    Retained<NSStatusItem>,
) {
    unsafe {
        let panel = ClipPanel::new(mtm);

        // ---- 毛玻璃背景(圆角) ----
        let blur = NSVisualEffectView::initWithFrame(
            NSVisualEffectView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PANEL_WIDTH, 520.0)),
        );
        blur.setMaterial(NSVisualEffectMaterial::HUDWindow);
        blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        blur.setState(NSVisualEffectState::Active);
        blur.setWantsLayer(true);
        if let Some(layer) = blur.layer() {
            layer.setCornerRadius(12.0);
            layer.setMasksToBounds(true);
        }
        panel.setContentView(Some(&blur));

        // ---- 搜索框 ----
        let search = NSSearchField::initWithFrame(
            NSSearchField::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PANEL_WIDTH - 24.0, 28.0)),
        );
        search.setPlaceholderString(Some(&NSString::from_str("搜索剪贴板历史")));
        blur.addSubview(&search);
        pin_top_height(&blur, &search, 10.0, 12.0, 28.0);

        // ---- 表格 + 滚动视图 ----
        let table = NSTableView::initWithFrame(
            NSTableView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PANEL_WIDTH, 300.0)),
        );
        let col = NSTableColumn::initWithIdentifier(
            NSTableColumn::alloc(mtm),
            &NSString::from_str("clip"),
        );
        // cell-based 渲染:允许双行(objectValue 含 \n)
        let data_cell: Retained<objc2_app_kit::NSCell> = objc2::msg_send![&col, dataCell];
        data_cell.setWraps(true);
        table.addTableColumn(&col);
        table.setHeaderView(None);
        table.setRowHeight(ROW_HEIGHT);
        table.setSelectionHighlightStyle(objc2_app_kit::NSTableViewSelectionHighlightStyle::Regular);
        table.setBackgroundColor(&objc2_app_kit::NSColor::clearColor());
        table.setDataSource(Some(objc2::runtime::ProtocolObject::from_ref(
            &**keep.datasource(),
        )));
        table.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(
            &**keep.delegate(),
        )));
        table.setTarget(Some(keep.controller().as_ref() as &objc2::runtime::AnyObject));
        table.setAction(Some(objc2::sel!(pasteSelected:)));

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PANEL_WIDTH, 300.0)),
        );
        scroll.setDocumentView(Some(&table));
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        scroll.setAutohidesScrollers(true);
        blur.addSubview(&scroll);
        pin_edges(&blur, &scroll, SEARCH_AREA, 6.0, 12.0, 6.0);

        // ---- 搜索框输入回调 ----
        search.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(
            &**keep.search_delegate(),
        )));

        // ---- 状态栏图标(SF Symbol,失败则退化为 emoji)----
        let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(-2.0);
        let button = status_item.button(mtm).expect("status item button");
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("clipboard"),
            None,
        );
        if let Some(icon) = icon {
            button.setImage(Some(&icon));
        } else {
            button.setTitle(&NSString::from_str("📋"));
        }
        button.setTarget(Some(keep.controller().as_ref() as &objc2::runtime::AnyObject));
        button.setAction(Some(objc2::sel!(togglePanel:)));

        (panel, search, table, button, status_item)
    }
}
