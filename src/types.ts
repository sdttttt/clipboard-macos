// ClipStack 数据模型(沿用旧 Go store.Entry 的语义)。

/** 条目种类。 */
export type Kind = "text" | "html" | "image" | "file_urls" | "other";

/**
 * 表示的格式名(沿用旧 store 的 UTI / 可移植格式名)。
 * 图片按实际字节嗅探到的格式命名,写回时据此还原 data: URL 的 MIME。
 */
export type RepFormat =
  | "public.utf8-plain-text"
  | "public.html"
  | "public.png"
  | "public.jpeg"
  | "public.gif"
  | "public.webp"
  | "public.bmp"
  | "text/uri-list";

/** 表示元信息;数据本体在磁盘 blobs/ 下按 hash + 格式落盘。 */
export interface RepMeta {
  f: RepFormat;
  size: number;
}

/** 历史条目(列表只看元信息,内容按需从 store 读取)。 */
export interface Entry {
  /** 内容 sha256 hex,同时是存储 key。 */
  hash: string;
  kind: Kind;
  /** 列表单行预览(≤200 字)。 */
  preview: string;
  /** epoch 毫秒。 */
  createdAt: number;
  /** epoch 毫秒。 */
  lastUsedAt: number;
  useCount: number;
  pinned: boolean;
  reps: RepMeta[];
}

/** 带实际字节的表示:只用于新建条目与写回剪贴板。 */
export interface Rep {
  f: RepFormat;
  data: Uint8Array;
}

/** 新建条目的输入。 */
export interface EntryContent {
  kind: Kind;
  reps: Rep[];
  /** 非 PNG 图片无法从字节解析尺寸时的预览兜底。 */
  previewHint?: string;
}

/** 从 store 读出的完整内容。 */
export interface EntryPayload {
  text?: string;
  html?: string;
  image?: { bytes: Uint8Array; format: RepFormat };
  files?: string[];
}
