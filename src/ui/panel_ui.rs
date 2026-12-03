//! GPUI 面板视图:搜索框 + uniform_list 虚拟化列表
//!
//! 视图状态(items/selected)由 `ui::refresh_panel` 写入,render 只读。
//! 长文本条目 hover / 键盘选中时,详情浮窗显示在主面板外侧(见 tip_window)。

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, rgb, rgba, uniform_list, Context, Entity, ImageSource,
    InteractiveElement, IntoElement, KeyDownEvent, ObjectFit, Render, RenderImage, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window,
};

use crate::model::{rel_time, ItemKind, ItemMeta};
use super::search_field::{SearchField};
use super::{tip_window, window_ctl, AppGlobals};

pub struct PanelUi {
    /// 过滤后的条目快照(新 → 旧;refresh_panel 写入)
    pub items: Vec<ItemMeta>,
    pub selected: Option<usize>,
    /// 列表滚动句柄(键盘导航 scroll_to_item 跟随,G3)
    pub scroll: UniformListScrollHandle,
    pub search: Entity<SearchField>,
    /// 鼠标悬停的行索引(长文本时浮窗已显示);None = 无
    hover: Option<usize>,
    /// 图片条目缩略图(同步解码好的 BGRA RenderImage,按条目标 id 缓存)
    thumbs: std::collections::HashMap<u64, Arc<RenderImage>>,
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
            thumbs: std::collections::HashMap::new(),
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
                // 隐藏面板后延迟模拟 Cmd+V:内容直接输入到原前台 app 的
                // 插入点(需辅助功能权限;未授权时静默退化为仅剪贴板)
                cx.spawn(async move |_this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    crate::paste::send_cmd_v();
                })
                .detach();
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
        if self.hover == Some(i) {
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
        self.hover = Some(i);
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
        if self.hover != Some(i) {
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

    /// 为列表中的图片条目补齐缩略图缓存(refresh_panel 调用):
    /// 只保留仍在列表中的 id;缺失的从 store 读 PNG/TIFF rep,同步解码、
    /// 等比缩到 72px 内(RGBA→BGRA,即 gpui RenderImage 格式),避免大图
    /// 常驻内存;同步解码每张几 ms,刷新时一次性代价可接受
    pub fn sync_thumbs(&mut self, cx: &mut Context<Self>) {
        let keep: HashSet<u64> = self
            .items
            .iter()
            .filter(|m| m.kind == ItemKind::Image)
            .map(|m| m.id)
            .collect();
        self.thumbs.retain(|id, _| keep.contains(id));
        let missing: Vec<u64> = keep
            .iter()
            .copied()
            .filter(|id| !self.thumbs.contains_key(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        let g = cx.global::<AppGlobals>();
        for id in missing {
            let Ok(Some(reps)) = g.store.contents_of(id) else {
                continue;
            };
            let found = reps
                .iter()
                .find(|(u, _)| u == crate::model::UTI_PNG || u == crate::model::UTI_TIFF);
            let Some((uti, data)) = found else { continue };
            let format = if uti == crate::model::UTI_PNG {
                image::ImageFormat::Png
            } else {
                image::ImageFormat::Tiff
            };
            let Ok(decoded) = image::load_from_memory_with_format(data, format) else {
                eprintln!("[ClipStack] 缩略图解码失败: id={id}");
                continue;
            };
            let mut rgba = decoded.thumbnail(72, 72).into_rgba8();
            // RGBA → BGRA(RenderImage 期望的顺序)
            for p in rgba.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            let frame = image::Frame::new(rgba);
            self.thumbs
                .insert(id, Arc::new(RenderImage::new(vec![frame])));
        }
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
                            let mut r = row(&ui.items[i], selected, ui.thumbs.get(&ui.items[i].id))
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
fn row(meta: &ItemMeta, selected: bool, thumb: Option<&Arc<RenderImage>>) -> gpui::Div {
    // 图片条目有缩略图时:36×36 缩略图 + 右侧两行文本(行高与文本行一致)
    if meta.kind == ItemKind::Image {
        if let Some(thumb) = thumb {
            return div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .px_4()
                .py(px(4.0))
                .when(selected, |d| d.bg(rgba(0x0a84ff33)))
                .child(
                    // 固定尺寸容器裁剪;img 填满容器
                    div()
                        .w(px(36.0))
                        .h(px(36.0))
                        .rounded_md()
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(
                            img(ImageSource::Render(thumb.clone()))
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                )
                .child(text_column(meta).ml_3());
        }
    }
    div()
        // 撑满列表宽:选中高亮必须整行覆盖(不能随内容收缩)
        .w_full()
        .flex()
        .flex_col()
        .px_4()
        .py_2()
        .when(selected, |d| d.bg(rgba(0x0a84ff33)))
        .child(text_column(meta))
}

/// 两行文本列:主行 preview(13pt)+ 副行「类型 · 时间 · 次数」(11pt)
fn text_column(meta: &ItemMeta) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .overflow_hidden()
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
