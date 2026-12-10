//! keeplocal: offline-first document and warranty vault.
//!
//! Everything stays on the machine that runs it: documents are indexed into a
//! local SQLite database and every derived value can be rebuilt from disk.

pub mod model;

pub use model::{DocKind, Document, Warranty};

/// Human readable summary used by the CLI `list` command.
pub fn summary_line(doc: &Document) -> String {
    match &doc.warranty {
        Some(w) => format!(
            "{} [{}] warranty until {}",
            doc.title, doc.kind, w.expires_on
        ),
        None => format!("{} [{}]", doc.title, doc.kind),
    }
}
