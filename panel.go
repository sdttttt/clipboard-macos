package main

import (
	"log"
	"strings"
	"time"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/transfer"
	"github.com/egoist/mygo/ui"

	"dev.kms.clipstack/helper"
	"dev.kms.clipstack/store"
)

// Panel 剪贴板历史面板:毛玻璃 PopUp,Option+V 呼出,失焦隐藏。
// 状态全在 signal 里;store 是权威数据,视图是其快照。
type Panel struct {
	win   *mygo.Window
	st    *store.Store
	query *ui.Signal[string]
	all   *ui.Signal[[]store.Entry] // 排序后的全量条目
	sel   *ui.Signal[string]        // 选中条目的 hash(List 的 key)
}

func NewPanel(st *store.Store) *Panel {
	return &Panel{
		st:    st,
		query: ui.NewSignal(""),
		all:   ui.NewSignalFunc[[]store.Entry](nil, sameEntries),
		sel:   ui.NewSignal(""),
	}
}

// SetupWindow 创建隐藏的面板窗口。须在 WhenReady 后调用。
func (p *Panel) SetupWindow() {
	p.win = mygo.NewWindow(mygo.WindowOptions{
		Title:        "ClipStack",
		Width:        560,
		Height:       480,
		Hidden:       true,
		Panel:        true, // 悬浮所有 app/全屏之上,不进任务栏/Dock;显示时抢键盘不激活 app
		Frameless:    true, // 无标题栏
		AlwaysOnTop:  true,
		Vibrancy:     mygo.VibrancyHUD, // 毛玻璃(旧版 NSVisualEffectView 语义)
		CornerRadius: 12,
		Content:      ui.View(p.view),
	})
	// 失焦自动隐藏(旧版 hide_on_blur)
	p.win.OnBlur(p.win.Hide)

	// 拉起 Swift helper(AX 光标定位 + 模拟 Cmd+V;找不到时功能退化,不阻塞)
	go helper.EnsureRunning()
}

// 面板尺寸(与 SetupWindow 的 Width/Height 保持一致)
const panelW, panelH = 560, 480

// anchorNear 把面板锚定到屏幕坐标 (x, y) 附近,clamp 到该屏幕工作区。
func (p *Panel) anchorNear(x, y float64) {
	disp := mygo.Screen.DisplayNearestPoint(mygo.Point{X: int(x), Y: int(y)})
	wa := disp.WorkArea
	px := int(x) - 80 // 光标右侧一点
	py := int(y) + 10 // 光标所在行下沿
	clamp := func(v, lo, hi int) int {
		if hi < lo {
			return lo
		}
		if v < lo {
			return lo
		}
		if v > hi {
			return hi
		}
		return v
	}
	p.win.SetPosition(clamp(px, wa.X+8, wa.X+wa.Width-panelW-8), clamp(py, wa.Y+8, wa.Y+wa.Height-panelH-8))
}

// Toggle 显示/隐藏面板(热键与托盘共用)。
func (p *Panel) Toggle() {
	if p.win == nil {
		return
	}
	if p.win.IsVisible() {
		log.Printf("面板: 隐藏")
		p.win.Hide()
		return
	}
	p.Refresh()
	// 锚定:优先 AX 光标插入点(helper),回退鼠标位置,再回退默认居中
	if x, y, ok := helper.Caret(); ok {
		p.anchorNear(x, y)
	} else if cur := mygo.Screen.CursorScreenPoint(); cur.X != 0 || cur.Y != 0 {
		p.anchorNear(float64(cur.X), float64(cur.Y))
	}
	p.win.Show()
	p.win.Focus() // Panel 窗口:取键盘但不激活 app,原前台 app 不失焦
	log.Printf("面板: 显示(共 %d 条)", len(p.all.Peek()))
}

// Refresh 从 store 重建视图快照(旧版 refresh_panel)。
func (p *Panel) Refresh() {
	items, err := p.st.All()
	if err != nil {
		log.Printf("读取历史失败: %v", err)
		return
	}
	p.all.Set(items)
}

