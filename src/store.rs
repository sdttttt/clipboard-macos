//! 持久层:redb 两表 + 内存权威索引
//!
//! - `items`:u64(id) -> JSON(ItemMeta),高频小改写
//! - `contents`:u64(id) -> bincode(Reps),写一次读多次
//! - 运行期内存(`items` Vec + `by_hash`)是唯一权威顺序;redb 只负责持久化
//! - 搜索/排序/去重全在内存做,条目规模几百级,无需任何索引结构

use std::collections::HashMap;
use std::path::Path;

use redb::{CompactionMode, Database, ReadableDatabase, ReadableTable, TableDefinition};

use crate::model::{ItemMeta, Reps};

const ITEMS_TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("items");
const CONTENTS_TABLE: TableDefinition<u64, &[u8]> = TableDefinition::new("contents");

/// 插入结果,供 UI 决定是否刷新
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertOutcome {
    New(u64),
    Bumped(u64),
}

pub struct Store {
    db: Database,
    /// 新 → 旧(index 0 最新);顺序以 last_used_at 为准
    items: Vec<ItemMeta>,
    by_hash: HashMap<String, u64>,
    next_id: u64,
}

pub type StoreResult<T> = Result<T, Box<dyn std::error::Error>>;

impl Store {
    pub fn open(path: &Path) -> StoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = if path.exists() {
            let mut db = Database::open(path)?;
            // 启动时独占、无事务,是 compact 的安全时机;失败不致命
            if let Err(e) = db.compact(CompactionMode::Balanced) {
                eprintln!("[store] compact 失败(忽略): {e}");
            }
            db
        } else {
            Database::create(path)?
        };

