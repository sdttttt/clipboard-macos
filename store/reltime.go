package store

import (
	"fmt"
	"time"
)

// RelTime 相对时间文案("刚刚"/"3 分钟前"/…;超一周显示 MM-DD)。平移自旧版 rel_time。
func RelTime(epochMs int64) string {
	diffS := time.Since(time.UnixMilli(epochMs)).Seconds()
	switch {
	case diffS < 60:
		return "刚刚"
	case diffS < 3600:
		return fmt.Sprintf("%d 分钟前", int(diffS)/60)
	case diffS < 86400:
		return fmt.Sprintf("%d 小时前", int(diffS)/3600)
	case diffS < 7*86400:
		return fmt.Sprintf("%d 天前", int(diffS)/86400)
	default:
		t := time.UnixMilli(epochMs)
		return fmt.Sprintf("%02d-%02d", int(t.Month()), t.Day())
	}
}
