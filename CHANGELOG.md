# Changelog

## v0.2.0

- Added append-only JSONL write-ahead logging with `server --wal <path>`.
- Replays `SET`, `DEL`, snapshot reset, and successful `GET` touch records.
- Preserves LRU order across restart when reads affect recency.
- Added WAL unit tests and integration tests for replay, TTL expiry, and LRU
  capacity behavior.
- Extended CI with clippy and rustfmt components.
- Added `.gitattributes` for LF-normalized repository text files.

## v0.1.0

- Initial Rust key-value database release.
- Added TCP server, CLI client, TTL, LRU eviction, JSON snapshots, protocol docs,
  benchmark command, and Windows release asset.
