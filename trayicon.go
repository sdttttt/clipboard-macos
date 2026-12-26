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

// trayIconPNG 程序生成 32x32(16pt@2x) Alma LOGO 风少女线稿模板图标:
// 黑白线稿风齐肩 bob 短发少女的细线线稿 — bob 发型内扣轮廓、斜刘海下缘波浪、
// 脸部轮廓与下巴、脸侧发丝、小花发饰(花蕊/花瓣实心小圆点)、肩线与衣领 V,
// 无五官。除花蕊小圆点外全部为细线描边,无填充(统一线宽 1.15)。
// 8x 超采样抗锯齿;描边 = 沿路径按 0.25 图标单位步长盖章半径 w/2 的实心圆,
// 覆盖度取 max;二次贝塞尔按参数式每段 24 点采样转多边形顶点;
// 降采样为各输出像素 8x8 子样本平均覆盖度 → alpha 通道。
// 近黑 RGB + alpha 成形,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const (
		S     = 32   // 输出边长(图标像素)
		SS    = 8    // 每轴子采样数(超采样)
		step  = 0.25 // 描边盖章步长(图标单位)
		w     = 1.15 // 统一线宽(图标单位)
		quadN = 24   // 二次贝塞尔每段采样点数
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

	// quadPts 二次贝塞尔参数式采样为折线顶点(图标坐标系,每段 quadN 点):
	// B(t) = (1-t)²·起点 + 2(1-t)t·控制点 + t²·终点,控制点不在曲线上。
	quadPts := func(x0, y0, cx, cy, x1, y1 float64) []float64 {
		pts := make([]float64, 0, 2*(quadN+1))
		for i := 0; i <= quadN; i++ {
			t := float64(i) / float64(quadN)
			u := 1 - t
			pts = append(pts, u*u*x0+2*u*t*cx+t*t*x1, u*u*y0+2*u*t*cy+t*t*y1)
		}
		return pts
	}

	// 1. bob 发型外轮廓:三段二次贝塞尔连成一条连续开放路径
	// (左下内扣 → 经头顶 → 右下内扣)
	{
		pts := quadPts(5.2, 25.5, 3.2, 16, 7.0, 10.2)
		pts = append(pts, quadPts(7.0, 10.2, 16, 2.8, 25.0, 10.2)[2:]...) // 首点与上段末点重复,跳过
		pts = append(pts, quadPts(25.0, 10.2, 28.8, 16, 26.8, 25.5)[2:]...)
		strokePolyline(pts, w)
	}
	// 2. 刘海下缘波浪:折线
	strokePolyline([]float64{
		7.4, 13.2, 9.6, 14.6, 11.2, 13.4, 13.4, 14.8, 16, 13.6,
		18.6, 14.8, 20.8, 13.4, 22.4, 14.6, 24.6, 13.2,
	}, w)
	// 3. 脸部轮廓:四段二次贝塞尔连成开放曲线(左脸颊 → 下巴 → 右脸颊)
	{
		pts := quadPts(7.4, 13.2, 6.8, 19, 10.8, 22.8)
		pts = append(pts, quadPts(10.8, 22.8, 13.2, 25.6, 16, 26.2)[2:]...) // 首点与上段末点重复,跳过
		pts = append(pts, quadPts(16, 26.2, 18.8, 25.6, 21.2, 22.8)[2:]...)
		pts = append(pts, quadPts(21.2, 22.8, 25.2, 19, 24.6, 13.2)[2:]...)
		strokePolyline(pts, w)
	}
	// 4. 脸侧发丝:左右两条短线
	strokePolyline([]float64{7.0, 12.6, 6.4, 17, 7.2, 21.5}, w)
	strokePolyline([]float64{25.0, 12.6, 25.6, 17, 24.8, 21.5}, w)
	// 5. 小花发饰(右上):茎折线 + 花蕊/花瓣实心小圆点(唯一的填充元素;
	//    stamp 中心与半径均已乘 SS,全部在子采样空间)
	strokePolyline([]float64{22.6, 8.2, 23.4, 6.6, 25.0, 6.2}, w)
	stamp(23.6*SS, 5.6*SS, 1.0*SS)
	stamp(25.2*SS, 5.2*SS, 1.0*SS)
	stamp(26.2*SS, 6.2*SS, 0.9*SS)
	stamp(24.4*SS, 6.6*SS, 0.7*SS)
	// 6. 肩线:左右两段二次贝塞尔
	strokePolyline(quadPts(4.8, 31.5, 9.5, 27.8, 15.2, 27.2), w)
	strokePolyline(quadPts(27.2, 31.5, 22.5, 27.8, 16.8, 27.2), w)
	// 7. 衣领 V:折线
	strokePolyline([]float64{13.6, 27.4, 16, 30.6, 18.4, 27.4}, w)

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
