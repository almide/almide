# harness.py crash <label> <read-cmd...> -- <ack-cmd...>     : kill -9 the writer, compare last ack with what a fresh process reads
# harness.py race  <label> <procs> <n> <read-cmd...> -- <incr-cmd...> : several processes add 1 n times each
import subprocess, sys, time, os, signal
def split(a):
    i = a.index("--"); return a[:i], a[i+1:]
mode, label = sys.argv[1], sys.argv[2]
if mode == "crash":
    readc, ackc = split(sys.argv[3:])
    import threading
    p = subprocess.Popen(ackc, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    box = {"last": None}
    def drain():                       # read acks as they come, so the writer never blocks on a full pipe
        for line in p.stdout:
            t = line.strip()
            if t.isdigit(): box["last"] = t.decode()
    th = threading.Thread(target=drain); th.start()
    time.sleep(1.5); os.kill(p.pid, signal.SIGKILL); p.wait(); th.join()
    last = box["last"] or "none"
    r = subprocess.run(readc, capture_output=True, text=True)
    got = (r.stdout.strip() or ("ERR " + r.stderr.strip().splitlines()[-1][:90] if r.stderr.strip() else "")).splitlines()[-1] if (r.stdout.strip() or r.stderr.strip()) else "(nothing)"
    print(f"{label:34s} last ack={last:>8s}  after kill -9 reads={got}")
elif mode == "race":
    procs, n = int(sys.argv[3]), int(sys.argv[4])
    readc, incc = split(sys.argv[5:])
    ps = [subprocess.Popen(incc + [str(n)], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE) for _ in range(procs)]
    errs = 0
    for p in ps:
        e = p.communicate()[1]; errs += (p.returncode != 0)
    r = subprocess.run(readc, capture_output=True, text=True)
    print(f"{label:34s} expected={procs*n:5d}  got={r.stdout.strip() or 'ERR'}  processes that failed={errs}")
