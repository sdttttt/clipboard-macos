// 历史存储:fs/promises 落盘到 ${dataDir}/history(不用 Storage,只有 5MB)。
// 语义沿用旧 Go store:hash(sha256) 去重 bump、pinned 置顶、500 条上限淘汰最旧非 pinned、
// 预览 200 字、单条总量上限 8MB(writeFile 单次上限 8MiB)。
//
// 磁盘布局:
//   index.json            条目元信息数组(不含内容字节)
//   blobs/<hash>.<ext>    每个表示一份原始字节(txt/html/png/jpg/gif/webp/bmp/uris)
// 内容文件按 hash + 格式命名,天然去重;条目被淘汰/删除时一并清理。

import { createHash } from "crypto";
import { mkdir, readFile, unlink, writeFile } from "fs/promises";
import { join } from "path";
import { pathToFileURL } from "url";
import { filenameFromURL, truncate } from "./format";
import type { Entry, EntryContent, EntryPayload, Rep, RepFormat, RepMeta } from "./types";

export type { Entry, EntryContent, EntryPayload, Rep, RepFormat, RepMeta } from "./types";

/** 历史条目上限。 */
export const MAX_ITEMS = 500;
/** 单条目内容总量上限:与 writeFile 单次 8MiB 上限对齐(单条按 8MB 算)。 */
export const MAX_ITEM_BYTES = 8 * 1024 * 1024;
/** 预览文本最大字符数。 */
export const PREVIEW_MAX_CHARS = 200;

/** 内容超上限,不应入库。 */
export class ItemTooLargeError extends Error {
  constructor(readonly size: number) {
    super(`内容过大: ${size} 字节,超过上限 ${MAX_ITEM_BYTES}`);
    this.name = "ItemTooLargeError";
  }
}

const FORMAT_EXT: Record<RepFormat, string> = {
  "public.utf8-plain-text": "txt",
  "public.html": "html",
  "public.png": "png",
  "public.jpeg": "jpg",
  "public.gif": "gif",
  "public.webp": "webp",
  "public.bmp": "bmp",
  "text/uri-list": "uris",
};

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** UTF-8 编码。 */
export function encodeText(s: string): Uint8Array {
  return encoder.encode(s);
}

/** UTF-8 解码。 */
export function decodeText(b: Uint8Array): string {
  return decoder.decode(b);
}

/** 是否是图片格式的表示。 */
export function isImageFormat(f: RepFormat): boolean {
  return f === "public.png" || f === "public.jpeg" || f === "public.gif" || f === "public.webp" || f === "public.bmp";
}

/** 解析 PNG IHDR 的宽高;失败返回 null(与旧 store.pngDimensions 一致)。 */
export function pngDimensions(data: Uint8Array): { width: number; height: number } | null {
  if (data.length < 24) return null;
  if (!(data[12] === 0x49 && data[13] === 0x48 && data[14] === 0x44 && data[15] === 0x52)) return null;
  const width = ((data[16] << 24) | (data[17] << 16) | (data[18] << 8) | data[19]) >>> 0;
  const height = ((data[20] << 24) | (data[21] << 16) | (data[22] << 8) | data[23]) >>> 0;
  return { width, height };
}

/** 新建条目:条目元信息 + 待落盘的表示字节。 */
export type NewEntry = { entry: Entry; reps: Rep[] };

/** 由内容构造新条目:算 hash、做预览、盖时间戳(与旧 store.NewEntry 一致)。 */
export function makeEntry(content: EntryContent, now: number = Date.now()): NewEntry {
  let total = 0;
  for (const r of content.reps) total += r.data.length;
  if (total > MAX_ITEM_BYTES) throw new ItemTooLargeError(total);

  const sum = createHash("sha256");
  const nul = new Uint8Array([0]);
  sum.update(encodeText(content.kind));
  sum.update(nul);
  for (const r of content.reps) {
    sum.update(encodeText(r.f));
    sum.update(nul);
    sum.update(r.data);
    sum.update(nul);
  }
  const hash = sum.digest("hex");
  return {
    entry: {
      hash,
      kind: content.kind,
      preview: makePreview(content),
      createdAt: now,
      lastUsedAt: now,
      useCount: 0,
      pinned: false,
      reps: content.reps.map((r): RepMeta => ({ f: r.f, size: r.data.length })),
    },
    reps: content.reps,
  };
}

