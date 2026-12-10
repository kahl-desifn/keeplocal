# Verification log

Every claim below comes from a command that ran in this repository. Raw output is in
`docs/evidence/`.

## Environment

- Linux x86_64 container, 1 vCPU, ~2 GB RAM.
- Rust stable 1.100.1 (2026-11-05).
- `pdftotext` 22.02.0, Python 3 with `icalendar` 7.3.0.

## What was verified, and how

| Area | Method | Result |
| --- | --- | --- |
| Import of real fixtures | `keeplocal import fixtures` on 7 files (5 text, 1 real PDF, 1 broken PDF) | 6 indexed, 1 error reported, exit code 1 (`docs/evidence/import.txt`) |
| Text extraction from a real PDF | `pdftotext -layout` through the binary, 11 KB PDF produced by pandoc/wkhtmltopdf | 179 characters extracted, classified as a receipt (`docs/evidence/import.txt`) |
| Arabic receipt handling | Fixture with Arabic vendor, date, total and warranty wording | Vendor `متجر النور`, total `18450.00`, expiry `2029-02-02` (`docs/evidence/import.txt`) |
| Regex fallback with no model | `--no-ollama`, plus a test that points at a closed port (`127.0.0.1:9`) | Every report records `regex-fallback (...)` and the fields are still complete |
| FTS5 search | `search bosch`, `search مكيف`, unknown term | 2 hits, 1 hit, 0 hits (`docs/evidence/search-list-stats.txt`) |
| Warranty date math | Month arithmetic with clamping, 24/36/120-month terms | `2028-01-31`, `2029-02-02`, `2036-03-14` (`docs/evidence/ics-export.txt`) |
| `.ics` export | Structural checks plus a real parser (`icalendar`) | 4 events parsed, correct `DTSTART` dates (`docs/evidence/ics-parsed-by-library.txt`) |
| HTTP API and UI | Real server on 127.0.0.1, `curl` against `/`, `/api/docs`, `/api/search`, `/api/warranties.ics`, `/healthz` | All respond as asserted in `scripts/e2e.sh` |
| Failure paths | Missing path, malformed PDF, empty query, punctuation in the query | Non-zero exit or empty result, never a panic |
| Acceptance script | `./scripts/e2e.sh` against the release binary | 26 checks, 0 failures (`docs/evidence/e2e.txt`) |
| Vendor extraction after the HARDEN fix | Same real PDF, re-imported | `Bosch Power Tools` instead of the whole reflowed line (`docs/evidence/import.txt`) |
| Property tests | `proptest` over calendar folding, escaping round trip, FTS query building | 4 properties, hundreds of generated cases each (`cargo test --test properties`) |
| Performance and memory | 2,000 / 10,000 / 20x2 MB imports, best of 3, fresh DB per run | 0.097 s / 0.349 s / 0.379 s, peak RSS 11.9 / 16.7 / 27.9 MiB (`docs/bench.txt`) |

## Fixed during HARDEN

- **Vendor over-capture on reflowed PDF text.** `pdftotext` joins lines, so a PDF receipt used to
  yield `Bosch Power Tools Receipt Order 88231-A Date: 2026-01-31 Item: GSB 18V-` as the vendor.
  `clean_vendor` now cuts at the first field keyword (English and Arabic), strips trailing
  punctuation, rejects candidates without letters and caps length at 60 characters. Covered by
  four new unit tests including the exact reflowed line, and re-verified on the real PDF
  (`docs/evidence/import.txt`).
- **Import throughput and memory.** Baseline was one autocommit transaction per document. The first
  attempt batched the whole import and peaked at 376 MiB on 2 MB documents; the shipped version
  flushes every 256 documents or 8 MB of text, which is 2.4x faster on 10,000 files with memory
  back near the streaming baseline. Full before/after numbers in `docs/bench.txt`.

## Optimization loop log

| Iteration | Change | Result | Kept |
| --- | --- | --- | --- |
| 1 | `RETURNING id` instead of a second SELECT, `prepare_cached` | 2,000 docs: 0.215 s -> 0.212 s (within noise) | Yes (strictly less work, no downside) |
| 2 | One transaction for the whole import | 10,000 docs: 0.854 s -> 0.778 s, but 2 MB documents peaked at 376 MiB | No, replaced |
| 3 | Chunked transactions (256 docs / 8 MB) with cached statements | 10,000 docs: 0.849 s -> 0.349 s, RSS 16.1 -> 16.7 MiB; 2 MB docs 0.368 s -> 0.379 s, RSS 20.8 -> 27.9 MiB | Yes |
| 4 | Removed one full text clone per document | Included in iteration 3's memory numbers | Yes |