// filtered 搜索过滤:子串匹配 preview(大小写不敏感)。
// 在视图上下文里被读,自动订阅 query 与 all。
func (p *Panel) filtered() []store.Entry {
	q := strings.ToLower(strings.TrimSpace(p.query.Get()))
	items := p.all.Get()
	if q == "" {
		return items
	}
	out := make([]store.Entry, 0, len(items))
	for _, e := range items {
		if strings.Contains(strings.ToLower(e.Preview), q) {
			out = append(out, e)
		}
	}
	return out
}

// view 面板视图。只跑一次;结构与快捷键常驻,变化全部走 signal。
func (p *Panel) view() {
	// 键盘(旧版 PanelUi on_key_down 的等价物)。
	// ui.Shortcut:窗口内任意处生效,焦点元素优先吃键;
	// SearchField 非空时自己吃 Esc(清空),空时放行 → 隐藏面板。
	ui.Shortcut(0, ui.KeyEscape, p.win.Hide)
	ui.Shortcut(ui.Cmd, ui.KeyBackspace, p.deleteSelected)
	ui.Shortcut(0, ui.KeyUp, func() { p.move(-1) })
	ui.Shortcut(0, ui.KeyDown, func() { p.move(1) })
	// Enter:无论焦点在搜索框还是列表行,一律激活选中条目(旧版面板根统一处理)
	ui.Shortcut(0, ui.KeyEnter, p.useSelected)
	for i := 1; i <= 9; i++ {
		i := i
		ui.Shortcut(ui.Cmd, digitKeys[i-1], func() { p.pickN(i) })
	}

	// 选中跟随过滤结果:选中项被滤掉时回落到第一条
	ui.WatchFunc(
		func() []store.Entry { return p.filtered() },
		func(items, _ []store.Entry) {
			h := p.sel.Peek()
			for i := range items {
				if items[i].Hash == h {
					return
				}
			}
			if len(items) > 0 {
				p.sel.Set(items[0].Hash)
			} else {
				p.sel.Set("")
			}
		},
		func(a, b []store.Entry) bool {
			if len(a) != len(b) {
				return false
			}
			for i := range a {
				if a[i].Hash != b[i].Hash {
					return false
				}
			}
			return true
		},
	)

	ui.Column().Style(s.Of(
		s.Width(s.Fill), s.Height(s.Fill),
		s.Padding(10), s.Gap(8),
	)).Children(func() {
		ui.SearchField(p.query).
			Placeholder("搜索剪贴板历史").
			AutoFocus().
			Style(s.FontSize(14))
		ui.List(func() []store.Entry { return p.filtered() },
			func(e store.Entry) string { return e.Hash },
			p.row,
		).Select(p.sel).
			OnActivate(p.use).
			Style(s.Of(s.Width(s.Fill), s.Height(s.Fill)))
	})
}

var digitKeys = [9]ui.Key{ui.Key1, ui.Key2, ui.Key3, ui.Key4, ui.Key5, ui.Key6, ui.Key7, ui.Key8, ui.Key9}

// row 列表行:kind 徽标 + 预览(单行截断)+ 相对时间。
// 选中背景以函数值交给 Background,行选中态变化时元素自动跟随。
func (p *Panel) row(e store.Entry, r ui.ListRow) {
	ui.Row().Style(s.Of(
		s.Width(s.Fill),
		s.PaddingX(10), s.PaddingY(7),
		s.Gap(8),
		s.Align(s.Center),
		s.Radius(6),
		s.Background(func() s.Color {
			if r.Selected() {
				return s.Palette.Accent
			}
			return s.Transparent
		}),
	)).Children(func() {
		ui.Text(e.Kind.Label()).
			Style(s.Of(
				s.FontSize(10), s.TextColor(s.Palette.TextMuted),
				s.Background(s.Palette.SurfaceHover), s.Radius(4),
				s.PaddingX(5), s.PaddingY(2),
				s.NoShrink(true),
			))
		ui.Text(e.Preview).
			Style(s.Of(
				s.FontSize(13),
				s.Width(s.Fill),
				s.SingleLine(true), s.Ellipsis("…"),
			))
		ui.Text(store.RelTime(e.LastUsedAt)).
			Style(s.Of(
				s.FontSize(11), s.TextColor(s.Palette.TextMuted),
				s.NoShrink(true),
			))
	})
}

