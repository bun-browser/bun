"""Compare Bun with other Windows browsers. See docs/BENCHMARKS.md.

Every browser gets its own throwaway profile under --work. The script starts
a server on 127.0.0.1 for the startup probe and a local Speedometer checkout.
"""
import argparse, json, os, shutil, statistics, subprocess, threading, time
from http.server import ThreadingHTTPServer, SimpleHTTPRequestHandler
from urllib.parse import urlparse, parse_qs

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PORT = 38471
BASE = f"http://127.0.0.1:{PORT}"

SITES = [
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    "https://github.com/rust-lang/rust",
    "https://www.youtube.com/",
    "https://www.reddit.com/r/programming/",
    "https://habr.com/ru/articles/",
    "https://www.bbc.com/news",
    "https://www.theverge.com/",
    "https://stackoverflow.com/questions/tagged/rust",
    "https://www.amazon.com/",
    "https://www.nytimes.com/",
]

# Skip first-run pages and crash recovery; everything else stays at defaults.
USER_JS = """
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("zen.welcome-screen.seen", true);
"""

START_PAGE = b"""<!doctype html><meta charset=utf-8><title>start</title>
<h1>Startup probe</h1><p>Lorem ipsum dolor sit amet.</p>
<script>addEventListener('load',()=>fetch('/report?kind=start'))</script>"""

REPORTER = b"""<script>setInterval(()=>{const n=document.querySelector('#result-number');
if(location.hash==='#summary'&&n&&n.textContent.trim()&&!window.__sent){window.__sent=1;
const c=document.querySelector('#confidence-number');
fetch('/report?kind=speedometer&score='+encodeURIComponent(n.textContent.trim())+'&ci='+encodeURIComponent(c?c.textContent.trim():''))}},1000)</script>"""

args = None
browsers = {}
since = 0
events = []
cond = threading.Condition()


def push(kind, data=None):
    with cond:
        events.append((kind, time.perf_counter(), data or {}))
        cond.notify_all()


def wait_event(kind, start, timeout):
    end = time.perf_counter() + timeout
    with cond:
        while True:
            for k, t, d in events:
                if k == kind and t >= start:
                    return t, d
            left = end - time.perf_counter()
            if left <= 0:
                return None, None
            cond.wait(left)


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=args.speedometer, **kw)

    def log_message(self, *a):
        pass

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_GET(self):
        u = urlparse(self.path)
        if u.path == "/start":
            push("request")
            self._send(START_PAGE)
        elif u.path == "/report":
            q = {k: v[0] for k, v in parse_qs(u.query).items()}
            push(q.get("kind", "?"), q)
            self._send(b"ok", "text/plain")
        elif u.path in ("/", "/index.html") and args.speedometer:
            with open(os.path.join(args.speedometer, "index.html"), "rb") as f:
                body = f.read().replace(b"</body>", REPORTER + b"</body>")
            self._send(body)
        else:
            super().do_GET()

    def _send(self, body, ctype="text/html; charset=utf-8"):
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


PS = (
    "[Console]::OutputEncoding=[Text.Encoding]::UTF8;"
    "$m=@{};Get-CimInstance Win32_PerfRawData_PerfProc_Process|%{$m[[int]$_.IDProcess]=$_.WorkingSetPrivate};"
    "Get-CimInstance Win32_Process|%{[pscustomobject]@{p=$_.ProcessId;pp=$_.ParentProcessId;n=$_.Name;"
    "c=$_.CommandLine;cpu=($_.KernelModeTime+$_.UserModeTime);"
    "t=([DateTimeOffset]$_.CreationDate).ToUnixTimeMilliseconds();ws=$m[[int]$_.ProcessId]}}|ConvertTo-Json -Compress"
)


def snapshot():
    out = subprocess.run(["powershell", "-NoProfile", "-Command", PS], capture_output=True).stdout
    return json.loads(out.decode("utf-8", "replace"))


def members(root, marker):
    # Windows reuses process IDs. Ignore anything older than this launch, or a
    # long-lived process can look like a child of the browser.
    procs = [p for p in snapshot() if (p.get("t") or 0) >= since]
    ids = {root}
    ids |= {p["p"] for p in procs if marker in (p["c"] or "")}
    grew = True
    while grew:
        grew = False
        for p in procs:
            if p["pp"] in ids and p["p"] not in ids and p["n"] != "conhost.exe":
                ids.add(p["p"])
                grew = True
    return [p for p in procs if p["p"] in ids]


def measure(root, marker):
    ps = members(root, marker)
    return {
        "mem_mb": round(sum((p["ws"] or 0) for p in ps) / 1048576, 1),
        "cpu_s": round(sum((p["cpu"] or 0) for p in ps) / 1e7, 1),
        "procs": len(ps),
    }


def kill(root, marker, graceful=False):
    if graceful:
        subprocess.run(["taskkill", "/PID", str(root), "/T"], capture_output=True)
        time.sleep(6)
    for p in members(root, marker):
        subprocess.run(["taskkill", "/PID", str(p["p"]), "/T", "/F"], capture_output=True)
    time.sleep(2)


