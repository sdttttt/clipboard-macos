// ClipStack — 剪贴板历史工具,nsh TSX 重写版。
// 菜单栏/托盘常驻,全局热键 Alt+V 呼出弹出面板,剪贴板变更自动入库,搜索历史并写回剪贴板。

import { colorScheme, computed, effect, keymap, mount, signal, untracked } from "nsh";
import { Application, GlobalShortcut, Tray, Window, displays, type WindowRef } from "nsh/desktop";
import { ClipStackNative } from "clipstack-native";
import trayIcon from "./assets/tray.svg";
import { computePanelPosition, type PanelPosition } from "./src/anchor";
import {
  CLIPBOARD_POLL_INTERVAL_MS,
  NativeClipboardSource,
  PollingClipboardSource,
  snapshotToNewEntry,
  startClipboardWatch,
  writeEntryToClipboard,
  type ClipboardSource,
} from "./src/clipboard";
import { Panel } from "./src/Panel";
import {
  defaultHistoryDir,
  filterEntries,
  HistoryStore,
  ItemTooLargeError,
  type Entry,
  type EntryPayload,
} from "./src/store";
import { DARK_THEME, LIGHT_THEME } from "./src/theme";
import { shouldShowTip } from "./src/tip";
import { TipWindow } from "./src/TipWindow";

function App() {
  const entries = signal<Entry[]>([]);
  const query = signal("");
  const selected = signal("");
  const panelOpen = signal(false);
  const panelWin = signal<WindowRef | null>(null);
  const panelPos = signal<PanelPosition>("center");
  const colors = computed(() => (colorScheme() === "dark" ? DARK_THEME : LIGHT_THEME));

  const store = new HistoryStore(defaultHistoryDir());
  // Windows/macOS 用原生剪贴板序号(ext);其它平台 ext 暂为占位,回退纯 TSX 轮询
  const source: ClipboardSource =
    process.platform === "windows" || process.platform === "darwin"
      ? new NativeClipboardSource()
      : new PollingClipboardSource();
  const filtered = computed(() => filterEntries(entries(), query()));

  const imageSrc = (entry: Entry) => store.imageSrc(entry);
  const loadPayload = (hash: string): Promise<EntryPayload | null> => store.loadPayload(hash);

  // 详情预览窗目标:面板打开且选中条目为图片或超长文本时显示;面板关闭(含失焦)即隐藏
  const tipTarget = computed<Entry | null>(() => {
    if (!panelOpen()) return null;
    const current = selected();
    const entry = entries().find((e) => e.hash === current);
    if (!entry) return null;
    return shouldShowTip(entry) ? entry : null;
  });

  // 选中跟随过滤结果:选中项被滤掉时回落到第一条,列表为空清空选中
  effect(() => {
    const list = filtered();
    const current = untracked(selected);
    if (list.length === 0) {
      if (current !== "") selected.set("");
    } else if (!list.some((e) => e.hash === current)) {
      selected.set(list[0].hash);
    }
  });

  const closePanel = () => panelOpen.set(false);

  // 光标锚点:caret 优先 → cursor;都取不到返回 null(回退居中)
  const currentAnchor = (): { x: number; y: number } | null => {
    try {
      const caret = ClipStackNative.caretPosition();
      if (caret !== null && caret.length === 2) return { x: caret[0], y: caret[1] };
      const cursor = ClipStackNative.cursorPosition();
      if (cursor !== null && cursor.length === 2) return { x: cursor[0], y: cursor[1] };
    } catch (err) {
      console.warn("读取光标位置失败:", err);
    }
    return null;
  };

  const openPanel = () => {
    // 先算位置再打开:Window 的 defaultPosition 在打开那一刻取值,不闪
    panelPos.set(computePanelPosition(currentAnchor(), displays()));
    const list = filtered();
    selected.set(list.length > 0 ? list[0].hash : "");
    panelOpen.set(true);
  };

  const togglePanel = () => {
    if (panelOpen()) closePanel();
    else openPanel();
  };

  const removeEntry = async (hash: string) => {
    try {
      entries.set(await store.delete(hash));
    } catch (err) {
      console.warn("删除条目失败:", err);
    }
  };

  // 激活条目:写回剪贴板 → bump → 隐藏面板(不模拟 Ctrl+V,粘贴由用户手动完成)
  const useEntry = async (hash: string) => {
    const entry = entries().find((e) => e.hash === hash);
    if (entry) {
      try {
        const payload = await store.loadPayload(hash);
        if (!payload) {
          console.warn("无法读取条目内容:", hash);
        } else {
          const written = await writeEntryToClipboard(entry, payload);
          if (written) await source.resync();
        }
        entries.set(await store.bump(hash));
      } catch (err) {
        console.warn("使用条目失败:", err);
      }
    }
    closePanel();
  };

  // 初始加载历史 + 启动剪贴板轮询(先建立基线,之后有变化才入库)
  let stopWatch: (() => void) | null = null;
  store
    .load()
    .then((list) => {
      entries.set(list);
      if (!store.persistent) console.warn("无 dataDir,历史仅保存在内存");
      stopWatch = startClipboardWatch(
        source,
        async (snapshot) => {
          let built;
          try {
            built = snapshotToNewEntry(snapshot);
          } catch (err) {
            console.warn("构造条目失败:", err);
            return;
          }
          if (!built) return;
          try {
            entries.set(await store.insertOrBump(built));
          } catch (err) {
            if (err instanceof ItemTooLargeError) console.warn("内容过大,不入库:", err.message);
            else console.warn("入库失败:", err);
          }
        },
        CLIPBOARD_POLL_INTERVAL_MS,
      );
    })
    .catch((err) => console.warn("打开历史库失败:", err));

  Application.on("quit", () => {
    stopWatch?.();
    stopWatch = null;
  });

  Tray.set({
    icon: trayIcon,
    tooltip: `ClipStack — 剪贴板历史(${keymap.label("alt+v")})`,
    onClick: togglePanel,
    menu: [
      { label: "显示面板", shortcut: "alt+v", onSelect: togglePanel },
      { type: "separator" },
      { label: "退出 ClipStack", onSelect: () => Application.quit() },
    ],
  });

  GlobalShortcut.register("alt+v", togglePanel)
    .then((ok) => {
      if (!ok) console.warn("注册全局热键失败: alt+v 已被占用或不可用");
    })
    .catch((err) => console.warn("注册全局热键失败:", err));

  return (
    <>
      <Window
        id="panel"
        kind="popup"
        title="ClipStack"
        ref={(node) => panelWin.set(node)}
        open={panelOpen()}
        onOpenChange={({ open }) => panelOpen.set(open)}
        defaultSize={{ width: 480, height: 480 }}
        defaultPosition={panelPos()}
        transparent={true}
        taskbar={false}
        workspaces="all"
        focusable={true}
        activate={true}
        closeOnBlur={true}
        // Esc 由 Panel 的 keymap 接管:搜索词非空先清空,为空才关面板
        closeOnEscape={false}
      >
        <Panel
          filtered={filtered}
          query={query}
          selected={selected}
          colors={colors}
          imageSrc={imageSrc}
          onUse={(hash) => {
            void useEntry(hash);
          }}
          onDelete={(hash) => {
            void removeEntry(hash);
          }}
          onClose={closePanel}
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

mount(App);
