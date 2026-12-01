//! UI 层:状态单例 + 面板 + 列表 + 状态栏
//!
//! 线程模型:全部 UI 与状态在主线程;所有 ObjC 回调(timer / monitor /
//! target-action / table dataSource)统一经 `APP` 单例访问状态。
//!
//! 重入安全:ObjC 方法会**同步**触发回调(如 setStringValue →
//! controlTextDidChange、reloadData → numberOfRows/viewForRow),
//! 因此 AppState 用 `Rc` + 字段级 `RefCell`/`Cell` 组织,所有方法为
//! `&self`,且在任何 ObjC 调用之前不持有内部 borrow——否则 RefCell
//! 双向借用会 panic。

pub mod list;
mod panel;
mod status_item;

pub use panel::ClipPanel;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSEventMask, NSPanel, NSSearchField, NSStatusBarButton, NSTableView,
    NSLayoutConstraint, NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSIndexSet, NSPoint, NSRect, NSSize, NSString};

use crate::clipboard::{self, Clipboard};
use crate::model::{rel_time, ItemMeta};
use crate::store::{InsertOutcome, Store};

pub const PANEL_WIDTH: f64 = 400.0;
pub const SEARCH_AREA: f64 = 46.0;
pub const ROW_HEIGHT: f64 = 44.0;
pub const MIN_VISIBLE_ROWS: usize = 4;
pub const MAX_VISIBLE_ROWS: usize = 12;

/// 主线程单例;所有回调经此访问应用状态
thread_local! {
    pub static APP: RefCell<Option<Rc<AppState>>> = const { RefCell::new(None) };
}

/// 不可变访问(返回 Rc 克隆,borrow 立即释放,回调可安全重入)
pub fn with_borrow<T>(f: impl FnOnce(Option<Rc<AppState>>) -> T) -> T {
    APP.with(|cell| f(cell.borrow().as_ref().map(Rc::clone)))
}

pub struct AppState {
    mtm: MainThreadMarker,
    pub store: RefCell<Store>,
    pub reader: RefCell<Clipboard>,
    pub panel: Retained<ClipPanel>,
    pub search: Retained<NSSearchField>,
    pub table: Retained<NSTableView>,
    pub status_button: Retained<NSStatusBarButton>,
    /// NSStatusBar 不持有 status item,必须自己保活
    pub status_item: Retained<objc2_app_kit::NSStatusItem>,
    /// 过滤后的条目快照(新 → 旧)
    filtered: RefCell<Vec<ItemMeta>>,
    selected: Cell<Option<usize>>,
    // 长期持有的 ObjC 组件(delegate/monitor 等),状态机不直接使用
    keep: KeepAlive,
}

/// delegate / monitor token 等只需保活的对象
struct KeepAlive {
    controller: Retained<status_item::AppController>,
    datasource: Retained<list::ListDataSource>,
    delegate: Retained<list::ListDelegate>,
    search_delegate: Retained<list::SearchDelegate>,
    /// monitor token 实际类型是 Retained<AnyObject>,保留以维持监视器存活
    local_monitor: Retained<objc2::runtime::AnyObject>,
    global_monitor: Retained<objc2::runtime::AnyObject>,
}

/// panel.rs 组装函数访问保活组件的接口
pub trait KeepAliveLike {
    fn datasource(&self) -> &Retained<list::ListDataSource>;
    fn delegate(&self) -> &Retained<list::ListDelegate>;
    fn search_delegate(&self) -> &Retained<list::SearchDelegate>;
    fn controller(&self) -> &Retained<status_item::AppController>;
}

impl KeepAliveLike for KeepAlive {
    fn datasource(&self) -> &Retained<list::ListDataSource> {
        &self.datasource
    }
    fn delegate(&self) -> &Retained<list::ListDelegate> {
        &self.delegate
    }
    fn search_delegate(&self) -> &Retained<list::SearchDelegate> {
        &self.search_delegate
    }
    fn controller(&self) -> &Retained<status_item::AppController> {
        &self.controller
    }
}

