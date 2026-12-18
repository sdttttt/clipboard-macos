// Package store 持久化剪贴板历史。
// 语义对齐旧版 Rust/redb 实现:hash 去重 bump、pinned 置顶、500 条上限、
// 超限淘汰最旧的非 pinned 条目。
package store

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	bolt "go.etcd.io/bbolt"
)

const (
	// MaxItems 历史条目上限(旧版 MAX_ITEMS)。
	MaxItems = 500
	// MaxItemBytes 单条目内容总量上限,超出不记录(旧版 MAX_ITEM_BYTES)。
	MaxItemBytes = 10 * 1024 * 1024
	// PreviewMaxChars 预览文本最大字符数(旧版 PREVIEW_MAX_CHARS)。
	PreviewMaxChars = 200

	bucketItems = "items"
)

// Kind 条目种类(旧版 ItemKind;RTF 暂不单独分,归入 Other)。
type Kind string

const (
	KindText    Kind = "text"
	KindHTML    Kind = "html"
	KindImage   Kind = "image"
	KindFileURL Kind = "file_urls"
	KindOther   Kind = "other"
)

// Label 中文标签,列表角标用。
func (k Kind) Label() string {
	switch k {
	case KindText:
		return "文本"
	case KindHTML:
		return "HTML"
	case KindImage:
		return "图片"
	case KindFileURL:
		return "文件"
	default:
		return "其他"
	}
}

// Rep 条目的一个表示(format 为 UTI 或可移植格式名)。
type Rep struct {
	Format string `json:"f"`
	Data   []byte `json:"d"`
}

// Entry 历史条目。Hash 是内容 sha256 hex,同时是存储 key。
type Entry struct {
	Hash       string `json:"hash"`
	Kind       Kind   `json:"kind"`
	Preview    string `json:"preview"`
	CreatedAt  int64  `json:"created_at"`   // epoch 毫秒
	LastUsedAt int64  `json:"last_used_at"` // epoch 毫秒
	UseCount   uint32 `json:"use_count"`
	Pinned     bool   `json:"pinned"`
	Reps       []Rep  `json:"reps"`
}

// Size 条目全部表示的总字节数。
func (e *Entry) Size() int {
	n := 0
	for _, r := range e.Reps {
		n += len(r.Data)
	}
	return n
}

// Store bbolt 封装。所有方法并发安全(bbolt 单写者队列)。
type Store struct {
	db *bolt.DB
}

// Open 打开(不存在则创建)path 处的数据库文件。
func Open(path string) (*Store, error) {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return nil, err
	}
	db, err := bolt.Open(path, 0o600, &bolt.Options{Timeout: 2 * time.Second})
	if err != nil {
		return nil, err
	}
	err = db.Update(func(tx *bolt.Tx) error {
		_, err := tx.CreateBucketIfNotExists([]byte(bucketItems))
		return err
	})
	if err != nil {
		db.Close()
		return nil, err
	}
	return &Store{db: db}, nil
}

// Close 关库。
func (s *Store) Close() error { return s.db.Close() }

// All 返回全部条目:pinned 优先,组内按 LastUsedAt 降序(旧版 all() 语义)。
func (s *Store) All() ([]Entry, error) {
	var out []Entry
	err := s.db.View(func(tx *bolt.Tx) error {
		return tx.Bucket([]byte(bucketItems)).ForEach(func(_, v []byte) error {
			var e Entry
			if err := json.Unmarshal(v, &e); err != nil {
				return err // 单条损坏不拖垮整库,但先 fail-fast 暴露问题
			}
			out = append(out, e)
			return nil
		})
	})
	if err != nil {
		return nil, err
	}
	sort.SliceStable(out, func(i, j int) bool {
		if out[i].Pinned != out[j].Pinned {
			return out[i].Pinned
		}
		return out[i].LastUsedAt > out[j].LastUsedAt
	})
	return out, nil
}

// ErrTooLarge 内容超上限,不应入库。
var ErrTooLarge = errors.New("store: item exceeds MaxItemBytes")

// CheckSize 在构造条目前校验内容总量(供捕获路径提前给出可读错误)。
func CheckSize(reps []Rep) error {
	total := 0
	for _, r := range reps {
		total += len(r.Data)
	}
	if total > MaxItemBytes {
		return fmt.Errorf("%w: %d bytes", ErrTooLarge, total)
	}
	return nil
}

// NewEntry 由内容构造条目:算 hash、做预览、盖时间戳。
// sameAs 非空时沿用其 created_at(bump 场景由 InsertOrBump 处理,这里供导入用)。
func NewEntry(kind Kind, reps []Rep) (*Entry, error) {
	total := 0
	for _, r := range reps {
		total += len(r.Data)
	}
	if total > MaxItemBytes {
		return nil, ErrTooLarge
	}
	sum := sha256.New()
	fmt.Fprintf(sum, "%s\x00", kind)
	for _, r := range reps {
		sum.Write([]byte(r.Format))
		sum.Write([]byte{0})
		sum.Write(r.Data)
		sum.Write([]byte{0})
	}
	now := time.Now().UnixMilli()
	return &Entry{
		Hash:       hex.EncodeToString(sum.Sum(nil)),
		Kind:       kind,
		Preview:    makePreview(kind, reps),
		CreatedAt:  now,
		LastUsedAt: now,
		Reps:       reps,
	}, nil
}

