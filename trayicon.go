package main

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"log"
	"math"

	"github.com/egoist/mygo"

	"github.com/sdttttt/clipboard-macos/store"
)

// app 应用装配:存储、面板、托盘。
type app struct {
	st    *store.Store
	panel *Panel
	tray  *mygo.Tray
	dump  bool // CLIPSTACK_DUMP=1 时捕获日志
}

// setupTray 菜单栏图标:左键呼出面板,右键菜单(显示面板 / 退出)。
func (a *app) setupTray() {
	var err error
	a.tray, err = mygo.NewTray(mygo.TrayOptions{
		ID:             "clipstack",
		Icon:           trayIconPNG(),
		IconIsTemplate: true, // 黑+透明,菜单栏自动适配明暗
		ToolTip:        "ClipStack — 剪贴板历史(Option+V)",
	})
	if err != nil {
		log.Printf("创建托盘图标失败: %v", err)
		return
	}
	a.tray.OnClick(func() { a.panel.Toggle() })
	a.tray.SetMenu(mygo.NewMenu([]*mygo.MenuItem{
		{Label: "显示面板", Accelerator: "Alt+V", Click: func(_ *mygo.MenuItem, _ *mygo.Window) { a.panel.Toggle() }},
		{Label: "退出 ClipStack", Click: func(_ *mygo.MenuItem, _ *mygo.Window) { mygo.App.Exit(0) }},
	}))
	a.tray.OnRightClick(a.tray.PopUpMenu)
}

// trayIconPNG 程序生成 32x32(16pt@2x) 纸质笔记本线稿模板图标:
// 细线线稿风 — 圆角本子外框(四直边 + 四角 90° 圆弧连成闭合折线)
// + 左侧四个装订圈(实心小圆点,骑在本子左边缘上) + 三行字线(第三行略短),
// 除装订圈外均为细线描边、无填充(外框线宽 1.15,字线 1.0)。
// 8x 超采样抗锯齿;描边 = 沿路径按 0.25 图标单位步长盖章半径 w/2 的实心圆,
// 覆盖度取 max;降采样为各输出像素 8x8 子样本平均覆盖度 → alpha 通道。
// 近黑 RGB + alpha 成形,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const (
		S     = 32   // 输出边长(图标像素)
		SS    = 8    // 每轴子采样数(超采样)
		step  = 0.25 // 描边盖章步长(图标单位)
		w     = 1.15 // 本子外框线宽(图标单位)
		wLine = 1.0  // 字线线宽(图标单位)
	)
	N := S * SS

	// cover 子样本覆盖度(0/1);坐标均为子采样空间(图标坐标 × SS)。
	cover := make([]float64, N*N)

	// stamp 在子采样空间 (px,py) 盖一个半径 r 的实心圆(覆盖度置 1)。
	// 边界预计算必须全在子采样空间:中心 px/py 已乘 SS,半径 r 也已乘 SS;
	// 混用单位(如 px - 图标半径)会导致包围盒偏移、一个像素都涂不上。
	stamp := func(px, py, r float64) {
		x0, x1 := int(math.Floor(px-r)), int(math.Ceil(px+r))
		y0, y1 := int(math.Floor(py-r)), int(math.Ceil(py+r))
		if x0 < 0 {
			x0 = 0
		}
		if y0 < 0 {
			y0 = 0
		}
		if x1 > N-1 {
			x1 = N - 1
		}
		if y1 > N-1 {
			y1 = N - 1
		}
		rr := r * r
		for iy := y0; iy <= y1; iy++ {
			dy := float64(iy) + 0.5 - py
			row := iy * N
			for ix := x0; ix <= x1; ix++ {
				dx := float64(ix) + 0.5 - px
				if dx*dx+dy*dy <= rr {
					cover[row+ix] = 1
				}
			}
		}
	}

	// strokePolyline 开放折线描边(图标坐标展平 [x0,y0,x1,y1,...]):
	// 每段按 step 插值采样点(含两端点),逐点盖章半径 w/2 的圆。
	strokePolyline := func(pts []float64, w float64) {
		r := w / 2 * SS
		for i := 0; i+3 < len(pts); i += 2 {
			x0, y0, x1, y1 := pts[i], pts[i+1], pts[i+2], pts[i+3]
			n := int(math.Ceil(math.Hypot(x1-x0, y1-y0) / step))
			if n < 1 {
				n = 1
			}
			for k := 0; k <= n; k++ {
				t := float64(k) / float64(n)
				stamp((x0+(x1-x0)*t)*SS, (y0+(y1-y0)*t)*SS, r)
			}
		}
	}

	// 1. 本子本体:圆角矩形外框描边(四直边 + 四角 90° 圆弧的连续折线)
	strokePolyline(roundedRectPts(8.5, 4.5, 23.5, 27.5, 2.5), w)
	// 2. 装订圈 ×4:实心小圆点,骑在本子左边缘 x=8.5 上
	//    (stamp 中心与半径均已乘 SS,全部在子采样空间)
	for _, cy := range [4]float64{8.5, 13.0, 17.5, 22.0} {
		stamp(7.6*SS, cy*SS, 1.15*SS)
	}
	// 3. 字线 ×3:水平开放折线,第三行略短
	//    (y 均取 x.5:y·SS ≡ 4 (mod 8) 时盖章恰对齐子采样块,单像素锐利;
	//    整数 y 会把覆盖摊到相邻两块各 ~40% alpha,线发虚)
	strokePolyline([]float64{11.5, 11.5, 20.5, 11.5}, wLine)
	strokePolyline([]float64{11.5, 14.5, 20.5, 14.5}, wLine)
	strokePolyline([]float64{11.5, 17.5, 19.0, 17.5}, wLine)

	// 降采样:每输出像素 = 对应 8x8 子样本块平均覆盖度 → alpha;RGB 取模板近黑色。
	img := image.NewRGBA(image.Rect(0, 0, S, S))
	for y := 0; y < S; y++ {
		for x := 0; x < S; x++ {
			sum := 0.0
			for sy := 0; sy < SS; sy++ {
				row := (y*SS + sy) * N
				for sx := 0; sx < SS; sx++ {
					sum += cover[row+x*SS+sx]
				}
			}
			a := uint8(math.Round(sum / (SS * SS) * 255))
			img.SetRGBA(x, y, color.RGBA{R: 15, G: 18, B: 25, A: a})
		}
	}

	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		return nil
	}
	return buf.Bytes()
}

