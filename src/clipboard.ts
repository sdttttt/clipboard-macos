// 剪贴板桥:读快照、写回、变更监听。
//
// nsh 0.11.1 的 Clipboard 没有"变更通知 / 序列号 / 读 HTML / 写文件列表"API(见规划)。
// 本轮用纯 TSX 轮询实现 ClipboardSource;后续 Rust ext 提供 clipboard_seq() 后,
// 换成同样实现 ClipboardSource 的原生源即可,App 侧无需改动。
//
// 读取优先级与旧 Go readEntry 一致:文本 > (HTML,暂无 API) > 图片 > 文件列表。
// 变更判断:每轮只按优先级探测到第一种内容(hasText → readText;否则 hasImage → readImage;
// 否则 readFiles),比对 token 变了才取图片字节并交给上层入库,不会每轮同时 readText+readImage。

import { Clipboard } from "nsh";
import { fileURLToPath } from "./format";
import { encodeText, makeEntry, type NewEntry } from "./store";
import type { Entry, EntryContent, EntryPayload, RepFormat } from "./types";

/** 默认轮询间隔(ms)。 */
export const CLIPBOARD_POLL_INTERVAL_MS = 300;

export interface ImageSnapshot {
  /** Clipboard.readImage() 给的 URL(实测形态见最终说明),fetch 可读字节。 */
  url: string;
  /** 像素尺寸。 */
  width: number;
  height: number;
  /** 由字节嗅探出的 MIME(writeImage 构造 data: URL 时用)。 */
  mime: string;
  bytes: Uint8Array;
}

export interface ClipboardSnapshot {
  kind: "text" | "html" | "image" | "file_urls";
  text?: string;
  html?: string;
  image?: ImageSnapshot;
  files?: string[];
}

/**
 * 剪贴板变更源。当前是 PollingClipboardSource(纯 TSX 轮询);
 * 后续 Rust ext 用 clipboard_seq() 实现同一接口:poll() 先比 seq,变了才 snapshot。
 */
export interface ClipboardSource {
  /** 内容相对上次有变化时返回新快照,否则 null。首次调用只建立基线(不返回快照)。 */
  poll(): Promise<ClipboardSnapshot | null>;
  /** 以当前剪贴板内容重新建立基线(写回剪贴板后调用,避免把刚写回的内容再捕获一遍)。 */
  resync(): Promise<void>;
}

interface ProbeResult {
  token: string;
  snapshot: ClipboardSnapshot;
}

/** 纯 TSX 轮询实现。 */
export class PollingClipboardSource implements ClipboardSource {
  private lastToken: string | null = null;
  private primed = false;
  private lastError = "";

  async poll(): Promise<ClipboardSnapshot | null> {
    let probe: ProbeResult | null;
    try {
      probe = await this.probe();
    } catch (err) {
      const message = err instanceof Error ? `${err.name}: ${err.message}` : String(err);
      if (message !== this.lastError) {
        this.lastError = message;
        console.warn("剪贴板探测失败:", message);
      }
      return null;
    }
    this.lastError = "";

    if (!this.primed) {
      this.primed = true;
      this.lastToken = probe ? probe.token : null;
      return null;
    }
    if (!probe) {
      this.lastToken = null;
      return null;
    }
    if (probe.token === this.lastToken) return null;
    this.lastToken = probe.token;

    // 图片:确认真的变了才去取字节(避免每轮 fetch 大图)
    if (probe.snapshot.kind === "image" && probe.snapshot.image) {
      const bytes = await fetchImageBytes(probe.snapshot.image.url);
      if (!bytes) return null;
      probe.snapshot.image.bytes = bytes;
      probe.snapshot.image.mime = sniffImageMime(bytes, probe.snapshot.image.url);
    }
    return probe.snapshot;
  }

  async resync(): Promise<void> {
    try {
      const probe = await this.probe();
      this.primed = true;
      this.lastToken = probe ? probe.token : null;
    } catch (err) {
      console.warn("剪贴板基线同步失败:", err);
    } finally {
      this.primed = true;
    }
  }

  /** 轻量探测:按优先级找到第一种可捕获内容,返回 token + 轻量快照(图片不含字节)。 */
  private async probe(): Promise<ProbeResult | null> {
    if (await Clipboard.hasText()) {
      const text = await Clipboard.readText();
      if (text.trim() !== "") {
        return { token: `text\0${text}`, snapshot: { kind: "text", text } };
      }
    }
    if (await Clipboard.hasImage()) {
      // 超过 48MB 的图片会抛 ERR_NSH_QUOTA_EXCEEDED;由 poll() 的 catch 记一次日志
      const image = await Clipboard.readImage();
      if (image) {
        const token = `image\0${image.size.width}x${image.size.height}\0${image.url}`;
        return {
          token,
          snapshot: {
            kind: "image",
            image: {
              url: image.url,
              width: image.size.width,
              height: image.size.height,
              mime: "",
              bytes: new Uint8Array(0),
            },
          },
        };
      }
    }
    const files = await Clipboard.readFiles();
    if (files.length > 0) {
      return { token: `files\0${files.join("\0")}`, snapshot: { kind: "file_urls", files } };
    }
    return null;
  }
}

/** 轮询循环:串行执行,上一轮没结束不叠加。返回停止函数。 */
export function startClipboardWatch(
  source: ClipboardSource,
  onChange: (snapshot: ClipboardSnapshot) => void | Promise<void>,
  intervalMs: number = CLIPBOARD_POLL_INTERVAL_MS,
): () => void {
  let stopped = false;
  let busy = false;
  const tick = async () => {
    if (stopped || busy) return;
    busy = true;
    try {
      const snapshot = await source.poll();
      if (snapshot && !stopped) await onChange(snapshot);
    } catch (err) {
      console.warn("剪贴板轮询回调失败:", err);
    } finally {
      busy = false;
    }
  };
  const id = setInterval(() => {
    void tick();
  }, intervalMs);
  return () => {
    stopped = true;
    clearInterval(id);
  };
}

