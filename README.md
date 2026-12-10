# keeplocal

Offline-first document and warranty vault: a single Rust binary that extracts, tags and indexes
your receipts, invoices and warranty papers on your own machine, then tells you when each warranty
ends.

```sh
cargo install --path . && keeplocal import ~/Documents/receipts && keeplocal serve
```

No account, no cloud, no telemetry. Your documents never leave the disk they are on.

## The problem

Warranty papers and receipts arrive as PDFs and photos, get dropped in a folder, and are never
looked at again until something breaks. The two questions people actually ask are *where is that
receipt* and *when does this warranty end*, and a folder of PDFs answers neither. keeplocal reads
them, tags them, indexes the text, and exports the expiries as a calendar feed.

## Quick start

```sh
keeplocal import ~/Documents/receipts          # extract, classify, index
keeplocal search bosch                          # full-text search with snippets
keeplocal export-ics --out warranties.ics       # import into any calendar app
keeplocal serve                                 # web UI on http://127.0.0.1:8787
```

PDF text extraction uses `pdftotext` (poppler-utils). Everything else is built in.

## Benchmarks

Measured on this project, not estimated. Machine: Linux x86_64 container, 1 vCPU, ~2 GB RAM.
Rust 1.100.1, release profile with `lto = "thin"` and `codegen-units = 1`. Method: fresh database
per run, `keeplocal --no-ollama import <dir>`, wall clock around the whole process, peak RSS from
`getrusage(RUSAGE_CHILDREN)`. Full detail and the before/after table: [`docs/bench.txt`](docs/bench.txt).

| Workload | Wall (best of 3) | Peak RSS |
| --- | --- | --- |
| 2,000 small receipts | 0.098 s | 11.8 MiB |
| 10,000 small receipts | 0.348 s | 17.0 MiB |
| 20 documents of 2 MB text | 0.412 s | 19.1 MiB |

A 10,000-file import writes 10,000 rows plus their FTS5 entries in about a third of a second on one
vCPU. Batching writes into transactions of at most 256 documents or 8 MB of text made the 10,000
file case 2.4x faster than one-transaction-per-document, and the byte budget is what keeps memory
flat when documents are large. Very large single documents are about 14% slower than the
unbatched baseline; that trade-off is measured and written down in `docs/bench.txt` rather than
hidden.

## Accuracy

The classifier is regex first: it reads vendor, document kind, purchase date, total and warranty
length from English and Arabic wording. A local Ollama model can replace it; when the model is
missing, slow or returns nonsense, keeplocal falls back to regex and records the reason in every
import report.

| Case | Result |
| --- | --- |
| Plain English receipt | vendor, date, total, 24-month expiry all correct |
| Arabic invoice (`فاتورة`, `الإجمالي`, `ضمان 36 شهر`) | stays an invoice despite the warranty line; vendor, total and 36-month expiry correct |
| Arabic warranty certificate (`شهادة ضمان`) | classified as warranty, 24-month expiry correct |
| Real PDF (reflowed by `pdftotext`) | vendor cut back to `Bosch Power Tools`, expiry correct |
| Malformed PDF | reported as an error, exit code 1, other files still imported |
| Empty or unrelated text | kind `other`, no invented fields |

Calendar output is checked by a real parser (`icalendar`), with RFC 5545 escaping, 75-octet line
folding that never splits a UTF-8 character, and a 7-day reminder alarm.

## Architecture

```mermaid
flowchart LR
    A[files: txt, md, csv, pdf] --> B[extract<br/>lossy UTF-8 / pdftotext]
    B --> C[classify<br/>regex EN+AR]
    C -->|Ollama reachable| D[local model fields]
    C -->|no model| E[regex fallback + reason]
    D --> F[merge]
    E --> F
    F --> G[(SQLite<br/>docs + docs_fts FTS5)]
    G --> H[CLI: list / search / stats / export-ics]
    G --> I[axum API + embedded UI]
    G --> J[.ics calendar]
```

Modules: `extract` (files to text), `classify` (fields + provenance), `db` (schema, FTS5, upserts),
`ingest` (batching pipeline), `ics` (RFC 5545), `server` (axum + rust-embed), `model` (domain types),
`error` (thiserror).

