package main

import (
	"log"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/transfer"
	"github.com/egoist/mygo/ui"

	"github.com/sdttttt/clipboard-macos/helper"
	"github.com/sdttttt/clipboard-macos/store"
)

// 面板尺寸常量;窗口创建统一引用这里,避免两处不同步
const (
	panelW, panelH = 480, 480
	tipW, tipH     = 340, 400  // 详情预览窗
	thumbSide      = 40        // 行内缩略图显示边长(DIP)
	thumbDecode    = 96        // 行内缩略图解码上限(2x 显示尺寸,Retina)
	tipImageMax    = 800       // 预览窗大图解码上限
	tipTextMax     = 20 * 1024 // 预览窗文本渲染上限(字节)
	longTextTip    = 80        // 文本超过此长度弹出预览窗(rune)
)

// Panel 剪贴板历史面板:毛玻璃 PopUp,Option+V 呼出,失焦隐藏。
// 状态全在 signal 里;store 是权威数据,视图是其快照。
type Panel struct {
	win       *mygo.Window
	tip       *mygo.Window // 详情预览窗(面板左侧,不抢键盘)
	st        *store.Store
	list      *ui.ListElement[store.Entry, string] // 历史列表(显示面板时用它滚回顶部)
	query     *ui.Signal[string]
	all       *ui.Signal[[]store.Entry] // 排序后的全量条目
	sel       *ui.Signal[string]        // 选中条目的 hash(List 的 key)
	tipOn     *ui.Signal[string]        // 预览窗正在展示的 hash("" = 隐藏)
	thumbs    map[string]*ui.Bitmap     // 行内缩略图缓存(主线程访问)
	tipThumbs map[string]*ui.Bitmap     // 预览窗大图缓存(更高分辨率)
}

func NewPanel(st *store.Store) *Panel {
	return &Panel{
		st:        st,
		query:     ui.NewSignal(""),
		all:       ui.NewSignalFunc[[]store.Entry](nil, sameEntries),
		sel:       ui.NewSignal(""),
		tipOn:     ui.NewSignal(""),
		thumbs:    map[string]*ui.Bitmap{},
		tipThumbs: map[string]*ui.Bitmap{},
	}
}

// SetupWindow 创建隐藏的面板窗口。须在 WhenReady 后调用。
func (p *Panel) SetupWindow() {
	p.win = mygo.NewWindow(mygo.WindowOptions{
		Title:        "ClipStack",
		Width:        panelW,
		Height:       panelH,
		Hidden:       true,
		Panel:        true, // 悬浮所有 app/全屏之上,不进任务栏/Dock;显示时抢键盘不激活 app
		Frameless:    true, // 无标题栏
		Transparent:  true, // 窗口背景层透明;否则非透明层的底色仍挡住材质
		AlwaysOnTop:  true,
		Vibrancy:     mygo.VibrancyGlass, // 整窗液态玻璃(macOS 26+,旧系统自动回落 popover/HUD)
		CornerRadius: 12,
		Content:      ui.View(p.view),
	})
	// 失焦自动隐藏,预览窗同步隐藏
	p.win.OnBlur(p.hideAll)

	// 详情预览窗:面板左侧,悬浮不抢键盘(DisableFocus)
	p.tip = mygo.NewWindow(mygo.WindowOptions{
		Title:        "ClipStack 预览",
		Width:        tipW,
		Height:       tipH,
		Hidden:       true,
		Panel:        true,
		DisableFocus: true, // 永不取键盘,纯展示
		Frameless:    true,
		Transparent:  true, // 与面板窗一致:窗口背景层透明,材质不被挡
		AlwaysOnTop:  true,
		Vibrancy:     mygo.VibrancyGlass, // 整窗液态玻璃(macOS 26+,旧系统自动回落 popover/HUD)
		CornerRadius: 10,
		Content:      ui.View(p.tipView),
	})

	// 拉起 Swift helper(AX 光标定位;找不到时功能退化,不阻塞)
	go helper.EnsureRunning()
}

// hideTip 隐藏详情预览窗。
func (p *Panel) hideTip() {
	if p.tip != nil {
		p.tip.Hide()
		p.tipOn.Set("")
	}
}

