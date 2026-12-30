// 面板:顶部搜索 Input + 虚拟化 List + 键盘绑定。
// 由 <Window id="panel" kind="popup"> 承载,每次打开窗口树重建(Input autoFocus、列表回到顶部)。

import {
  effect,
  keymap,
  List,
  signal,
  Text,
  View,
  type Accessor,
  type ListRef,
  type Signal,
} from "nsh";
import { Input } from "nsh/base";
import { Row } from "./Row";
import type { ThemeColors } from "./theme";
import type { Entry } from "./types";

export interface PanelProps {
  /** 过滤后的列表(按 pinned/lastUsedAt 排序)。 */
  filtered: Accessor<Entry[]>;
  /** 搜索词 signal(受控输入 + Esc 清空)。 */
  query: Signal<string>;
  /** 选中条目的 hash。 */
  selected: Signal<string>;
  colors: Accessor<ThemeColors>;
  /** 图片条目的本地 src(行内缩略图用)。 */
  imageSrc: (entry: Entry) => string | null;
  onUse: (hash: string) => void;
  onDelete: (hash: string) => void;
  onClose: () => void;
}

export function Panel(props: PanelProps) {
  let listRef: ListRef | undefined;
  const now = signal(Date.now());
  // 当前视口内的行号范围(键盘移动选中项时用来决定要不要滚动)
  const viewable = { first: 0, last: 0, known: false };

  // 相对时间每 30s 刷新一次(窗口关闭时随 owner 清理)
  effect(() => {
    const id = setInterval(() => now.set(Date.now()), 30_000);
    return () => clearInterval(id);
  });

  // 打开/搜索词变化时列表滚回顶部
  effect(() => {
    props.query();
    listRef?.scrollToIndex({ index: 0, animated: false });
  });

  const move = (delta: number) => {
    const list = props.filtered();
    if (list.length === 0) return;
    const current = props.selected();
    let idx = list.findIndex((e) => e.hash === current);
    if (idx < 0) idx = 0;
    const next = Math.min(Math.max(idx + delta, 0), list.length - 1);
    const hash = list[next].hash;
    if (hash === current) return;
    props.selected.set(hash);
    if (viewable.known && (next < viewable.first || next > viewable.last)) {
      listRef?.scrollToIndex({
        index: next,
        animated: false,
        viewPosition: next < viewable.first ? 0 : 1,
      });
    }
  };

  const useSelected = () => {
    const hash = props.selected();
    if (hash !== "") props.onUse(hash);
  };

  const deleteSelected = () => {
    const hash = props.selected();
    if (hash !== "") props.onDelete(hash);
  };

  const pickN = (n: number) => {
    const entry = props.filtered()[n - 1];
    if (entry) props.onUse(entry.hash);
  };

  // Esc:搜索词非空先清空,否则关面板
  const onEscape = () => {
    if (props.query() !== "") props.query.set("");
    else props.onClose();
  };

  // 输入框聚焦时也必须生效 → when: "always"
  keymap.bind("up", () => move(-1), { when: "always", repeat: true });
  keymap.bind("down", () => move(1), { when: "always", repeat: true });
  keymap.bind("enter", useSelected, { when: "always" });
  keymap.bind("escape", onEscape, { when: "always" });
  keymap.bind("mod+backspace", deleteSelected, { when: "always" });
  for (let i = 1; i <= 9; i++) {
    keymap.bind(`mod+${i}`, () => pickN(i), { when: "always" });
  }

  return (
    <View
      // 系统材质放在根视图上(而不是 Window 的 backdrop):透明窗 + 窗口级 backdrop 在
      // Windows 上会给整个方形窗口铺 Acrylic(四角露出直角);视图级 blur 按 borderRadius 裁切。
      windows={{ backdrop: { material: "blur" } }}
      macos={{ backdrop: { material: "hudWindow", blending: "behindWindow" } }}
      style={{
        flex: 1,
        padding: 10,
        gap: 8,
        borderRadius: 12,
        backgroundColor: props.colors().surface,
        borderWidth: 1,
        borderColor: props.colors().surfaceBorder,
      }}
    >
      <Input
        testID="search"
        value={props.query()}
        onChange={({ value }) => props.query.set(value)}
        placeholder="搜索剪贴板历史"
        autoFocus
        autoCorrect={false}
        autoCapitalize="none"
        returnKeyType="search"
        style={{
          fontSize: 14,
          paddingHorizontal: 10,
          paddingVertical: 8,
          borderRadius: 8,
          color: props.colors().text,
          backgroundColor: props.colors().inputBg,
          borderWidth: 1,
          borderColor: props.colors().inputBorder,
          placeholderColor: props.colors().inputPlaceholder,
          caretColor: props.colors().text,
        }}
      />
      <List
        ref={(node) => {
          listRef = node;
        }}
        each={props.filtered()}
        keyExtractor={(e) => e.hash}
        estimatedItemSize={36}
        style={{ flex: 1 }}
        onViewableItemsChange={({ viewableItems }) => {
          const visible = viewableItems.filter((v) => v.isViewable);
          if (visible.length > 0) {
            let first = visible[0].index;
            let last = visible[0].index;
            for (const v of visible) {
              if (v.index < first) first = v.index;
              if (v.index > last) last = v.index;
            }
            viewable.first = first;
            viewable.last = last;
            viewable.known = true;
          } else {
            viewable.known = false;
          }
        }}
        empty={() => (
          <Text
            style={{
              fontSize: 13,
              color: props.colors().muted,
              textAlign: "center",
              paddingVertical: 24,
            }}
          >
            {props.query().trim() !== "" ? "没有匹配的剪贴板条目" : "暂无剪贴板历史"}
          </Text>
        )}
      >
        {(item) => (
          <Row
            entry={item}
            selectedHash={props.selected}
            colors={props.colors}
            now={now}
            imageSrc={props.imageSrc}
            onPress={() => {
              const hash = item().hash;
              props.selected.set(hash);
              props.onUse(hash);
            }}
          />
        )}
      </List>
    </View>
  );
}
