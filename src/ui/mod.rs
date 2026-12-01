//! UI 层:状态单例 + 面板 + 列表 + 状态栏
//!
//! 线程模型:全部 UI 与状态在主线程;所有 ObjC 回调(timer / monitor /
//! target-action / table dataSource)统一经 `APP` 单例访问状态,
//! block 本身不捕获 Rust 数据,避免引用循环。

mod list;
mod panel;
mod status_item;

pub use panel::ClipPanel;

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventToken, NSSearchField, NSTableView, NSView, NSWindowStyleMask,
};
use objc2_foundation::{MainQueueMarker, NSString};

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
    pub static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub struct AppState {
    mtm: MainThreadMarker,
    pub store: Store,
    pub reader: Clipboard,
    pub panel: Retained<ClipPanel>,
    pub search: Retained<NSSearchField>,
    pub table: Retained<NSTableView>,
    pub status_button: Retained<objc2_app_kit::NSStatusBarButton>,
    // 保持各类 ObjC 组件存活(防 delegate/dataSource 被释放)
    _keep: KeepAlive,
    // 展示状态
    /// 过滤后的条目快照(新 → 旧)
    pub filtered: Vec<ItemMeta>,
    pub selected: Option<usize>,
}

/// monitor token / delegate / controller 等需要长期持有但状态机不直接用的对象
struct KeepAlive {
    controller: Retained<status_item::AppController>,
    datasource: Retained<list::ListDataSource>,
    delegate: Retained<list::ListDelegate>,
    search_delegate: Retained<list::SearchDelegate>,
    local_monitor: Retained<NSEventToken>,
    global_monitor: Retained<NSEventToken>,
}

impl AppState {
    pub fn new(mtm: MainThreadMarker, store: Store, reader: Clipboard) -> Retained<Self> {
        let keep = KeepAlive {
            controller: status_item::create_controller(mtm),
            datasource: list::ListDataSource::new(mtm),
            delegate: list::ListDelegate::new(mtm),
            search_delegate: list::SearchDelegate::new(mtm),
            local_monitor: install_monitors(mtm).0,
            global_monitor: install_monitors(mtm).1,
        };
        unsafe { Self::alloc(mtm).set_ivars(store, reader, keep) }
    }

    /// 组装全部 UI 并接管状态;调用后即可与 ObjC 回调交互
    pub fn setup_ui(&mut self) {
        let (panel, search, table, status_button) =
            panel::build_panel_and_views(self.mtm, &self._keep);
        self.panel = panel;
        self.search = search;
        self.table = table;
        self.status_button = status_button;
    }
}

impl AppState {
    // ---- 展示状态 ----

    /// 按当前搜索框内容重算 filtered 并刷新列表
    pub fn refresh(&mut self, reset_selection: bool) {
        let query = self.search.stringValue().to_string().to_lowercase();
        self.filtered = self
            .store
            .all()
            .iter()
            .filter(|m| query.is_empty() || m.preview.to_lowercase().contains(&query))
            .cloned()
            .collect();
        if reset_selection {
            self.selected = (!self.filtered.is_empty()).then_some(0);
        } else {
            let n = self.filtered.len();
            self.selected = self.selected.filter(|i| *i < n).or((!n == 0 as bool).then_some(0));
        }
        self.table.reloadData();
        self.sync_table_selection();
        self.resize_to_rows();
    }

    pub fn sync_table_selection(&mut self) {
        unsafe {
            match self.selected {
                Some(i) => {
                    let indexes = objc2_foundation::NSIndexSet::indexSetWithIndex(i);
                    self.table
                        .selectRowIndexes_byExtendingSelection(&indexes, false);
                    self.table.scrollRowToVisible(i as isize);
                }
                None => {
                    let empty = objc2_foundation::NSIndexSet::indexSet();
                    self.table
                        .selectRowIndexes_byExtendingSelection(&empty, false);
                }
            }
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let cur = self.selected.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, self.filtered.len() as isize - 1) as usize;
        self.selected = Some(next);
        self.sync_table_selection();
    }

    fn selection_from_table(&mut self, row: isize) {
        if row >= 0 && (row as usize) < self.filtered.len() {
            self.selected = Some(row as usize);
        }
    }