function makePreview(content: EntryContent): string {
  const { kind, reps } = content;
  switch (kind) {
    case "text": {
      const r = reps.find((x) => x.f === "public.utf8-plain-text");
      return r ? truncate(decodeText(r.data), PREVIEW_MAX_CHARS) : "";
    }
    case "html": {
      const r = reps.find((x) => x.f === "public.html");
      return r ? truncate(decodeText(r.data), PREVIEW_MAX_CHARS) : "";
    }
    case "image": {
      const r = reps.find((x) => isImageFormat(x.f));
      if (r) {
        const dims = pngDimensions(r.data);
        if (dims) return `图片 ${dims.width}×${dims.height}`;
      }
      return content.previewHint ?? "图片";
    }
    case "file_urls": {
      const r = reps.find((x) => x.f === "text/uri-list");
      if (r) {
        const names = decodeText(r.data)
          .split("\n")
          .map((line) => line.trim())
          .filter((line) => line.length > 0)
          .map(filenameFromURL);
        if (names.length > 0) return truncate(names.join(", "), PREVIEW_MAX_CHARS);
      }
      return "文件";
    }
    default:
      return "其他内容";
  }
}

/** 搜索过滤:子串匹配 preview,大小写不敏感(与旧 panel.filtered 一致)。 */
export function filterEntries(entries: readonly Entry[], query: string): Entry[] {
  const q = query.trim().toLowerCase();
  if (q === "") return entries.slice();
  return entries.filter((e) => e.preview.toLowerCase().includes(q));
}

/** 应用数据目录下的历史目录;headless 无 dataDir 时返回 null(退化为纯内存)。 */
export function defaultHistoryDir(): string | null {
  const dataDir = process.dataDir;
  return dataDir ? join(dataDir, "history") : null;
}

function isErrno(err: unknown, code: string): boolean {
  return typeof err === "object" && err !== null && (err as { code?: unknown }).code === code;
}

function isEntry(value: unknown): value is Entry {
  if (typeof value !== "object" || value === null) return false;
  const e = value as Partial<Entry>;
  return (
    typeof e.hash === "string" &&
    typeof e.kind === "string" &&
    typeof e.preview === "string" &&
    typeof e.createdAt === "number" &&
    typeof e.lastUsedAt === "number" &&
    typeof e.useCount === "number" &&
    typeof e.pinned === "boolean" &&
    Array.isArray(e.reps)
  );
}

/** 历史存储。所有写操作串行化,避免 index.json 并发覆盖。 */
export class HistoryStore {
  private readonly dir: string | null;
  private entries: Entry[] = [];
  private queue: Promise<unknown> = Promise.resolve();
  private imageSrcCache = new Map<string, string | null>();

  /** dir 为 null 时不落盘(仅内存,供 headless 测试等无 dataDir 的场景)。 */
  constructor(dir: string | null) {
    this.dir = dir;
  }

  /** 是否持久化到磁盘。 */
  get persistent(): boolean {
    return this.dir !== null;
  }

