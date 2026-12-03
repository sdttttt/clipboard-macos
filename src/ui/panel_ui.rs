//! GPUI 面板视图:搜索框 + uniform_list 虚拟化列表
//!
//! 视图状态(items/selected)由 `ui::refresh_panel` 写入,render 只读。
//! 长文本条目 hover 时弹出完整内容浮层(absolute 覆盖层,不占布局)。

use gpui::{
    div, prelude::*, px, rgb, rgba, uniform_list, Context, Entity, InteractiveElement,
    IntoElement, KeyDownEvent, Render, ScrollStrategy, SharedString, StatefulInteractiveElement,
    Styled, UniformListScrollHandle, Window,
};

use crate::model::{rel_time, ItemMeta};
use super::search_field::{SearchField};
use super::{tip_window, window_ctl, AppGlobals};

/// 悬停浮层状态:行索引 + 进入行时的鼠标窗口坐标(浮窗定位基准)
struct HoverTip {
    index: usize,
    pos: gpui::Point<gpui::Pixels>,
}

pub struct PanelUi {
    /// 过滤后的条目快照(新 → 旧;refresh_panel 写入)
    pub items: Vec<ItemMeta>,
    pub selected: Option<usize>,
    /// 列表滚动句柄(键盘导航 scroll_to_item 跟随,G3)
    pub scroll: UniformListScrollHandle,
    pub search: Entity<SearchField>,
    /// 长文本 hover 浮层;None = 不显示
    hover: Option<HoverTip>,
}