    /// 依据行数调整面板高度(顶边固定)
    fn resize_to_rows(&mut self) {
        let rows = self
            .filtered
            .len()
            .clamp(MIN_VISIBLE_ROWS, MAX_VISIBLE_ROWS) as f64;
        let h = (SEARCH_AREA + rows * ROW_HEIGHT + 12.0).min(screen_max_height(self.mtm));
        unsafe {
            let frame = self.panel.frame();
            let origin = objc2_foundation::NSPoint::new(frame.origin.x, frame.max_y() - h);
            self.panel.setFrame_display(
                objc2_foundation::NSRect::new(origin, objc2_foundation::NSSize::new(PANEL_WIDTH, h)),
                true,
            );
        }
    }

    // ---- 面板动作 ----

    pub fn toggle_panel(&mut self) {
        unsafe {
            if self.panel.isVisible() {
                self.hide_panel();
            } else {
                self.show_panel();
            }
        }
    }

    pub fn show_panel(&mut self) {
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
                    objc2_foundation::NSRect::new(
                        objc2_foundation::NSPoint::new(x, y),
                        objc2_foundation::NSSize::new(PANEL_WIDTH, h),
                    ),
                    true,
                );
            }
            self.panel.makeKeyAndOrderFront(None);
            self.search.selectText(None);
        }
    }

    pub fn hide_panel(&mut self) {
        unsafe {
            self.panel.orderOut(None);
        }
    }

    pub fn panel_visible(&self) -> bool {
        unsafe { self.panel.isVisible() }
    }

    /// Enter:把选中条目完整写回系统剪贴板,关闭面板
    pub fn paste_selected(&mut self) {
        let Some(meta) = self.selected.and_then(|i| self.filtered.get(i).cloned()) else {
            return;
        };
        match self.store.contents_of(meta.id) {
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
    pub fn delete_selected(&mut self) {
        let Some(meta) = self.selected.and_then(|i| self.filtered.get(i).cloned()) else {
            return;
        };
        if let Err(e) = self.store.delete(meta.id) {
            eprintln!("[ClipStack] 删除失败: {e}");
        }
        self.refresh(false);
    }

    /// 轮询到新内容后的刷新(保留搜索过滤与选中)
    pub fn after_capture(&mut self, outcome: InsertOutcome) {
        match outcome {
            InsertOutcome::New(_) => self.refresh(false),
            InsertOutcome::Bumped(_) => self.refresh(false),
        }
    }
}

// ---- ObjC 事件入口(由各类回调调用)----

pub fn on_key_down(event: &NSEvent) -> bool {
    // 返回 true 表示事件已消费
    let code = event.keyCode();
    let flags = event.modifierFlags();
    let cmd = flags.contains(objc2_app_kit::NSEventModifierFlags::Command);
    APP.with_borrow_mut(|s| {
        if !s.panel_visible() {
            return false;
        }
        match code {
            53 => {
                s.hide_panel();
                true
            }
            125 => {
                s.move_selection(1);
                true
            }
            126 => {
                s.move_selection(-1);
                true
            }
            36 | 76 => {
                s.paste_selected();
                true
            }
            51 if cmd => {
                s.delete_selected();
                true
            }
            _ => false,
        }
    })
}

pub fn on_local_mouse_down(window_is_panel: bool) -> bool {
    APP.with_borrow_mut(|s| {
        if s.panel_visible() && !window_is_panel {
            s.hide_panel();
            true
        } else {
            false
        }
    })
}

pub fn on_global_mouse_down() {
    APP.with_borrow_mut(|s| {
        if s.panel_visible() {
            s.hide_panel();
        }
    });
}

pub fn on_search_changed() {
    APP.with_borrow_mut(|s| s.refresh(true));
}

pub fn on_table_selected(row: isize) {
    APP.with_borrow_mut(|s| s.selection_from_table(row));
}

pub fn with_store<T>(f: impl FnOnce(&mut Store) -> T) -> Option<T> {
    APP.with_borrow_mut(|s| Some(f(&mut s.store)))
}

// ---- 监视器 ----

/// 返回 (local, global) 两个 monitor token
fn install_monitors(mtm: MainThreadMarker) -> (Retained<NSEventToken>, Retained<NSEventToken>) {
    let _ = mtm;
    let mouse_mask = NSEventMask::LeftMouseDown
        | NSEventMask::RightMouseDown
        | NSEventMask::OtherMouseDown;

    // local:本 app 内的键盘 + 鼠标
    let local_block = block2::RcBlock::new(|event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { Retained::retain(event) };
        let Some(event) = event else { return std::ptr::null_mut() };
        unsafe {
            match event.r#type() {
                objc2_app_kit::NSEventType::KeyDown => {
                    if on_key_down(&event) {
                        std::ptr::null_mut()
                    } else {
                        Retained::into_raw(event) as *mut NSEvent
                    }
                }
                t if t == objc2_app_kit::NSEventType::LeftMouseDown
                    || t == objc2_app_kit::NSEventType::RightMouseDown
                    || t == objc2_app_kit::NSEventType::OtherMouseDown =>
                {
                    let in_panel = event
                        .window()
                        .is_some_and(|w| objc2::rc::ptr::ptr_eq(&w, &*panel_ptr()));
                    if on_local_mouse_down(in_panel) {
                        std::ptr::null_mut()
                    } else {
                        Retained::into_raw(event) as *mut NSEvent
                    }
                }
                _ => Retained::into_raw(event) as *mut NSEvent,
            }
        }
    });

    // global:其他 app 的点击 → 关闭面板
    let global_block = block2::RcBlock::new(|_event: std::ptr::NonNull<NSEvent>| {
        on_global_mouse_down();
    });

    unsafe {
        let local = NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::KeyDown | mouse_mask,
            &local_block,
        )
        .expect("local monitor 注册失败");
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mouse_mask, &global_block)
            .expect("global monitor 注册失败");
        (local, global)
    }
}

