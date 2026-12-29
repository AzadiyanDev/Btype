use crate::error::AppError;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use voice_core::fold_for_search;

const MAX_QUERY_LIMIT: u32 = 10_000;
const DEFAULT_QUERY_LIMIT: u32 = 200;

/// Persistent transcript history record stored in SQLite WAL + FTS5.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub language: String,
    pub model_id: String,
    pub injection_mode: String,
    pub raw_text: String,
    pub formatted_text: String,
    pub search_folded: String,
    pub word_count: u32,
}

/// Filter & pagination criteria for `list_history` and `export_history`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryQuery {
    #[serde(alias = "search")]
    pub query: Option<String>,
    pub language: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Payload for creating or saving a transcript into history.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveHistoryItemInput {
    pub id: Option<String>,
    pub created_at_ms: Option<i64>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_model_id")]
    pub model_id: String,
    #[serde(default = "default_injection_mode")]
    pub injection_mode: String,
    pub raw_text: String,
    pub formatted_text: String,
}

fn default_language() -> String {
    "fa".to_string()
}

fn default_model_id() -> String {
    "tinyasr-fa-tzf7".to_string()
}

fn default_injection_mode() -> String {
    "auto_type".to_string()
}

/// Supported export formats for transcript history.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Txt,
    Md,
    Json,
}

/// Result returned by `export_history`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportHistoryResult {
    pub format: ExportFormat,
    pub count: usize,
    pub content: String,
    pub path: Option<String>,
}

/// Thread-safe SQLite WAL + FTS5 transcript history store.
pub struct HistoryStore {
    conn: Mutex<Connection>,
}

