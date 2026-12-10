#![allow(clippy::missing_errors_doc)] // every fallible API returns crate::error::AppError, documented once in error.rs
//! keeplocal: offline-first document and warranty vault.
//!
//! Everything stays on the machine that runs it. Documents are extracted to
//! text, classified locally (regex first, a local Ollama model when available),
//! indexed in SQLite with FTS5, and warranty expiries can be exported as iCalendar.

pub mod classify;
pub mod db;
pub mod error;
pub mod extract;
pub mod ics;
pub mod ingest;
pub mod model;
pub mod server;

pub use error::{AppError, Result};
pub use model::{DocKind, Document, Warranty};
