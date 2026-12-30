// 测试用面板载体:把真实的 Panel + TipWindow 挂到两个窗口里,喂入假数据,记录 onUse/onDelete 结果。
// 不是应用入口(不被 App.tsx 引用),只给 nsh test 的 open() 用。

import {
  colorScheme,
  computed,
  effect,
  mount,
  signal,
  Storage,
  untracked,
} from "nsh";
import { Window, type WindowRef } from "nsh/desktop";
import { Panel } from "../src/Panel";
import { filterEntries, type Entry, type EntryPayload } from "../src/store";
import { shouldShowTip } from "../src/tip";
import { TipWindow } from "../src/TipWindow";
import { DARK_THEME, LIGHT_THEME } from "../src/theme";

const base = 1_700_000_000_000;
const LONG_TEXT =
  "这是一段超过八十个字符的长文本,用来触发详情预览窗。".repeat(4) + "\n第二行内容,用于验证全文读取。";

const fixtures: Entry[] = [
  {
    hash: "h1",
    kind: "text",
    preview: "Hello clipboard",
    createdAt: base - 600_000,
    lastUsedAt: base - 5_000,
    useCount: 0,
    pinned: false,
    reps: [],
  },
  {
    hash: "h2",
    kind: "html",
    preview: "<p>Rich text</p>",
    createdAt: base - 500_000,
    lastUsedAt: base - 60_000,
    useCount: 1,
    pinned: false,
    reps: [],
  },
  {
    hash: "h3",
    kind: "image",
    preview: "图片 800×600",
    createdAt: base - 400_000,
    lastUsedAt: base - 3_600_000,
    useCount: 0,
    pinned: false,
    reps: [{ f: "public.png", size: 1234 }],
  },
  {
    hash: "h4",
    kind: "file_urls",
    preview: "report.pdf, notes.txt",
    createdAt: base - 300_000,
    lastUsedAt: base - 86_400_000,
    useCount: 2,
    pinned: false,
    reps: [],
  },
  {
    hash: "h5",
    kind: "text",
    preview: LONG_TEXT.slice(0, 120),
    createdAt: base - 200_000,
    lastUsedAt: base - 2 * 86_400_000,
    useCount: 0,
    pinned: false,
    reps: [{ f: "public.utf8-plain-text", size: LONG_TEXT.length }],
  },
];

const payloads: Record<string, EntryPayload> = {
  h1: { text: "Hello clipboard" },
  h5: { text: LONG_TEXT },
};

function Harness() {
  const entries = signal<Entry[]>(fixtures);
  const query = signal("");
  const selected = signal("h1");
  const open = signal(true);
  const panelWin = signal<WindowRef | null>(null);
  const colors = computed(() => (colorScheme() === "dark" ? DARK_THEME : LIGHT_THEME));
  const filtered = computed(() => filterEntries(entries(), query()));

  // data: URL 不需 fs.read 授权(headless 不实际解码图片)
  const imageSrc = (entry: Entry) =>
    entry.kind === "image" ? "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==" : null;
  const loadPayload = async (hash: string): Promise<EntryPayload | null> => payloads[hash] ?? null;

  const tipTarget = computed<Entry | null>(() => {
    if (!open()) return null;
    const current = selected();
    const entry = entries().find((e) => e.hash === current);
    return entry !== undefined && shouldShowTip(entry) ? entry : null;
  });

  effect(() => {
    const list = filtered();
    const current = untracked(selected);
    if (list.length === 0) {
      if (current !== "") selected.set("");
    } else if (!list.some((e) => e.hash === current)) {
      selected.set(list[0].hash);
    }
  });

  return (
    <>
      <Window
        id="panel"
        kind="popup"
        title="ClipStack Panel Harness"
        ref={(node) => panelWin.set(node)}
        open={open()}
        onOpenChange={({ open: nowOpen }) => open.set(nowOpen)}
        defaultSize={{ width: 480, height: 480 }}
        defaultPosition={{ x: 600, y: 300 }}
        closeOnEscape={false}
      >
        <Panel
          filtered={filtered}
          query={query}
          selected={selected}
          colors={colors}
          imageSrc={imageSrc}
          onUse={(hash) => {
            void Storage.setItem("used", hash);
            open.set(false);
          }}
          onDelete={(hash) => {
            entries.update((list) => list.filter((e) => e.hash !== hash));
            void Storage.setItem("deleted", hash);
          }}
          onClose={() => open.set(false)}
        />
      </Window>
      <TipWindow
        target={tipTarget}
        panelWin={panelWin}
        colors={colors}
        imageSrc={imageSrc}
        loadPayload={loadPayload}
      />
    </>
  );
}

mount(Harness);
