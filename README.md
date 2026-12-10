# keeplocal

Offline-first document and warranty vault. Receipts, invoices and warranty papers stay on
your machine: keeplocal extracts their text, tags them, indexes them in SQLite FTS5 and turns
warranty expiries into an iCalendar file. No account, no cloud, no telemetry.

```sh
cargo run --release -- import ~/Documents/receipts && cargo run --release -- serve
```

## Why

Warranty papers and receipts arrive as PDFs and photos, get filed in a folder, and are never
looked at again until something breaks. keeplocal keeps them local and makes the two questions
you actually ask answerable: *where is that receipt* and *when does this warranty end*.

## What works today (BUILD phase)

- `import <paths...>` walks files and directories, extracts text (plain text, Markdown, CSV, PDF
  via `pdftotext`), classifies each document and stores it in SQLite.
- Classification is regex first (English and Arabic wording) with an optional local Ollama model;
  when the model is missing or slow it falls back to regex and records why.
- SQLite FTS5 index over title, body and vendor, with a `unicode61` tokenizer so Arabic and other
  non-Latin scripts are searchable.
- `search`, `list`, `stats`, `export-ics`, and `serve` (embedded web UI + JSON API).
- `.ics` export with RFC 5545 escaping, 75-octet line folding and a 7-day reminder alarm.

## Install

```sh
cargo install --path .          # from a clone
# or
cargo build --release && ./target/release/keeplocal --help
```

PDF text extraction needs `pdftotext` (poppler-utils). Everything else is self-contained.

## CLI

| Command | What it does |
| --- | --- |
| `keeplocal import <paths...>` | Extract, classify and index files or directories (JSON per file) |
| `keeplocal list [--limit N] [--json]` | Recent documents with warranty expiry |
| `keeplocal search <terms> [--limit N] [--json]` | FTS5 search with highlighted snippets |
| `keeplocal export-ics [--out FILE] [--within-days N]` | Write warranty expiries as iCalendar |
| `keeplocal serve [--addr HOST:PORT]` | Embedded UI and JSON API (default 127.0.0.1:8787) |
| `keeplocal stats` | Document count, warranties, next expiry |

Global flags: `--db PATH`, `--ollama-url URL`, `--ollama-model NAME`, `--no-ollama`.

## HTTP API

| Route | Purpose |
| --- | --- |
| `GET /` | Embedded single-page UI |
| `GET /api/docs` | All documents |
| `GET /api/search?q=` | FTS5 search |
| `POST /api/import` | `{"paths": ["..."]}` |
| `GET /api/warranties.ics` | Calendar feed |
| `GET /healthz` | Liveness |

## Verification

Nothing here is claimed on the strength of unit tests alone. `scripts/e2e.sh` builds the release
binary, imports the real fixtures in `fixtures/` (including a real PDF and an Arabic receipt),
and asserts exact outputs, exit codes, the HTTP API and the parsed `.ics`. Raw run logs live in
`docs/evidence/`, and `docs/VERIFICATION.md` records what was verified, how, and what is not.

```sh
cargo build --release && ./scripts/e2e.sh
```

## Roadmap

- Vendor extraction on reflowed PDF text is currently over-eager; tightening it is the first
  HARDEN item.
- Optional OCR for photographed receipts (currently filename-only).
- Encrypted at-rest database option.

## License

MIT