async function fetchImageBytes(url: string): Promise<Uint8Array | null> {
  try {
    const res = await fetch(url);
    if (!res.ok) {
      console.warn(`读取剪贴板图片失败: HTTP ${res.status}`);
      return null;
    }
    return new Uint8Array(await res.arrayBuffer());
  } catch (err) {
    console.warn("读取剪贴板图片字节失败:", err);
    return null;
  }
}

function sniffImageMime(bytes: Uint8Array, url: string): string {
  if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return "image/png";
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
  if (bytes.length >= 6 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) return "image/gif";
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return "image/webp";
  }
  if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) return "image/bmp";
  const m = /^data:(image\/[a-z0-9.+-]+)[;,]/i.exec(url);
  return m ? m[1].toLowerCase() : "image/png";
}

function mimeToFormat(mime: string): RepFormat {
  switch (mime) {
    case "image/jpeg":
    case "image/jpg":
      return "public.jpeg";
    case "image/gif":
      return "public.gif";
    case "image/webp":
      return "public.webp";
    case "image/bmp":
      return "public.bmp";
    default:
      return "public.png";
  }
}

function formatToMime(format: RepFormat): string {
  switch (format) {
    case "public.jpeg":
      return "image/jpeg";
    case "public.gif":
      return "image/gif";
    case "public.webp":
      return "image/webp";
    case "public.bmp":
      return "image/bmp";
    default:
      return "image/png";
  }
}

/** 快照 → 条目内容(不满足入库条件返回 null,如纯空白文本)。 */
export function snapshotToContent(snapshot: ClipboardSnapshot): EntryContent | null {
  switch (snapshot.kind) {
    case "text":
      if (snapshot.text !== undefined && snapshot.text.trim() !== "") {
        // 读 HTML 目前无 nsh API;后续 Rust ext 可追加 public.html 表示
        return { kind: "text", reps: [{ f: "public.utf8-plain-text", data: encodeText(snapshot.text) }] };
      }
      return null;
    case "html":
      if (snapshot.html !== undefined && snapshot.html.trim() !== "") {
        return { kind: "html", reps: [{ f: "public.html", data: encodeText(snapshot.html) }] };
      }
      return null;
    case "image":
      if (snapshot.image && snapshot.image.bytes.length > 0) {
        return {
          kind: "image",
          reps: [{ f: mimeToFormat(snapshot.image.mime), data: snapshot.image.bytes }],
          previewHint: `图片 ${snapshot.image.width}×${snapshot.image.height}`,
        };
      }
      return null;
    case "file_urls":
      if (snapshot.files && snapshot.files.length > 0) {
        return { kind: "file_urls", reps: [{ f: "text/uri-list", data: encodeText(snapshot.files.join("\n")) }] };
      }
      return null;
  }
}

/** 快照 → 可入库的新条目(含 hash / 预览 / 时间戳)。 */
export function snapshotToNewEntry(snapshot: ClipboardSnapshot): NewEntry | null {
  const content = snapshotToContent(snapshot);
  return content ? makeEntry(content) : null;
}

/**
 * 把条目按原格式写回剪贴板。
 * - 文本 + HTML:Clipboard.write({ text, html })
 * - 纯文本:Clipboard.writeText(text)
 * - 图片:PNG/JPEG/… 字节转 data: URL → Clipboard.writeImage
 * - 文件列表:nsh 暂无 writeFiles,退化为把本地路径按文本写回
 * 返回是否写入成功(ClipboardWrite === "failed" 或抛异常算失败)。
 */
export async function writeEntryToClipboard(entry: Entry, payload: EntryPayload): Promise<boolean> {
  try {
    if (payload.image) {
      const base64 = Buffer.from(payload.image.bytes).toString("base64");
      await Clipboard.writeImage(`data:${formatToMime(payload.image.format)};base64,${base64}`);
      return true;
    }
    if (payload.text !== undefined) {
      if (payload.html !== undefined) {
        const result = await Clipboard.write({ text: payload.text, html: payload.html });
        if (result === "failed") {
          console.warn("写回剪贴板失败(文本+HTML)");
          return false;
        }
        return true;
      }
      const result = await Clipboard.writeText(payload.text);
      if (result === "failed") {
        console.warn("写回剪贴板失败(文本)");
        return false;
      }
      return true;
    }
    if (payload.html !== undefined) {
      // ClipboardItem 的 text 必填;HTML-only 条目用预览兜底纯文本
      const result = await Clipboard.write({ text: entry.preview, html: payload.html });
      if (result === "failed") {
        console.warn("写回剪贴板失败(HTML)");
        return false;
      }
      return true;
    }
    if (payload.files && payload.files.length > 0) {
      // TODO(ext): nsh 无 writeFiles API,先用文本路径兜底
      const paths = payload.files.map(fileURLToPath);
      const result = await Clipboard.writeText(paths.join("\n"));
      if (result === "failed") {
        console.warn("写回剪贴板失败(文件路径)");
        return false;
      }
      return true;
    }
    if (entry.preview !== "") {
      const result = await Clipboard.writeText(entry.preview);
      return result !== "failed";
    }
    return false;
  } catch (err) {
    console.warn("写回剪贴板失败:", err);
    return false;
  }
}
