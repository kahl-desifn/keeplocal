//! Shared import pipeline used by the CLI and the HTTP API.

use std::path::PathBuf;

use serde::Serialize;

use crate::classify::{classify, Classified};
use crate::db::{NewDocument, Store};
use crate::error::Result;
use crate::extract::{collect_files, extract_text, title_for};
use crate::model::DocKind;

/// One line of the import report.
#[derive(Debug, Clone, Serialize)]
pub struct IngestReport {
    pub path: String,
    pub title: String,
    pub id: Option<i64>,
    pub kind: String,
    pub vendor: Option<String>,
    pub purchased_on: Option<String>,
    pub total: Option<String>,
    pub warranty_expires: Option<String>,
    pub engine: String,
    pub text_chars: usize,
    pub error: Option<String>,
}

/// Documents per transaction, and the byte budget that caps how much document
/// text is held in memory before the chunk is flushed.
const CHUNK_DOCS: usize = 256;
const CHUNK_BYTES: usize = 8 * 1024 * 1024;

type Pending = (String, String, Classified, usize);

/// Import every file under `inputs`, one report per file. A file that fails to
/// extract is reported with its error and does not stop the rest.
pub fn ingest_paths(
    store: &Store,
    inputs: &[PathBuf],
    ollama: Option<(&str, &str)>,
) -> Result<Vec<IngestReport>> {
    let files = collect_files(inputs)?;
    let mut reports = Vec::with_capacity(files.len());
    let mut documents: Vec<NewDocument> = Vec::new();
    let mut pending: Vec<Pending> = Vec::new();
    let mut slots: Vec<Option<IngestReport>> = Vec::new();
    let mut buffered_bytes = 0usize;

    for path in &files {
        let title = title_for(path);
        let display = path.display().to_string();
        match extract_text(path) {
            Ok(text) => {
                let classified: Classified = classify(&text, ollama);
                let text_chars = text.chars().count();
                buffered_bytes += text.len();
                documents.push(NewDocument {
                    title: title.clone(),
                    path: display.clone(),
                    text,
                    classified: classified.clone(),
                });
                pending.push((display, title, classified, text_chars));
                slots.push(None);
            }
            Err(err) => {
                slots.push(Some(failed(&display, &title, err.to_string())));
            }
        }
        if documents.len() >= CHUNK_DOCS || buffered_bytes >= CHUNK_BYTES {
            flush(
                store,
                &mut documents,
                &mut pending,
                &mut slots,
                &mut reports,
            )?;
            buffered_bytes = 0;
        }
    }
    flush(
        store,
        &mut documents,
        &mut pending,
        &mut slots,
        &mut reports,
    )?;
    Ok(reports)
}

fn flush(
    store: &Store,
    documents: &mut Vec<NewDocument>,
    pending: &mut Vec<Pending>,
    slots: &mut Vec<Option<IngestReport>>,
    reports: &mut Vec<IngestReport>,
) -> Result<()> {
    if slots.is_empty() {
        return Ok(());
    }
    let ids = store.upsert_all(documents)?;
    let mut ids = ids.into_iter();
    let mut pending = std::mem::take(pending).into_iter();
    for slot in std::mem::take(slots) {
        if let Some(done) = slot {
            reports.push(done);
        } else {
            let Some((path, title, classified, text_chars)) = pending.next() else {
                continue;
            };
            match ids.next().flatten() {
                Some(id) => {
                    reports.push(report_for(&path, &title, id, &classified, text_chars));
                }
                None => reports.push(failed(
                    &path,
                    &title,
                    "row could not be written".to_string(),
                )),
            }
        }
    }
    documents.clear();
    Ok(())
}

fn report_for(
    path: &str,
    title: &str,
    id: i64,
    classified: &Classified,
    text_chars: usize,
) -> IngestReport {
    let fields = &classified.fields;
    let warranty_expires = match (fields.purchased_on, fields.warranty_months) {
        (Some(purchased), Some(months)) if months > 0 => Some(
            crate::model::Warranty::from_purchase(purchased, months)
                .expires_on
                .to_string(),
        ),
        _ => None,
    };
    IngestReport {
        path: path.to_string(),
        title: title.to_string(),
        id: Some(id),
        kind: fields.kind.unwrap_or(DocKind::Other).to_string(),
        vendor: fields.vendor.clone(),
        purchased_on: fields.purchased_on.map(|d| d.to_string()),
        total: fields.total.clone(),
        warranty_expires,
        engine: match &classified.source {
            crate::classify::Source::Ollama => "ollama".to_string(),
            crate::classify::Source::RegexFallback(reason) => format!("regex-fallback ({reason})"),
        },
        text_chars,
        error: None,
    }
}

fn failed(path: &str, title: &str, error: String) -> IngestReport {
    IngestReport {
        path: path.to_string(),
        title: title.to_string(),
        id: None,
        kind: "other".to_string(),
        vendor: None,
        purchased_on: None,
        total: None,
        warranty_expires: None,
        engine: "none".to_string(),
        text_chars: 0,
        error: Some(error),
    }
}

/// True when every file imported cleanly.
#[must_use]
pub fn all_ok(reports: &[IngestReport]) -> bool {
    reports.iter().all(|r| r.error.is_none())
}
