import { expect, open, test } from "nsh/test";
import { ClipStackNative } from "clipstack-native";
import { computePanelPosition } from "./src/anchor";
import { parseClipboardExtra, snapshotToContent } from "./src/clipboard";
import { filenameFromURL, relTime, truncate } from "./src/format";
import { filterEntries, HistoryStore, makeEntry, type Entry } from "./src/store";
import {
  computeTipPosition,
  shouldShowTip,
  tipTextFromPayload,
  truncateTipText,
  TIP_TEXT_MAX_BYTES,
  TIP_TRUNCATED_SUFFIX,
} from "./src/tip";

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

test("预览触发:图片或纯文本 rune 数 > 80", () => {
  const mk = (kind: Entry["kind"], preview: string): Entry => ({
    hash: "x",
    kind,
    preview,
    createdAt: 0,
    lastUsedAt: 0,
    useCount: 0,
    pinned: false,
    reps: [],
  });
  expect(shouldShowTip(mk("text", "a".repeat(80)))).toBe(false);
  expect(shouldShowTip(mk("text", "a".repeat(81)))).toBe(true);
  expect(shouldShowTip(mk("text", "字".repeat(81)))).toBe(true);
  expect(shouldShowTip(mk("image", "图片 10×10"))).toBe(true);
  expect(shouldShowTip(mk("html", "a".repeat(200)))).toBe(false);
  expect(shouldShowTip(mk("file_urls", "a".repeat(200)))).toBe(false);
});

test("预览全文:html 回退与 20KiB UTF-8 截断", () => {
  expect(tipTextFromPayload(null)).toBe("");
  expect(tipTextFromPayload({ text: "plain", html: "<b>plain</b>" })).toBe("plain");
  expect(tipTextFromPayload({ html: "<p>only html</p>" })).toBe("<p>only html</p>");
  expect(tipTextFromPayload({ text: "", html: "<p>fallback</p>" })).toBe("<p>fallback</p>");
  // 未超限:原样返回
  const exact = "a".repeat(TIP_TEXT_MAX_BYTES);
  expect(truncateTipText(exact)).toBe(exact);
  // 超限:截断 + 后缀
  const over = truncateTipText("a".repeat(TIP_TEXT_MAX_BYTES + 1));
  expect(over).toBe("a".repeat(TIP_TEXT_MAX_BYTES) + TIP_TRUNCATED_SUFFIX);
  // 多字节边界:20479 个 'a' + 3 字节汉字 → 汉字整个丢弃,不产生乱码
  const cjk = truncateTipText("a".repeat(TIP_TEXT_MAX_BYTES - 1) + "汉");
  expect(cjk).toBe("a".repeat(TIP_TEXT_MAX_BYTES - 1) + TIP_TRUNCATED_SUFFIX);
  expect(cjk.includes("\ufffd")).toBe(false);
});

test("预览窗定位:左侧优先、左侧放不下改右侧、clamp 到 visibleBounds", () => {
  const visible = { origin: { x: 0, y: 0 }, size: { width: 1920, height: 1080 } };
  const panel = (x: number, y: number) => ({ origin: { x, y }, size: { width: 480, height: 480 } });
  // 常规:左侧 12px、上缘 +16
  expect(computeTipPosition(panel(600, 300), visible)).toEqual({ x: 248, y: 316 });
  // 左侧放不下(x - 340 - 12 < 8)→ 右侧 面板x + 480 + 12
  expect(computeTipPosition(panel(100, 300), visible)).toEqual({ x: 592, y: 316 });
  // y 下越界 → clamp 到 1080 - 400 - 8 = 672
  expect(computeTipPosition(panel(600, 900), visible).y).toBe(672);
  // y 上越界 → clamp 到 8;x 右越界 → clamp 到 1920 - 340 - 8 = 1572
  expect(computeTipPosition(panel(1900, -100), visible)).toEqual({ x: 1548, y: 8 });
  // 窄屏:改放右侧后仍越界 → clamp 到 600 - 340 - 8 = 252
  const narrow = { origin: { x: 0, y: 0 }, size: { width: 600, height: 1080 } };
  expect(computeTipPosition(panel(5, 300), narrow)).toEqual({ x: 252, y: 316 });
  // 副屏负坐标(可见区 x: -1920..0)
  const second = { origin: { x: -1920, y: 0 }, size: { width: 1920, height: 1080 } };
  expect(computeTipPosition(panel(-1000, 100), second)).toEqual({ x: -1352, y: 116 });
  expect(computeTipPosition(panel(-1800, 100), second)).toEqual({ x: -1308, y: 116 });
});

