//! Error types shared by the library and the CLI.

use std::path::PathBuf;

/// Everything keeplocal can fail with.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("i/o error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid utf-8 in {path}")]
    NotUtf8 { path: PathBuf },

    #[error("cannot parse {what}: {value}")]
    Parse { what: &'static str, value: String },

    #[error("pdf text extraction failed for {path}: {reason}")]
    Pdf { path: PathBuf, reason: String },

    #[error("this SQLite build has no FTS5 support")]
    NoFts5,

    #[error("http server error: {0}")]
    Server(String),

    #[error("{0}")]
    Message(String),
}

impl AppError {
    /// Wrap an I/O error with the path that caused it.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Build a plain message error.
    pub fn msg(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

impl From<std::io::Error> for AppError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            path: PathBuf::from("<unknown>"),
            source,
        }
    }
}

/// Convenience result alias.
pub type Result<T> = std::result::Result<T, AppError>;