// hideAll 隐藏面板与详情预览窗(所有关闭路径统一走这里)。
func (p *Panel) hideAll() {
	p.win.Hide()
	p.hideTip()
}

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
		p.hideAll()
		return
	}
	p.Refresh()
	// 锚定:优先 AX 光标插入点(helper),回退鼠标位置,再回退默认居中
	if x, y, ok := helper.Caret(); ok {
		p.anchorNear(x, y)
	} else if cur := mygo.Screen.CursorScreenPoint(); cur.X != 0 || cur.Y != 0 {
		p.anchorNear(float64(cur.X), float64(cur.Y))
	}
	// 每次显示都把历史列表滚回顶部(虚拟化列表,走框架滚动 API;
	// 首次显示列表尚未构建,其本来就在顶部,跳过即可)
	if p.list != nil {
		p.list.ScrollTo(0, s.Start)
	}
	// 选择光标归位到数据源第一条(有过滤词时为过滤后第一条),
	// 避免打开时高亮停留在上次会话的旧条目;列表为空则保持 sel 为空
	if items := p.filtered(); len(items) > 0 {
		p.sel.Set(items[0].Hash)
	} else {
		p.sel.Set("")
	}
	p.win.Show()
	p.win.Focus() // Panel 窗口:取键盘但不激活 app,原前台 app 不失焦
	log.Printf("面板: 显示(共 %d 条)", len(p.all.Peek()))
}

// Refresh 从 store 重建视图快照。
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
	// 键盘。
	// ui.Shortcut:窗口内任意处生效,焦点元素优先吃键;
	// SearchField 非空时自己吃 Esc(清空),空时放行 → 隐藏面板。
	ui.Shortcut(0, ui.KeyEscape, p.hideAll)
	ui.Shortcut(ui.Cmd, ui.KeyBackspace, p.deleteSelected)
	ui.Shortcut(0, ui.KeyUp, func() { p.move(-1) })
	ui.Shortcut(0, ui.KeyDown, func() { p.move(1) })
	// Enter:无论焦点在搜索框还是列表行,一律激活选中条目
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
			found := false
			for i := range items {
				if items[i].Hash == h {
					found = true
					break
				}
			}
			if !found {
				if len(items) > 0 {
					p.sel.Set(items[0].Hash)
				} else {
					p.sel.Set("")
				}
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

	// 选中变化 → 同步详情预览窗(图片/长文本时在面板旁展示完整内容)
	ui.Watch(
		func() string { return p.sel.Get() },
		func(h, _ string) { p.updateTip(h) },
	)

	// 玻璃材质可见化:根元素默认画不透明主题背景,会把窗口材质整个盖住。
	// 按 ui/vibrancy.go 官方姿势:材质可用时根背景透明,否则回落空 Attr(画主题背景)。
	// view() 只跑一次,Dynamic 闭包常驻,材质变化经 Vibrancy 信号驱动。
	c := ui.Current()
	vibrant := c.Vibrancy()
	c.Root().Style(s.Dynamic(func() s.Attr {
		if vibrant.Get() {
			return s.Background(s.Transparent)
		}
		return s.Attr{}
	}))

	ui.Column().Style(s.Of(
		s.Width(s.Fill), s.Height(s.Fill),
		s.Padding(10), s.Gap(8),
	)).Children(func() {
		ui.SearchField(p.query).
			Placeholder("搜索剪贴板历史").
			AutoFocus().
			Style(s.FontSize(14))
		p.list = ui.List(func() []store.Entry { return p.filtered() },
			func(e store.Entry) string { return e.Hash },
			p.row,
		).Select(p.sel).
			OnActivate(p.use).
			Style(s.Of(s.Width(s.Fill), s.Height(s.Fill)))
	})
}

var digitKeys = [9]ui.Key{ui.Key1, ui.Key2, ui.Key3, ui.Key4, ui.Key5, ui.Key6, ui.Key7, ui.Key8, ui.Key9}

// row 列表行:[缩略图(图片)] kind 徽标 + 预览(单行截断)+ 相对时间。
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
		// 图片条目:行内缩略图(解码结果缓存,虚拟化下仅视口内解码)
		if e.Kind == store.KindImage {
			if b := p.thumbnail(e); b != nil {
				ui.Image(b).
					Style(s.Of(
						s.Width(thumbSide), s.Height(thumbSide),
						s.Radius(6), s.NoShrink(true),
					))
			}
		}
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

// pngOf 取条目的 PNG 表示。
func pngOf(e store.Entry) []byte {
	for _, r := range e.Reps {
		if r.Format == "public.png" || r.Format == "image/png" {
			return r.Data
		}
	}
	return nil
}

// bitmapFor 解码并缓存(maxSide 区分行内缩略图与预览大图;失败记 nil 不重试)。
func (p *Panel) bitmapFor(e store.Entry, maxSide int) *ui.Bitmap {
	cache := p.thumbs
	if maxSide > thumbDecode {
		cache = p.tipThumbs
	}
	if b, ok := cache[e.Hash]; ok {
		return b
	}
	png := pngOf(e)
	if png == nil {
		cache[e.Hash] = nil
		return nil
	}
	b, err := ui.DecodeBitmapScaled(png, maxSide)
	if err != nil {
		log.Printf("图片解码失败: %v", err)
		cache[e.Hash] = nil
		return nil
	}
	cache[e.Hash] = b
	return b
}

