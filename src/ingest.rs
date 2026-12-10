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

/// Import every file under `inputs`, one report per file. A file that fails to
/// extract is reported with its error and does not stop the rest.
pub fn ingest_paths(
    store: &Store,
    inputs: &[PathBuf],
    ollama: Option<(&str, &str)>,
) -> Result<Vec<IngestReport>> {
    let files = collect_files(inputs)?;
    let mut reports = Vec::with_capacity(files.len());
    for path in files {
        let title = title_for(&path);
        let display = path.display().to_string();
        match extract_text(&path) {
            Ok(text) => {
                let classified: Classified = classify(&text, ollama);
                let new_doc = NewDocument {
                    title: title.clone(),
                    path: display.clone(),
                    text: text.clone(),
                    classified: classified.clone(),
                };
                match store.upsert(&new_doc) {
                    Ok(id) => reports.push(report_for(
                        &display,
                        &title,
                        id,
                        &classified,
                        text.chars().count(),
                    )),
                    Err(err) => reports.push(failed(&display, &title, err.to_string())),
                }
            }
            Err(err) => reports.push(failed(&display, &title, err.to_string())),
        }
    }
    Ok(reports)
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
pub fn all_ok(reports: &[IngestReport]) -> bool {
    reports.iter().all(|r| r.error.is_none())
}