## CLI

| Command | Description |
| --- | --- |
| `keeplocal import <paths...>` | Import files or directories, one JSON report per file |
| `keeplocal list [--limit N] [--json]` | Recent documents with warranty expiry |
| `keeplocal search <terms> [--limit N] [--json]` | FTS5 search, ranked by bm25, with snippets |
| `keeplocal export-ics [--out FILE] [--within-days N]` | Warranty expiries as iCalendar |
| `keeplocal serve [--addr HOST:PORT]` | Embedded web UI and JSON API |
| `keeplocal stats` | Document count, warranty count, next expiry |

| Flag | Default | Meaning |
| --- | --- | --- |
| `--db PATH` | `keeplocal.db` | SQLite database file (env `KEEPLOCAL_DB`) |
| `--ollama-url URL` | `http://127.0.0.1:11434` | Local Ollama endpoint (env `KEEPLOCAL_OLLAMA_URL`) |
| `--ollama-model NAME` | `llama3.2` | Model used for classification (env `KEEPLOCAL_OLLAMA_MODEL`) |
| `--no-ollama` | off | Never call Ollama; regex only |

## HTTP API

| Route | Purpose |
| --- | --- |
| `GET /` | Embedded single-page UI |
| `GET /api/docs` | All documents as JSON |
| `GET /api/search?q=&limit=` | FTS5 search |
| `POST /api/import` | `{"paths": ["..."]}` |
| `GET /api/warranties.ics` | Calendar feed |
| `GET /healthz` | Liveness check |

## Verification

Nothing here is claimed on the strength of unit tests alone:

- `scripts/e2e.sh` builds the release binary, imports the real fixtures (including a real PDF and
  an Arabic receipt), and asserts exact outputs, exit codes, the HTTP API and the parsed calendar.
  26 checks, run in CI on every push.
- 40 Rust tests: 33 unit, 3 integration over the real fixtures, 4 property tests (calendar folding,
  escaping round trip, FTS query construction).
- `cargo audit` reports **0 vulnerabilities**. One unmaintained-crate warning remains (see below).
- Raw run logs in [`docs/evidence/`](docs/evidence/), what was and was not verified in
  [`docs/VERIFICATION.md`](docs/VERIFICATION.md).

## Security

- `cargo audit` (advisory-db snapshot at the time of the v0.1.0 review): **0 vulnerabilities**.
  Raw output in [`docs/evidence/cargo-audit.txt`](docs/evidence/cargo-audit.txt).
- `libsqlite3-sys` 0.41.0 (SQLite 3.54.x, via `rusqlite` 0.44) is above the patched line for
  RUSTSEC-2026-0459 / CVE-2026-119375, an information-disclosure bug in SQLite's WAL handling.
  Earlier builds of this project bundled an affected SQLite; the lockfile is what matters.
- `chrono` 0.4 is flagged unmaintained (RUSTSEC-2026-0543) with **no fixed upgrade available**. It is
  used only for date arithmetic and formatting; the flag is accepted, not hidden.

## Known limitations

- **No OCR.** Photographed receipts are indexed by filename only.
- **Vendor heuristics are regex-based.** Unusual layouts can still over- or under-capture a name;
  the failure is visible in the import report rather than silent.
- **The Ollama path is not verified end to end in this environment** (no model installed here).
  See `docs/VERIFICATION.md`; the fallback path is fully tested.
- PDF extraction depends on `pdftotext` being installed; without it PDFs are filed by filename.
- `chrono` is unmaintained upstream (RUSTSEC-2026-0543); no drop-in replacement is available today.
- Imports of very large single documents are ~14% slower than the pre-batching baseline.
- **No prebuilt macOS binaries yet.** macOS jobs on this repository are cancelled about 15 minutes after they queue (observed twice on 2026-12-10), so releases ship Linux and Windows builds only. On macOS, build from source: `cargo install --path .`.

## Roadmap

- OCR for images (tesseract or a local vision model).
- Encrypted database option (SQLCipher).
- Warranty reminders delivered as notifications, not only calendar events.
- Better vendor extraction for non-Latin scripts beyond Arabic.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). MIT licensed.
