# Contributing

Thanks for looking. This project values verified behaviour over features.

## Before you open a pull request

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release && ./scripts/e2e.sh
```

All four must pass. CI runs the same commands, plus the acceptance script against the release
binary.

## Ground rules

- No `unwrap()` or `expect()` on production paths; errors go through `crate::error::AppError`.
- No new dependency without a note in the pull request explaining what it replaces.
- A behaviour claim needs a test or an entry in `docs/evidence/`. If something cannot be verified
  here, say so in `docs/VERIFICATION.md` rather than implying it works.
- Benchmarks go in `docs/bench.txt` with the machine, the method and the raw numbers.

## Reporting bugs

Include the command you ran, the file type involved (never the document itself), and the JSON report
line for the affected file. That report is designed to be enough to reproduce the classification.