impl AppState {
    /// 组装全部 UI 与监视器;调用后以 `Rc` 放入 `APP` 即可响应回调
    pub fn create(mtm: MainThreadMarker, store: Store, reader: Clipboard) -> AppState {
        let controller = status_item::create_controller(mtm);
        let datasource = list::ListDataSource::new(mtm);
        let delegate = list::ListDelegate::new(mtm);
        let search_delegate = list::SearchDelegate::new(mtm);
        let (local_monitor, global_monitor) = install_monitors();
        let keep = KeepAlive {
            controller,
            datasource,
            delegate,
            search_delegate,
            local_monitor,
            global_monitor,
        };
        let (panel, search, table, status_button, status_item) = panel::build(mtm, &keep);
        AppState {
            mtm,
            store: RefCell::new(store),
            reader: RefCell::new(reader),
            panel,
            search,
            table,
            status_button,
            status_item,
            filtered: RefCell::new(Vec::new()),
            selected: Cell::new(None),
            keep,
        }
    }
}

impl AppState {
    // ---- 捕获(timer 回调) ----

    /// 轮询剪贴板;有新内容则入库并刷新列表。
    /// reader / store 的 borrow 全部限制在本方法内、且在 ObjC 调用前释放。
    pub fn poll_capture(&self) -> Option<InsertOutcome> {
        let captured = self.reader.borrow_mut().poll()?;
        let outcome = self
            .store
            .borrow_mut()
            .insert_or_bump(captured.hash, captured.kind, captured.preview, captured.reps);
        match outcome {
            Ok(o) => {
                self.refresh(false);
                Some(o)
            }
            Err(e) => {
                eprintln!("[ClipStack] 入库失败: {e}");
                None
            }
        }
    }

    // ---- 展示状态 ----

    /// 按当前搜索框内容重算 filtered 并刷新列表
    pub fn refresh(&self, reset_selection: bool) {
        // 注意:任何 RefCell 写操作都必须在 reloadData 之前结束,
        // reloadData 会同步回调 numberOfRows / viewForRow(它们会再读 filtered)
        let query = self.search.stringValue().to_string().to_lowercase();
        let new_filtered: Vec<ItemMeta> = self
            .store
            .borrow()
            .all()
            .iter()
            .filter(|m| query.is_empty() || m.preview.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let n = new_filtered.len();
        let sel = match (reset_selection, self.selected.get()) {
            (true, _) => (n > 0).then_some(0),
            (false, Some(i)) if i < n => Some(i),
            (false, _) => (n > 0).then_some(0),
        };
        *self.filtered.borrow_mut() = new_filtered;
        self.selected.set(sel);

        unsafe {
            self.table.reloadData();
        }
        self.sync_table_selection();
        self.resize_to_rows();
    }

    pub fn sync_table_selection(&self) {
        unsafe {
            let indexes = match self.selected.get() {
                Some(i) => NSIndexSet::indexSetWithIndex(i),
                None => NSIndexSet::indexSet(),
            };
            self.table
                .selectRowIndexes_byExtendingSelection(&indexes, false);
            if let Some(i) = self.selected.get() {
                self.table.scrollRowToVisible(i as isize);
            }
        }
    }

    pub fn move_selection(&self, delta: isize) {
        let n = self.filtered.borrow().len();
        if n == 0 {
            return;
        }
        let cur = self.selected.get().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, n as isize - 1) as usize;
        self.selected.set(Some(next));
        self.sync_table_selection();
    }

    /// table delegate 回调:同步鼠标点选的行
    pub fn selection_from_table(&self, row: isize) {
        if row >= 0 && (row as usize) < self.filtered.borrow().len() {
            self.selected.set(Some(row as usize));
        }
    }

    /// 依据行数调整面板高度(顶边固定)
    fn resize_to_rows(&self) {
        let rows = self
            .filtered
            .borrow()
            .len()
            .clamp(MIN_VISIBLE_ROWS, MAX_VISIBLE_ROWS) as f64;
        let h = (SEARCH_AREA + rows * ROW_HEIGHT + 12.0).min(screen_max_height(self.mtm));
        unsafe {
            let frame = self.panel.frame();
            let top = frame.origin.y + frame.size.height;
            self.panel.setFrame_display(
                NSRect::new(NSPoint::new(frame.origin.x, top - h), NSSize::new(PANEL_WIDTH, h)),
                true,
            );
        }
    }