def command(name, prof, urls):
    exe = browsers[name]
    if name == "bun":
        return [exe, "--profile-dir", prof] + (["--", urls[0]] if urls else [])
    if name == "chrome":
        return [exe, f"--user-data-dir={prof}", "--no-first-run", "--no-default-browser-check"] + urls
    return [exe, "-profile", prof, "-no-remote"] + urls


def template(name):
    return os.path.join(args.work, "profiles", f"bp_{name}_template")


def prepare(name):
    t = template(name)
    if os.path.isdir(t):
        return
    os.makedirs(t)
    if name in ("firefox", "zen"):
        with open(os.path.join(t, "user.js"), "w") as f:
            f.write(USER_JS)
    p = subprocess.Popen(command(name, t, []))
    time.sleep(20)
    kill(p.pid, f"bp_{name}_template", graceful=True)


def fresh(name):
    run = os.path.join(args.work, "profiles", f"bp_{name}_run")
    for _ in range(5):
        shutil.rmtree(run, ignore_errors=True)
        if not os.path.exists(run):
            break
        time.sleep(2)
    shutil.copytree(template(name), run, dirs_exist_ok=True,
                    ignore=shutil.ignore_patterns("parent.lock", "lockfile", "instance.*", "Singleton*"))
    return run, f"bp_{name}_run"


def launch(name, urls):
    global since
    prof, marker = fresh(name)
    since = time.time() * 1000 - 2000
    t0 = time.perf_counter()
    p = subprocess.Popen(command(name, prof, urls))
    if name == "bun":
        # Bun takes one URL per launch; later launches hand theirs to the running window.
        for u in urls[1:]:
            time.sleep(1.5)
            subprocess.Popen(command(name, prof, [u]))
    return p.pid, marker, t0


def test_start(names):
    res = {n: {"request": [], "load": []} for n in names}
    for i in range(args.runs):
        for n in names:
            pid, marker, t0 = launch(n, [BASE + "/start"])
            tr, _ = wait_event("request", t0, 90)
            tl, _ = wait_event("start", t0, 30) if tr else (None, None)
            if tr and tl:
                res[n]["request"].append(round(tr - t0, 3))
                res[n]["load"].append(round(tl - t0, 3))
            print("start", i, n, tr and round(tr - t0, 3), tl and round(tl - t0, 3), flush=True)
            time.sleep(3)
            kill(pid, marker)
    for n, r in res.items():
        if r["load"]:
            r["median"] = statistics.median(r["load"])
    return res


def test_idle(names):
    res = {}
    for n in names:
        pid, marker, t0 = launch(n, [BASE + "/start"])
        time.sleep(30)
        res[n] = measure(pid, marker)
        print("idle", n, res[n], flush=True)
        kill(pid, marker)
    return res


def test_sites(names):
    res = {}
    for n in names:
        pid, marker, t0 = launch(n, SITES)
        res[n] = {}
        for at in (60, 120, 180, 255):
            time.sleep(max(0, at - (time.perf_counter() - t0)))
            res[n][f"at_{at}s"] = measure(pid, marker)
        print("sites", n, res[n], flush=True)
        kill(pid, marker)
    return res


def test_speedometer(names):
    res = {}
    for n in names:
        pid, marker, t0 = launch(n, [BASE + "/?startAutomatically"])
        t, d = wait_event("speedometer", t0, 900)
        res[n] = {"score": d.get("score"), "ci": d.get("ci")} if t else None
        print("speedometer", n, res[n], flush=True)
        kill(pid, marker)
        time.sleep(20)
    return res


TESTS = {"start": test_start, "idle": test_idle, "sites": test_sites, "speedometer": test_speedometer}


def main():
    global args
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tests", default="start,idle,sites,speedometer")
    ap.add_argument("--runs", type=int, default=7, help="launches per browser in the start test")
    ap.add_argument("--work", required=True, help="empty directory for profiles and results.json")
    ap.add_argument("--speedometer", help="checkout of WebKit/Speedometer, branch release/3.1")
    ap.add_argument("--bun", default=os.path.join(ROOT, "target", "release", "bun-browser.exe"))
    ap.add_argument("--zen")
    ap.add_argument("--firefox")
    ap.add_argument("--chrome")
    args = ap.parse_args()
    for name in ("bun", "zen", "firefox", "chrome"):
        if getattr(args, name):
            browsers[name] = getattr(args, name)
    tests = args.tests.split(",")
    if "speedometer" in tests and not args.speedometer:
        ap.error("--speedometer is required for the speedometer test")
    names = list(browsers)
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    os.makedirs(os.path.join(args.work, "profiles"), exist_ok=True)
    for n in names:
        prepare(n)
    out_path = os.path.join(args.work, "results.json")
    out = json.load(open(out_path)) if os.path.exists(out_path) else {}
    for t in tests:
        out[t] = TESTS[t](names)
        json.dump(out, open(out_path, "w"), indent=1)


main()
