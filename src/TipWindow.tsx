// 详情预览窗(旧 panel.go 的 tip 窗):选中图片或超长文本时,在面板旁显示大图/全文。
// 第二个 <Window kind="panel">,focusable={false} activate={false},不抢键盘焦点。

import {
  computed,
  effect,
  Image,
  Scroll,
  signal,
  Text,
  View,
  type Accessor,
  type Point,
} from "nsh";
import { displays, Window, type WindowRef } from "nsh/desktop";
import type { ThemeColors } from "./theme";
import { computeTipPosition, TIP_HEIGHT, TIP_WIDTH, tipTextFromPayload } from "./tip";
import type { Entry, EntryPayload } from "./types";

export interface TipWindowProps {
  /** 当前应显示预览的选中条目;null 表示隐藏预览窗。 */
  target: Accessor<Entry | null>;
  /** 面板窗口 ref(读取位置/所在显示器)。 */
  panelWin: Accessor<WindowRef | null>;
  colors: Accessor<ThemeColors>;
  imageSrc: (entry: Entry) => string | null;
  loadPayload: (hash: string) => Promise<EntryPayload | null>;
}

export function TipWindow(props: TipWindowProps) {
  const tipWin = signal<WindowRef | null>(null);

  // 面板位置就绪后计算预览窗坐标;面板移动/换显示器时跟随
  const position = computed<Point | null>(() => {
    if (props.target() === null) return null;
    const panel = props.panelWin()?.state() ?? null;
    if (!panel || !panel.visible) return null;
    const display = panel.display ?? displays()[0] ?? null;
    if (!display) return null;
    return computeTipPosition(panel.bounds, display.visibleBounds);
  });

  // 目标存在且面板位置已知时才打开(避免先出现在错误位置)
  const visible = computed(() => props.target() !== null && position() !== null);

  // 已打开时位置变化(面板移动等)直接 setBounds
  effect(() => {
    const pos = position();
    if (!pos) return;
    tipWin()?.setBounds({ origin: pos });
  });

  return (
    <Window
      id="tip"
      kind="panel"
      title="ClipStack 预览"
      open={visible()}
      ref={(node) => tipWin.set(node)}
      defaultSize={{ width: TIP_WIDTH, height: TIP_HEIGHT }}
      defaultPosition={position() ?? "center"}
      frame="none"
      transparent={true}
      resizable={false}
      movable={false}
      focusable={false}
      activate={false}
      closeOnBlur={false}
      closeOnEscape={false}
      taskbar={false}
      workspaces="all"
    >
      <TipContent
        target={props.target}
        colors={props.colors}
        imageSrc={props.imageSrc}
        loadPayload={props.loadPayload}
      />
    </Window>
  );
}

function TipContent(props: {
  target: Accessor<Entry | null>;
  colors: Accessor<ThemeColors>;
  imageSrc: (entry: Entry) => string | null;
  loadPayload: (hash: string) => Promise<EntryPayload | null>;
}) {
  const text = signal("");
  const imageFailed = signal(false);

  const isImage = computed(() => props.target()?.kind === "image");
  const imageSrc = computed(() => {
    const entry = props.target();
    return entry !== null && entry.kind === "image" ? props.imageSrc(entry) : null;
  });

  // 文本条目:选中变化时异步取全文(截断到 20KiB);图片条目清空
  effect(() => {
    const entry = props.target();
    imageFailed.set(false);
    if (!entry || entry.kind !== "text") {
      text.set("");
      return;
    }
    let cancelled = false;
    props
      .loadPayload(entry.hash)
      .then((payload) => {
        if (!cancelled) text.set(tipTextFromPayload(payload));
      })
      .catch((err) => {
        if (!cancelled) {
          console.warn("读取预览文本失败:", err);
          text.set("");
        }
      });
    return () => {
      cancelled = true;
    };
  });

  return (
    <View
      windows={{ backdrop: { material: "blur" } }}
      macos={{ backdrop: { material: "hudWindow", blending: "behindWindow" } }}
      style={{
        flex: 1,
        padding: 14,
        borderRadius: 10,
        backgroundColor: props.colors().surface,
        borderWidth: 1,
        borderColor: props.colors().surfaceBorder,
      }}
    >
      <If when={isImage()} else={<TipTextBody text={text} colors={props.colors} />}>
        <If
          when={imageSrc() !== null && !imageFailed()}
          else={<Text style={{ fontSize: 13, color: props.colors().muted }}>图片(无法解码预览)</Text>}
        >
          <Image
            testID="tip-image"
            src={imageSrc() ?? ""}
            onError={() => imageFailed.set(true)}
            style={{ flex: 1, width: "100%", objectFit: "contain" }}
          />
        </If>
      </If>
    </View>
  );
}

function TipTextBody(props: { text: Accessor<string>; colors: Accessor<ThemeColors> }) {
  return (
    <Scroll style={{ flex: 1 }}>
      <Text
        testID="tip-text"
        style={{ fontSize: 13, color: props.colors().text, width: "100%" }}
      >
        {props.text()}
      </Text>
    </Scroll>
  );
}
