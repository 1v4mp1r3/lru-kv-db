# lru-kv-db protocol

`lru-kv-db` uses a newline-delimited text protocol designed for local experiments,
manual testing with `nc`, and a tiny CLI client.

## Response prefixes

| Prefix | Meaning |
| --- | --- |
| `+` | Success message |
| `$` | Value response |
| `$nil` | Missing value |
| `:` | Integer response |
| `#` | Stats response |
| `!` | Error response |

## Commands

```text
PING
HELP
SET <key> <value> [EX seconds|PX milliseconds]
GET <key>
DEL <key>
TTL <key>
SNAPSHOT SAVE <path>
SNAPSHOT LOAD <path>
STATS
QUIT
```

Values with whitespace can be wrapped in quotes:

```text
SET greeting "hello rust" EX 60
GET greeting
```

TTL follows Redis-like integer semantics:

| Response | Meaning |
| --- | --- |
| `:-2` | Key does not exist |
| `:-1` | Key exists without expiration |
| `:<n>` | Key expires in approximately `n` seconds |

Snapshots are JSON files containing the configured capacity, live keys, values,
and absolute expiration timestamps. Expired keys are skipped when snapshots are
saved or loaded.
