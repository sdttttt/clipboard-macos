// 面板锚定计算(复刻旧 panel.go 的 anchorNear):
// caret / cursor(屏幕 point 坐标)→ px = x - 80, py = y + 10,clamp 到所在显示器 visibleBounds(8px 边距)。

import type { Bounds, Point } from "nsh";

/** 面板默认尺寸(与 App.tsx 的 defaultSize 一致)。 */
export const PANEL_WIDTH = 480;
export const PANEL_HEIGHT = 480;
/** 相对光标的偏移(旧 anchorNear: px = x-80, py = y+10)。 */
export const ANCHOR_OFFSET_X = 80;
export const ANCHOR_OFFSET_Y = 10;
/** 距显示器可见区边缘的最小边距。 */
export const ANCHOR_MARGIN = 8;

/** 锚定只需要显示器的这些字段(Display 结构兼容)。 */
export interface AnchorDisplay {
  bounds: Bounds;
  visibleBounds: Bounds;
  primary: boolean;
}

/** 面板打开位置:锚定 Point 或居中。 */
export type PanelPosition = Point | "center";

function contains(display: AnchorDisplay, point: Point): boolean {
  const b = display.bounds;
  return (
    point.x >= b.origin.x &&
    point.x < b.origin.x + b.size.width &&
    point.y >= b.origin.y &&
    point.y < b.origin.y + b.size.height
  );
}

function distanceSq(display: AnchorDisplay, point: Point): number {
  const b = display.bounds;
  const dx = Math.max(b.origin.x - point.x, 0, point.x - (b.origin.x + b.size.width));
  const dy = Math.max(b.origin.y - point.y, 0, point.y - (b.origin.y + b.size.height));
  return dx * dx + dy * dy;
}

/** 找到锚点所在显示器;不在任何显示器内时取最近的一个,否则主屏/第一个。 */
export function findDisplayAt(point: Point, displays: readonly AnchorDisplay[]): AnchorDisplay | null {
  const inside = displays.find((d) => contains(d, point));
  if (inside) return inside;
  let nearest: AnchorDisplay | null = null;
  let best = Number.POSITIVE_INFINITY;
  for (const d of displays) {
    const dist = distanceSq(d, point);
    if (dist < best) {
      best = dist;
      nearest = d;
    }
  }
  return nearest ?? displays.find((d) => d.primary) ?? displays[0] ?? null;
}

function clamp(v: number, lo: number, hi: number): number {
  if (hi < lo) return lo;
  return Math.min(Math.max(v, lo), hi);
}

/**
 * 由锚点计算面板左上角位置:
 * 无锚点(取不到 caret/cursor)→ "center";
 * 有锚点 → (x - 80, y + 10) 再 clamp 到所在显示器 visibleBounds(8px 边距)。
 */
export function computePanelPosition(
  anchor: Point | null,
  displays: readonly AnchorDisplay[],
): PanelPosition {
  if (anchor === null) return "center";
  const raw: Point = { x: anchor.x - ANCHOR_OFFSET_X, y: anchor.y + ANCHOR_OFFSET_Y };
  const display = findDisplayAt(anchor, displays);
  if (display === null) return raw;
  const area = display.visibleBounds;
  return {
    x: clamp(
      raw.x,
      area.origin.x + ANCHOR_MARGIN,
      area.origin.x + area.size.width - PANEL_WIDTH - ANCHOR_MARGIN,
    ),
    y: clamp(
      raw.y,
      area.origin.y + ANCHOR_MARGIN,
      area.origin.y + area.size.height - PANEL_HEIGHT - ANCHOR_MARGIN,
    ),
  };
}
