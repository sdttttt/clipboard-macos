// 测试用载体:验证 <Window defaultPosition={signal()}> 在打开那一刻取最新值(先定位再显示)。
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import type { PanelPosition } from "../src/anchor";

function Harness() {
  const open = signal(false);
  const pos = signal<PanelPosition>("center");
  const showAt = (p: PanelPosition) => {
    pos.set(p);
    open.set(true);
  };
  return (
    <>
      <Window
        id="ctl"
        defaultSize={{ width: 200, height: 140 }}
        defaultPosition={{ x: 0, y: 0 }}
      >
        <View style={{ flex: 1, gap: 8, padding: 8 }}>
          <View testID="open-a" onPress={() => showAt({ x: 400, y: 200 })}>
            <Text>open-a</Text>
          </View>
          <View testID="open-b" onPress={() => showAt("center")}>
            <Text>open-b</Text>
          </View>
          <View testID="close-panel" onPress={() => open.set(false)}>
            <Text>close-panel</Text>
          </View>
        </View>
      </Window>
      <Window
        id="panel"
        kind="popup"
        open={open()}
        onOpenChange={({ open: nowOpen }) => open.set(nowOpen)}
        defaultPosition={pos()}
        defaultSize={{ width: 480, height: 480 }}
      >
        <View style={{ flex: 1 }}>
          <Text>panel-body</Text>
        </View>
      </Window>
    </>
  );
}

mount(Harness);
