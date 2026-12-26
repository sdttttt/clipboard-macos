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

// trayIconPNG 程序生成 32x32(16pt@2x)二次元少女头像剪影模板图标:
// 实色发量大圆顶 + 半透明脸部(无五官) + 两侧侧发 + 刘海三束 + 头顶呆毛。
// 8x 超采样抗锯齿;实心图元取 max 叠加,脸部/刘海用 ASSIGN 直接覆写覆盖度,
// 才能把发量在脸区域改写为半透明、再把刘海改回实色。
// 近黑 RGB + alpha 成形,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const (
		S      = 32          // 输出边长(图标像素)
		SS     = 8           // 每轴子采样数(超采样)
		origin = float64(SS) // 图标坐标 → 子采样坐标的缩放
	)
	N := S * SS

	// cover 子样本覆盖度(0..1);坐标均为子采样空间(图标坐标 × origin)。
	cover := make([]float64, N*N)
	// paintMax 实心图元:覆盖区内取 max(alpha),实色图元之间互不影响。
	paintMax := func(opacity float64, hit func(sx, sy float64) bool) {
		for sy := 0; sy < N; sy++ {
			for sx := 0; sx < N; sx++ {
				if !hit(float64(sx)+0.5, float64(sy)+0.5) {
					continue
				}
				if opacity > cover[sy*N+sx] {
					cover[sy*N+sx] = opacity
				}
			}
		}
	}
	// paintAssign 覆写图元:覆盖区内直接赋值 alpha(非 max),
	// 用于后绘制图元改写先绘制图元(脸部半透明压过发量、刘海实色盖回脸)。
	paintAssign := func(alpha float64, hit func(sx, sy float64) bool) {
		for sy := 0; sy < N; sy++ {
			for sx := 0; sx < N; sx++ {
				if hit(float64(sx)+0.5, float64(sy)+0.5) {
					cover[sy*N+sx] = alpha
				}
			}
		}
	}

	inEllipse := func(sx, sy, cx, cy, rx, ry float64) bool {
		dx, dy := (sx-cx)/rx, (sy-cy)/ry
		return dx*dx+dy*dy <= 1
	}
	// inPoly 射线法判点在多边形内;pts 为展平的 [x0,y0,x1,y1,...] 顶点。
	inPoly := func(sx, sy float64, pts []float64) bool {
		inside := false
		j := len(pts) - 2
		for i := 0; i < len(pts); i += 2 {
			xi, yi := pts[i], pts[i+1]
			xj, yj := pts[j], pts[j+1]
			if (yi > sy) != (yj > sy) && sx < (xj-xi)*(sy-yi)/(yj-yi)+xi {
				inside = !inside
			}
			j = i
		}
		return inside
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

	// 1. 发量大圆顶(实心椭圆):圆心 (16,12.5) rx=11.8 ry=9.5
	{
		cx, cy, rx, ry := 16*origin, 12.5*origin, 11.8*origin, 9.5*origin
		paintMax(1, func(sx, sy float64) bool { return inEllipse(sx, sy, cx, cy, rx, ry) })
	}
	// 2. 太阳穴加宽(实心圆):圆心 (6.5,17) 与 (25.5,17) r=4.2
	for _, px := range []float64{6.5, 25.5} {
		cx, cy, r := px*origin, 17*origin, 4.2*origin
		paintMax(1, func(sx, sy float64) bool {
			dx, dy := sx-cx, sy-cy
			return dx*dx+dy*dy <= r*r
		})
	}
	// 3. 脸部(ASSIGN 半透明 0.22):两段二次贝塞尔围成的含下巴尖闭合多边形。
	// 控制点坐标已按曲线中点 = 0.25·起点 + 0.5·控制点 + 0.25·终点 校准,勿再修正。
	{
		pts := quadPts(8.4, 13.5, 4.8, 23.45, 16, 27.6, 20)                      // 曲线段A:左脸颊→下巴尖
		pts = append(pts, quadPts(16, 27.6, 27.2, 23.45, 23.6, 13.5, 20)[2:]...) // 段B:下巴尖→右脸颊
		for i := range pts {
			pts[i] *= origin
		}
		minX, minY, maxX, maxY := math.Inf(1), math.Inf(1), math.Inf(-1), math.Inf(-1)
		for i := 0; i < len(pts); i += 2 {
			minX, maxX = math.Min(minX, pts[i]), math.Max(maxX, pts[i])
			minY, maxY = math.Min(minY, pts[i+1]), math.Max(maxY, pts[i+1])
		}
		paintAssign(0.22, func(sx, sy float64) bool {
			return sx >= minX && sx <= maxX && sy >= minY && sy <= maxY && inPoly(sx, sy, pts)
		})
	}
	// 4. 侧发(实心多边形,脸部之后绘制,盖回被 ASSIGN 压暗的两侧脸颊)
	for _, raw := range [][]float64{
		{3.8, 14, 8.5, 14, 8.5, 22, 6.8, 26.8, 4.2, 25.8},      // 左
		{23.5, 14, 28.2, 14, 27.8, 25.8, 25.2, 26.8, 23.5, 22}, // 右
	} {
		pts := make([]float64, len(raw))
		for i, v := range raw {
			pts[i] = v * origin
		}
		paintMax(1, func(sx, sy float64) bool { return inPoly(sx, sy, pts) })
	}
	// 5. 刘海三束(ASSIGN 实色 1.0,盖在脸上沿,把发际线处的半透明脸改回实色)
	for _, raw := range [][]float64{
		{8.9, 10.5, 13, 13.2, 12.4, 17.2, 10.2, 14.8, 9.0, 15.8},
		{13.5, 11.5, 16.6, 13.5, 17.4, 18.4, 15.4, 15.2, 13.2, 16.4},
		{19, 13.2, 23.1, 10.5, 23.1, 15.8, 20.5, 14.6, 18.6, 17},
	} {
		pts := make([]float64, len(raw))
		for i, v := range raw {
			pts[i] = v * origin
		}
		paintAssign(1, func(sx, sy float64) bool { return inPoly(sx, sy, pts) })
	}
	// 6. 呆毛(圆弧描边):圆心 (16.8,4.4) r=2.6,描边宽 1.4。
	// 图像坐标 y 向下,-90° 即正上方;atan2 返回 -180..180,区间必须写 -150..-30。
	{
		cx, cy, r, hw := 16.8*origin, 4.4*origin, 2.6*origin, 0.7*origin // hw = 描边半宽
		paintMax(1, func(sx, sy float64) bool {
			dx, dy := sx-cx, sy-cy
			if math.Abs(math.Hypot(dx, dy)-r) > hw {
				return false
			}
			deg := math.Atan2(dy, dx) * 180 / math.Pi
			return deg >= -150 && deg <= -30
		})
	}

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