// InsertOrBump 存入条目;hash 已存在则刷新数据、提前、计数加一(旧版 insert_or_bump)。
// 落库后执行上限淘汰,返回操作后的完整有序列表。
func (s *Store) InsertOrBump(e *Entry) ([]Entry, error) {
	err := s.db.Update(func(tx *bolt.Tx) error {
		b := tx.Bucket([]byte(bucketItems))
		if raw := b.Get([]byte(e.Hash)); raw != nil {
			var old Entry
			if err := json.Unmarshal(raw, &old); err == nil {
				e.CreatedAt = old.CreatedAt
				e.Pinned = old.Pinned
				e.UseCount = old.UseCount + 1
			}
		}
		if e.LastUsedAt == 0 {
			e.LastUsedAt = time.Now().UnixMilli()
		}
		raw, err := json.Marshal(e)
		if err != nil {
			return err
		}
		if err := b.Put([]byte(e.Hash), raw); err != nil {
			return err
		}
		return evict(b)
	})
	if err != nil {
		return nil, err
	}
	return s.All()
}

// evict 超出 MaxItems 时淘汰最旧的非 pinned 条目。须在写事务内调用。
func evict(b *bolt.Bucket) error {
	type ref struct {
		key string
		at  int64
		pin bool
	}
	var refs []ref
	c := b.Cursor()
	for k, v := c.First(); k != nil; k, v = c.Next() {
		var e Entry
		if err := json.Unmarshal(v, &e); err != nil {
			continue
		}
		refs = append(refs, ref{string(k), e.LastUsedAt, e.Pinned})
	}
	if len(refs) <= MaxItems {
		return nil
	}
	sort.Slice(refs, func(i, j int) bool { return refs[i].at < refs[j].at })
	victims := len(refs) - MaxItems
	for _, r := range refs {
		if victims == 0 {
			break
		}
		if r.pin {
			continue
		}
		if err := b.Delete([]byte(r.key)); err != nil {
			return err
		}
		victims--
	}
	return nil
}

// Delete 按 hash 删除。
func (s *Store) Delete(hash string) ([]Entry, error) {
	err := s.db.Update(func(tx *bolt.Tx) error {
		return tx.Bucket([]byte(bucketItems)).Delete([]byte(hash))
	})
	if err != nil {
		return nil, err
	}
	return s.All()
}

// SetPinned 置顶/取消置顶。
func (s *Store) SetPinned(hash string, pinned bool) ([]Entry, error) {
	err := s.db.Update(func(tx *bolt.Tx) error {
		b := tx.Bucket([]byte(bucketItems))
		raw := b.Get([]byte(hash))
		if raw == nil {
			return nil
		}
		var e Entry
		if err := json.Unmarshal(raw, &e); err != nil {
			return err
		}
		e.Pinned = pinned
		nr, err := json.Marshal(e)
		if err != nil {
			return err
		}
		return b.Put([]byte(hash), nr)
	})
	if err != nil {
		return nil, err
	}
	return s.All()
}

// RepText 取条目里第一个匹配 format 前缀的表示。
func (e *Entry) RepText(format string) (string, bool) {
	for _, r := range e.Reps {
		if r.Format == format {
			return string(r.Data), true
		}
	}
	return "", false
}

func makePreview(kind Kind, reps []Rep) string {
	switch kind {
	case KindText, KindHTML:
		for _, r := range reps {
			if kind == KindText && r.Format == "public.utf8-plain-text" ||
				kind == KindHTML && r.Format == "public.html" {
				return truncate(string(r.Data), PreviewMaxChars)
			}
		}
		return ""
	case KindImage:
		for _, r := range reps {
			if w, h, ok := pngDimensions(r.Data); ok {
				return fmt.Sprintf("图片 %d×%d", w, h)
			}
		}
		return "图片"
	case KindFileURL:
		names := []string{}
		for _, r := range reps {
			if r.Format == "text/uri-list" || r.Format == "public.file-url" {
				for _, line := range bytes.Split(r.Data, []byte("\n")) {
					if u := string(bytes.TrimSpace(line)); u != "" {
						names = append(names, filenameFromURL(u))
					}
				}
			}
		}
		if len(names) == 0 {
			return "文件"
		}
		return truncate(strings.Join(names, ", "), PreviewMaxChars)
	default:
		return "其他内容"
	}
}

func truncate(s string, n int) string {
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n]) + "…"
}

// pngDimensions 解析 PNG IHDR 的宽高;失败返回 0(旧版 png_dimensions)。
func pngDimensions(data []byte) (w, h uint32, ok bool) {
	if len(data) >= 24 && bytes.Equal(data[12:16], []byte("IHDR")) {
		w = uint32(data[16])<<24 | uint32(data[17])<<16 | uint32(data[18])<<8 | uint32(data[19])
		h = uint32(data[20])<<24 | uint32(data[21])<<16 | uint32(data[22])<<8 | uint32(data[23])
		return w, h, true
	}
	return 0, 0, false
}

// filenameFromURL 由 file:///… URL 提取展示名(旧版 filename_from_file_url)。
func filenameFromURL(raw string) string {
	u := strings.TrimSuffix(strings.TrimPrefix(raw, "file://"), "/")
	if decoded, err := url.PathUnescape(u); err == nil {
		u = decoded
	}
	if i := strings.LastIndexByte(u, '/'); i >= 0 {
		u = u[i+1:]
	}
	return u
}