impl PanelUi {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = cx.new(|scx| SearchField::new(scx));
        // 搜索词变化(用户输入/IME)→ 重算过滤。
        // gpui 0.2.2 的 observe 回调跑在 panel 的 update 上下文里,里面
        // 直接 read panel 会 double-lease;defer 把刷新推迟到 update 外。
        cx.observe(&search, |_, _, cx| {
            cx.defer(|cx| super::refresh_panel(cx, false));
        })
        .detach();
        Self {
            items: Vec::new(),
            selected: None,
            scroll: Default::default(),
            search,
            hover: None,
        }
    }

    // ---- 键盘导航(on_key_down 统一入口)----

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        let cur = self.selected.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, n as isize - 1) as usize;
        self.selected = Some(next);
        // 越出视口时最小幅度滚动到可见
        self.scroll.scroll_to_item(next, ScrollStrategy::Bottom);
        self.sync_tip_for_selected(cx);
        cx.notify();
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        self.selected = Some(0);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.sync_tip_for_selected(cx);
        cx.notify();
    }

    fn select_last(&mut self, cx: &mut Context<Self>) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = Some(n - 1);
        self.scroll.scroll_to_item(n - 1, ScrollStrategy::Bottom);
        self.sync_tip_for_selected(cx);
        cx.notify();
    }

    /// Enter:写回选中条目并关闭面板
    fn paste_selected(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.selected.and_then(|i| self.items.get(i).cloned()) else {
            return;
        };
        let g = cx.global::<AppGlobals>();
        match g.store.contents_of(meta.id) {
            Ok(Some(reps)) => {
                crate::clipboard::write_back(&reps);
                window_ctl::hide();
            }
            Ok(None) => eprintln!("[ClipStack] 条目 #{} 数据缺失", meta.id),
            Err(e) => eprintln!("[ClipStack] 读条目失败: {e}"),
        }
    }

    fn paste_index(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.items.len() {
            self.selected = Some(i);
            self.paste_selected(cx);
        }
    }

    /// Cmd+Delete:删除选中条目(刷新 defer 到 update 外)
    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.selected.and_then(|i| self.items.get(i).cloned()) else {
            return;
        };
        let g = cx.global_mut::<AppGlobals>();
        if let Err(e) = g.store.delete(meta.id) {
            eprintln!("[ClipStack] 删除失败: {e}");
            return;
        }
        cx.defer(|cx| super::refresh_panel(cx, false));
    }

    // ---- 悬停浮层(长文本完整显示)----

    /// 鼠标进入某行:长文本时在进入点旁弹完整内容浮层。
    /// 行内移动直接返回(浮层位置保持进入点,避免高频重渲)。
    fn set_hover(&mut self, i: usize, pos: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.hover.as_ref().map(|h| h.index) == Some(i) {
            return;
        }
        let Some(meta) = self.items.get(i).cloned() else {
            return;
        };
        // 完整内容:优先取 store 里的 plain-text rep;取不到退回 preview
        let mut text = meta.preview.clone();
        if let Ok(Some(reps)) = cx.global::<AppGlobals>().store.contents_of(meta.id) {
            if let Some((_, data)) = reps
                .iter()
                .find(|(uti, _)| uti == crate::model::UTI_TEXT)
            {
                text = String::from_utf8_lossy(data).to_string();
            }
        }
        // 只有会超出单行宽度的长文本才弹浮层(短文本不打扰)
        if est_text_width(&text) <= ROW_TEXT_WIDTH {
            if self.hover.take().is_some() {
                tip_window::hide();
                cx.notify();
            }
            return;
        }
        self.hover = Some(HoverTip { index: i, pos });
        // 完整内容显示在主面板外侧的独立 AppKit 浮窗(左侧优先)
        if let Some(pf) = window_ctl::panel_frame() {
            tip_window::show_beside_panel(
                &text,
                objc2_foundation::NSPoint::new(f64::from(pos.x), f64::from(pos.y)),
                pf,
            );
        }
        cx.notify();
    }

    /// 鼠标离开某行:指针若已落在浮窗上(正在阅读)则保留,由浮窗自己的
    /// mouseExited 兜底隐藏;否则立即隐藏
    fn clear_hover(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.hover.as_ref().map(|h| h.index) != Some(i) {
            return;
        }
        self.hover = None;
        if !tip_window::mouse_over_tip() {
            tip_window::hide();
        }
        cx.notify();
    }

    /// 数据/搜索变化时清空悬停浮层(refresh_panel 调用,index 语义已变)
    pub fn dismiss_hover(&mut self) {
        self.hover = None;
        tip_window::hide();
    }

    /// 键盘选中变化时同步浮窗:选中长条目则在面板外侧显示完整内容,
    /// 短条目/无选中则隐藏。浮窗垂直位置对齐选中行(按滚动顶部推算)
    fn sync_tip_for_selected(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.selected.and_then(|i| self.items.get(i).cloned()) else {
            tip_window::hide();
            return;
        };
        let mut text = meta.preview.clone();
        if let Ok(Some(reps)) = cx.global::<AppGlobals>().store.contents_of(meta.id) {
            if let Some((_, data)) = reps
                .iter()
                .find(|(uti, _)| uti == crate::model::UTI_TEXT)
            {
                text = String::from_utf8_lossy(data).to_string();
            }
        }
        if est_text_width(&text) <= ROW_TEXT_WIDTH {
            tip_window::hide();
            return;
        }
        if let Some(pf) = window_ctl::panel_frame() {
            // 行级精确位置拿不到(gpui 滚动偏移为私有 API),固定以面板
            // 垂直中心为基准——键盘浏览时浮窗稳定不跳动
            let y = pf.size.height / 2.0;
            tip_window::show_beside_panel(
                &text,
                objc2_foundation::NSPoint::new(ROW_CENTER_X, y),
                pf,
            );
        }
    }

    /// 面板级键盘统一入口(焦点在搜索框,按键冒泡到根 div)
    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        // gpui 的平台键:macOS 上即 Command
        let cmd = event.keystroke.modifiers.secondary();
        match key {
            "down" if cmd => self.select_last(cx),
            "up" if cmd => self.select_first(cx),
            "down" => self.move_selection(1, cx),
            "up" => self.move_selection(-1, cx),
            "enter" => self.paste_selected(cx),
            "escape" => window_ctl::hide(),
            "backspace" if cmd => self.delete_selected(cx),
            // Cmd+1..9 直选(0 不参与)
            k if cmd && k.len() == 1 => {
                let b = k.as_bytes()[0];
                if (b'1'..=b'9').contains(&b) {
                    self.paste_index(b as usize - b'1' as usize, cx);
                } else {
                    return; // 其他 Cmd 组合放行(如 Cmd+Q)
                }
            }
            _ => return, // 其余按键放行(搜索框正常输入)
        }
        cx.stop_propagation();
    }
}

