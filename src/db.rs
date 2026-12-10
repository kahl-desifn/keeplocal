//! SQLite storage with an FTS5 index over the extracted document text.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

use crate::classify::Classified;
use crate::error::{AppError, Result};
use crate::model::{DocKind, Document, Warranty};

const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS docs (
    id              INTEGER PRIMARY KEY,
    title           TEXT NOT NULL,
    kind            TEXT NOT NULL,
    path            TEXT NOT NULL UNIQUE,
    vendor          TEXT,
    total           TEXT,
    purchased_on    TEXT,
    warranty_months INTEGER,
    warranty_expires TEXT,
    text            TEXT NOT NULL,
    created_at      TEXT NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
    title, text, vendor,
    content='docs',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS docs_ai AFTER INSERT ON docs BEGIN
    INSERT INTO docs_fts(rowid, title, text, vendor) VALUES (new.id, new.title, new.text, new.vendor);
END;
CREATE TRIGGER IF NOT EXISTS docs_ad AFTER DELETE ON docs BEGIN
    INSERT INTO docs_fts(docs_fts, rowid, title, text, vendor) VALUES ('delete', old.id, old.title, old.text, old.vendor);
END;
CREATE TRIGGER IF NOT EXISTS docs_au AFTER UPDATE ON docs BEGIN
    INSERT INTO docs_fts(docs_fts, rowid, title, text, vendor) VALUES ('delete', old.id, old.title, old.text, old.vendor);
    INSERT INTO docs_fts(rowid, title, text, vendor) VALUES (new.id, new.title, new.text, new.vendor);
END;
";

/// A document about to be written.
#[derive(Debug, Clone)]
pub struct NewDocument {
    pub title: String,
    pub path: String,
    pub text: String,
    pub classified: Classified,
}

/// A search result with its rank and highlighted snippet.
#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub document: Document,
    pub rank: f64,
    pub snippet: String,
}

/// Handle to the local database.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    /// Open (and create) the database at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Open a throwaway in-memory database (tests and `--db :memory:`).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn init(conn: &Connection) -> Result<()> {
        let has_fts5: i64 = conn.query_row(
            "SELECT sqlite_compileoption_used('ENABLE_FTS5')",
            [],
            |row| row.get(0),
        )?;
        if has_fts5 != 1 {
            return Err(AppError::NoFts5);
        }
        // WAL returns a row; the value itself does not matter.
        let _mode: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .unwrap_or_default();
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA)?;
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::msg("database lock poisoned"))
    }

    /// Insert or update a document identified by its path. Returns the row id.
    pub fn upsert(&self, doc: &NewDocument) -> Result<i64> {
        let fields = &doc.classified.fields;
        let kind = fields.kind.unwrap_or(DocKind::Other);
        let expires = warranty_expiry(fields.purchased_on, fields.warranty_months);
        let created_at = Utc::now().to_rfc3339();
        let conn = self.lock()?;
        let mut stmt = conn.prepare_cached(INSERT_SQL)?;
        let id: i64 = stmt.query_row(
            params![
                doc.title,
                kind.to_string(),
                doc.path,
                fields.vendor,
                fields.total,
                fields.purchased_on.map(|d| d.to_string()),
                fields.warranty_months,
                expires.map(|d| d.to_string()),
                doc.text,
                created_at,
            ],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    /// Insert many documents in one transaction. Returns one id per document;
    /// `None` marks a row that failed to write, so callers can report per file.
    pub fn upsert_all(&self, docs: &[NewDocument]) -> Result<Vec<Option<i64>>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut ids = Vec::with_capacity(docs.len());
        {
            let mut stmt = tx.prepare_cached(INSERT_SQL)?;
            for doc in docs {
                let fields = &doc.classified.fields;
                let kind = fields.kind.unwrap_or(DocKind::Other);
                let expires = warranty_expiry(fields.purchased_on, fields.warranty_months);
                let created_at = Utc::now().to_rfc3339();
                let result: rusqlite::Result<i64> = stmt.query_row(
                    params![
                        doc.title,
                        kind.to_string(),
                        doc.path,
                        fields.vendor,
                        fields.total,
                        fields.purchased_on.map(|d| d.to_string()),
                        fields.warranty_months,
                        expires.map(|d| d.to_string()),
                        doc.text,
                        created_at,
                    ],
                    |row| row.get(0),
                );
                ids.push(result.ok());
            }
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Every document, newest first.
    pub fn list(&self, limit: usize) -> Result<Vec<Document>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM docs ORDER BY id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![limit as i64], row_to_document)?;
        collect(rows)
    }

    /// Documents whose warranty expires on or before `until`.
    pub fn warranties_until(&self, until: Option<NaiveDate>) -> Result<Vec<Document>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM docs WHERE warranty_expires IS NOT NULL AND (?1 IS NULL OR warranty_expires <= ?1)
             ORDER BY warranty_expires ASC"
        ))?;
        let rows = stmt.query_map(params![until.map(|d| d.to_string())], row_to_document)?;
        collect(rows)
    }

    /// Full-text search over title, body and vendor.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let match_expr = fts_query(query);
        if match_expr.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.lock()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS_PREFIXED}, bm25(docs_fts) AS rank, snippet(docs_fts, 1, '[', ']', '...', 12) AS snip
             FROM docs_fts JOIN docs ON docs.id = docs_fts.rowid
             WHERE docs_fts MATCH ?1
             ORDER BY rank
             LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![match_expr, limit as i64], |row| {
            let document = row_to_document(row)?;
            let rank: f64 = row.get("rank")?;
            let snippet: String = row.get("snip")?;
            Ok(SearchHit {
                document,
                rank,
                snippet,
            })
        })?;
        collect(rows)
    }

    /// Number of stored documents.
    pub fn count(&self) -> Result<i64> {
        let conn = self.lock()?;
        Ok(conn.query_row("SELECT COUNT(*) FROM docs", [], |row| row.get(0))?)
    }

    /// One document by id.
    pub fn get(&self, id: i64) -> Result<Option<Document>> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM docs WHERE id = ?1"),
                params![id],
                row_to_document,
            )
            .optional()?)
    }
}