        let mut store = Self {
            db,
            items: Vec::new(),
            by_hash: HashMap::new(),
            next_id: 1,
        };
        store.load()?;
        Ok(store)
    }

    fn load(&mut self) -> StoreResult<()> {
        let rtxn = self.db.begin_read()?;
        let Ok(table) = rtxn.open_table(ITEMS_TABLE) else {
            return Ok(()); // 空库:表尚未创建
        };
        let mut rows: Vec<(u64, ItemMeta)> = Vec::new();
        for kv in table.iter()? {
            let (k, v) = kv?;
            let meta: ItemMeta = serde_json::from_slice(v.value())?;
            rows.push((k.value(), meta));
        }
        // 按 last_used_at 重建「新 → 旧」顺序
        rows.sort_by_key(|(_, m)| m.last_used_at);
        self.next_id = rows.last().map(|(id, _)| id + 1).unwrap_or(1);
        for (_, meta) in rows.into_iter().rev() {
            self.by_hash.insert(meta.hash.clone(), meta.id);
            self.items.push(meta);
        }
        Ok(())
    }

    /// 新内容入库;hash 命中则去重置顶(更新 last_used_at / use_count)
    pub fn insert_or_bump(
        &mut self,
        hash: String,
        kind: crate::model::ItemKind,
        preview: String,
        reps: Vec<(String, Vec<u8>)>,
    ) -> StoreResult<InsertOutcome> {
        let now = now_ms();

        if let Some(&id) = self.by_hash.get(&hash) {
            let Some(pos) = self.items.iter().position(|m| m.id == id) else {
                return Err("内存索引与列表不一致".into());
            };
            let mut meta = self.items.remove(pos);
            meta.last_used_at = now;
            meta.use_count += 1;
            self.items.insert(0, meta.clone());
            self.persist_meta(&meta)?;
            return Ok(InsertOutcome::Bumped(id));
        }

        let id = self.next_id;
        self.next_id += 1;
        let meta = ItemMeta {
            v: crate::model::SCHEMA_V,
            id,
            hash: hash.clone(),
            kind,
            preview,
            created_at: now,
            last_used_at: now,
            use_count: 1,
            pinned: false,
        };

        // 一个写事务里写两表,原子落盘
        let payload = bincode::serde::encode_to_vec(&Reps { reps }, bincode::config::standard())?;
        let meta_json = serde_json::to_vec(&meta)?;
        let wtxn = self.db.begin_write()?;
        {
            let mut t = wtxn.open_table(CONTENTS_TABLE)?;
            t.insert(id, payload.as_slice())?;
            let mut t = wtxn.open_table(ITEMS_TABLE)?;
            t.insert(id, meta_json.as_slice())?;
        }
        wtxn.commit()?;

        self.by_hash.insert(hash, id);
        self.items.insert(0, meta);
        self.evict()?;
        Ok(InsertOutcome::New(id))
    }

    fn persist_meta(&mut self, meta: &ItemMeta) -> StoreResult<()> {
        let meta_json = serde_json::to_vec(meta)?;
        let wtxn = self.db.begin_write()?;
        {
            let mut t = wtxn.open_table(ITEMS_TABLE)?;
            t.insert(meta.id, meta_json.as_slice())?;
        }
        wtxn.commit()?;
        Ok(())
    }

    /// 删除指定条目(内存 + 两表)
    pub fn delete(&mut self, id: u64) -> StoreResult<()> {
        let Some(pos) = self.items.iter().position(|m| m.id == id) else {
            return Ok(());
        };
        let meta = self.items.remove(pos);
        self.by_hash.remove(&meta.hash);
        let wtxn = self.db.begin_write()?;
        {
            let mut t = wtxn.open_table(ITEMS_TABLE)?;
            t.remove(id)?;
            let mut t = wtxn.open_table(CONTENTS_TABLE)?;
            t.remove(id)?;
        }
        wtxn.commit()?;
        Ok(())
    }

    /// 超限清理:从最旧端删非 pinned 条目
    fn evict(&mut self) -> StoreResult<()> {
        let mut evicted: Vec<u64> = Vec::new();
        while self.items.len() > crate::model::MAX_ITEMS {
            let Some(pos) = self.items.iter().rposition(|m| !m.pinned) else {
                break; // 全部 pinned,不再清理
            };
            let meta = self.items.remove(pos);
            self.by_hash.remove(&meta.hash);
            evicted.push(meta.id);
        }
        if evicted.is_empty() {
            return Ok(());
        }
        let wtxn = self.db.begin_write()?;
        {
            let mut t = wtxn.open_table(ITEMS_TABLE)?;
            let mut c = wtxn.open_table(CONTENTS_TABLE)?;
            for id in &evicted {
                t.remove(*id)?;
                c.remove(*id)?;
            }
        }
        wtxn.commit()?;
        Ok(())
    }

    /// 全量元数据(新 → 旧)。UI 直接按此顺序展示
    pub fn all(&self) -> &[ItemMeta] {
        &self.items
    }

    /// 取条目全部 representation(写回用)
    pub fn contents_of(&self, id: u64) -> StoreResult<Option<Vec<(String, Vec<u8>)>>> {
        let rtxn = self.db.begin_read()?;
        let table = rtxn.open_table(CONTENTS_TABLE)?;
        let Some(v) = table.get(id)? else {
            return Ok(None);
        };
        let (reps, _) =
            bincode::serde::decode_from_slice::<Reps, _>(v.value(), bincode::config::standard())?;
        Ok(Some(reps.reps))
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemKind;

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "clipstack-test-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        dir.join("history.redb")
    }

    fn meta_of(store: &Store, id: u64) -> &ItemMeta {
        store.all().iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn insert_dedup_bump_evict_roundtrip() {
        let path = temp_db("dedup");
        {
            let mut store = Store::open(&path).unwrap();
            // 新条目
            let o1 = store
                .insert_or_bump("h1".into(), ItemKind::Text, "one".into(), vec![(
                    crate::model::UTI_TEXT.into(),
                    b"one".to_vec(),
                )])
                .unwrap();
            assert!(matches!(o1, InsertOutcome::New(_)));
            // 重复内容 → Bumped,不新增行
            let o2 = store
                .insert_or_bump("h1".into(), ItemKind::Text, "one".into(), vec![(
                    crate::model::UTI_TEXT.into(),
                    b"one".to_vec(),
                )])
                .unwrap();
            let id1 = match o1 {
                InsertOutcome::New(id) => id,
                _ => unreachable!(),
            };
            assert!(matches!(o2, InsertOutcome::Bumped(id) if id == id1));
            assert_eq!(store.all().len(), 1);
            assert_eq!(meta_of(&store, id1).use_count, 2);
            // bump 后应排最前
            store
                .insert_or_bump("h2".into(), ItemKind::Text, "two".into(), vec![(
                    crate::model::UTI_TEXT.into(),
                    b"two".to_vec(),
                )])
                .unwrap();
            assert_eq!(store.all()[0].hash, "h2");
            // contents 可取回
            let reps = store.contents_of(id1).unwrap().unwrap();
            assert_eq!(reps[0].1, b"one".to_vec());
        }
        {
            // 重新打开:数据完整、顺序按 last_used_at 重建
            let store = Store::open(&path).unwrap();
            assert_eq!(store.all().len(), 2);
            assert_eq!(store.all()[0].hash, "h2");
            assert_eq!(store.all()[1].hash, "h1");
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn evicts_oldest_unpinned() {
        let path = temp_db("evict");
        let mut store = Store::open(&path).unwrap();
        for i in 0..(crate::model::MAX_ITEMS + 5) {
            store
                .insert_or_bump(
                    format!("h{i}"),
                    ItemKind::Text,
                    format!("p{i}"),
                    vec![(crate::model::UTI_TEXT.into(), format!("data{i}").into_bytes())],
                )
                .unwrap();
        }
        assert_eq!(store.all().len(), crate::model::MAX_ITEMS);
        // 最旧的 h0..h4 被淘汰;最新的仍在
        assert!(!store.all().iter().any(|m| m.hash == "h0"));
        assert!(store.all().iter().any(|m| m.hash == "h504"));
        // 重开验证持久化一致(先显式 drop,释放 redb 文件锁)
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.all().len(), crate::model::MAX_ITEMS);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn delete_removes_everywhere() {
        let path = temp_db("delete");
        let mut store = Store::open(&path).unwrap();
        let o = store
            .insert_or_bump("hx".into(), ItemKind::Text, "x".into(), vec![(
                crate::model::UTI_TEXT.into(),
                b"x".to_vec(),
            )])
            .unwrap();
        let id = match o {
            InsertOutcome::New(id) => id,
            _ => unreachable!(),
        };
        store.delete(id).unwrap();
        assert!(store.all().is_empty());
        assert!(store.contents_of(id).unwrap().is_none());
        // 同 hash 可重新入库
        let o = store
            .insert_or_bump("hx".into(), ItemKind::Text, "x".into(), vec![(
                crate::model::UTI_TEXT.into(),
                b"x".to_vec(),
            )])
            .unwrap();
        assert!(matches!(o, InsertOutcome::New(_)));
        std::fs::remove_file(&path).ok();
    }
}
