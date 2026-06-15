# lru-kv-db

`lru-kv-db` is a small Redis-like key-value database written in Rust. It keeps
data in memory, evicts old keys with LRU, supports TTL, saves and loads JSON
snapshots, exposes a TCP protocol, and ships with a CLI client plus a simple
benchmark command.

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
- CLI client for one-shot commands or interactive use.
- In-process SET/GET benchmark for quick smoke testing.
- Unit tests for LRU behavior, TTL expiry, snapshots, and command parsing.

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

## Architecture

```text
TCP client
  -> protocol parser
  -> command executor
  -> storage engine
  -> LRU eviction
  -> snapshot persistence
```

The storage engine keeps a `HashMap` for key lookup and a `VecDeque` for LRU
ordering. Reads and writes touch keys, and capacity overflow removes the least
recently used live key. TTL cleanup is lazy: expired keys are removed on access,
stats, and snapshot operations.

## Development

```powershell
cargo fmt --all
cargo test
cargo run --release -- bench
```

## Safety Scope

This is a learning project for local experiments. It is intentionally not a
production database: there is no WAL, replication, authentication, TLS, or
crash-consistency guarantee beyond explicit snapshot files.

## License

MIT