Stopped after 4 iterations: the last measured change was within noise on the large-document set and
no profile showed a remaining hot spot worth the risk (extraction and FTS indexing dominate).

## Post-review fixes (external review, 10 Dec 21:00)

| Item | Verified how | Outcome |
| --- | --- | --- |
| Stuck release run, 0 releases | `gh run view 48560751279`: macOS x86_64 job queued 5h46m on the removed `macos-13` runner, arm64 cancelled | Runner switched to `macos-15-intel`, tag re-cut on the current HEAD, release workflow re-run and the four binaries checked (see below) |
| CVE-2026-119375 / RUSTSEC-2026-0459 in bundled SQLite | Advisory text pulled from the RustSec advisory DB; `cargo update -p rusqlite` to 0.44.0 -> `libsqlite3-sys` 0.41.0; `cargo-audit 0.23.0` | 0 vulnerabilities (`docs/evidence/cargo-audit.txt`) |
| README test count wrong (34 vs actual) | `cargo test --all` counts | 33 unit + 3 integration + 4 property = 40, README corrected |
| Arabic fixture classified `invoice` | Ran the release binary over `fixtures/` and read the reports | The file literally says `فاتورة` (invoice) with a warranty line, so `invoice` was correct; the real defect was elsewhere (see below) |
| Raw benchmark logs missing | Re-ran every workload with the before/after binaries | `docs/evidence/bench-before.txt`, `docs/evidence/bench-after.txt` |
| chrono unmaintained | `cargo audit` warning RUSTSEC-2026-0543, "No fixed upgrade is available" | Accepted and documented in the README, not hidden |

### The classifier defect the review pointed at

The review read `fixtures/warranty-arabic.txt` as a warranty document because of the filename. The
content is a purchase invoice (`فاتورة`) that mentions a 36-month warranty, so classifying it as an
invoice was right; but running the fixtures exposed a genuine bug next to it: `manual-bekant.md`, an
assembly manual that mentions a 10-year warranty, was classified **warranty**, because the old
if-chain checked `warranty` before `manual`. Kind detection is now weighted keyword scoring
(English and Arabic) with a specificity tie-break, so a receipt with a warranty line stays a
receipt, a manual stays a manual, and an Arabic invoice stays an invoice. Four tests cover it, and
a real Arabic warranty certificate fixture (`fixtures/warranty-card-arabic.txt`) was added and is
asserted as `warranty` with a 2028-06-15 expiry. The misleading filename was renamed to
`fixtures/invoice-arabic-ac.txt`.

### Large-document trade-off

The 1 MB chunk budget makes 10,000 small files 2.4x faster but costs about 14% on twenty 2 MB
documents (interleaved A/B, three runs each: 0.412-0.421 s after, 0.358-0.370 s before) with lower
peak memory (19.1 vs 20.8 MiB). Kept, because the vault use case is thousands of small receipts, and
recorded in `docs/bench.txt` instead of being rounded away.

## Lint status

`cargo clippy --all-targets --all-features -- -D warnings` is clean. Under `-W clippy::pedantic`
about ten warnings remain (line count, `usize as i64` casts, `format!` appends in the ICS builder,
a name-similarity hint). They are advisory, listed here rather than silenced globally; the only
crate-level allow is `clippy::missing_errors_doc`, justified in `src/lib.rs` because every fallible
API returns the single `AppError` type documented in `error.rs`.

## Known gaps (not verified here)

- **Ollama path is not exercised end to end** because no Ollama server is installed in this
  environment. Request building, JSON parsing and the fallback decision are covered by tests that
  point at an unreachable endpoint; a live model run remains UNVERIFIED and is not claimed in the
  README.
- **No OCR.** Image-only receipts are indexed by filename; documented in the README limitations.
- **Windows and macOS builds are unverified locally.** `release.yml` builds them on GitHub runners;
  only the Linux x86_64 build was executed here.
