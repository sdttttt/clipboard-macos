//! NSPasteboard 轮询 / 读取 / 写回
//!
//! macOS 没有公开的剪贴板变更通知,轮询 `changeCount` 是行业标准做法。

use objc2::rc::Retained;
use objc2::{ClassType, MainThreadMarker};
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSData, NSString};

use crate::model::{
    filename_from_file_url, png_dimensions, ItemKind, UTI_CONCEALED, UTI_FILE_URL, UTI_HTML,
    UTI_PNG, UTI_RTF, UTI_TEXT, UTI_TIFF, UTI_TRANSIENT, PREVIEW_MAX_CHARS, MAX_ITEM_BYTES,
};

/// 一次成功读取的剪贴板内容
pub struct Captured {
    pub hash: String,
    pub kind: ItemKind,
    pub preview: String,
    /// (uti, data) 按优先级排序
    pub reps: Vec<(String, Vec<u8>)>,
}

pub struct Clipboard {
    last_count: isize,
}

impl Clipboard {
    pub fn new() -> Self {
        let count = unsafe { NSPasteboard::generalPasteboard().changeCount() };
        Self { last_count: count }
    }

    /// changeCount 变化时读取一次;其余情况返回 None
    pub fn poll(&mut self) -> Option<Captured> {
        let pb = NSPasteboard::generalPasteboard();
        let count = pb.changeCount();
        if count == self.last_count {
            return None;
        }
        self.last_count = count;
        self.read_current()
    }

    fn read_current(&self) -> Option<Captured> {
        let pb = NSPasteboard::generalPasteboard();
        let types = pb.types()?;
        let type_strs: Vec<String> = types.iter().map(|t| t.to_string()).collect();

        // 敏感 / 临时条目:一律不记录
        if type_strs
            .iter()
            .any(|t| t == UTI_CONCEALED || t == UTI_TRANSIENT)
        {
            return None;
        }

        let get_data = |uti: &str| -> Option<Vec<u8>> {
            let ns = NSString::from_str(uti);
            let data: Retained<NSData> = pb.dataForType(&ns)?;
            Some(unsafe { data.as_bytes_unchecked() }.to_vec())
        };

        let mut reps: Vec<(String, Vec<u8>)> = Vec::new();
        let hash_input: Vec<u8>;
        let kind;
        let preview;

        let text = get_data(UTI_TEXT).filter(|d| !d.is_empty());
        if let Some(t) = text {
            kind = ItemKind::Text;
            preview = text_preview(&t);
            hash_input = t.clone();
            // 富文本表示跟随文本一起保存(有则存)
            for (uti, v) in [(UTI_RTF, get_data(UTI_RTF)), (UTI_HTML, get_data(UTI_HTML))] {
                if let Some(v) = v {
                    reps.push((uti.into(), v));
                }
            }
            reps.push((UTI_TEXT.into(), t));
        } else if let Some(png) = get_data(UTI_PNG) {
            kind = ItemKind::Image;
            preview = image_preview(&png);
            hash_input = png.clone();
            reps.push((UTI_PNG.into(), png));
        } else if let Some(tiff) = get_data(UTI_TIFF) {
            kind = ItemKind::Image;
            preview = image_preview(&tiff);
            hash_input = tiff.clone();
            reps.push((UTI_TIFF.into(), tiff));
        } else if let Some(furl) = get_data(UTI_FILE_URL) {
            kind = ItemKind::FileUrls;
            let name = filename_from_file_url(&String::from_utf8_lossy(&furl));
            preview = format!("[文件] {name}");
            hash_input = furl.clone();
            reps.push((UTI_FILE_URL.into(), furl));
        } else {
            // 未知类型组合,不记录
            return None;
        }

        if reps.iter().map(|(_, d)| d.len()).sum::<usize>() > MAX_ITEM_BYTES {
            return None;
        }
        if kind == ItemKind::Text && preview.trim().is_empty() {
            return None;
        }

        let hash = blake3::hash(&hash_input).to_hex().to_string();
        Some(Captured {
            hash,
            kind,
            preview,
            reps,
        })
    }
}

/// 把 `reps` 写回系统剪贴板:clearContents 后逐类型 setData,保留完整表示
pub fn write_back(reps: &[(String, Vec<u8>)]) {
    let pb = NSPasteboard::generalPasteboard();
    unsafe {
        pb.clearContents();
    }
    for (uti, data) in reps {
        let ns = NSString::from_str(uti);
        let d = NSData::with_bytes(data);
        unsafe {
            pb.setData_forType(Some(&d), &ns);
        }
    }
}

fn text_preview(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let mut out: String = s
        .chars()
        .take(PREVIEW_MAX_CHARS)
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if s.chars().count() > PREVIEW_MAX_CHARS {
        out.push('…');
    }
    out
}

fn image_preview(data: &[u8]) -> String {
    match png_dimensions(data) {
        Some((w, h)) => format!("[图片 {w}×{h}]"),
        None => "[图片]".to_string(),
    }
}
