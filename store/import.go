package store

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"golang.org/x/image/tiff"
	"image/png"
	"os"
	"time"

	bolt "go.etcd.io/bbolt"
)

// dumpJSON 旧版(Rust/redb)CLIPSTACK_EXPORT 的导出格式。
type dumpJSON struct {
	Version int `json:"version"`
	Items   []struct {
		Hash       string     `json:"hash"`
		Kind       string     `json:"kind"`
		Preview    string     `json:"preview"`
		CreatedAt  int64      `json:"created_at"`
		LastUsedAt int64      `json:"last_used_at"`
		UseCount   uint32     `json:"use_count"`
		Pinned     bool       `json:"pinned"`
		Reps       [][]string `json:"reps"` // [uti, base64]
	} `json:"items"`
}

// ImportJSON 导入旧版导出文件,返回导入条数。
// hash 统一重算为新算法(内容级去重与新增捕获一致);时间戳/计数/置顶保留。
// 库非空时跳过(只在首启迁移)。
func (s *Store) ImportJSON(path string) (int, error) {
	if n, _ := s.Count(); n > 0 {
		return 0, nil
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return 0, err
	}
	var dump dumpJSON
	if err := json.Unmarshal(raw, &dump); err != nil {
		return 0, fmt.Errorf("解析导出文件: %w", err)
	}
	n := 0
	for _, it := range dump.Items {
		reps := make([]Rep, 0, len(it.Reps))
		for _, r := range it.Reps {
			if len(r) != 2 {
				continue
			}
			data, err := base64.StdEncoding.DecodeString(r[1])
			if err != nil {
				continue
			}
			// 旧版图片常是 TIFF;新写回只支持 PNG,导入时转换
			if r[0] == "public.tiff" {
				if converted, ok := tiffToPNG(data); ok {
					r[0] = "public.png"
					data = converted
				}
			}
			reps = append(reps, Rep{Format: r[0], Data: data})
		}
		if len(reps) == 0 {
			continue
		}
		kind := KindOther
		switch it.Kind {
		case "text":
			kind = KindText
		case "html":
			kind = KindHTML
		case "image":
			kind = KindImage
		case "file_urls":
			kind = KindFileURL
		}
		e, err := NewEntry(kind, reps)
		if err != nil {
			continue
		}
		e.CreatedAt = it.CreatedAt
		if e.CreatedAt == 0 {
			e.CreatedAt = time.Now().UnixMilli()
		}
		e.LastUsedAt = it.LastUsedAt
		if e.LastUsedAt == 0 {
			e.LastUsedAt = e.CreatedAt
		}
		e.UseCount = it.UseCount
		e.Pinned = it.Pinned
		if err := s.put(e); err != nil {
			return n, err
		}
		n++
	}
	return n, nil
}

// put 直接写入条目(不经 bump/淘汰,导入专用)。
func (s *Store) put(e *Entry) error {
	return s.db.Update(func(tx *bolt.Tx) error {
		raw, err := json.Marshal(e)
		if err != nil {
			return err
		}
		return tx.Bucket([]byte(bucketItems)).Put([]byte(e.Hash), raw)
	})
}

// Count 当前条目总数。
func (s *Store) Count() (int, error) {
	n := 0
	err := s.db.View(func(tx *bolt.Tx) error {
		n = tx.Bucket([]byte(bucketItems)).Stats().KeyN
		return nil
	})
	return n, err
}

func tiffToPNG(data []byte) ([]byte, bool) {
	img, err := tiff.Decode(bytes.NewReader(data))
	if err != nil {
		return nil, false
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		return nil, false
	}
	return buf.Bytes(), true
}