// thumbnail 行内缩略图。
func (p *Panel) thumbnail(e store.Entry) *ui.Bitmap { return p.bitmapFor(e, thumbDecode) }

// updateTip 选中条目为图片或长文本时,在面板旁展示详情预览窗。
func (p *Panel) updateTip(hash string) {
	if p.tip == nil {
		return
	}
	if hash == "" {
		p.hideTip()
		return
	}
	var e store.Entry
	ok := false
	for _, it := range p.all.Peek() {
		if it.Hash == hash {
			e, ok = it, true
			break
		}
	}
	if !ok {
		p.hideTip()
		return
	}
	show := e.Kind == store.KindImage
	if !show {
		txt, _ := e.RepText("public.utf8-plain-text")
		show = len([]rune(txt)) > longTextTip
	}
	if !show {
		p.hideTip()
		return
	}
	if p.tipOn.Peek() != hash || !p.tip.IsVisible() {
		p.tipOn.Set(hash)
		p.placeTip()
		p.tip.Show()
	}
}

// placeTip 预览窗贴面板左侧(左缘放不下换右侧),纵向对齐面板上缘。
func (p *Panel) placeTip() {
	px, py := p.win.Position()
	x := px - tipW - 12
	if x < 8 {
		x = px + panelW + 12
	}
	y := py + 16
	disp := mygo.Screen.DisplayNearestPoint(mygo.Point{X: x, Y: y})
	wa := disp.WorkArea
	if y+tipH > wa.Y+wa.Height-8 {
		y = wa.Y + wa.Height - tipH - 8
	}
	if y < wa.Y+8 {
		y = wa.Y + 8
	}
	p.tip.SetPosition(x, y)
}

// tipEntry 预览窗当前展示的条目。
func (p *Panel) tipEntry() (store.Entry, bool) {
	h := p.tipOn.Get()
	for _, e := range p.all.Peek() {
		if e.Hash == h {
			return e, true
		}
	}
	return store.Entry{}, false
}

// fullText 预览窗的完整文本(超上限截断渲染,防止超大条目拖垮 UI)。
func fullText(e store.Entry) string {
	txt, _ := e.RepText("public.utf8-plain-text")
	if txt == "" {
		if h, _ := e.RepText("public.html"); h != "" {
			txt = h
		}
	}
	if len(txt) > tipTextMax {
		return txt[:tipTextMax] + "\n…(内容过长,已截断)"
	}
	return txt
}

// tipView 详情预览窗视图:图片大图 / 文本全文(可滚动)。
// 内容包在 Dynamic 里:tipOn/all 变化时整块重建(组件体读 signal 只读一次)。
func (p *Panel) tipView() {
	// 玻璃材质可见化:与面板窗同姿势(ui/vibrancy.go 官方文档),
	// 材质可用时根背景透明,否则回落空 Attr 画主题背景。
	c := ui.Current()
	vibrant := c.Vibrancy()
	c.Root().Style(s.Dynamic(func() s.Attr {
		if vibrant.Get() {
			return s.Background(s.Transparent)
		}
		return s.Attr{}
	}))

	ui.ScrollView().Style(s.Of(
		s.Width(s.Fill), s.Height(s.Fill),
		s.Padding(14),
	)).Children(func() {
		ui.Dynamic(func() {
			e, ok := p.tipEntry()
			if !ok {
				return
			}
			if e.Kind == store.KindImage {
				if b := p.bitmapFor(e, tipImageMax); b != nil {
					// 填满预览窗内容区,Contain 等比适配(只给 Width 时高度仍取位图固有值)
					ui.Image(b).Style(s.Of(s.Width(s.Fill), s.Height(tipH-28)))
				} else {
					ui.Text("图片(无法解码预览)").Style(s.TextColor(s.Palette.TextMuted))
				}
				return
			}
			ui.Text(fullText(e)).Style(s.Of(
				s.FontSize(13), s.Width(s.Fill),
				s.TextColor(s.Palette.Text),
			))
		})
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

// use 使用条目:写回剪贴板 + bump + 隐藏面板。粘贴由用户手动 Cmd+V 完成。
func (p *Panel) use(e store.Entry) {
	writeBack(e)
	e.LastUsedAt = timeNowMs()
	if items, err := p.st.InsertOrBump(&e); err != nil {
		log.Printf("bump 失败: %v", err)
	} else {
		p.all.Set(items)
	}
	p.hideAll()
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