impl Render for PanelUi {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let n = self.items.len();

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .key_context("Panel")
            .on_key_down(cx.listener(Self::on_key))
            .rounded_lg()
            .overflow_hidden()
            // 深色底:压住模糊层透度(90% 不透明,留一点玻璃感)
            .bg(rgba(0x1c1c1ee6))
            // 真实搜索框(含 IME;文本变化 → refresh_panel)
            .child(self.search.clone())
            .child(
                uniform_list("history", n, move |range, _window, cx| {
                    let ui = entity.read(cx);
                    range
                        .map(|i| {
                            let selected = ui.selected.unwrap_or(usize::MAX) == i;
                            // 行需要 id 才能用 StatefulInteractiveElement::on_hover
                            let enter = entity.clone();
                            let mut r = row(&ui.items[i], selected)
                                .id(i)
                                .on_mouse_move(move |ev, _window, cx| {
                                    enter.update(cx, |ui, cx| ui.set_hover(i, ev.position, cx));
                                });
                            let leave = entity.clone();
                            r = r.on_hover(move |hovered, _window, cx| {
                                if !*hovered {
                                    leave.update(cx, |ui, cx| ui.clear_hover(i, cx));
                                }
                            });
                            // 点击 = 选中该条并写回、关闭面板
                            let click = entity.clone();
                            r = r.on_click(move |_ev, _window, cx| {
                                click.update(cx, |ui, cx| ui.paste_index(i, cx));
                            });
                            r
                        })
                        .collect::<Vec<_>>()
                })
                .flex_1()
                .mt_2(),
            )
    }
}

/// 单行文本可用宽度(面板 400 − 两侧 px_4 内边距,略保守)
const ROW_TEXT_WIDTH: f32 = 360.0;
/// 浮窗水平基准(面板内任意 x;show_beside_panel 只用 y 做垂直对齐)
const ROW_CENTER_X: f64 = 200.0;

/// 粗略估算单行渲染宽度(CJK 约 13px/字,ASCII 约 7px/字)
fn est_text_width(s: &str) -> f32 {
    s.chars()
        .map(|c| if c as u32 >= 0x2E80 { 13.0 } else { 7.0 })
        .sum()
}

/// 单行:主行 preview(13pt)+ 副行「类型 · 时间 · 次数」(11pt)
/// (返回具体 Div——edition 2024 下 impl Trait 会捕获引用生命周期,
///  uniform_list 闭包要求无生命周期输出)
fn row(meta: &ItemMeta, selected: bool) -> gpui::Div {
    div()
        // 撑满列表宽:选中高亮必须整行覆盖(不能随内容收缩)
        .w_full()
        .flex()
        .flex_col()
        .px_4()
        .py_2()
        .when(selected, |d| d.bg(rgba(0x0a84ff33)))
        .child(
            div()
                .w_full()
                .text_size(px(13.0))
                .text_color(rgb(0xffffff))
                // 单行截断:长文本不换行、末尾省略号,不撑破面板
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(meta.preview.clone())),
        )
        .child(
            div()
                .w_full()
                .text_size(px(11.0))
                .text_color(rgb(0x98989d))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(sub_text(meta)),
        )
}

/// 副行文本:类型 · 相对时间 · 使用次数
fn sub_text(meta: &ItemMeta) -> SharedString {
    let mut s = format!("{} · {}", meta.kind.label(), rel_time(meta.created_at));
    if meta.use_count > 1 {
        s.push_str(&format!(" · {} 次", meta.use_count));
    }
    SharedString::from(s)
}