test("HistoryStore.imageSrc:按 hash 缓存 blob 的 file: URL", () => {
  // 断言依赖 Windows 风格路径(C:/data)与 pathToFileURL 绑定,headless iOS 无该绑定,
  // 实现走 catch 退化 src=path 断言必挂。test() 不收 platform 参数,按平台守卫跳过,
  // 与窗口用例显式 platform:"windows" 的惯例对齐。
  if (process.platform !== "windows") return;
  const store = new HistoryStore("C:/data");
  const img: Entry = {
    hash: "abc",
    kind: "image",
    preview: "图片 1×1",
    createdAt: 0,
    lastUsedAt: 0,
    useCount: 0,
    pinned: false,
    reps: [{ f: "public.png", size: 1 }],
  };
  const src = store.imageSrc(img);
  expect(src?.startsWith("file:///")).toBe(true);
  expect(src?.endsWith("/abc.png")).toBe(true);
  expect(store.imageSrc(img)).toBe(src); // 同 hash 复用缓存
  expect(store.imageSrc({ ...img, kind: "text", reps: [] })).toBeNull();
});

test("clipboard_extra 解析与文本+HTML 多表示", () => {
  expect(parseClipboardExtra('{"html":"<b>x</b>","concealed":false}')).toEqual({
    html: "<b>x</b>",
    concealed: false,
  });
  expect(parseClipboardExtra('{"html":null,"concealed":true}')).toEqual({ html: null, concealed: true });
  expect(parseClipboardExtra('{"html":123}')).toEqual({ html: null, concealed: false });
  expect(parseClipboardExtra("null")).toEqual({ html: null, concealed: false });

  const both = snapshotToContent({ kind: "text", text: "hello", html: "<b>hello</b>" });
  expect(both?.kind).toBe("text");
  expect(both?.reps.map((r) => r.f)).toEqual(["public.utf8-plain-text", "public.html"]);
  expect(makeEntry(both!).entry.preview).toBe("hello");
  expect(makeEntry(both!).entry.reps).toHaveLength(2);

  const htmlOnly = snapshotToContent({ kind: "html", html: "<p>only</p>" });
  expect(htmlOnly?.kind).toBe("html");
  expect(htmlOnly?.reps.map((r) => r.f)).toEqual(["public.html"]);
  // 空白文本 + HTML 归为 html 条目
  const fallback = snapshotToContent({ kind: "text", text: "   ", html: "<p>x</p>" });
  expect(fallback?.kind).toBe("html");
  expect(snapshotToContent({ kind: "text", text: " ", html: "  " })).toBeNull();
});

test("面板锚定:光标偏移、visibleBounds clamp 与多显示器", () => {
  const visible = { origin: { x: 0, y: 0 }, size: { width: 1920, height: 1080 } };
  const primary = { bounds: visible, visibleBounds: visible, primary: true };
  // 无锚点 → 居中
  expect(computePanelPosition(null, [primary])).toBe("center");
  // px = x - 80, py = y + 10
  expect(computePanelPosition({ x: 500, y: 300 }, [primary])).toEqual({ x: 420, y: 310 });
  // 左上越界 → x 夹到 8;y 的 y+10=10 未越界
  expect(computePanelPosition({ x: 10, y: 0 }, [primary])).toEqual({ x: 8, y: 10 });
  // 右下越界 → 1920-480-8, 1080-480-8
  expect(computePanelPosition({ x: 1900, y: 1070 }, [primary])).toEqual({ x: 1432, y: 592 });
  // 任务栏占用底部 40px:按 visibleBounds 夹
  const withTaskbar = {
    bounds: visible,
    visibleBounds: { origin: { x: 0, y: 0 }, size: { width: 1920, height: 1040 } },
    primary: true,
  };
  expect(computePanelPosition({ x: 500, y: 1070 }, [withTaskbar])).toEqual({ x: 420, y: 552 });
  // 右侧副屏(point 原点在主屏 1.5x 的 1706.67 处)
  const right = {
    bounds: { origin: { x: 1706.6667, y: 0 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: 1706.6667, y: 0 }, size: { width: 1920, height: 1080 } },
    primary: false,
  };
  expect(computePanelPosition({ x: 2000, y: 100 }, [primary, right])).toEqual({ x: 1920, y: 110 });
  // 左侧副屏负坐标
  const left = {
    bounds: { origin: { x: -1920, y: 0 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: -1920, y: 0 }, size: { width: 1920, height: 1080 } },
    primary: false,
  };
  expect(computePanelPosition({ x: -1000, y: 100 }, [primary, left])).toEqual({ x: -1080, y: 110 });
  expect(computePanelPosition({ x: -1915, y: 0 }, [primary, left])).toEqual({ x: -1912, y: 10 });
});

