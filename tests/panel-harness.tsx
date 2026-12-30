// 测试用面板载体:把真实的 Panel 挂到 popup 窗口里,喂入假数据,记录 onUse/onDelete 结果。
// 不是应用入口(不被 App.tsx 引用),只给 nsh test 的 open() 用。

import { colorScheme, computed, effect, mount, signal, untracked, Storage } from "nsh";
import { Window } from "nsh/desktop";
import { Panel } from "../src/Panel";
import { filterEntries, type Entry } from "../src/store";
import { DARK_THEME, LIGHT_THEME } from "../src/theme";

const base = 1_700_000_000_000;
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
    reps: [],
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
];

function Harness() {
  const entries = signal<Entry[]>(fixtures);
  const query = signal("");
  const selected = signal("h1");
  const open = signal(true);
  const colors = computed(() => (colorScheme() === "dark" ? DARK_THEME : LIGHT_THEME));
  const filtered = computed(() => filterEntries(entries(), query()));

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
    <Window
      id="panel"
      kind="popup"
      title="ClipStack Panel Harness"
      open={open()}
      onOpenChange={({ open: nowOpen }) => open.set(nowOpen)}
      defaultSize={{ width: 480, height: 480 }}
      closeOnEscape={false}
    >
      <Panel
        filtered={filtered}
        query={query}
        selected={selected}
        colors={colors}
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
  );
}

mount(Harness);
