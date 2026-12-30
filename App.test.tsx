import { expect, open, test } from "nsh/test";
import { filenameFromURL, relTime, truncate } from "./src/format";
import { filterEntries, HistoryStore, makeEntry, type Entry } from "./src/store";

test("relTime 文案与旧版一致", () => {
  const now = 1_700_000_000_000;
  expect(relTime(now - 10_000, now)).toBe("刚刚");
  expect(relTime(now - 3 * 60_000, now)).toBe("3 分钟前");
  expect(relTime(now - 2 * 3_600_000, now)).toBe("2 小时前");
  expect(relTime(now - 3 * 86_400_000, now)).toBe("3 天前");
  const old = now - 10 * 86_400_000;
  const d = new Date(old);
  const expected = `${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  expect(relTime(old, now)).toBe(expected);
});

test("truncate 按码点截断并追加省略号", () => {
  expect(truncate("你好世界", 2)).toBe("你好…");
  expect(truncate("你好", 2)).toBe("你好");
  expect(Array.from(truncate("a".repeat(201), 200)).length).toBe(201);
  expect(filenameFromURL("file:///C:/Users/me/a%20b/report.pdf")).toBe("report.pdf");
});

test("makeEntry:sha256 去重与预览", () => {
  const encoder = new TextEncoder();
  const a = makeEntry({ kind: "text", reps: [{ f: "public.utf8-plain-text", data: encoder.encode("hello") }] });
  const b = makeEntry({ kind: "text", reps: [{ f: "public.utf8-plain-text", data: encoder.encode("hello") }] });
  const c = makeEntry({ kind: "text", reps: [{ f: "public.utf8-plain-text", data: encoder.encode("world") }] });
  expect(a.entry.hash).toHaveLength(64);
  expect(a.entry.hash).toBe(b.entry.hash);
  expect(a.entry.hash).not.toBe(c.entry.hash);
  expect(a.entry.preview).toBe("hello");
  expect(a.entry.useCount).toBe(0);
  expect(a.entry.reps).toEqual([{ f: "public.utf8-plain-text", size: 5 }]);
});

test("filterEntries:大小写不敏感子串匹配 preview", () => {
  const now = Date.now();
  const list: Entry[] = [
    { hash: "a", kind: "text", preview: "Hello World", createdAt: now, lastUsedAt: now, useCount: 0, pinned: false, reps: [] },
    { hash: "b", kind: "text", preview: "foo bar", createdAt: now, lastUsedAt: now, useCount: 0, pinned: false, reps: [] },
  ];
  expect(filterEntries(list, "hello").map((e) => e.hash)).toEqual(["a"]);
  expect(filterEntries(list, "  BAR ").map((e) => e.hash)).toEqual(["b"]);
  expect(filterEntries(list, "").map((e) => e.hash)).toEqual(["a", "b"]);
  expect(filterEntries(list, "zzz")).toEqual([]);
});

test("HistoryStore:去重 bump、pinned 优先排序、删除与 500 条淘汰", async () => {
  const encoder = new TextEncoder();
  const text = (s: string, now?: number) =>
    makeEntry({ kind: "text", reps: [{ f: "public.utf8-plain-text", data: encoder.encode(s) }] }, now);

  // 内存库(dir=null)验证语义
  const store = new HistoryStore(null);
  await store.insertOrBump(text("a", 1000));
  await store.insertOrBump(text("b", 2000));
  // 再存 "a":hash 命中 → 只 bump,useCount+1、lastUsedAt 刷新、置顶到首
  await store.insertOrBump(text("a", 3000));
  let list = store.all();
  expect(list.map((e) => e.preview)).toEqual(["a", "b"]);
  expect(list[0].useCount).toBe(1);
  expect(list[0].createdAt).toBe(1000);
  expect(list[0].lastUsedAt).toBeGreaterThan(1000);

  // pinned 优先,组内按 lastUsedAt 降序
  await store.setPinned(list[1].hash, true);
  list = store.all();
  expect(list.map((e) => e.preview)).toEqual(["b", "a"]);

  // 删除
  const items = await store.delete(list[1].hash);
  expect(items.map((e) => e.preview)).toEqual(["b"]);

  // 500 条上限:pinned 不淘汰,淘汰最旧的非 pinned
  const cap = new HistoryStore(null);
  for (let i = 0; i < 500; i++) await cap.insertOrBump(text(`item${i}`, 1000 + i));
  const oldest = cap.all().find((e) => e.preview === "item0")!;
  await cap.setPinned(oldest.hash, true);
  await cap.insertOrBump(text("item500", 2000));
  list = cap.all();
  expect(list.length).toBe(500);
  expect(list[0].preview).toBe("item0"); // pinned 置顶且不被淘汰
  expect(list.some((e) => e.preview === "item1")).toBe(false); // 最旧非 pinned 被淘汰
  expect(list.some((e) => e.preview === "item500")).toBe(true);
});

test("面板:输入框聚焦时键盘导航/过滤回落/Esc 清空再关闭", async () => {
  const app = await open("./tests/panel-harness.tsx", { platform: "windows" });
  expect(app.texts()).toContain("Hello clipboard");
  expect(app.texts()).toContain("图片 800×600");
  expect(app.accessibility("id:row-h1")?.selected).toBe(true);

  // 箭头移动选中项
  await app.keyboard.press("down");
  expect(app.accessibility("id:row-h2")?.selected).toBe(true);
  await app.keyboard.press("up");
  expect(app.accessibility("id:row-h1")?.selected).toBe(true);

  // 输入框聚焦时输入搜索词:只留匹配项,选中项被滤掉回落到第一条
  await app.type("id:search", "rich");
  expect(app.value("id:search")).toBe("rich");
  expect(app.shows("text:<p>Rich text</p>")).toBe(true);
  expect(app.shows("text:Hello clipboard")).toBe(false);
  expect(app.accessibility("id:row-h2")?.selected).toBe(true);

  // 输入框仍聚焦:Esc 先清空搜索词,面板不关
  await app.keyboard.press("escape");
  expect(app.value("id:search")).toBe("");
  expect(app.windowIds()).toContain("panel");
  expect(app.shows("text:Hello clipboard")).toBe(true);

  // 搜索词为空时再按 Esc 关闭面板
  await app.keyboard.press("escape");
  expect(app.windowIds()).not.toContain("panel");
});

test("面板:Enter 激活选中项、mod+1..9 直选、mod+backspace 删除", async () => {
  const app = await open("./tests/panel-harness.tsx", { platform: "windows" });

  // mod+backspace 删除选中项(h2),选中回落到第一条 h1
  await app.keyboard.press("down");
  expect(app.accessibility("id:row-h2")?.selected).toBe(true);
  await app.keyboard.press("mod+backspace");
  await app.waitUntil(() => app.storage().deleted === "h2");
  expect(app.shows("text:<p>Rich text</p>")).toBe(false);
  expect(app.accessibility("id:row-h1")?.selected).toBe(true);

  // Enter 激活选中项:面板关闭,记录 used=h1
  await app.keyboard.press("enter");
  await app.waitUntil(() => app.storage().used === "h1");
  expect(app.windowIds()).not.toContain("panel");

  // mod+2 直选第 2 条(h2)
  const app2 = await open("./tests/panel-harness.tsx", { platform: "windows" });
  await app2.keyboard.press("mod+2");
  await app2.waitUntil(() => app2.storage().used === "h2");
  expect(app2.windowIds()).not.toContain("panel");
});
