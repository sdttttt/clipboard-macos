// Package helper 与 Swift 辅助进程(ClipStackHelper)通信:
// AX 光标定位、模拟 Cmd+V 粘贴、辅助功能权限状态。
// 协议见 helper/ax.swift 头注释。
package helper

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"time"
)

const socketPath = "/tmp/dev.kms.clipstack.helper.sock"

// ErrUnavailable helper 未运行或连接失败。
var ErrUnavailable = errors.New("helper: helper 进程不可用")

type resp struct {
	OK      bool    `json:"ok"`
	X       float64 `json:"x"`
	Y       float64 `json:"y"`
	Trusted bool    `json:"trusted"`
	Error   string  `json:"error"`
}

func call(op string, timeout time.Duration) (*resp, error) {
	conn, err := net.DialTimeout("unix", socketPath, 500*time.Millisecond)
	if err != nil {
		return nil, fmt.Errorf("%w: %v", ErrUnavailable, err)
	}
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(timeout))

	req, _ := json.Marshal(map[string]string{"op": op})
	req = append(req, '\n')
	if _, err := conn.Write(req); err != nil {
		return nil, err
	}
	line, err := bufio.NewReader(conn).ReadString('\n')
	if err != nil {
		return nil, err
	}
	var r resp
	if err := json.Unmarshal([]byte(line), &r); err != nil {
		return nil, err
	}
	return &r, nil
}

// Trusted 辅助功能授权状态。
func Trusted() bool {
	r, err := call("trusted", time.Second)
	return err == nil && r.OK && r.Trusted
}

// Caret 焦点文本控件插入点屏幕坐标;失败返回 false(面板回退默认位置)。
func Caret() (x, y float64, ok bool) {
	r, err := call("caret", 2*time.Second) // AX 查询可能慢(messaging timeout 0.5s)
	if err != nil || !r.OK {
		return 0, 0, false
	}
	return r.X, r.Y, true
}

// Paste 模拟 Cmd+V。未授权时 helper 已弹授权引导,error 带说明。
func Paste() error {
	r, err := call("paste", 2*time.Second)
	if err != nil {
		return err
	}
	if !r.OK {
		return errors.New(r.Error)
	}
	return nil
}

// EnsureRunning 找到并拉起 helper(若 socket 已有实例服务则跳过)。
// 查找顺序:CLIPSTACK_HELPER 环境变量 → 可执行文件同目录 ClipStackHelper(bundle)。
func EnsureRunning() {
	if _, err := call("trusted", 500*time.Millisecond); err == nil {
		return // 已有实例
	}
	exe, err := os.Executable()
	if err != nil {
		return
	}
	candidates := []string{}
	if p := os.Getenv("CLIPSTACK_HELPER"); p != "" {
		candidates = append(candidates, p)
	}
	candidates = append(candidates, filepath.Join(filepath.Dir(exe), "ClipStackHelper"))
	for _, bin := range candidates {
		if st, err := os.Stat(bin); err != nil || st.IsDir() {
			continue
		}
		cmd := exec.Command(bin)
		cmd.Stdout = nil
		cmd.Stderr = os.Stderr
		if err := cmd.Start(); err != nil {
			log.Printf("helper 启动失败 (%s): %v", bin, err)
			return
		}
		// 等 socket 就绪
		for i := 0; i < 20; i++ {
			time.Sleep(100 * time.Millisecond)
			if _, err := call("trusted", 300*time.Millisecond); err == nil {
				log.Printf("helper 已启动 (%s)", bin)
				return
			}
		}
		log.Printf("helper 启动后 socket 未就绪 (%s)", bin)
		return
	}
	log.Printf("未找到 helper(ClipStackHelper);光标锚定与自动粘贴不可用")
}