    // ---- 面板动作 ----

    pub fn toggle_panel(&self) {
        if self.panel_visible() {
            self.hide_panel();
        } else {
            self.show_panel();
        }
    }

    pub fn show_panel(&self) {
        unsafe {
            self.search.setStringValue(&NSString::from_str(""));
            self.refresh(true);
            // 定位:状态栏按钮下方居中
            if let Some(win) = self.status_button.window() {
                let bf = win.frame();
                let h = self.panel.frame().size.height;
                let x = bf.origin.x + bf.size.width / 2.0 - PANEL_WIDTH / 2.0;
                let y = bf.origin.y - h - 8.0;
                self.panel.setFrame_display(
                    NSRect::new(NSPoint::new(x, y), NSSize::new(PANEL_WIDTH, h)),
                    true,
                );
            }
            self.panel.makeKeyAndOrderFront(None);
            self.search.selectText(None);
        }
    }

    pub fn hide_panel(&self) {
        unsafe {
            self.panel.orderOut(None);
        }
    }

    pub fn panel_visible(&self) -> bool {
        unsafe { self.panel.isVisible() }
    }

    /// Enter:把选中条目完整写回系统剪贴板,关闭面板
    pub fn paste_selected(&self) {
        let meta = self
            .selected
            .get()
            .and_then(|i| self.filtered.borrow().get(i).cloned());
        let Some(meta) = meta else { return };
        match self.store.borrow().contents_of(meta.id) {
            Ok(Some(reps)) => {
                clipboard::write_back(&reps);
                self.hide_panel();
                // 写回产生的 changeCount 变化会被轮询捕获并置顶(bump)
            }
            Ok(None) => eprintln!("[ClipStack] 条目 #{} 数据缺失", meta.id),
            Err(e) => eprintln!("[ClipStack] 读条目失败: {e}"),
        }
    }

    /// Cmd+Delete:删除选中条目
    pub fn delete_selected(&self) {
        let meta = self
            .selected
            .get()
            .and_then(|i| self.filtered.borrow().get(i).cloned());
        let Some(meta) = meta else { return };
        if let Err(e) = self.store.borrow_mut().delete(meta.id) {
            eprintln!("[ClipStack] 删除失败: {e}");
            return;
        }
        self.refresh(false);
    }

    /// 当前选中行(AUTOSHOW 调试用)
    pub fn selected_row(&self) -> Option<usize> {
        self.selected.get()
    }

    /// 判断某个窗口是否是面板本体(供 monitor 使用)
    fn is_panel_window(&self, window: Option<&objc2_app_kit::NSWindow>) -> bool {
        window
            .map(|w| {
                let a = w as *const objc2_app_kit::NSWindow as *const u8;
                let b = &*self.panel as *const ClipPanel as *const u8;
                std::ptr::eq(a, b)
            })
            .unwrap_or(false)
    }
}

// ---- ObjC 事件入口(由各类回调调用)----

pub fn on_key_down(event: &NSEvent) -> bool {
    let code = event.keyCode();
    let cmd = event
        .modifierFlags()
        .contains(objc2_app_kit::NSEventModifierFlags::Command);
    with_borrow(|s| {
        let Some(s) = s else { return false };
        if !s.panel_visible() {
            return false;
        }
        match code {
            53 => s.hide_panel(),
            125 => s.move_selection(1),
            126 => s.move_selection(-1),
            36 | 76 => s.paste_selected(),
            51 if cmd => s.delete_selected(),
            _ => return false,
        }
        true
    })
}

/// 本 app 内的鼠标按下;`window_is_panel` = 点击是否落在面板内
pub fn on_local_mouse_down(window_is_panel: bool) -> bool {
    with_borrow(|s| {
        let Some(s) = s else { return false };
        if s.panel_visible() && !window_is_panel {
            s.hide_panel();
            true
        } else {
            false
        }
    })
}

pub fn on_global_mouse_down() {
    with_borrow(|s| {
        if let Some(s) = s {
            if s.panel_visible() {
                s.hide_panel();
            }
        }
    });
}

