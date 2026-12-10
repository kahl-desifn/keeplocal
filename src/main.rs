//! Command line entry point for keeplocal.

use anyhow::Result;
use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use keeplocal::model::{DocKind, Document, Warranty};

#[derive(Debug, Parser)]
#[command(
    name = "keeplocal",
    version,
    about = "Offline-first document and warranty vault"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show the warranty status of a document bought on a date.
    Warranty {
        /// Purchase date in YYYY-MM-DD form.
        #[arg(long)]
        purchased: NaiveDate,
        /// Warranty length in months.
        #[arg(long, default_value_t = 12)]
        months: u32,
        /// Date used as "today" (defaults to the system date).
        #[arg(long)]
        today: Option<NaiveDate>,
    },
    /// Print a one line summary for a document of the given kind.
    Preview {
        /// Document kind: receipt, invoice, warranty, manual, contract, other.
        #[arg(long, default_value = "other")]
        kind: DocKind,
        /// Document title.
        title: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Warranty {
            purchased,
            months,
            today,
        } => {
            let warranty = Warranty::from_purchase(purchased, months);
            let today = today.unwrap_or_else(|| chrono::Local::now().date_naive());
            println!(
                "warranty expires {} ({} days left)",
                warranty.expires_on,
                warranty.days_left(today)
            );
        }
        Command::Preview { kind, title } => {
            let doc = Document {
                id: 0,
                title,
                kind,
                path: String::new(),
                purchased_on: None,
                vendor: None,
                warranty: None,
            };
            println!("{}", keeplocal::summary_line(&doc));
        }
    }
    Ok(())
}
