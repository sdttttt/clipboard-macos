//go:build e2e

// e2e 构建标签:启用 mygo automation 插件(MYGO_AUTOMATION=sock),
// 供 mygo-automation CLI 驱动验证(不进发布构建)。
package main

import _ "github.com/egoist/mygo/plugins/automation"
