# usage: py_store.py <kind> <mode> <path> [n]
# kind: shelve | dumb | sqlite ; mode: ack | read | incr
import sys, os
kind, mode, path = sys.argv[1:4]
def open_store():
    if kind == "shelve":
        import shelve; return shelve.open(path)
    if kind == "dumb":
        import dbm.dumb; return dbm.dumb.open(path, "c")
    if kind == "sqlite":
        import sqlite3
        c = sqlite3.connect(path, timeout=30, isolation_level=None)
        c.execute("create table if not exists kv(k text primary key, v text)")
        return c
def get(s, k):
    if kind == "sqlite":
        r = s.execute("select v from kv where k=?", (k,)).fetchone(); return None if r is None else r[0]
    try:
        v = s[k]; return v.decode() if isinstance(v, bytes) else v
    except KeyError: return None
def put(s, k, v):
    if kind == "sqlite": s.execute("insert into kv values(?,?) on conflict(k) do update set v=excluded.v", (k, v))
    elif kind == "dumb": s[k] = v.encode()
    else: s[k] = v
if mode == "ack":
    s = open_store(); i = 0
    while True:
        i += 1; put(s, "n", str(i)); sys.stdout.write(f"{i}\n"); sys.stdout.flush()
elif mode == "read":
    s = open_store(); print(get(s, "n"))
elif mode == "incr":          # the plain shape: read, add, write
    n = int(sys.argv[4])
    for _ in range(n):
        s = open_store(); v = int(get(s, "n") or 0); put(s, "n", str(v + 1))
        s.close()
elif mode == "incr_atomic":   # sqlite only: one statement
    n = int(sys.argv[4]); s = open_store()
    for _ in range(n):
        s.execute("insert into kv values('n','1') on conflict(k) do update set v=cast(v as integer)+1")