pub fn on_search_changed() {
    with_borrow(|s| {
        if let Some(s) = s {
            s.refresh(true);
        }
    });
}

pub fn on_table_selected(row: isize) {
    with_borrow(|s| {
        if let Some(s) = s {
            s.selection_from_table(row);
        }
    });
}

// ---- 监视器 ----

/// 返回 (local, global) 两个 monitor token
fn install_monitors() -> (Retained<objc2::runtime::AnyObject>, Retained<objc2::runtime::AnyObject>) {
    let mouse_mask =
        NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;

    // local:本 app 内的键盘 + 鼠标
    let local_block =
        block2::RcBlock::new(|event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
            let Some(event) = (unsafe { Retained::retain(event.as_ptr()) }) else {
                return std::ptr::null_mut();
            };
            unsafe {
                use objc2_app_kit::NSEventType as T;
                match event.r#type() {
                    T::KeyDown => {
                        if on_key_down(&event) {
                            std::ptr::null_mut()
                        } else {
                            Retained::into_raw(event).cast()
                        }
                    }
                    T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown => {
                        let mtm = MainThreadMarker::new().expect("monitor 回调在主线程");
                        let in_panel = with_borrow(|s| {
                            s.map(|st| {
                                event
                                    .window(mtm)
                                    .map(|w| st.is_panel_window(Some(&w)))
                                    .unwrap_or(false)
                            })
                            .unwrap_or(false)
                        });
                        if on_local_mouse_down(in_panel) {
                            std::ptr::null_mut()
                        } else {
                            Retained::into_raw(event).cast()
                        }
                    }
                    _ => Retained::into_raw(event).cast(),
                }
            }
        });

    // global:其他 app 的点击 → 关闭面板
    let global_block =
        block2::RcBlock::new(|_event: std::ptr::NonNull<NSEvent>| on_global_mouse_down());

    unsafe {
        let local = NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::KeyDown | mouse_mask,
            &local_block,
        )
        .expect("local monitor 注册失败");
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            mouse_mask,
            &global_block,
        )
        .expect("global monitor 注册失败");
        (local, global)
    }
}

// ---- 杂项 ----

fn screen_max_height(mtm: MainThreadMarker) -> f64 {
    // 面板最大高度:主屏高度的 60%
    unsafe {
        objc2_app_kit::NSScreen::screens(mtm)
            .firstObject()
            .map(|s| s.frame().size.height * 0.6)
            .unwrap_or(600.0)
    }
}

/// NSView 四边约束助手(正数=从父边向内偏移)
pub fn pin_edges(
    parent: &NSView,
    child: &NSView,
    top: f64,
    leading: f64,
    bottom: f64,
    trailing: f64,
) {
    unsafe {
        child.setTranslatesAutoresizingMaskIntoConstraints(false);
        let cs = [
            child
                .topAnchor()
                .constraintEqualToAnchor_constant(&parent.topAnchor(), top),
            child
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&parent.bottomAnchor(), -bottom),
            child
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&parent.leadingAnchor(), leading),
            child
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&parent.trailingAnchor(), -trailing),
        ];
        let arr = NSArray::from_retained_slice(&cs);
        NSLayoutConstraint::activateConstraints(&arr);
    }
}

/// 顶边 + 高度固定、左右对齐的约束助手(搜索框等固定高度控件)
pub fn pin_top_height(parent: &NSView, child: &NSView, top: f64, leading: f64, height: f64) {
    unsafe {
        child.setTranslatesAutoresizingMaskIntoConstraints(false);
        let cs = [
            child
                .topAnchor()
                .constraintEqualToAnchor_constant(&parent.topAnchor(), top),
            child
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&parent.leadingAnchor(), leading),
            child
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&parent.trailingAnchor(), -leading),
            child.heightAnchor().constraintEqualToConstant(height),
        ];
        let arr = NSArray::from_retained_slice(&cs);
        NSLayoutConstraint::activateConstraints(&arr);
    }
}

/// 面板 styleMask:nonactivating(不抢焦点)+ borderless
pub(crate) fn style_mask() -> NSWindowStyleMask {
    NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless
}