impl HistoryStore {
    pub fn default_db_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("btype")
            .join("history.db")
    }

    pub fn legacy_vtot_db_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vtot")
            .join("history.db")
    }

    pub fn open(path: &Path) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Seamless one-time migration of legacy VtoT history database into Btype
        if !path.exists() && path == Self::default_db_path() {
            let legacy = Self::legacy_vtot_db_path();
            if legacy.exists() {
                let _ = fs::copy(&legacy, path);
            }
        }
        let conn = Connection::open(path)?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<(), AppError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS transcripts (
                id              TEXT PRIMARY KEY,
                created_at_ms   INTEGER NOT NULL,
                duration_ms     INTEGER NOT NULL,
                language        TEXT NOT NULL,
                model_id        TEXT NOT NULL,
                injection_mode  TEXT NOT NULL,
                raw_text        TEXT NOT NULL,
                formatted_text  TEXT NOT NULL,
                search_folded   TEXT NOT NULL,
                word_count      INTEGER NOT NULL,
                deleted_at_ms   INTEGER DEFAULT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS transcripts_fts USING fts5(
                search_folded,
                formatted_text,
                content='transcripts',
                content_rowid='rowid',
                tokenize='unicode61 remove_diacritics 2'
            );

            CREATE TRIGGER IF NOT EXISTS transcripts_ai AFTER INSERT ON transcripts BEGIN
                INSERT INTO transcripts_fts(rowid, search_folded, formatted_text)
                VALUES (new.rowid, new.search_folded, new.formatted_text);
            END;

            CREATE TRIGGER IF NOT EXISTS transcripts_ad AFTER DELETE ON transcripts BEGIN
                INSERT INTO transcripts_fts(transcripts_fts, rowid, search_folded, formatted_text)
                VALUES ('delete', old.rowid, old.search_folded, old.formatted_text);
            END;

            CREATE TRIGGER IF NOT EXISTS transcripts_au AFTER UPDATE ON transcripts BEGIN
                INSERT INTO transcripts_fts(transcripts_fts, rowid, search_folded, formatted_text)
                VALUES ('delete', old.rowid, old.search_folded, old.formatted_text);
                INSERT INTO transcripts_fts(rowid, search_folded, formatted_text)
                VALUES (new.rowid, new.search_folded, new.formatted_text);
            END;

            CREATE INDEX IF NOT EXISTS idx_transcripts_created ON transcripts(created_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_transcripts_deleted ON transcripts(deleted_at_ms);
            ",
        )?;

        // Forward migration guard if an older schema lacks `deleted_at_ms`.
        let has_deleted_col = {
            let mut stmt = conn.prepare("PRAGMA table_info(transcripts)")?;
            let cols = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            cols.iter().any(|c| c == "deleted_at_ms")
        };
        if !has_deleted_col {
            conn.execute(
                "ALTER TABLE transcripts ADD COLUMN deleted_at_ms INTEGER DEFAULT NULL",
                [],
            )?;
        }

        Ok(())
    }

    pub fn save_item(&self, input: SaveHistoryItemInput) -> Result<HistoryItem, AppError> {
        let formatted = input.formatted_text.trim().to_string();
        if formatted.is_empty() {
            return Err(AppError::InvalidArgument(
                "formatted_text must not be empty".into(),
            ));
        }
        let raw = if input.raw_text.trim().is_empty() {
            formatted.clone()
        } else {
            input.raw_text.trim().to_string()
        };

        let id = input
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::now_v7().to_string());
        let created_at_ms = input.created_at_ms.unwrap_or_else(now_unix_ms);
        let search_folded = fold_for_search(&formatted);
        let word_count = formatted.split_whitespace().count() as u32;
        let language = normalize_language(&input.language);

        let item = HistoryItem {
            id: id.clone(),
            created_at_ms,
            duration_ms: input.duration_ms,
            language,
            model_id: input.model_id,
            injection_mode: input.injection_mode,
            raw_text: raw,
            formatted_text: formatted,
            search_folded,
            word_count,
        };

        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;

        conn.execute(
            "
            INSERT INTO transcripts (
                id, created_at_ms, duration_ms, language, model_id,
                injection_mode, raw_text, formatted_text, search_folded,
                word_count, deleted_at_ms
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL)
            ON CONFLICT(id) DO UPDATE SET
                duration_ms = excluded.duration_ms,
                language = excluded.language,
                model_id = excluded.model_id,
                injection_mode = excluded.injection_mode,
                raw_text = excluded.raw_text,
                formatted_text = excluded.formatted_text,
                search_folded = excluded.search_folded,
                word_count = excluded.word_count,
                deleted_at_ms = NULL
            ",
            params![
                item.id,
                item.created_at_ms,
                item.duration_ms as i64,
                item.language,
                item.model_id,
                item.injection_mode,
                item.raw_text,
                item.formatted_text,
                item.search_folded,
                item.word_count as i64,
            ],
        )?;

        Ok(item)
    }

    pub fn list(&self, query: &HistoryQuery) -> Result<Vec<HistoryItem>, AppError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;

        let limit = query
            .limit
            .unwrap_or(DEFAULT_QUERY_LIMIT)
            .clamp(1, MAX_QUERY_LIMIT) as i64;
        let offset = query.offset.unwrap_or(0) as i64;
        let lang_filter = query
            .language
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("all"))
            .map(|l| l.to_ascii_lowercase());

        let search_expr = query.query.as_deref().and_then(build_fts5_match_query);

        let items = if let Some(fts_query) = search_expr {
            if let Some(lang) = lang_filter {
                let mut stmt = conn.prepare(
                    "
                    SELECT t.id, t.created_at_ms, t.duration_ms, t.language, t.model_id,
                           t.injection_mode, t.raw_text, t.formatted_text, t.search_folded, t.word_count
                    FROM transcripts t
                    INNER JOIN transcripts_fts fts ON t.rowid = fts.rowid
                    WHERE transcripts_fts MATCH ?1
                      AND t.deleted_at_ms IS NULL
                      AND lower(t.language) = ?2
                    ORDER BY t.created_at_ms DESC
                    LIMIT ?3 OFFSET ?4
                    ",
                )?;
                let rows = stmt.query_map(params![fts_query, lang, limit, offset], row_to_item)?;
                rows.collect::<Result<Vec<_>, _>>()?
            } else {
                let mut stmt = conn.prepare(
                    "
                    SELECT t.id, t.created_at_ms, t.duration_ms, t.language, t.model_id,
                           t.injection_mode, t.raw_text, t.formatted_text, t.search_folded, t.word_count
                    FROM transcripts t
                    INNER JOIN transcripts_fts fts ON t.rowid = fts.rowid
                    WHERE transcripts_fts MATCH ?1
                      AND t.deleted_at_ms IS NULL
                    ORDER BY t.created_at_ms DESC
                    LIMIT ?2 OFFSET ?3
                    ",
                )?;
                let rows = stmt.query_map(params![fts_query, limit, offset], row_to_item)?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
        } else if let Some(lang) = lang_filter {
            let mut stmt = conn.prepare(
                "
                SELECT id, created_at_ms, duration_ms, language, model_id,
                       injection_mode, raw_text, formatted_text, search_folded, word_count
                FROM transcripts
                WHERE deleted_at_ms IS NULL
                  AND lower(language) = ?1
                ORDER BY created_at_ms DESC
                LIMIT ?2 OFFSET ?3
                ",
            )?;
            let rows = stmt.query_map(params![lang, limit, offset], row_to_item)?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let mut stmt = conn.prepare(
                "
                SELECT id, created_at_ms, duration_ms, language, model_id,
                       injection_mode, raw_text, formatted_text, search_folded, word_count
                FROM transcripts
                WHERE deleted_at_ms IS NULL
                ORDER BY created_at_ms DESC
                LIMIT ?1 OFFSET ?2
                ",
            )?;
            let rows = stmt.query_map(params![limit, offset], row_to_item)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        Ok(items)
    }

    /// Soft-deletes a transcript item so the Studio undo toast can call `restore_item`.
    pub fn delete_item(&self, id: &str) -> Result<bool, AppError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;
        let affected = conn.execute(
            "UPDATE transcripts SET deleted_at_ms = ?1 WHERE id = ?2 AND deleted_at_ms IS NULL",
            params![now_unix_ms(), id],
        )?;
        Ok(affected > 0)
    }

    /// Restores a previously soft-deleted transcript item.
    pub fn restore_item(&self, id: &str) -> Result<Option<HistoryItem>, AppError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;
        let affected = conn.execute(
            "UPDATE transcripts SET deleted_at_ms = NULL WHERE id = ?1",
            params![id],
        )?;
        if affected == 0 {
            return Ok(None);
        }
        let item = conn
            .query_row(
                "
                SELECT id, created_at_ms, duration_ms, language, model_id,
                       injection_mode, raw_text, formatted_text, search_folded, word_count
                FROM transcripts
                WHERE id = ?1 AND deleted_at_ms IS NULL
                ",
                params![id],
                row_to_item,
            )
            .optional()?;
        Ok(item)
    }

    /// Exports non-deleted matching transcripts as `.txt`, `.md`, or `.json`.
    pub fn export(
        &self,
        format: ExportFormat,
        query: &HistoryQuery,
        destination_path: Option<&Path>,
    ) -> Result<ExportHistoryResult, AppError> {
        let mut export_query = query.clone();
        if export_query.limit.is_none() {
            export_query.limit = Some(MAX_QUERY_LIMIT);
        }
        let items = self.list(&export_query)?;
        let content = format_export_payload(format, &items)?;

        let written_path = if let Some(dest) = destination_path {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            let tmp = dest.with_extension("vtot-export.tmp");
            fs::write(&tmp, content.as_bytes())?;
            fs::rename(&tmp, dest)?;
            Some(dest.display().to_string())
        } else {
            None
        };

        Ok(ExportHistoryResult {
            format,
            count: items.len(),
            content,
            path: written_path,
        })
    }

    /// Permanently clears all transcripts from history (used by Settings -> Clear All History).
    pub fn clear_all(&self) -> Result<usize, AppError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;
        let affected = conn.execute("DELETE FROM transcripts", [])?;
        Ok(affected)
    }

    /// Removes transcripts older than `days` days (`0` disables pruning).
    pub fn prune_older_than_days(&self, days: u32) -> Result<usize, AppError> {
        if days == 0 {
            return Ok(0);
        }
        let cutoff_ms = now_unix_ms().saturating_sub((days as i64) * 86_400_000);
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("history db lock poisoned".into()))?;
        let affected = conn.execute(
            "DELETE FROM transcripts WHERE created_at_ms < ?1",
            params![cutoff_ms],
        )?;
        Ok(affected)
    }

    /// Flushes WAL checkpoint cleanly before app exit.
    pub fn flush(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
}

fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryItem> {
    Ok(HistoryItem {
        id: row.get(0)?,
        created_at_ms: row.get(1)?,
        duration_ms: row.get::<_, i64>(2)?.max(0) as u64,
        language: row.get(3)?,
        model_id: row.get(4)?,
        injection_mode: row.get(5)?,
        raw_text: row.get(6)?,
        formatted_text: row.get(7)?,
        search_folded: row.get(8)?,
        word_count: row.get::<_, i64>(9)?.max(0) as u32,
    })
}

/// Folds user search query using `voice_core::fold_for_search` and quotes tokens safely for FTS5.
pub fn build_fts5_match_query(raw: &str) -> Option<String> {
    let folded = fold_for_search(raw);
    let mut terms = Vec::new();
    for part in folded.split_whitespace() {
        let cleaned: String = part
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !cleaned.is_empty() {
            terms.push(format!("\"{cleaned}\"*"));
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

fn format_export_payload(format: ExportFormat, items: &[HistoryItem]) -> Result<String, AppError> {
    match format {
        ExportFormat::Txt => {
            let mut out = String::new();
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str("\n\n---\n\n");
                }
                out.push_str(&format!(
                    "[{} | {} | {}]\n{}",
                    item.created_at_ms, item.language, item.model_id, item.formatted_text
                ));
            }
            Ok(out)
        }
        ExportFormat::Md => {
            let mut out = String::from("# VtoT Transcript History\n\n");
            for item in items {
                out.push_str(&format!(
                    "## {} · `{}` · `{}` ({} words)\n\n{}\n\n",
                    item.created_at_ms,
                    item.language,
                    item.model_id,
                    item.word_count,
                    item.formatted_text
                ));
            }
            Ok(out)
        }
        ExportFormat::Json => serde_json::to_string_pretty(items)
            .map_err(|e| AppError::Database(format!("failed to serialize history export: {e}"))),
    }
}

fn normalize_language(lang: &str) -> String {
    let trimmed = lang.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "fa" | "en" | "mixed" => trimmed,
        "" | "auto" => "fa".to_string(),
        other => other.to_string(),
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_persian_arabic_and_digit_folding_matches_uniformly() {
        let store = HistoryStore::open_in_memory().expect("open in-memory db");

        store
            .save_item(SaveHistoryItemInput {
                id: None,
                created_at_ms: Some(1_700_000_001_000),
                duration_ms: 2_400,
                language: "fa".into(),
                model_id: "tinyasr-fa-tzf7".into(),
                injection_mode: "clipboard_safe".into(),
                raw_text: "من می خواهم کتاب ۱۲۳ را بخوانم".into(),
                formatted_text: "من می‌خواهم کتاب ۱۲۳ را بخوانم".into(),
            })
            .expect("save persian item");

        store
            .save_item(SaveHistoryItemInput {
                id: None,
                created_at_ms: Some(1_700_000_002_000),
                duration_ms: 1_500,
                language: "en".into(),
                model_id: "tinyasr-fa-tzf7".into(),
                injection_mode: "auto_type".into(),
                raw_text: "Hello WebGL2 liquid ring".into(),
                formatted_text: "Hello WebGL2 liquid ring".into(),
            })
            .expect("save english item");

        // Search using Arabic ك + ي + Arabic-Indic digits ١٢٣ must match Persian کتاب + می‌خواهم + ۱۲۳!
        let hits = store
            .list(&HistoryQuery {
                query: Some("كتاب ١٢٣".into()),
                ..Default::default()
            })
            .expect("fts arabic query");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].formatted_text.contains("می‌خواهم"));

        // Search with ASCII digits and Arabic ye without ZWNJ must also match
        let hits2 = store
            .list(&HistoryQuery {
                query: Some("مي خواهم 123".into()),
                ..Default::default()
            })
            .expect("fts mixed query");
        assert_eq!(hits2.len(), 1);

        // Language filter isolates EN record
        let en_only = store
            .list(&HistoryQuery {
                language: Some("en".into()),
                ..Default::default()
            })
            .expect("language filter");
        assert_eq!(en_only.len(), 1);
        assert_eq!(en_only[0].language, "en");
    }

    #[test]
    fn soft_delete_and_restore_undo_roundtrip() {
        let store = HistoryStore::open_in_memory().expect("open in-memory db");

        let saved = store
            .save_item(SaveHistoryItemInput {
                id: None,
                created_at_ms: Some(1_700_000_010_000),
                duration_ms: 1_000,
                language: "mixed".into(),
                model_id: "tinyasr-fa-tzf7".into(),
                injection_mode: "clipboard_safe".into(),
                raw_text: "تست WebGL2".into(),
                formatted_text: "تست WebGL2".into(),
            })
            .expect("save item");

        assert!(store.delete_item(&saved.id).expect("soft delete"));
        // Must be hidden from normal list & FTS search
        assert!(store.list(&HistoryQuery::default()).unwrap().is_empty());
        assert!(store
            .list(&HistoryQuery {
                query: Some("WebGL2".into()),
                ..Default::default()
            })
            .unwrap()
            .is_empty());

        // Undo restore brings it back intact
        let restored = store
            .restore_item(&saved.id)
            .expect("restore")
            .expect("item should exist");
        assert_eq!(restored.id, saved.id);
        assert_eq!(restored.formatted_text, "تست WebGL2");
        assert_eq!(store.list(&HistoryQuery::default()).unwrap().len(), 1);
    }

    #[test]
    fn export_formats_txt_md_json_and_file_write() {
        let store = HistoryStore::open_in_memory().expect("open in-memory db");
        store
            .save_item(SaveHistoryItemInput {
                id: Some("01900000-0000-7000-8000-000000000001".into()),
                created_at_ms: Some(1_700_000_020_000),
                duration_ms: 3_200,
                language: "fa".into(),
                model_id: "tinyasr-fa-tzf7".into(),
                injection_mode: "auto_type".into(),
                raw_text: "سلام دنیا".into(),
                formatted_text: "سلام دنیا".into(),
            })
            .expect("save");

        let txt = store
            .export(ExportFormat::Txt, &HistoryQuery::default(), None)
            .expect("export txt");
        assert_eq!(txt.count, 1);
        assert!(txt.content.contains("سلام دنیا"));

        let md = store
            .export(ExportFormat::Md, &HistoryQuery::default(), None)
            .expect("export md");
        assert!(md.content.starts_with("# VtoT Transcript History"));
        assert!(md.content.contains("سلام دنیا"));

        let dest = std::env::temp_dir().join(format!("vtot-export-{}.json", Uuid::now_v7()));
        let json = store
            .export(ExportFormat::Json, &HistoryQuery::default(), Some(&dest))
            .expect("export json");
        assert_eq!(json.count, 1);
        let parsed: Vec<HistoryItem> = serde_json::from_str(&json.content).expect("valid json");
        assert_eq!(parsed[0].formatted_text, "سلام دنیا");
        assert!(dest.exists());
        let _ = fs::remove_file(&dest);
    }
}
