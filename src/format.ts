import type { Kind } from "./types";

/** 中文标签,列表角标用。 */
export function kindLabel(kind: Kind): string {
  switch (kind) {
    case "text":
      return "文本";
    case "html":
      return "HTML";
    case "image":
      return "图片";
    case "file_urls":
      return "文件";
    default:
      return "其他";
  }
}

/** 按 Unicode 码点截断到 n 个字符,超长追加 "…"(与旧 store.truncate 一致)。 */
export function truncate(s: string, n: number): string {
  const chars = Array.from(s);
  if (chars.length <= n) return s;
  return chars.slice(0, n).join("") + "…";
}

/** 相对时间文案("刚刚"/"3 分钟前"/…;超一周显示 MM-DD,与旧 store.RelTime 一致)。 */
export function relTime(epochMs: number, now: number = Date.now()): string {
  const diffS = (now - epochMs) / 1000;
  if (diffS < 60) return "刚刚";
  if (diffS < 3600) return `${Math.floor(diffS / 60)} 分钟前`;
  if (diffS < 86400) return `${Math.floor(diffS / 3600)} 小时前`;
  if (diffS < 7 * 86400) return `${Math.floor(diffS / 86400)} 天前`;
  const d = new Date(epochMs);
  const mm = String(d.getMonth() + 1).padStart(2, "0");
  const dd = String(d.getDate()).padStart(2, "0");
  return `${mm}-${dd}`;
}

/** 由 file:///… URL 提取展示名(与旧 store.filenameFromURL 一致)。 */
export function filenameFromURL(raw: string): string {
  let u = raw.trim();
  if (u.startsWith("file://")) u = u.slice("file://".length);
  try {
    u = decodeURIComponent(u);
  } catch {
    // 非法转义:保留原串
  }
  u = u.replace(/[\\/]+$/, "");
  const i = Math.max(u.lastIndexOf("/"), u.lastIndexOf("\\"));
  return i >= 0 ? u.slice(i + 1) : u;
}

/** file: URL → 本地路径(Windows 的 /C:/… 去掉前导斜杠)。 */
export function fileURLToPath(raw: string): string {
  let u = raw.trim();
  if (!u.startsWith("file://")) return u;
  u = u.slice("file://".length);
  try {
    u = decodeURIComponent(u);
  } catch {
    // 保留原串
  }
  if (/^\/[A-Za-z]:\//.test(u)) u = u.slice(1);
  return u;
}