// roundedRectPts 圆角矩形描边路径(图标坐标,y 向下,顺时针闭合折线):
// 四条直边 + 四角 90° 圆弧各 14 点(i=0..arcN,a = a0 + π/2·i/arcN)连成连续折线,
// 点 = 圆心 + (r·cos a, r·sin a) — 即参考式 圆心 + (r·sinθ, ±r·cosθ)
// 的象限变换,y 向下坐标系中 a 增即顺时针;弧首点与直边末点重合,跳过。
func roundedRectPts(x0, y0, x1, y1, r float64) []float64 {
	const arcN = 13 // 每弧采样份数(共 arcN+1 = 14 点,含两端)
	pts := make([]float64, 0, 2+2*4*(arcN+1))
	add := func(x, y float64) { pts = append(pts, x, y) }
	arc := func(cx, cy, a0 float64) {
		for i := 1; i <= arcN; i++ { // 首点与上一段末点重合,从 i=1 开始
			a := a0 + math.Pi/2*float64(i)/float64(arcN)
			add(cx+r*math.Cos(a), cy+r*math.Sin(a))
		}
	}
	add(x0+r, y0)               // 顶边起点
	add(x1-r, y0)               // 顶边终点
	arc(x1-r, y0+r, -math.Pi/2) // 右上角弧 → (x1, y0+r)
	add(x1, y1-r)               // 右边终点
	arc(x1-r, y1-r, 0)          // 右下角弧 → (x1-r, y1)
	add(x0+r, y1)               // 底边终点
	arc(x0+r, y1-r, math.Pi/2)  // 左下角弧 → (x0, y1-r)
	add(x0, y0+r)               // 左边终点
	arc(x0+r, y0+r, math.Pi)    // 左上角弧 → 起点,闭合
	return pts
}
