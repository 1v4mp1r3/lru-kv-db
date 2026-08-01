# lru-kv-db

[![CI](https://github.com/1v4mp1r3/lru-kv-db/actions/workflows/ci.yml/badge.svg)](https://github.com/1v4mp1r3/lru-kv-db/actions/workflows/ci.yml)

`lru-kv-db` is a small Redis-like key-value database written in Rust. It keeps
data in memory, evicts old keys with LRU, supports TTL, saves and loads JSON
snapshots, exposes a TCP protocol, and ships with a CLI client plus a simple
benchmark command. Version `0.2.0` also adds an append-only write-ahead log for
crash/restart recovery experiments.

The project is based on the Notion idea **“In-Memory Key-Value DB с LRU и
Snapshot”**: build a local educational database to understand storage engines,
memory pressure, protocols, and persistence without claiming production
durability.

## Features

- TCP server with a tiny newline-delimited protocol.
- `GET`, `SET`, `DEL`, `TTL`, `PING`, `STATS`, `HELP`, and `QUIT`.
- TTL support via `EX seconds` and `PX milliseconds`.
- LRU eviction when the configured capacity is reached.
- Snapshot save/load to human-readable JSON.
- Append-only JSONL WAL replay for writes, snapshot resets, and read touches.
- CLI client for one-shot commands or interactive use.
- In-process SET/GET benchmark for quick smoke testing.
- Unit and integration tests for LRU behavior, TTL expiry, snapshots, WAL
  replay, and command parsing.

## Install

```powershell
cargo install --path .
```

Or run it directly while developing:

```powershell
cargo run -- server --capacity 10000
```

## Quick Start

Start the server:

```powershell
cargo run -- server --addr 127.0.0.1:7379 --capacity 3
```

Start the server with write-ahead logging enabled:

```powershell
cargo run -- server --addr 127.0.0.1:7379 --capacity 3 --wal data/ops.jsonl
```

In another terminal, write and read data:

```powershell
cargo run -- client SET language rust
cargo run -- client GET language
cargo run -- client SET greeting "hello rust" EX 60
cargo run -- client TTL greeting
```

Open an interactive session:

```powershell
cargo run -- client
```

Save and load a snapshot:

```powershell
cargo run -- client SNAPSHOT SAVE snapshot.json
cargo run -- server --capacity 10000 --load snapshot.json
```

Recover from a snapshot and replay later WAL records:

```powershell
cargo run -- server --capacity 10000 --load snapshot.json --wal data/ops.jsonl
```

Run the benchmark:

```powershell
cargo run --release -- bench --items 100000 --capacity 50000
```

## Protocol Example

```text
SET session:1 "user=alice" EX 30
+OK
GET session:1
$user=alice
TTL session:1
:30
STATS
#entries=1 capacity=10000 expired_removed=0
```

See [docs/PROTOCOL.md](docs/PROTOCOL.md) for the full command reference.

## What's New in 0.2.0

- Added `--wal <path>` for append-only JSONL recovery.
- Replays SET, DEL, snapshot reset, and successful GET touch records.
- Added WAL integration tests and a stricter CI workflow with clippy.
- Added `.gitattributes` to keep repository text files LF-normalized.

## Architecture

```text
TCP client
  -> protocol parser
  -> command executor
  -> storage engine
  -> LRU eviction
  -> snapshot persistence + WAL replay
```

The storage engine keeps a `HashMap` for key lookup and a `VecDeque` for LRU
ordering. Reads and writes touch keys, and capacity overflow removes the least
recently used live key. TTL cleanup is lazy: expired keys are removed on access,
stats, and snapshot operations.

When `--wal <path>` is enabled, mutating server commands are written as JSONL
records before memory is changed. Successful `GET` commands also append a small
touch record so LRU order survives restart. On startup the server optionally
loads a snapshot first, then replays the WAL. Expired WAL entries are ignored
during replay, and replay still respects the configured capacity.

## Development

```powershell
cargo fmt --all
cargo test
cargo clippy --all-targets -- -D warnings
cargo run --release -- bench
```

## Safety Scope

This is a learning project for local experiments. It is intentionally not a
production database: there is no replication, authentication, TLS, background
compaction, or production-grade crash-consistency guarantee. WAL records are
best-effort local durability for understanding recovery mechanics.

## License

MIT
