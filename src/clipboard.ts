// 剪贴板桥:读快照、写回、变更监听。
//
// 两种 ClipboardSource 实现:
// - NativeClipboardSource(Windows 默认):用 ext/clipstack-native 的剪贴板序号做变更判断,
//   变了才读内容;同时补 HTML(CF_HTML)与隐私标记。macOS 的 ext 分支暂为占位,不可用。
// - PollingClipboardSource(其它平台回退):纯 TSX 300ms 轮询 + 内容 token 比对。
//
// 读取优先级:文本(可带 HTML 双表示)> 仅 HTML > 图片 > 文件列表。

import { Clipboard } from "nsh";
import { ClipStackNative } from "clipstack-native";
import { fileURLToPath } from "./format";
import { encodeText, makeEntry, type NewEntry } from "./store";
import type { Entry, EntryContent, EntryPayload, Rep, RepFormat } from "./types";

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
 * 剪贴板变更源。
 * NativeClipboardSource:Windows 上用剪贴板序号;PollingClipboardSource:其它平台回退。
 */
export interface ClipboardSource {
  /** 内容相对上次有变化时返回新快照,否则 null。首次调用只建立基线(不返回快照)。 */
  poll(): Promise<ClipboardSnapshot | null>;
  /** 以当前剪贴板内容重新建立基线(写回剪贴板后调用,避免把刚写回的内容再捕获一遍)。 */
  resync(): Promise<void>;
}

/** ext clipboard_extra() 解析结果。 */
export interface ClipboardExtra {
  html: string | null;
  concealed: boolean;
}

/** 解析 ext 返回的 JSON;坏数据按无 HTML / 非隐私处理。 */
export function parseClipboardExtra(raw: string): ClipboardExtra {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === "object" && parsed !== null) {
      const obj = parsed as { html?: unknown; concealed?: unknown };
      return {
        html: typeof obj.html === "string" ? obj.html : null,
        concealed: obj.concealed === true,
      };
    }
  } catch (err) {
    console.warn("解析剪贴板附加信息失败:", err);
  }
  return { html: null, concealed: false };
}

/** 原生实现(Windows):poll 先比 clipboard_seq,没变直接返回 null;变了才读内容。 */
export class NativeClipboardSource implements ClipboardSource {
  private lastSeq: number | null = null;
  private primed = false;
  private lastError = "";

  async poll(): Promise<ClipboardSnapshot | null> {
    let seq: number;
    try {
      seq = ClipStackNative.clipboardSeq();
    } catch (err) {
      console.warn("读取剪贴板序号失败:", err);
      return null;
    }
    if (!this.primed) {
      this.primed = true;
      this.lastSeq = seq;
      return null;
    }
    if (seq === this.lastSeq) return null;
    this.lastSeq = seq;
    try {
      const snapshot = await this.read();
      this.lastError = "";
      return snapshot;
    } catch (err) {
      // 读失败(剪贴板被占用等):清掉基线,下一轮重试;相同错误只记一次
      const message = err instanceof Error ? `${err.name}: ${err.message}` : String(err);
      if (message !== this.lastError) {
        this.lastError = message;
        console.warn("读取剪贴板失败:", message);
      }
      this.lastSeq = null;
      return null;
    }
  }

  resync(): Promise<void> {
    this.primed = true;
    try {
      this.lastSeq = ClipStackNative.clipboardSeq();
    } catch (err) {
      this.lastSeq = null;
      console.warn("同步剪贴板序号失败:", err);
    }
    return Promise.resolve();
  }

  private async read(): Promise<ClipboardSnapshot | null> {
    const extra = parseClipboardExtra(ClipStackNative.clipboardExtra());
    if (extra.concealed) {
      console.log("剪贴板: 跳过受保护/隐私内容");
      return null;
    }
    const html = extra.html !== null && extra.html.trim() !== "" ? extra.html : undefined;

    if (await Clipboard.hasText()) {
      const text = await Clipboard.readText();
      if (text.trim() !== "") {
        return { kind: "text", text, html };
      }
    }
    if (html !== undefined) {
      return { kind: "html", html };
    }
    const image = await readClipboardImage();
    if (image) return { kind: "image", image };
    const files = await Clipboard.readFiles();
    if (files.length > 0) return { kind: "file_urls", files };
    return null;
  }
}

/** 读取剪贴板图片(含字节与格式嗅探);没有/失败返回 null。 */
async function readClipboardImage(): Promise<ImageSnapshot | null> {
  try {
    if (!(await Clipboard.hasImage())) return null;
    const image = await Clipboard.readImage();
    if (!image) return null;
    const bytes = await fetchImageBytes(image.url);
    if (!bytes) return null;
    return {
      url: image.url,
      width: image.size.width,
      height: image.size.height,
      mime: sniffImageMime(bytes, image.url),
      bytes,
    };
  } catch (err) {
    console.warn("读取剪贴板图片失败:", err);
    return null;
  }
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
        const reps: Rep[] = [{ f: "public.utf8-plain-text", data: encodeText(snapshot.text) }];
        if (snapshot.html !== undefined && snapshot.html.trim() !== "") {
          reps.push({ f: "public.html", data: encodeText(snapshot.html) });
        }
        return { kind: "text", reps };
      }
      if (snapshot.html !== undefined && snapshot.html.trim() !== "") {
        return { kind: "html", reps: [{ f: "public.html", data: encodeText(snapshot.html) }] };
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
 * - 文件列表:ext write_files(CF_HDROP),失败退化为按文本写回路径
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
      const paths = payload.files.map(fileURLToPath);
      // 原生 CF_HDROP(Windows);不可用/失败时退化为文本路径
      try {
        if (ClipStackNative.writeFiles(paths)) return true;
        console.warn("writeFiles 失败,退化为按文本写回文件路径");
      } catch (err) {
        console.warn("writeFiles 失败,退化为按文本写回文件路径:", err);
      }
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