  /** 读入索引(不存在则空库)。 */
  async load(): Promise<Entry[]> {
    this.entries = [];
    if (this.dir === null) return [];
    await mkdir(join(this.dir, "blobs"), { recursive: true });
    let raw: string;
    try {
      raw = await readFile(join(this.dir, "index.json"), "utf8");
    } catch (err) {
      if (isErrno(err, "ENOENT")) return [];
      throw err;
    }
    try {
      const parsed: unknown = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        this.entries = parsed.filter(isEntry).map((e) => ({ ...e }));
      } else {
        console.warn("历史索引格式异常,已忽略");
      }
    } catch (err) {
      console.warn("历史索引解析失败,已忽略:", err);
      this.entries = [];
    }
    this.sort();
    return this.entries.slice();
  }

  /** 全部条目:pinned 优先,组内按 lastUsedAt 降序。 */
  all(): Entry[] {
    return this.entries.slice();
  }

  /** 存入条目;hash 已存在则只 bump(保留 createdAt/pinned,useCount+1),新条目写入 blobs 并做上限淘汰。 */
  insertOrBump(newEntry: NewEntry): Promise<Entry[]> {
    return this.enqueue(async () => {
      const incoming = newEntry.entry;
      const idx = this.entries.findIndex((e) => e.hash === incoming.hash);
      if (idx >= 0) {
        const old = this.entries[idx];
        this.entries[idx] = { ...old, lastUsedAt: Date.now(), useCount: old.useCount + 1 };
      } else {
        await this.writeBlobs(incoming.hash, newEntry.reps);
        this.entries.push({ ...incoming });
        await this.evict();
      }
      this.sort();
      await this.persist();
      return this.entries.slice();
    });
  }

  /** 使用一次(写回剪贴板后调用):刷新 lastUsedAt 并 useCount+1。 */
  bump(hash: string): Promise<Entry[]> {
    return this.enqueue(async () => {
      const idx = this.entries.findIndex((e) => e.hash === hash);
      if (idx >= 0) {
        const old = this.entries[idx];
        this.entries[idx] = { ...old, lastUsedAt: Date.now(), useCount: old.useCount + 1 };
        this.sort();
        await this.persist();
      }
      return this.entries.slice();
    });
  }

  /** 按 hash 删除(连同 blobs)。 */
  delete(hash: string): Promise<Entry[]> {
    return this.enqueue(async () => {
      const idx = this.entries.findIndex((e) => e.hash === hash);
      if (idx >= 0) {
        const [removed] = this.entries.splice(idx, 1);
        await this.removeBlobs(removed.hash, removed.reps);
        await this.persist();
      }
      return this.entries.slice();
    });
  }

  /** 置顶 / 取消置顶。 */
  setPinned(hash: string, pinned: boolean): Promise<Entry[]> {
    return this.enqueue(async () => {
      const idx = this.entries.findIndex((e) => e.hash === hash);
      if (idx >= 0) {
        this.entries[idx] = { ...this.entries[idx], pinned };
        this.sort();
        await this.persist();
      }
      return this.entries.slice();
    });
  }

  /** 图片条目的本地 src(file: URL,指向 blobs/<hash>.<ext>),按 hash 缓存;非图片/无磁盘返回 null。 */
  imageSrc(entry: Entry): string | null {
    if (this.dir === null) return null;
    const rep = entry.reps.find((r) => isImageFormat(r.f));
    if (rep === undefined) return null;
    const cached = this.imageSrcCache.get(entry.hash);
    if (cached !== undefined) return cached;
    const path = this.blobPath(entry.hash, rep.f);
    let src: string;
    try {
      src = pathToFileURL(path).href;
    } catch {
      src = path;
    }
    this.imageSrcCache.set(entry.hash, src);
    return src;
  }

  /** 读取条目的完整内容(按需读 blobs)。 */
  async loadPayload(hash: string): Promise<EntryPayload | null> {
    const entry = this.entries.find((e) => e.hash === hash);
    if (!entry) return null;
    const payload: EntryPayload = {};
    if (this.dir === null) return null;
    for (const rep of entry.reps) {
      const file = this.blobPath(hash, rep.f);
      try {
        if (rep.f === "public.utf8-plain-text") {
          payload.text = await readFile(file, "utf8");
        } else if (rep.f === "public.html") {
          payload.html = await readFile(file, "utf8");
        } else if (rep.f === "text/uri-list") {
          const text = await readFile(file, "utf8");
          payload.files = text
            .split("\n")
            .map((line) => line.trim())
            .filter((line) => line.length > 0);
        } else if (isImageFormat(rep.f)) {
          payload.image = { bytes: await readFile(file), format: rep.f };
        }
      } catch (err) {
        console.warn(`读取条目的表示失败 ${hash}/${rep.f}:`, err);
      }
    }
    if (payload.text === undefined && payload.html === undefined && payload.image === undefined && payload.files === undefined) {
      return null;
    }
    return payload;
  }

  private enqueue<T>(fn: () => Promise<T>): Promise<T> {
    const next = this.queue.then(fn, fn);
    this.queue = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  }

  private sort(): void {
    this.entries.sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      return b.lastUsedAt - a.lastUsedAt;
    });
  }

  private blobPath(hash: string, f: RepFormat): string {
    return join(this.dir ?? "", "blobs", `${hash}.${FORMAT_EXT[f]}`);
  }

  private async writeBlobs(hash: string, reps: Rep[]): Promise<void> {
    if (this.dir === null) return;
    await mkdir(join(this.dir, "blobs"), { recursive: true });
    for (const rep of reps) {
      await writeFile(this.blobPath(hash, rep.f), rep.data);
    }
  }

  private async removeBlobs(hash: string, reps: RepMeta[]): Promise<void> {
    if (this.dir === null) return;
    for (const rep of reps) {
      try {
        await unlink(this.blobPath(hash, rep.f));
      } catch (err) {
        if (!isErrno(err, "ENOENT")) console.warn(`删除内容文件失败 ${hash}/${rep.f}:`, err);
      }
    }
  }

  /** 超出上限时淘汰最旧的非 pinned 条目(与旧 store.evict 一致)。 */
  private async evict(): Promise<void> {
    if (this.entries.length <= MAX_ITEMS) return;
    const byAge = this.entries.slice().sort((a, b) => a.lastUsedAt - b.lastUsedAt);
    const victimHashes = new Set<string>();
    let over = this.entries.length - MAX_ITEMS;
    for (const e of byAge) {
      if (over <= 0) break;
      if (e.pinned) continue;
      victimHashes.add(e.hash);
      over--;
    }
    if (victimHashes.size === 0) return;
    const victims = this.entries.filter((e) => victimHashes.has(e.hash));
    this.entries = this.entries.filter((e) => !victimHashes.has(e.hash));
    for (const victim of victims) {
      await this.removeBlobs(victim.hash, victim.reps);
    }
  }

  private async persist(): Promise<void> {
    if (this.dir === null) return;
    await mkdir(this.dir, { recursive: true });
    await writeFile(join(this.dir, "index.json"), JSON.stringify(this.entries));
  }
}
