package main

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"log"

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

// trayIconPNG 程序生成 32x32(16pt@2x)模板图标:剪贴板意象。
// 黑色 + 透明,IconIsTemplate 时系统自动着色。
func trayIconPNG() []byte {
	const S = 32
	img := image.NewRGBA(image.Rect(0, 0, S, S))
	black := color.RGBA{0, 0, 0, 255}

	// 圆角边框(板体):外 4..27,描边 2px
	put := func(x, y int) {
		if x >= 0 && y >= 0 && x < S && y < S {
			img.Set(x, y, black)
		}
	}
	x0, y0, x1, y1, r := 5, 8, 26, 29, 4
	for x := x0; x <= x1; x++ {
		for y := y0; y <= y1; y++ {
			// 只画边框带
			inBand := x <= x0+1 || x >= x1-1 || y <= y0+1 || y >= y1-1
			if !inBand {
				continue
			}
			// 圆角:角区裁掉超出内切圆的点
			cx, cy := x, y
			if cx < x0+r {
				cx = x0 + r
			} else if cx > x1-r {
				cx = x1 - r
			}
			if cy < y0+r {
				cy = y0 + r
			} else if cy > y1-r {
				cy = y1 - r
			}
			dx, dy := x-cx, y-cy
			if dx*dx+dy*dy <= r*r {
				put(x, y)
			}
		}
	}
	// 顶部夹子
	for x := 12; x <= 19; x++ {
		put(x, 5)
		put(x, 6)
	}
	for y := 4; y <= 6; y++ {
		put(11, y)
		put(20, y)
	}

	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		return nil
	}
	return buf.Bytes()
}
