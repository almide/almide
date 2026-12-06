# What a key-value store keeps: after a kill, and under several writers

Programs for the open question of ADR-0020 §4.4 (a `kv` store lives as long as
its process; whether and how one outlives it is not decided). Nothing here is
a decision. Each store is the one a language ships with, or the one its
programs reach for first.

Run on macOS 26.3 (arm64), 2026-12-05. A power loss was not measured: every
"survived" below is about a killed process on a running machine.

## A write is acknowledged, then the process is killed

`harness.py crash <label> <read-cmd…> -- <ack-cmd…>` starts a writer that
stores 1, 2, 3, … and prints each number after its write returns, kills it
with `kill -9` after 1.5 s, and reads the store from a fresh process.

| Store | Last acknowledged | Read back |
|---|---|---|
| Python `dbm.dumb` | 62227 | 6 |
| Redis 8.10.3, default configuration (`redis_crash.py`, the server is killed) | 72943 | nothing |
| Redis 8.10.3, `--appendonly yes` | all | all |
| Erlang DETS, default (`dets_store2.erl`) | 20000 | 19998 |
| Erlang DETS with `dets:sync` after each write | all | all |
| Python `shelve` (over `dbm.sqlite3`), Python `sqlite3`, Ruby PStore 0.2.1, `node:sqlite`, Deno KV | all | all |

## Eight processes add 1, two hundred times each

`harness.py race <label> 8 200 <read-cmd…> -- <incr-cmd…>`; 1600 is the sum
with no update lost.

| Store | Read, then write | One statement or one transaction |
|---|---|---|
| Python `shelve` | 242, and 6 of 8 processes failed | — |
| Python `sqlite3` | 294 | 1600 |
| Ruby PStore | 302 | 1600 |
| `node:sqlite` | 209 | 1600 |
| Deno KV, one file | 200, and 7 of 8 processes failed with `database is locked` | — |
| Deno KV, eight tasks in one process (`deno_inproc.ts`) | 200 | 1600 with `atomic().check()`, after 6458 retries |

## Commands

Each script's first line gives its arguments. For example:

```sh
python3 harness.py crash "python dbm.dumb" python3 py_store.py dumb read data/d1 -- python3 py_store.py dumb ack data/d1
python3 harness.py race  "python sqlite3"  8 200 python3 py_store.py sqlite read data/s1 -- python3 py_store.py sqlite incr data/s1
python3 redis_crash.py "default" "$(command -v redis-server)"
python3 redis_crash.py "appendonly" "$(command -v redis-server)" --appendonly yes
deno run --unstable-kv -A deno_inproc.ts
```
