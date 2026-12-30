// 详情预览窗(旧 panel.go 的 tip 窗)的纯逻辑:触发判断、全文截断、定位计算。

import type { Bounds, Point } from "nsh";
import { decodeText, encodeText } from "./store";
import type { Entry, EntryPayload } from "./types";

/** 预览窗默认尺寸(与旧 panel.go 一致)。 */
export const TIP_WIDTH = 340;
export const TIP_HEIGHT = 400;
/** 预览窗与面板之间的间距。 */
export const TIP_GAP = 12;
/** 预览窗相对面板上缘的下移量。 */
export const TIP_TOP_OFFSET = 16;
/** 距所在显示器 visibleBounds 边缘的最小边距。 */
export const EDGE_MARGIN = 8;
/** 文本超过该 rune 数时弹出预览窗(旧 longTextTip)。 */
export const LONG_TEXT_TIP_CHARS = 80;
/** 预览窗文本最多渲染的 UTF-8 字节数(旧 tipTextMax = 20*1024)。 */
export const TIP_TEXT_MAX_BYTES = 20 * 1024;
/** 超长文本截断后缀(与旧 fullText 一致)。 */
export const TIP_TRUNCATED_SUFFIX = "\n…(内容过长,已截断)";

/**
 * 是否弹出详情预览窗(同旧 updateTip):
 * 图片条目,或纯文本 rune 数 > 80。
 * 文本条目用预览判断即可:预览最多 200 字(超长会带 "…"),与 80 阈值相比不失真。
 */
export function shouldShowTip(entry: Entry): boolean {
  if (entry.kind === "image") return true;
  if (entry.kind === "text") return Array.from(entry.preview).length > LONG_TEXT_TIP_CHARS;
  return false;
}

/** 预览窗全文:优先纯文本 rep,取不到退回 html rep;超 20KiB 截断(同旧 fullText)。 */
export function tipTextFromPayload(payload: EntryPayload | null): string {
  if (!payload) return "";
  const raw = payload.text !== undefined && payload.text !== "" ? payload.text : (payload.html ?? "");
  return truncateTipText(raw);
}

/** 按 UTF-8 字节数截断(不切坏多字节字符),截断时追加后缀。 */
export function truncateTipText(text: string): string {
  const bytes = encodeText(text);
  if (bytes.length <= TIP_TEXT_MAX_BYTES) return text;
  let end = TIP_TEXT_MAX_BYTES;
  // 若切在 UTF-8 续字节上,回退到所在字符的起始字节之前
  while (end > 0 && (bytes[end] & 0xc0) === 0x80) end--;
  return decodeText(bytes.slice(0, end)) + TIP_TRUNCATED_SUFFIX;
}

function clamp(v: number, lo: number, hi: number): number {
  if (hi < lo) return lo;
  return Math.min(Math.max(v, lo), hi);
}

/**
 * 计算预览窗位置(同旧 placeTip):
 * 默认面板左侧 12px、上缘 +16;左侧放不下改放面板右侧 面板x + 面板宽 + 12;
 * 最后 clamp 到所在显示器 visibleBounds(8px 边距)。
 */
export function computeTipPosition(
  panel: Bounds,
  visible: Bounds,
  tipW: number = TIP_WIDTH,
  tipH: number = TIP_HEIGHT,
): Point {
  const minX = visible.origin.x + EDGE_MARGIN;
  const maxX = visible.origin.x + visible.size.width - tipW - EDGE_MARGIN;
  const minY = visible.origin.y + EDGE_MARGIN;
  const maxY = visible.origin.y + visible.size.height - tipH - EDGE_MARGIN;
  let x = panel.origin.x - tipW - TIP_GAP;
  if (x < minX) x = panel.origin.x + panel.size.width + TIP_GAP;
  const y = panel.origin.y + TIP_TOP_OFFSET;
  return { x: clamp(x, minX, maxX), y: clamp(y, minY, maxY) };
}