// move 键盘上下移动选中行。
func (p *Panel) move(d int) {
	items := p.filtered()
	if len(items) == 0 {
		return
	}
	h := p.sel.Peek()
	cur := 0
	for i := range items {
		if items[i].Hash == h {
			cur = i
			break
		}
	}
	next := cur + d
	if next < 0 {
		next = 0
	}
	if next >= len(items) {
		next = len(items) - 1
	}
	p.sel.Set(items[next].Hash)
}

// pickN Cmd+N 直选第 N 条并使用(1-based)。
func (p *Panel) pickN(n int) {
	items := p.filtered()
	if n-1 < len(items) {
		p.use(items[n-1])
	}
}

// useSelected 激活当前选中条目(Enter 路径)。
func (p *Panel) useSelected() {
	h := p.sel.Peek()
	if h == "" {
		return
	}
	for _, e := range p.filtered() {
		if e.Hash == h {
			p.use(e)
			return
		}
	}
}

// deleteSelected Cmd+Backspace 删除选中条目。
func (p *Panel) deleteSelected() {
	h := p.sel.Peek()
	if h == "" {
		return
	}
	items, err := p.st.Delete(h)
	if err != nil {
		log.Printf("删除失败: %v", err)
		return
	}
	p.all.Set(items)
}

// use 使用条目:写回剪贴板 + bump + 隐藏面板 + 模拟 Cmd+V(选中即粘贴)。
func (p *Panel) use(e store.Entry) {
	writeBack(e)
	e.LastUsedAt = timeNowMs()
	if items, err := p.st.InsertOrBump(&e); err != nil {
		log.Printf("bump 失败: %v", err)
	} else {
		p.all.Set(items)
	}
	p.win.Hide()
	// 面板隐藏、原前台 app 收回键盘后再发 Cmd+V(旧版 paste 时序)
	go func() {
		time.Sleep(80 * time.Millisecond)
		if err := helper.Paste(); err != nil {
			log.Printf("自动粘贴跳过: %v(内容已写回剪贴板,可手动 Cmd+V)", err)
		}
	}()
}

// writeBack 按条目的表示写回剪贴板:一次写入全部格式(保持多表示)。
func writeBack(e store.Entry) {
	var reps []transfer.Representation
	add := func(f transfer.Format, data []byte) {
		if len(data) > 0 {
			reps = append(reps, transfer.Bytes(f, data))
		}
	}
	for _, r := range e.Reps {
		switch r.Format {
		case "public.utf8-plain-text":
			add(transfer.Text, r.Data)
		case "public.html", "text/html":
			add(transfer.HTML, r.Data)
		case "public.png", "image/png":
			add(transfer.PNG, r.Data)
		case "text/uri-list", "public.file-url":
			add(transfer.URIList, r.Data)
		}
	}
	if len(reps) == 0 {
		// 兜底:至少写 preview 文本
		if e.Preview != "" {
			mygo.Clipboard.WriteText(e.Preview)
		}
		return
	}
	if err := mygo.Clipboard.Write(transfer.New(transfer.NewItem(reps...))); err != nil {
		log.Printf("写回剪贴板失败: %v", err)
	}
}

// sameEntries slice 相等性(仅比 hash,足以判断"列表变了")。
func sameEntries(a, b []store.Entry) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i].Hash != b[i].Hash {
			return false
		}
	}
	return true
}