/// 取当前面板指针(local monitor 判断点击是否落在面板内)
fn panel_ptr() -> Retained<objc2_app_kit::NSPanel> {
    APP.with_borrow(|s| {
        s.as_ref()
            .map(|st| st.panel.clone())
            .expect("panel 应已创建")
    })
}

// ---- 杂项 ----

fn screen_max_height(_mtm: MainThreadMarker) -> f64 {
    // 面板最大高度:屏幕高度的 60%(取主屏;简化处理)
    unsafe {
        objc2_app_kit::NSScreen::screens()
            .and_then(|s| s.first())
            .map(|s| s.frame().size.height * 0.6)
            .unwrap_or(600.0)
    }
}

/// 与 ObjC 无关的便捷入口:主线程上获取 MainQueueMarker 用
pub fn main_queue() -> MainQueueMarker {
    MainQueueMarker::new()
}

// 给 Retained<NSPanel> 判等用的小工具(见 install_monitors)
mod ptr_eq_impl {
    pub use objc2::rc::ptr::ptr_eq as objc_ptr_eq;
}

impl AppState {
    /// window 是否就是面板本体
    pub fn is_panel_window(&self, window: Option<&objc2_app_kit::NSWindow>) -> bool {
        window
            .map(|w| {
                // NSPanel 继承 NSWindow:比较指针
                let panel: &objc2_app_kit::NSWindow = &self.panel;
                std::ptr::eq(w as *const _ as *const u8, panel as *const _ as *const u8)
            })
            .unwrap_or(false)
    }
}

// NSWindowStyleMask 组合助手
pub fn panel_style_mask() -> NSWindowStyleMask {
    NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless
}

// NSView 四边约束助手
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
        let c1 = child
            .topAnchor()
            .constraintEqualToAnchor_constant(Some(&parent.topAnchor()), top)
            .unwrap();
        let c2 = child
            .bottomAnchor()
            .constraintEqualToAnchor_constant(Some(&parent.bottomAnchor()), bottom)
            .unwrap();
        let c3 = child
            .leadingAnchor()
            .constraintEqualToAnchor_constant(Some(&parent.leadingAnchor()), leading)
            .unwrap();
        let c4 = child
            .trailingAnchor()
            .constraintEqualToAnchor_constant(Some(&parent.trailingAnchor()), trailing)
            .unwrap();
        let arr = objc2_foundation::NSArray::from_retained_slice(&[c1, c2, c3, c4]);
        objc2_app_kit::NSLayoutConstraint::activateConstraints(&arr);
    }
}

// 没有直接使用的引用避免未用告警
#[allow(unused_imports)]
use objc2_app_kit::NSWindow;

pub use list::{build_cell, sub_text};
use crate::model::rel_time as _rel_time_import;
#[allow(unused_imports)]
use _rel_time_import as _;
