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

## Known gaps (tracked for HARDEN)

- **Vendor over-capture on reflowed PDF text.** `pdftotext` joins lines, so a PDF receipt yields
  `Bosch Power Tools Receipt Order 88231-A Date: 2026-01-31 Item: GSB 18V-` as the vendor instead
  of `Bosch Power Tools`. Real defect, reproduced in `docs/evidence/import.txt`; the fix (stop at
  the first keyword/date boundary, cap length) is the first HARDEN item.
- **Ollama path is not exercised end to end here** because no Ollama server is installed in this
  environment. The request/parse/fallback logic is covered by tests against an unreachable
  endpoint; a live model run is planned for HARDEN and will be recorded here.
- **No OCR.** Image-only receipts are indexed by filename; documented in the README roadmap.
