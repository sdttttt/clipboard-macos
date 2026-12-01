//! 数据模型与 UTI 常量

use serde::{Deserialize, Serialize};

// ---- NSPasteboard 类型(UTI 字符串)----
pub const UTI_TEXT: &str = "public.utf8-plain-text";
pub const UTI_RTF: &str = "public.rtf";
pub const UTI_HTML: &str = "public.html";
pub const UTI_PNG: &str = "public.png";
pub const UTI_TIFF: &str = "public.tiff";
pub const UTI_FILE_URL: &str = "public.file-url";

/// nspasteboard.org 惯例:密码管理器标记,必须跳过
pub const UTI_CONCEALED: &str = "org.nspasteboard.ConcealedType";
/// nspasteboard.org 惯例:临时性复制,必须跳过
pub const UTI_TRANSIENT: &str = "org.nspasteboard.TransientType";

/// 历史条目上限
pub const MAX_ITEMS: usize = 500;
/// 单条目内容总量上限,超出直接不记录(防大文件撑爆库)
pub const MAX_ITEM_BYTES: usize = 10 * 1024 * 1024;
/// 预览文本最大字符数
pub const PREVIEW_MAX_CHARS: usize = 200;

/// items 表 value 的 schema 版本;加字段靠 serde default 无痛迁移
pub const SCHEMA_V: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Text,
    Rtf,
    Html,
    Image,
    FileUrls,
    Other,
}

impl ItemKind {
    pub fn label(self) -> &'static str {
        match self {
            ItemKind::Text => "文本",
            ItemKind::Rtf => "富文本",
            ItemKind::Html => "HTML",
            ItemKind::Image => "图片",
            ItemKind::FileUrls => "文件",
            ItemKind::Other => "其他",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemMeta {
    pub v: u32,
    pub id: u64,
    pub hash: String,
    pub kind: ItemKind,
    pub preview: String,
    /// epoch 毫秒
    pub created_at: u64,
    pub last_used_at: u64,
    pub use_count: u32,
    pub pinned: bool,
}

/// contents 表的 bincode 载荷:一个条目的全部 representation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reps {
    /// (uti, data) 按优先级排序
    pub reps: Vec<(String, Vec<u8>)>,
}

/// 由文件 URL 字符串(`file:///…`)提取展示名
pub fn filename_from_file_url(url: &str) -> String {
    let decoded = url
        .strip_prefix("file://")
        .unwrap_or(url)
        .trim_end_matches('/');
    // percent-decode(仅处理常见 %XX)
    let mut out = Vec::with_capacity(decoded.len());
    let bytes = decoded.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 1 && i + 2 < bytes.len() + 1 {
            if let Ok(v) = u8::from_str_radix(
                std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"),
                16,
            ) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8_lossy(&out);
    path.rsplit('/').next().unwrap_or(&path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_extraction() {
        assert_eq!(
            filename_from_file_url("file:///Users/kms/Downloads/a%20b.png"),
            "a b.png"
        );
        assert_eq!(
            filename_from_file_url("file:///Users/kms/report.pdf"),
            "report.pdf"
        );
    }

    #[test]
    fn png_dimensions_parses_ihdr() {
        let mut png = vec![0u8; 33];
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&1280u32.to_be_bytes());
        png[20..24].copy_from_slice(&800u32.to_be_bytes());
        assert_eq!(png_dimensions(&png), Some((1280, 800)));
        assert_eq!(png_dimensions(&[0u8; 10]), None);
    }
}

/// 解析 PNG IHDR 的 (宽, 高);失败返回 None(展示时退化为「图片」)
pub fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() >= 24 && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
        Some((w, h))
    } else {
        None
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// 相对时间文案("刚刚" / "3 分钟前" / …)
pub fn rel_time(epoch_ms: u64) -> String {
    let diff_s = now_ms().saturating_sub(epoch_ms) / 1000;
    match diff_s {
        0..=59 => "刚刚".to_string(),
        60..=3599 => format!("{} 分钟前", diff_s / 60),
        3600..=86399 => format!("{} 小时前", diff_s / 3600),
        d if d < 7 * 86400 => format!("{} 天前", d / 86400),
        _ => {
            // 超过一周:显示 MM-DD
            let secs = epoch_ms / 1000;
            let days = secs / 86400;
            // 1970-01-01 是周四;简单 civil 算法(Howard Hinnant)求 y-m-d
            let z = days + 719468;
            let era = z / 146097;
            let doe = z % 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let y = yoe + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = if m <= 2 { y + 1 } else { y };
            format!("{y:04}-{m:02}-{d:02}")
        }
    }
}
