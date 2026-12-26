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

// trayIconPNG 程序生成 32x32(16pt@2x)Q 版可爱剪贴板模板图标:
// 胖圆角板身 + 顶部夹子 + 点点眼 + 微笑嘴 + 腮红。
// 8x 超采样抗锯齿;近黑 RGB + alpha 成形,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const (
		S      = 32          // 输出边长(图标像素)
		SS     = 8           // 每轴子采样数(超采样)
		origin = float64(SS) // 图标坐标 → 子采样坐标的缩放
	)
	N := S * SS

	// cover 子样本覆盖度(0..1);图元按自身不透明度取 max 叠加,不做相乘。
	cover := make([]float64, N*N)
	paint := func(opacity float64, hit func(sx, sy float64) bool) {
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
	// inRRect 点是否在圆角矩形内:先做轴对齐范围检查,再把角区收敛到圆心判距。
	inRRect := func(sx, sy, x0, y0, x1, y1, r float64) bool {
		if sx < x0 || sx > x1 || sy < y0 || sy > y1 {
			return false
		}
		cx := min(max(sx, x0+r), x1-r)
		cy := min(max(sy, y0+r), y1-r)
		dx, dy := sx-cx, sy-cy
		return dx*dx+dy*dy <= r*r
	}

	// 以下坐标均为图标坐标系,乘 origin 换算到子采样空间。
	// 胖圆角板身(描边):外框 (3.5,8.5)-(28.5,28.5) r=5.5,描边宽 2.2
	bx0, by0, bx1, by1 := 3.5*origin, 8.5*origin, 28.5*origin, 28.5*origin
	br, bw := 5.5*origin, 2.2*origin
	paint(1, func(sx, sy float64) bool {
		return inRRect(sx, sy, bx0, by0, bx1, by1, br) &&
			!inRRect(sx, sy, bx0+bw, by0+bw, bx1-bw, by1-bw, max(br-bw, 0.5*origin))
	})
	// 顶部夹子(实心):(11.5,4.5)-(20.5,9.5) r=2.2
	paint(1, func(sx, sy float64) bool {
		return inRRect(sx, sy, 11.5*origin, 4.5*origin, 20.5*origin, 9.5*origin, 2.2*origin)
	})
	// 点点眼(实心圆):圆心 (12.2,17.3) 与 (19.8,17.3),r=2.2
	for _, ex := range []float64{12.2, 19.8} {
		cx, cy, r := ex*origin, 17.3*origin, 2.2*origin
		paint(1, func(sx, sy float64) bool {
			dx, dy := sx-cx, sy-cy
			return dx*dx+dy*dy <= r*r
		})
	}
	// 微笑嘴(圆弧):圆心 (16,18.6) r=3.4,角度 15°..165°(y 向下即下弯笑),描边宽 2.0
	{
		cx, cy, r, hw := 16*origin, 18.6*origin, 3.4*origin, 1.0*origin // hw = 描边半宽
		paint(1, func(sx, sy float64) bool {
			dx, dy := sx-cx, sy-cy
			if math.Abs(math.Hypot(dx, dy)-r) > hw {
				return false
			}
			deg := math.Atan2(dy, dx) * 180 / math.Pi
			return deg >= 15 && deg <= 165
		})
	}
	// 腮红(半透明圆):圆心 (8.6,20.6) 与 (23.4,20.6),r=1.7,alpha 0.5
	for _, ex := range []float64{8.6, 23.4} {
		cx, cy, r := ex*origin, 20.6*origin, 1.7*origin
		paint(0.5, func(sx, sy float64) bool {
			dx, dy := sx-cx, sy-cy
			return dx*dx+dy*dy <= r*r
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
