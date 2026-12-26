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

// trayIconPNG 程序生成 32x32(16pt@2x)二次元少女头像细线轮廓描边模板图标:
// 无任何填充,全部为细描边线条(统一线宽 1.1,呆毛 1.3):
// 发量外轮廓(左右竖线 + 上半椭圆弧)、两侧侧发内缘、脸部轮廓(两段二次贝塞尔)、
// 刘海三束、头顶呆毛(椭圆弧)。
// 8x 超采样抗锯齿;描边 = 沿路径按 0.25 图标单位步长盖章半径 w/2 的实心圆,
// 覆盖度取 max;降采样为各输出像素 8x8 子样本平均覆盖度 → alpha 通道。
// 近黑 RGB + alpha 成形,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const (
		S    = 32   // 输出边长(图标像素)
		SS   = 8    // 每轴子采样数(超采样)
		step = 0.25 // 描边盖章步长(图标单位)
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

	// arcPts 椭圆弧参数式采样为折线顶点(图标坐标):
	// 点 = (cx + rx·cosθ, cy + ry·sinθ),θ(度)从 deg0 到 deg1 线性插值。
	// 图像坐标 y 向下,-90° 即正上方;atan2 返回 -180..180,
	// 上半弧/呆毛等区间必须写 -180..0 形式,不能写 210..330。
	arcPts := func(cx, cy, rx, ry, deg0, deg1 float64, n int) []float64 {
		pts := make([]float64, 0, 2*(n+1))
		for i := 0; i <= n; i++ {
			rad := (deg0 + (deg1-deg0)*float64(i)/float64(n)) * math.Pi / 180
			pts = append(pts, cx+rx*math.Cos(rad), cy+ry*math.Sin(rad))
		}
		return pts
	}

	// quadPts 二次贝塞尔参数式采样为折线顶点(图标坐标系):
	// B(t) = (1-t)²·起点 + 2(1-t)t·控制点 + t²·终点,控制点不在曲线上。
	quadPts := func(x0, y0, cx, cy, x1, y1 float64, n int) []float64 {
		pts := make([]float64, 0, 2*(n+1))
		for i := 0; i <= n; i++ {
			t := float64(i) / float64(n)
			u := 1 - t
			pts = append(pts, u*u*x0+2*u*t*cx+t*t*x1, u*u*y0+2*u*t*cy+t*t*y1)
		}
		return pts
	}

	// a. 发量外轮廓:左竖线 + 上半椭圆弧(180°..360°,经顶部) + 右竖线,整条连续
	{
		pts := []float64{4.2, 25.8, 4.2, 12.5}
		pts = append(pts, arcPts(16, 12.5, 11.8, 9.5, 180, 360, 48)[2:]...) // 首点与竖线末点重复,跳过
		pts = append(pts, 27.8, 25.8)
		strokePolyline(pts, 1.1)
	}
	// b. 侧发内缘(两条开放折线)
	for _, raw := range [][]float64{
		{8.5, 14, 8.5, 22, 6.8, 26.8},
		{23.5, 14, 23.5, 22, 25.2, 26.8},
	} {
		strokePolyline(raw, 1.1)
	}
	// c. 脸部轮廓:两段二次贝塞尔连成开放曲线(左脸颊→下巴尖→右脸颊)
	{
		pts := quadPts(8.4, 13.5, 4.8, 23.45, 16, 27.6, 32)
		pts = append(pts, quadPts(16, 27.6, 27.2, 23.45, 23.6, 13.5, 32)[2:]...) // 首点与段A末点重复
		strokePolyline(pts, 1.1)
	}
	// d. 刘海三束(开放折线 ×3)
	for _, raw := range [][]float64{
		{8.9, 10.5, 13, 13.2, 12.4, 17.2, 10.2, 14.8, 9.0, 15.8},
		{13.5, 11.5, 16.6, 13.5, 17.4, 18.4, 15.4, 15.2, 13.2, 16.4},
		{19, 13.2, 23.1, 10.5, 23.1, 15.8, 20.5, 14.6, 18.6, 17},
	} {
		strokePolyline(raw, 1.1)
	}
	// e. 呆毛:椭圆弧(圆心 (16.8,4.4) rx 2.6 ry 2.2,角度 -150°..-30°,即正上方一段)
	strokePolyline(arcPts(16.8, 4.4, 2.6, 2.2, -150, -30, 24), 1.3)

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
