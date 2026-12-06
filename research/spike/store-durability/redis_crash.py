# redis_crash.py <label> <redis-server> <extra server args...> : SET through a socket, kill -9 the SERVER, start it again, GET
import socket, subprocess, sys, time, os, signal, shutil
label, server, extra = sys.argv[1], sys.argv[2], sys.argv[3:]
d = os.path.abspath("data/redis_" + label.replace(" ", "_")); shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
def start(): 
    p = subprocess.Popen([server, "--port", "7411", "--dir", d, "--bind", "127.0.0.1"] + extra, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(100):
        try: s = socket.create_connection(("127.0.0.1", 7411), timeout=1); return p, s
        except OSError: time.sleep(0.05)
    raise SystemExit("server did not start")
def cmd(s, *a):
    s.sendall(("*%d\r\n" % len(a) + "".join("$%d\r\n%s\r\n" % (len(x), x) for x in a)).encode()); return s.recv(4096)
p, s = start(); last = 0; t0 = time.time()
while time.time() - t0 < 1.5:
    last += 1; r = cmd(s, "SET", "n", str(last)); assert r.startswith(b"+OK"), r
os.kill(p.pid, signal.SIGKILL); p.wait(); s.close()
p, s = start(); r = cmd(s, "GET", "n"); got = r.split(b"\r\n")[1].decode() if r.startswith(b"$") and not r.startswith(b"$-1") else "none"
print(f"{label:34s} last ack={last:>8d}  after kill -9 of the server reads={got}")
os.kill(p.pid, signal.SIGKILL); p.wait()
