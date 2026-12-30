// 列表行:可选 40×40 缩略图 + kind 徽标 + 预览(单行省略) + 相对时间;选中高亮用背景色。
// 列表单元格会被复用:所有随行变化的值 (props.entry()) 都在使用处读取,不提前拷贝。

import { computed, Image, Text, View, type Accessor } from "nsh";
import { kindLabel, relTime } from "./format";
import type { ThemeColors } from "./theme";
import type { Entry } from "./types";

export interface RowProps {
  /** 当前单元格对应的条目(复用后会变)。 */
  entry: () => Entry;
  /** 当前选中条目的 hash。 */
  selectedHash: Accessor<string>;
  colors: Accessor<ThemeColors>;
  /** 当前时间(epoch ms),用于相对时间刷新。 */
  now: Accessor<number>;
  /** 图片条目的本地 src(缩略图用),非图片或不可用返回 null。 */
  imageSrc: (entry: Entry) => string | null;
  onPress: () => void;
}

export function Row(props: RowProps) {
  const isSelected = () => props.selectedHash() === props.entry().hash;
  // 单元格复用:entry() 变时缩略图 src 跟着变;非图片条目为 null 不渲染
  const thumbSrc = computed(() => {
    const entry = props.entry();
    return entry.kind === "image" ? props.imageSrc(entry) : null;
  });
  return (
    <View
      testID={`row-${props.entry().hash}`}
      role="option"
      accessibilityState={{ selected: isSelected() }}
      onPress={props.onPress}
      style={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        paddingHorizontal: 10,
        paddingVertical: 7,
        borderRadius: 6,
        backgroundColor: isSelected() ? props.colors().selectedBg : "transparent",
      }}
    >
      <If when={thumbSrc()}>
        {(src) => (
          <Image
            testID={`thumb-${props.entry().hash}`}
            src={src()}
            style={{
              width: 40,
              height: 40,
              borderRadius: 6,
              flexShrink: 0,
              objectFit: "cover",
            }}
          />
        )}
      </If>
      <Text
        style={{
          numberOfLines: 1,
          fontSize: 10,
          color: props.colors().badgeText,
          backgroundColor: props.colors().badgeBg,
          borderRadius: 4,
          paddingHorizontal: 5,
          paddingVertical: 2,
          flexShrink: 0,
        }}
      >
        {kindLabel(props.entry().kind)}
      </Text>
      <Text
        style={{
          numberOfLines: 1,
          textOverflow: "ellipsis",
          flex: 1,
          fontSize: 13,
          color: props.colors().text,
        }}
      >
        {props.entry().preview}
      </Text>
      <Text
        style={{
          numberOfLines: 1,
          fontSize: 11,
          color: props.colors().muted,
          flexShrink: 0,
        }}
      >
        {relTime(props.entry().lastUsedAt, props.now())}
      </Text>
    </View>
  );
}
