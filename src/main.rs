//! keeplocal command line entry point.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::Context;
use chrono::{Duration, NaiveDate, Utc};
use clap::{Parser, Subcommand};
use keeplocal::db::Store;
use keeplocal::error::AppError;
use keeplocal::ingest::{all_ok, ingest_paths};
use keeplocal::{ics, server};

#[derive(Debug, Parser)]
#[command(
    name = "keeplocal",
    version,
    about = "Offline-first document and warranty vault"
)]
struct Cli {
    /// SQLite database file.
    #[arg(
        long,
        global = true,
        default_value = "keeplocal.db",
        env = "KEEPLOCAL_DB"
    )]
    db: PathBuf,

    /// Base URL of a local Ollama server.
    #[arg(
        long,
        global = true,
        default_value = "http://127.0.0.1:11434",
        env = "KEEPLOCAL_OLLAMA_URL"
    )]
    ollama_url: String,

    /// Ollama model used for classification.
    #[arg(
        long,
        global = true,
        default_value = "llama3.2",
        env = "KEEPLOCAL_OLLAMA_MODEL"
    )]
    ollama_model: String,

    /// Never call Ollama; classify with regex only.
    #[arg(long, global = true)]
    no_ollama: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Import files or directories and index them.
    Import {
        /// Files or directories to import.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// List the most recent documents.
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Full-text search across titles, text and vendors.
    Search {
        /// Search terms.
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Write warranty expiries as an iCalendar file.
    ExportIcs {
        /// Output .ics path.
        #[arg(long, default_value = "warranties.ics")]
        out: PathBuf,
        /// Only include warranties expiring within this many days.
        #[arg(long)]
        within_days: Option<i64>,
    },
    /// Serve the embedded web UI.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8787")]
        addr: String,
    },
    /// Print database statistics.
    Stats,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .try_init()
        .ok();

    let cli = Cli::parse();
    let store =
        Store::open(&cli.db).with_context(|| format!("opening database {}", cli.db.display()))?;
    let ollama = if cli.no_ollama {
        None
    } else {
        Some((cli.ollama_url.clone(), cli.ollama_model.clone()))
    };

    match cli.command {
        Command::Import { paths } => {
            let borrowed = ollama
                .as_ref()
                .map(|(url, model)| (url.as_str(), model.as_str()));
            let reports = ingest_paths(&store, &paths, borrowed)?;
            for report in &reports {
                println!("{}", serde_json::to_string(report)?);
            }
            if !all_ok(&reports) {
                std::process::exit(1);
            }
        }
        Command::List { limit, json } => {
            let documents = store.list(limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&documents)?);
            } else {
                println!(
                    "{:>4}  {:<12}  {:<32}  warranty ends",
                    "id", "kind", "title"
                );
                for doc in &documents {
                    let expires = doc
                        .warranty_expires()
                        .map(|d| d.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    println!(
                        "{:>4}  {:<12}  {:<32}  {}",
                        doc.id,
                        doc.kind.to_string(),
                        doc.title,
                        expires
                    );
                }
                println!("{} document(s)", documents.len());
            }
        }
        Command::Search { query, limit, json } => {
            let hits = store.search(&query, limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else {
                for hit in &hits {
                    let expires = hit
                        .document
                        .warranty_expires()
                        .map(|d| d.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    println!(
                        "{:>4}  {:<12}  {:<32}  {}  {}",
                        hit.document.id,
                        hit.document.kind.to_string(),
                        hit.document.title,
                        expires,
                        hit.snippet
                    );
                }
                println!("{} hit(s)", hits.len());
            }
        }
        Command::ExportIcs { out, within_days } => {
            let until: Option<NaiveDate> =
                within_days.map(|days| (Utc::now() + Duration::days(days)).date_naive());
            let documents = store.warranties_until(until)?;
            let body = ics::calendar(&documents, Utc::now());
            std::fs::write(&out, body).map_err(|e| AppError::io(&out, e))?;
            println!("wrote {} event(s) to {}", documents.len(), out.display());
        }
        Command::Serve { addr } => {
            let parsed: SocketAddr = addr
                .parse()
                .map_err(|e| AppError::msg(format!("bad --addr {addr}: {e}")))?;
            server::serve(server::AppState { store, ollama }, parsed).await?;
        }
        Command::Stats => {
            let count = store.count()?;
            let upcoming = store.warranties_until(None)?;
            println!("documents: {count}");
            println!("with warranty: {}", upcoming.len());
            if let Some(next) = upcoming.first().and_then(|d| d.warranty_expires()) {
                println!("next expiry: {next}");
            }
            println!("database: {}", Path::new(&cli.db).display());
        }
    }
    Ok(())
}
