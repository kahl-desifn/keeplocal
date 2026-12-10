//! Turn a file on disk into text the classifier can read.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{AppError, Result};

/// File extensions we treat as plain text.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "log", "eml", "html", "htm", "xml", "yaml",
    "yml", "toml",
];

/// Extract the text of one document. Unsupported binaries yield an empty string
/// so the document is still filed under its filename.
pub fn extract_text(path: &Path) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if ext == "pdf" {
        return pdf_text(path);
    }
    if TEXT_EXTENSIONS.contains(&ext.as_str()) || ext.is_empty() {
        return read_text(path);
    }
    Ok(String::new())
}

fn read_text(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|e| AppError::io(path, e))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn pdf_text(path: &Path) -> Result<String> {
    let output = Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()
        .map_err(|e| AppError::Pdf {
            path: path.to_path_buf(),
            reason: format!("pdftotext not runnable: {e}"),
        })?;

    if !output.status.success() {
        return Err(AppError::Pdf {
            path: path.to_path_buf(),
            reason: format!("pdftotext exited with {}", output.status),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Expand the given paths into a sorted list of files, walking directories.
pub fn collect_files(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for input in inputs {
        if input.is_dir() {
            walk_dir(input, 0, &mut out)?;
        } else if input.is_file() {
            out.push(input.clone());
        } else {
            return Err(AppError::msg(format!(
                "no such file or directory: {}",
                input.display()
            )));
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn walk_dir(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<()> {
    if depth > 8 {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| AppError::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| AppError::io(dir, e))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            walk_dir(&path, depth + 1, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Human title for a document: the filename without extension, underscores
/// turned into spaces.
#[must_use]
pub fn title_for(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let cleaned = stem.replace(['_', '-'], " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "document".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn title_strips_extension_and_separators() {
        assert_eq!(
            title_for(Path::new("/tmp/bosch_drill-receipt.txt")),
            "bosch drill receipt"
        );
    }

    #[test]
    fn collects_files_recursively_and_skips_hidden() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nested = dir.path().join("2026");
        fs::create_dir_all(&nested).expect("mkdir");
        let mut a = fs::File::create(dir.path().join("a.txt")).expect("create");
        a.write_all(b"hello").expect("write");
        let mut b = fs::File::create(nested.join("b.md")).expect("create");
        b.write_all(b"world").expect("write");
        fs::create_dir_all(dir.path().join(".hidden")).expect("mkdir");
        fs::File::create(dir.path().join(".hidden").join("c.txt")).expect("create");

        let files = collect_files(&[dir.path().to_path_buf()]).expect("collect");
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn missing_path_is_an_error() {
        let err = collect_files(&[PathBuf::from("/nonexistent/keeplocal/x.txt")]);
        assert!(err.is_err());
    }

    #[test]
    fn non_utf8_text_is_lossily_decoded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("latin1.txt");
        fs::write(&path, [0x52, 0xe9, 0x63, 0x75]).expect("write");
        let text = extract_text(&path).expect("extract");
        assert!(text.starts_with('R'));
    }
}
