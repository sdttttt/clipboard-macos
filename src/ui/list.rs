//! 列表:dataSource / delegate / 搜索框 delegate 子类 + cell 渲染

use objc2::rc::Retained;
use objc2::{define_class, MainThreadMarker, MainThreadOnly};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2_app_kit::{
    NSColor, NSControlTextEditingDelegate, NSFont, NSTableCellView, NSTableView, NSTextField,
    NSLineBreakMode, NSView, NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate,
    NSTextFieldDelegate, NSTextDelegate,
};
use objc2_foundation::NSArray;
use objc2_app_kit::NSLayoutConstraint;
use objc2_foundation::NSNotification;
use objc2_foundation::NSString;

use crate::model::{rel_time, ItemMeta};

use super::with_borrow;

fn init_object<T: objc2::ClassType>(alloc: objc2::rc::Allocated<T>) -> Retained<T> {
    unsafe { objc2::msg_send![alloc, init] }
}

// ---- dataSource ----

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipListDataSource"]
    pub struct ListDataSource;

    unsafe impl NSObjectProtocol for ListDataSource {}

    unsafe impl NSTableViewDataSource for ListDataSource {
        /// cell-based 路径:AppKit 校验点名要求此方法;返回双行 attributed 字符串
        #[unsafe(method(tableView:objectValueForTableColumn:row:))]
        unsafe fn object_value_for(
            &self,
            _table_view: *mut NSTableView,
            _column: *mut objc2_app_kit::NSTableColumn,
            row: isize,
        ) -> *mut NSObject {
            let meta = with_borrow(|s| {
                s.and_then(|st| st.filtered.borrow().get(row as usize).cloned())
            });
            let Some(meta) = meta else {
                return std::ptr::null_mut();
            };
            let text = format!("{}\n{}", meta.preview, sub_text(&meta));
            let ns = NSString::from_str(&text);
            Retained::into_raw(ns) as *mut NSObject
}

        #[unsafe(method(numberOfRowsInTableView:))]
        unsafe fn number_of_rows(&self, _table_view: *mut NSTableView) -> isize {
            with_borrow(|s| {
                s.map(|st| st.filtered.borrow().len() as isize).unwrap_or(0)
            })
        }

        #[unsafe(method(tableView:viewForTableColumn:row:))]
        unsafe fn view_for(
            &self,
            _table_view: *mut NSTableView,
            _column: *mut objc2_app_kit::NSTableColumn,
            row: isize,
        ) -> *mut NSView {
            let meta = with_borrow(|s| {
                s.and_then(|st| st.filtered.borrow().get(row as usize).cloned())
            });
            let Some(meta) = meta else {
                return std::ptr::null_mut();
            };
            let mtm = MainThreadMarker::new().expect("UI 回调必须在主线程");
            let cell = build_cell(mtm, &meta);
            Retained::into_raw(cell) as *mut NSView
        }
    }
);

impl ListDataSource {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        init_object(Self::alloc(mtm))
    }
}

// ---- delegate(点选同步) ----

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipListDelegate"]
    pub struct ListDelegate;

    unsafe impl NSObjectProtocol for ListDelegate {}

    unsafe impl NSControlTextEditingDelegate for ListDelegate {}

    unsafe impl NSTextDelegate for ListDelegate {}

    unsafe impl NSTableViewDelegate for ListDelegate {
        #[unsafe(method(tableViewSelectionDidChange:))]
        unsafe fn selection_did_change(&self, _note: *mut NSNotification) {
            // 直接取 table 的 selectedRow 最可靠
            let row = with_borrow(|s| {
                s.map(|st| st.table.selectedRow()).unwrap_or(-1)
            });
            if row >= 0 {
                super::on_table_selected(row);
            }
        }
    }
);

impl ListDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        init_object(Self::alloc(mtm))
    }
}

// ---- 搜索框 delegate ----

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipSearchDelegate"]
    pub struct SearchDelegate;

    unsafe impl NSObjectProtocol for SearchDelegate {}

    // NSSearchFieldDelegate 的完整父协议链,需显式声明
    unsafe impl NSControlTextEditingDelegate for SearchDelegate {}

    unsafe impl NSTextFieldDelegate for SearchDelegate {}

    unsafe impl NSSearchFieldDelegate for SearchDelegate {
        #[unsafe(method(controlTextDidChange:))]
        unsafe fn control_text_did_change(&self, _note: *mut NSNotification) {
            super::on_search_changed();
        }
    }
);

impl SearchDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        init_object(Self::alloc(mtm))
    }
}

// ---- cell 渲染 ----

/// 一行:主行 preview + 副行「类型 · 时间 · 次数」
pub fn build_cell(mtm: MainThreadMarker, meta: &ItemMeta) -> Retained<NSTableCellView> {
    unsafe {
        let cell: Retained<NSTableCellView> = NSTableCellView::initWithFrame(
            NSTableCellView::alloc(mtm),
            objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(0.0, 0.0),
                objc2_foundation::NSSize::new(super::PANEL_WIDTH, super::ROW_HEIGHT),
            ),
        );

        let main = NSTextField::labelWithString(
            &NSString::from_str(&meta.preview),
            mtm,
        );
        main.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, 400.0)));
        main.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);

        let sub = NSTextField::labelWithString(
            &NSString::from_str(&sub_text(meta)),
            mtm,
        );
        sub.setFont(Some(&NSFont::systemFontOfSize_weight(11.0, 400.0)));
        sub.setTextColor(Some(&NSColor::secondaryLabelColor()));
        sub.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);

        // 直接双 label + 约束(比 NSStackView 的数组 upcast 简单)
        cell.addSubview(&main);
        cell.addSubview(&sub);
        let cs = [
            main.topAnchor()
                .constraintEqualToAnchor_constant(&cell.topAnchor(), 7.0),
            main.leadingAnchor()
                .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 12.0),
            main.trailingAnchor()
                .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -12.0),
            sub.topAnchor()
                .constraintEqualToAnchor_constant(&main.bottomAnchor(), 1.0),
            sub.leadingAnchor()
                .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 12.0),
            sub.trailingAnchor()
                .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -12.0),
            sub.bottomAnchor()
                .constraintEqualToAnchor_constant(&cell.bottomAnchor(), -5.0),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&cs));
        cell
    }
}

/// 副行文案
pub fn sub_text(meta: &ItemMeta) -> String {
    format!(
        "{} · {} · {} 次",
        meta.kind.label(),
        rel_time(meta.last_used_at),
        meta.use_count
    )
}