const INSERT_SQL: &str = "INSERT INTO docs (title, kind, path, vendor, total, purchased_on,
        warranty_months, warranty_expires, text, created_at)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
     ON CONFLICT(path) DO UPDATE SET
        title = excluded.title,
        kind = excluded.kind,
        vendor = excluded.vendor,
        total = excluded.total,
        purchased_on = excluded.purchased_on,
        warranty_months = excluded.warranty_months,
        warranty_expires = excluded.warranty_expires,
        text = excluded.text
     RETURNING id";

fn warranty_expiry(purchased: Option<NaiveDate>, months: Option<u32>) -> Option<NaiveDate> {
    match (purchased, months) {
        (Some(purchased), Some(months)) if months > 0 => {
            Some(Warranty::from_purchase(purchased, months).expires_on)
        }
        _ => None,
    }
}

const COLUMNS: &str =
    "id, title, kind, path, vendor, total, purchased_on, warranty_months, warranty_expires";
const COLUMNS_PREFIXED: &str = "docs.id, docs.title, docs.kind, docs.path, docs.vendor, docs.total, docs.purchased_on, docs.warranty_months, docs.warranty_expires";

fn collect<T, F>(rows: rusqlite::MappedRows<'_, F>) -> Result<Vec<T>>
where
    F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn row_to_document(row: &Row<'_>) -> rusqlite::Result<Document> {
    let kind_raw: String = row.get("kind")?;
    let purchased_raw: Option<String> = row.get("purchased_on")?;
    let months: Option<u32> = row
        .get::<_, Option<i64>>("warranty_months")?
        .and_then(|m| u32::try_from(m).ok());
    let expires_raw: Option<String> = row.get("warranty_expires")?;
    let warranty = match (months, expires_raw.as_deref()) {
        (Some(months), Some(expires)) => NaiveDate::parse_from_str(expires, "%Y-%m-%d")
            .ok()
            .map(|expires_on| Warranty { months, expires_on }),
        _ => None,
    };
    Ok(Document {
        id: row.get("id")?,
        title: row.get("title")?,
        kind: kind_raw.parse().unwrap_or(DocKind::Other),
        path: row.get("path")?,
        purchased_on: purchased_raw.and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()),
        vendor: row.get("vendor")?,
        total: row.get("total")?,
        warranty,
    })
}