test("clipstack-native 扩展可调用", () => {
  const extra = parseClipboardExtra(ClipStackNative.clipboardExtra());
  expect(extra.html === null || typeof extra.html === "string").toBe(true);
  expect(typeof extra.concealed).toBe("boolean");
  expect(typeof ClipStackNative.clipboardSeq()).toBe("number");
  const cursor = ClipStackNative.cursorPosition();
  if (cursor !== null) {
    expect(cursor).toHaveLength(2);
    expect(Number.isFinite(cursor[0])).toBe(true);
    expect(Number.isFinite(cursor[1])).toBe(true);
  }
  const caret = ClipStackNative.caretPosition();
  if (caret !== null) {
    expect(caret).toHaveLength(2);
  }
});

test("defaultPosition 在打开那一刻取值(先定位再显示)", async () => {
  const app = await open("./tests/anchor-harness.tsx", {
    platform: "windows",
    width: 1920,
    height: 1080,
  });
  expect(app.windowIds()).not.toContain("panel");
  await app.press("id:open-a");
  await app.waitUntil(() => app.windowIds().includes("panel"));
  expect(app.window("panel").state()?.bounds.origin).toEqual({ x: 400, y: 200 });

  await app.press("id:close-panel");
  await app.waitUntil(() => !app.windowIds().includes("panel"));

  await app.press("id:open-b");
  await app.waitUntil(() => app.windowIds().includes("panel"));
  // 1920×1080 视口居中:(1920-480)/2=720, (1080-480)/2=300
  expect(app.window("panel").state()?.bounds.origin).toEqual({ x: 720, y: 300 });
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

test("图片条目行内缩略图:仅图片行渲染 40×40 Image", async () => {
  const app = await open("./tests/panel-harness.tsx", { platform: "windows" });
  expect(app.shows("id:thumb-h3")).toBe(true);
  expect(app.shows("id:thumb-h1")).toBe(false);
  expect(app.shows("id:thumb-h4")).toBe(false);
});

test("详情预览窗:图片/长文本触发,不抢焦点,随选中与面板关闭", async () => {
  const app = await open("./tests/panel-harness.tsx", {
    platform: "windows",
    width: 1920,
    height: 1080,
  });
  expect(app.windowIds()).toContain("panel");
  expect(app.windowIds()).not.toContain("tip"); // h1 短文本不触发

  await app.keyboard.press("down"); // h2 html:不触发
  expect(app.windowIds()).not.toContain("tip");

  await app.keyboard.press("down"); // h3 图片:打开预览窗
  await app.waitUntil(() => app.windowIds().includes("tip"));
  expect(app.window("panel").state()?.focused).toBe(true);
  expect(app.window("tip").state()?.focused).toBe(false);
  // 面板 600,300 480×480;屏幕 1920×1080 → 左侧 x=248, y=316
  expect(app.window("tip").state()?.bounds.origin).toEqual({ x: 248, y: 316 });
  expect(app.shows("id:tip-image")).toBe(true);

  await app.keyboard.press("down"); // h4 文件:不触发,预览窗关闭
  await app.waitUntil(() => !app.windowIds().includes("tip"));

  await app.keyboard.press("down"); // h5 长文本:打开预览窗显示全文
  await app.waitUntil(() => app.windowIds().includes("tip"));
  await app.waitUntil(() => app.shows("id:tip-text"));
  expect(app.texts("id:tip-text").join("")).toContain("第二行内容");
  expect(app.window("panel").state()?.focused).toBe(true);
  expect(app.window("tip").state()?.focused).toBe(false);

  await app.keyboard.press("escape"); // 搜索词为空 → 关面板
  await app.waitUntil(() => !app.windowIds().includes("panel"));
  expect(app.windowIds()).not.toContain("tip");
});
