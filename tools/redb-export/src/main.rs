// ClipStack 旧版(redb)历史导出工具 → 新版(mygo/bbolt)可导入的 JSON。
// 用法: redb-export <history.redb> <out.json>
// 格式与 Go 版 store.ImportJSON 对齐(见 clipboard-mygo/store/import.go)。
use std::process;

use serde::Deserialize;
use serde::Serialize;

use redb::{ReadableDatabase, ReadableTable, TableDefinition};
const ITEMS_TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("items");
const CONTENTS_TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("contents");

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum ItemKind {
    Text,
    Rtf,
    Html,
    Image,
    FileUrls,
    Other,
}

#[derive(Deserialize)]
struct ItemMeta {
    #[allow(dead_code)]
    v: u32,
    id: u64,
    #[allow(dead_code)]
    hash: String,
    kind: ItemKind,
    preview: String,
    created_at: u64,
    last_used_at: u64,
    use_count: u32,
    pinned: bool,
}

#[derive(Deserialize)]
struct Reps {
    reps: Vec<(String, Vec<u8>)>,
}

#[derive(Serialize)]
struct ExportItem {
    hash: String,
    kind: &'static str,
    preview: String,
    created_at: u64,
    last_used_at: u64,
    use_count: u32,
    pinned: bool,
    reps: Vec<(String, String)>, // (uti, base64)
}

fn kind_str(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Text => "text",
        ItemKind::Rtf => "rtf",
        ItemKind::Html => "html",
        ItemKind::Image => "image",
        ItemKind::FileUrls => "file_urls",
        ItemKind::Other => "other",
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("用法: redb-export <history.redb> <out.json>");
        process::exit(2);
    }
    let (db_path, out_path) = (&args[1], &args[2]);

    let db = redb::Database::open(db_path).unwrap_or_else(|e| {
        eprintln!("打开 redb 失败(旧版 ClipStack 还在跑?): {e}");
        process::exit(1);
    });
    let rtxn = db.begin_read().unwrap();
    let items = rtxn.open_table(ITEMS_TABLE).unwrap_or_else(|_| {
        eprintln!("items 表不存在(空库)");
        process::exit(0);
    });
    let contents = rtxn.open_table(CONTENTS_TABLE).ok();

    let mut out: Vec<ExportItem> = Vec::new();
    for kv in items.iter().unwrap() {
        let (k, v) = kv.unwrap();
        let meta: ItemMeta = match serde_json::from_slice(v.value()) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("跳过损坏条目 id={}: {e}", k.value());
                continue;
            }
        };
        let reps = contents
            .as_ref()
            .and_then(|t| t.get(k.value()).ok().flatten())
            .and_then(|v| {
                bincode::serde::decode_from_slice::<Reps, _>(v.value(), bincode::config::standard())
                    .ok()
                    .map(|(r, _)| r.reps)
            })
            .unwrap_or_default();
        out.push(ExportItem {
            hash: meta.hash.clone(),
            kind: kind_str(meta.kind),
            preview: meta.preview.clone(),
            created_at: meta.created_at,
            last_used_at: meta.last_used_at,
            use_count: meta.use_count,
            pinned: meta.pinned,
            reps: reps
                .into_iter()
                .map(|(uti, data)| {
                    use base64::Engine;
                    (uti, base64::engine::general_purpose::STANDARD.encode(data))
                })
                .collect(),
        });
    }
    // 新 → 旧排序
    out.sort_by_key(|i| std::cmp::Reverse(i.last_used_at));

    let json = serde_json::json!({ "version": 1, "items": out });
    std::fs::write(
        out_path,
        serde_json::to_vec_pretty(&json).expect("序列化"),
    )
    .unwrap_or_else(|e| {
        eprintln!("写出失败: {e}");
        process::exit(1);
    });
    eprintln!("已导出 {} 条 → {}", out.len(), out_path);
}
