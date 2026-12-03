//! GPUI 面板视图:搜索框 + uniform_list 虚拟化列表
//!
//! 视图状态(items/selected)由 `ui::refresh_panel` 写入,render 只读;
//! 搜索框 G1 为占位 div,G2 换成 SearchField Entity。

use gpui::{
    div, prelude::*, px, rgb, rgba, uniform_list, Context, Entity, IntoElement, KeyDownEvent,
    Render, ScrollStrategy, SharedString, Styled, UniformListScrollHandle, Window,
};

use crate::model::{rel_time, ItemMeta};
use super::search_field::{SearchField};
use super::{window_ctl, AppGlobals};

pub struct PanelUi {
    /// 过滤后的条目快照(新 → 旧;refresh_panel 写入)
    pub items: Vec<ItemMeta>,
    pub selected: Option<usize>,
    /// 列表滚动句柄(键盘导航 scroll_to_item 跟随,G3)
    pub scroll: UniformListScrollHandle,
    pub search: Entity<SearchField>,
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
        cx.notify();
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        self.selected = Some(0);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn select_last(&mut self, cx: &mut Context<Self>) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = Some(n - 1);
        self.scroll.scroll_to_item(n - 1, ScrollStrategy::Bottom);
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
                            row(&ui.items[i], selected)
                        })
                        .collect::<Vec<_>>()
                })
                .flex_1()
                .mt_2(),
            )
    }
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
