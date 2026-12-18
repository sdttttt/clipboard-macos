// ClipStack — macOS 剪贴板历史工具,mygo 版。
// 菜单栏常驻(accessory),全局热键 Option+V 呼出毛玻璃面板,
// 剪贴板变更自动入库,搜索历史并写回剪贴板。
package main

import (
	"fmt"
	"log"
	"os"
	"path/filepath"
	"time"

	"github.com/egoist/mygo"

	"dev.kms.clipstack/store"
)

func main() {
	log.SetFlags(log.Flags() | log.Lmicroseconds)

	st, err := store.Open(dataPath())
	if err != nil {
		log.Fatalf("打开历史库失败: %v", err)
	}
	defer st.Close()

	a := &app{st: st, dump: os.Getenv("CLIPSTACK_DUMP") == "1"}
	a.panel = NewPanel(st)

	// 旧版(redb)历史迁移:仅当库为空且给出导出文件时导入
	if p := os.Getenv("CLIPSTACK_IMPORT"); p != "" {
		if n, err := st.ImportJSON(p); err != nil {
			log.Printf("迁移导入失败: %v", err)
		} else if n > 0 {
			log.Printf("已从旧版迁移 %d 条历史", n)
		}
	}

	// 菜单栏 app:不进 Dock 与 app 切换器(旧版 LSUIElement 语义)
	mygo.App.SetActivationPolicy(mygo.ActivationPolicyAccessory)

	mygo.App.WhenReady(func() {
		a.setupTray()
		a.panel.SetupWindow()

		// 初始加载历史
		a.panel.Refresh()

		// 全局热键 Option+V(旧版 Swift helper 职责并入框架)
		if err := mygo.GlobalShortcut.Register("Alt+V", a.panel.Toggle); err != nil {
			log.Printf("注册全局热键失败: %v", err)
		} else {
			log.Printf("全局热键 Option+V 已注册")
		}

		// 剪贴板监听(旧版 0.5s changeCount 轮询的等价物)
		off := mygo.Clipboard.OnChanged(a.onChanged)
		_ = off

		debugHooks(a.panel)
		log.Printf("ClipStack 就绪 pid=%d", os.Getpid())
	})

	if err := mygo.App.Run(); err != nil {
		log.Fatalf("应用退出异常: %v", err)
	}
}

// dataPath 历史库路径:~/Library/Application Support/ClipStack/history.bolt
// 目录沿用旧版(与 history.redb 并存,不迁移互不影响)。
func dataPath() string {
	cfg, err := os.UserConfigDir()
	if err != nil {
		log.Fatalf("无法定位用户目录: %v", err)
	}
	return filepath.Join(cfg, "ClipStack", "history.bolt")
}

// debugHooks 平移旧版三个调试开关,供自动化验证。
func debugHooks(p *Panel) {
	if os.Getenv("CLIPSTACK_DUMP") == "1" {
		items, err := p.st.All()
		if err != nil {
			log.Printf("dump 失败: %v", err)
		}
		for i, e := range items {
			fmt.Printf("[%d] %s %q pinned=%v reps=%d\n", i, e.Kind, e.Preview, e.Pinned, len(e.Reps))
		}
	}
	if os.Getenv("CLIPSTACK_AUTOSHOW") == "1" {
		time.AfterFunc(1200*time.Millisecond, p.Toggle)
	}
	if term := os.Getenv("CLIPSTACK_SEARCH"); term != "" {
		time.AfterFunc(2500*time.Millisecond, func() {
			// 跨 goroutine 改 signal 须经窗口调度(框架线程规则)
			if p.win != nil {
				p.win.Update(func() { p.query.Set(term) })
			}
		})
	}
}
