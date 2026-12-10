# keeplocal

Offline-first document and warranty vault. Files stay on your machine; nothing is uploaded.

**Status: day 1 MVP.** CLI scaffolding and warranty date math are in place; the SQLite FTS5
store and the Axum UI land in the next phase.

## Quick start

```sh
cargo run -- warranty --purchased 2026-01-31 --months 24
cargo run -- preview --kind receipt "Bosch drill"
```

## License

MIT