/// Turn user input into a safe FTS5 MATCH expression: every token is quoted so
/// punctuation, quotes and FTS operators cannot break the query.
#[must_use]
pub fn fts_query(input: &str) -> String {
    input
        .split_whitespace()
        .map(|token| token.replace(['"', '\''], ""))
        .filter(|token| !token.is_empty())
        .map(|token| format!("\"{token}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{regex_classify, Classified, Source};

    fn new_doc(path: &str, title: &str, text: &str) -> NewDocument {
        NewDocument {
            title: title.to_string(),
            path: path.to_string(),
            text: text.to_string(),
            classified: Classified {
                fields: regex_classify(text),
                source: Source::RegexFallback("test".to_string()),
            },
        }
    }

    #[test]
    fn upsert_is_idempotent_per_path() {
        let store = Store::open_in_memory().expect("store");
        let doc = new_doc(
            "/tmp/a.txt",
            "Bosch receipt",
            "Vendor: Bosch\nTotal: 10.00\n",
        );
        let first = store.upsert(&doc).expect("insert");
        let second = store.upsert(&doc).expect("update");
        assert_eq!(first, second);
        assert_eq!(store.count().expect("count"), 1);
    }

    #[test]
    fn search_finds_terms_across_title_and_body() {
        let store = Store::open_in_memory().expect("store");
        store
            .upsert(&new_doc("/tmp/a.txt", "Bosch drill", "Warranty 24 months"))
            .expect("a");
        store
            .upsert(&new_doc("/tmp/b.txt", "Ikea desk", "Assembly manual"))
            .expect("b");
        let hits = store.search("bosch", 10).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document.title, "Bosch drill");
        let body_hits = store.search("assembly", 10).expect("search");
        assert_eq!(body_hits.len(), 1);
    }

    #[test]
    fn search_with_punctuation_does_not_error() {
        let store = Store::open_in_memory().expect("store");
        store
            .upsert(&new_doc("/tmp/a.txt", "Bosch drill", "body"))
            .expect("a");
        let hits = store.search("\"bosch\" (drill", 10).expect("search");
        assert_eq!(hits.len(), 1);
        assert!(store.search("   ", 10).expect("empty").is_empty());
    }

    #[test]
    fn arabic_terms_are_searchable() {
        let store = Store::open_in_memory().expect("store");
        store
            .upsert(&new_doc(
                "/tmp/ar.txt",
                "فاتورة متجر النور",
                "ضمان سنة كاملة",
            ))
            .expect("ar");
        let hits = store.search("النور", 10).expect("search");
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn warranty_rows_are_filtered_by_date() {
        let store = Store::open_in_memory().expect("store");
        store
            .upsert(&new_doc(
                "/tmp/w.txt",
                "Drill",
                "Vendor: Bosch\nDate: 2026-01-31\nWarranty: 24 months",
            ))
            .expect("w");
        let all = store.warranties_until(None).expect("all");
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].warranty_expires(),
            NaiveDate::from_ymd_opt(2028, 1, 31)
        );
        let early = store
            .warranties_until(NaiveDate::from_ymd_opt(2027, 1, 1))
            .expect("early");
        assert!(early.is_empty());
    }

    #[test]
    fn update_keeps_the_fts_index_in_sync() {
        let store = Store::open_in_memory().expect("store");
        store
            .upsert(&new_doc("/tmp/a.txt", "Old title", "alpha"))
            .expect("a");
        store
            .upsert(&new_doc("/tmp/a.txt", "New title", "beta"))
            .expect("a2");
        assert!(store.search("alpha", 10).expect("old").is_empty());
        assert_eq!(store.search("beta", 10).expect("new").len(), 1);
    }
}
