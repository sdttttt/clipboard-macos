package store

import (
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func tmpStore(t *testing.T) *Store {
	t.Helper()
	s, err := Open(filepath.Join(t.TempDir(), "history.bolt"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { s.Close() })
	return s
}

func textEntry(t *testing.T, text string) *Entry {
	t.Helper()
	e, err := NewEntry(KindText, []Rep{{Format: "public.utf8-plain-text", Data: []byte(text)}})
	if err != nil {
		t.Fatal(err)
	}
	return e
}

func TestInsertBumpDedup(t *testing.T) {
	s := tmpStore(t)

	if _, err := s.InsertOrBump(textEntry(t, "hello")); err != nil {
		t.Fatal(err)
	}
	time.Sleep(2 * time.Millisecond)
	items, err := s.InsertOrBump(textEntry(t, "world"))
	if err != nil {
		t.Fatal(err)
	}
	if len(items) != 2 || items[0].Preview != "world" {
		t.Fatalf("want world first, got %+v", items)
	}

	// 同内容再入库:去重 bump,不新增
	e := textEntry(t, "hello")
	e.LastUsedAt = time.Now().UnixMilli()
	items, err = s.InsertOrBump(e)
	if err != nil {
		t.Fatal(err)
	}
	if len(items) != 2 {
		t.Fatalf("dedup failed: %d items", len(items))
	}
	if items[0].Preview != "hello" || items[0].UseCount != 1 || items[0].CreatedAt == items[0].LastUsedAt {
		t.Fatalf("bump semantics wrong: %+v", items[0])
	}
}

func TestPinnedOrderAndEviction(t *testing.T) {
	s := tmpStore(t)
	for i := 0; i < 5; i++ {
		time.Sleep(2 * time.Millisecond)
		if _, err := s.InsertOrBump(textEntry(t, strings.Repeat("x", 1)+string(rune('a'+i)))); err != nil {
			t.Fatal(err)
		}
	}
	// 置顶最旧的一条
	items, _ := s.All()
	oldest := items[len(items)-1]
	if _, err := s.SetPinned(oldest.Hash, true); err != nil {
		t.Fatal(err)
	}
	items, _ = s.All()
	if !items[0].Pinned {
		t.Fatal("pinned not first")
	}

	// 灌满并超限:pinned 保留,最旧的非 pinned 被淘汰
	for i := 0; i < MaxItems; i++ {
		time.Sleep(1 * time.Millisecond)
		if _, err := s.InsertOrBump(textEntry(t, time.Now().Format("150405.000000")+string(rune('a'+i%26))+string(rune('a'+i/26)))); err != nil {
			t.Fatal(err)
		}
	}
	items, _ = s.All()
	if len(items) != MaxItems {
		t.Fatalf("eviction failed: %d items", len(items))
	}
	for _, e := range items {
		if e.Hash == oldest.Hash && !e.Pinned {
			t.Fatal("pinned entry was evicted")
		}
	}
}

func TestDelete(t *testing.T) {
	s := tmpStore(t)
	e := textEntry(t, "gone")
	if _, err := s.InsertOrBump(e); err != nil {
		t.Fatal(err)
	}
	items, err := s.Delete(e.Hash)
	if err != nil {
		t.Fatal(err)
	}
	if len(items) != 0 {
		t.Fatalf("delete failed: %d left", len(items))
	}
}

func TestPreviewAndHelpers(t *testing.T) {
	if got := makePreview(KindText, []Rep{{"public.utf8-plain-text", []byte(strings.Repeat("好", 300))}}); len([]rune(got)) != PreviewMaxChars+1 || !strings.HasSuffix(got, "…") {
		t.Fatalf("truncate wrong: %d runes", len([]rune(got)))
	}
	png := make([]byte, 24)
	copy(png[12:16], "IHDR")
	png[19], png[23] = 5, 9 // 宽高大端低字节
	if w, h, ok := pngDimensions(png); !ok || w != 5 || h != 9 {
		t.Fatalf("png dims wrong: %d %d %v", w, h, ok)
	}
	if got := filenameFromURL("file:///Users/kms/Downloads/a%20b.png"); got != "a b.png" {
		t.Fatalf("filename wrong: %q", got)
	}
}

func TestTooLarge(t *testing.T) {
	_, err := NewEntry(KindText, []Rep{{"public.utf8-plain-text", make([]byte, MaxItemBytes+1)}})
	if err != ErrTooLarge {
		t.Fatalf("want ErrTooLarge, got %v", err)
	}
}
