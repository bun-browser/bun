//! Windows browser comparisons. Use cumulative Windows counters, never monitor
//! or terminate processes based on an executable's name alone.
use crate::desktop::{close, exited, pause};
use anyhow::{ensure, Context, Result};
use axum::{extract::Query, response::Html, routing::get, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use wmi::{COMLibrary, WMIConnection};

const SITES: [&str; 10] = [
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
];
const PREFS: &str = r#"user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("zen.welcome-screen.seen", true);
"#;
const START: &str = r#"<!doctype html><meta charset=utf-8><title>start</title>
<h1>Startup probe</h1><p>Lorem ipsum dolor sit amet.</p>
<script>addEventListener('load',()=>fetch('/report?kind=start'))</script>"#;
const REPORTER: &str = r#"<script>setInterval(()=>{const n=document.querySelector('#result-number');
if(location.hash==='#summary'&&n&&n.textContent.trim()&&!window.__sent){window.__sent=1;
const c=document.querySelector('#confidence-number');
fetch('/report?kind=speedometer&score='+encodeURIComponent(n.textContent.trim())+'&ci='+encodeURIComponent(c?c.textContent.trim():''))}},1000)</script></body>"#;
const LOCAL: &str = r#"<!doctype html><meta charset=utf-8><title>Local test</title>
<h1>Local test</h1><script>
document.title += location.search;
document.body.insertAdjacentHTML('beforeend','<section><b>Article</b> <span>Text</span></section>'.repeat(2000));
addEventListener('load',()=>fetch('/report?kind=local&id='+location.search.slice(1)));
</script>"#;

#[derive(clap::Args)]
pub struct Bench {
    #[arg(long)]
    work: PathBuf,
    #[arg(long, default_value = "start,idle,sites,speedometer", value_delimiter = ',',
        value_parser = ["start", "idle", "sites", "speedometer", "local", "minimized"])]
    tests: Vec<String>,
    #[arg(long,default_value_t=7,value_parser=clap::value_parser!(u32).range(1..))]
    runs: u32,
    #[arg(long)]
    speedometer: Option<PathBuf>,
    #[arg(long, default_value = "target/release/bun-browser.exe")]
    bun: PathBuf,
    #[arg(long)]
    zen: Option<PathBuf>,
    #[arg(long)]
    firefox: Option<PathBuf>,
    #[arg(long)]
    chrome: Option<PathBuf>,
}

type Report = HashMap<String, String>;
struct Server {
    base: String,
    events: Receiver<(Instant, Report)>,
    _runtime: tokio::runtime::Runtime,
}

impl Server {
    fn new(speed: Option<&Path>) -> Result<Self> {
        let (tx, events) = mpsc::channel();
        let start = tx.clone();
        let mut router = Router::new()
            .route(
                "/start",
                get(move || async move {
                    let _ = start.send((
                        Instant::now(),
                        Report::from([("kind".into(), "request".into())]),
                    ));
                    Html(START)
                }),
            )
            .route("/local", get(|| async { Html(LOCAL) }))
            .route(
                "/report",
                get(move |Query(data): Query<Report>| async move {
                    let _ = tx.send((Instant::now(), data));
                    "ok"
                }),
            );
        if let Some(dir) = speed {
            let body = fs::read_to_string(dir.join("index.html"))?.replace("</body>", REPORTER);
            let index = get(move || async move { Html(body) });
            router = router
                .route("/", index.clone())
                .route("/index.html", index)
                .fallback_service(tower_http::services::ServeDir::new(dir));
        }
        let router = router.layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async {
                response.headers_mut().insert(
                    axum::http::header::CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("no-store"),
                );
                response
            },
        ));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))?;
        let base = format!("http://{}", listener.local_addr()?);
        rt.spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self {
            base,
            events,
            _runtime: rt,
        })
    }

    fn wait(&self, kind: &str, since: Instant, seconds: u64) -> Result<(f64, Report)> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let (time, data) = self
                .events
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .with_context(|| format!("no {kind} report from the browser"))?;
            if time >= since && data.get("kind").is_some_and(|k| k == kind) {
                return Ok(((time - since).as_secs_f64(), data));
            }
        }
    }
}

#[derive(Deserialize)]
struct Process {
    #[serde(rename = "IDProcess")]
    id: u32,
    #[serde(rename = "CreatingProcessID")]
    parent: u32,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "ElapsedTime")]
    created: u64,
    #[serde(rename = "WorkingSetPrivate")]
    memory: u64,
    #[serde(rename = "PercentProcessorTime")]
    cpu: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Engine {
    name: String,
    running_time: u64,
}

fn measure(wmi: &WMIConnection, root: u32) -> Result<Value> {
    let processes: Vec<Process> = wmi.raw_query(
        "SELECT IDProcess,CreatingProcessID,Name,ElapsedTime,WorkingSetPrivate,PercentProcessorTime \
         FROM Win32_PerfRawData_PerfProc_Process"
    )?;
    let since = processes
        .iter()
        .find(|p| p.id == root)
        .context("browser exited before measurement")?
        .created;
    let mut ids = HashSet::from([root]);
    loop {
        let count = ids.len();
        for p in &processes {
            if p.created >= since && !p.name.starts_with("conhost") && ids.contains(&p.parent) {
                ids.insert(p.id);
            }
        }
        if count == ids.len() {
            break;
        }
    }
    let (mem, cpu) = processes
        .iter()
        .filter(|p| ids.contains(&p.id))
        .fold((0, 0), |(m, c), p| (m + p.memory, c + p.cpu));
    let gpu = wmi
        .raw_query::<Engine>(
            "SELECT Name,RunningTime FROM Win32_PerfRawData_GPUPerformanceCounters_GPUEngine",
        )
        .ok()
        .map(|engines| {
            let ticks = engines
                .iter()
                .filter(|e| {
                    e.name
                        .strip_prefix("pid_")
                        .and_then(|s| s.split_once('_'))
                        .and_then(|(id, _)| id.parse::<u32>().ok())
                        .is_some_and(|id| ids.contains(&id))
                })
                .map(|e| e.running_time)
                .sum::<u64>();
            ticks as f64 / 1e7
        });
    Ok(json!({
        "mem_mb": (mem as f64 / 1048576. * 10.).round() / 10.,
        "cpu_s": cpu as f64 / 1e7,
        "gpu_engine_s": gpu,
        "procs": ids.len()
    }))
}

struct Browser<'a> {
    name: &'static str,
    exe: &'a Path,
    template: PathBuf,
}

struct Run {
    child: Child,
    start: Instant,
    _profile: tempfile::TempDir,
}

fn stop(child: &mut Child) {
    if !exited(child, 0) && (!close(child.id()) || !exited(child, 6)) {
        let _ = child.kill();
    }
    let _ = child.wait();
    pause(2);
}
impl Drop for Run {
    fn drop(&mut self) {
        stop(&mut self.child);
        // A WebView2 subprocess can keep the profile open after its owner exits.
        let _ = after_shutdown(|| fs::remove_dir_all(self._profile.path()));
    }
}

fn after_shutdown(mut operation: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match operation() {
            Err(error)
                if matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            result => return result,
        }
    }
}

#[test]
fn profile_handles_can_outlive_the_browser() {
    let mut attempts = 0;
    after_shutdown(|| {
        attempts += 1;
        if attempts == 1 {
            Err(std::io::Error::from_raw_os_error(5))
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(attempts, 2);
}

impl Browser<'_> {
    fn spawn(&self, profile: &Path, urls: &[&str]) -> Result<Child> {
        let mut cmd = Command::new(self.exe);
        match self.name {
            "bun" => {
                cmd.arg("--profile-dir").arg(profile);
                if let Some(url) = urls.first() {
                    cmd.args(["--", url]);
                }
            }
            "chrome" => {
                cmd.arg(format!("--user-data-dir={}", profile.display()))
                    .args(["--no-first-run", "--no-default-browser-check"])
                    .args(urls);
            }
            _ => {
                cmd.arg("-profile")
                    .arg(profile)
                    .arg("-no-remote")
                    .args(urls);
            }
        }
        cmd.spawn().with_context(|| self.exe.display().to_string())
    }

    fn prepare(&self) -> Result<()> {
        if self.template.is_dir() {
            return Ok(());
        }
        let tmp = tempfile::tempdir_in(self.template.parent().unwrap())?;
        if matches!(self.name, "firefox" | "zen") {
            fs::write(tmp.path().join("user.js"), PREFS)?;
        }
        let mut browser = self.spawn(tmp.path(), &[])?;
        pause(20);
        ensure!(
            !exited(&browser, 0),
            "{} exited during profile preparation",
            self.name
        );
        stop(&mut browser);
        after_shutdown(|| fs::rename(tmp.path(), &self.template))
            .with_context(|| format!("saving profile template {}", self.template.display()))?;
        Ok(())
    }

    fn launch(&self, urls: &[&str]) -> Result<Run> {
        let profile = tempfile::tempdir_in(self.template.parent().unwrap())?;
        for entry in walkdir::WalkDir::new(&self.template)
            .into_iter()
            .filter_entry(|e| {
                let n = e.file_name().to_string_lossy();
                !matches!(n.as_ref(), "parent.lock" | "lockfile")
                    && !n.starts_with("instance.")
                    && !n.starts_with("Singleton")
            })
        {
            let entry = entry?;
            let out = profile
                .path()
                .join(entry.path().strip_prefix(&self.template)?);
            if entry.file_type().is_dir() {
                fs::create_dir_all(out)?;
            } else if entry.file_type().is_file() {
                fs::copy(entry.path(), out)?;
            }
        }
        let start = Instant::now();
        let child = self.spawn(profile.path(), urls)?;
        let run = Run {
            child,
            start,
            _profile: profile,
        };
        if self.name == "bun" {
            for url in &urls[1..] {
                std::thread::sleep(Duration::from_millis(1500));
                let mut forward = self.spawn(run._profile.path(), &[url])?;
                if !exited(&forward, 10) {
                    stop(&mut forward);
                    anyhow::bail!("URL forwarding timed out");
                }
                ensure!(forward.wait()?.success(), "URL forwarding failed");
            }
        }
        Ok(run)
    }
}

fn startup(browsers: &[Browser], server: &Server, runs: u32) -> Result<Value> {
    let mut results = json!({});
    for browser in browsers {
        results[browser.name] = json!({"request":[],"load":[]});
    }
    for _ in 0..runs {
        for browser in browsers {
            let run = browser.launch(&[&format!("{}/start", server.base)])?;
            for (event, key, sec) in [("request", "request", 90), ("start", "load", 30)] {
                let (time, _) = server.wait(event, run.start, sec)?;
                results[browser.name][key]
                    .as_array_mut()
                    .unwrap()
                    .push(json!((time * 1000.).round() / 1000.));
            }
            pause(3);
        }
    }
    for browser in browsers {
        let mut values: Vec<f64> = serde_json::from_value(results[browser.name]["load"].clone())?;
        values.sort_by(f64::total_cmp);
        let n = values.len();
        results[browser.name]["median"] = json!((values[n / 2] + values[(n - 1) / 2]) / 2.);
    }
    Ok(results)
}

fn sample(test: &str, browser: &Browser, server: &Server, wmi: &WMIConnection) -> Result<Value> {
    let base = &server.base;
    if test == "speedometer" {
        let run = browser.launch(&[&format!("{base}/?startAutomatically")])?;
        let (_, data) = server.wait("speedometer", run.start, 900)?;
        drop(run);
        pause(20);
        return Ok(json!({"score":data.get("score"),"ci":data.get("ci")}));
    }
    let tabs = if test == "minimized" { 2 } else { 10 };
    let local: Vec<_> = (0..tabs).map(|id| format!("{base}/local?{id}")).collect();
    let (run, times) = match test {
        "idle" => (browser.launch(&[&format!("{base}/start")])?, &[30][..]),
        "sites" => (browser.launch(&SITES)?, &[60, 120, 180, 255][..]),
        "local" | "minimized" => (
            browser.launch(&local.iter().map(String::as_str).collect::<Vec<_>>())?,
            if test == "minimized" {
                &[20, 55, 75][..]
            } else {
                &[25, 60, 145, 200][..]
            },
        ),
        _ => unreachable!(),
    };
    if test == "idle" {
        server.wait("start", run.start, 30)?;
    }
    if matches!(test, "local" | "minimized") {
        let mut loaded = HashSet::new();
        for _ in 0..tabs {
            let (_, event) = server.wait("local", run.start, 10)?;
            let id = event
                .get("id")
                .context("missing local page id")?
                .parse::<usize>()?;
            ensure!(id < local.len(), "unknown local page");
            loaded.insert(id);
        }
        ensure!(loaded.len() == tabs, "expected {tabs} distinct local pages");
    }
    let mut data = json!({});
    for &at in times {
        std::thread::sleep(Duration::from_secs(at).saturating_sub(run.start.elapsed()));
        ensure!(!exited(&run.child, 0), "browser exited early");
        let value = measure(wmi, run.child.id())?;
        println!("{} {at}s: {value}", browser.name);
        if test == "idle" {
            return Ok(value);
        }
        data[format!("at_{at}s")] = value;
        if test == "minimized" && at != 75 {
            crate::desktop::set_minimized(&run.child, at == 20)?;
        }
    }
    Ok(data)
}

impl Bench {
    pub fn run(self) -> Result<()> {
        ensure!(
            self.speedometer.is_some() || !self.tests.iter().any(|t| t == "speedometer"),
            "--speedometer is required for the speedometer test"
        );
        let server = Server::new(self.speedometer.as_deref())?;
        let wmi = WMIConnection::new(COMLibrary::new()?)?;
        let profiles = std::path::absolute(self.work.join("profiles"))?;
        fs::create_dir_all(&profiles)?;
        let path = self.work.join("results.json");
        let mut results = if path.exists() {
            serde_json::from_slice(&fs::read(&path)?)?
        } else {
            json!({})
        };
        ensure!(results.is_object(), "invalid results.json");
        let mut browsers = Vec::new();
        for (name, exe) in [
            ("bun", Some(&self.bun)),
            ("zen", self.zen.as_ref()),
            ("firefox", self.firefox.as_ref()),
            ("chrome", self.chrome.as_ref()),
        ] {
            if let Some(exe) = exe {
                let browser = Browser {
                    name,
                    exe,
                    template: profiles.join(format!("bp_{name}_template")),
                };
                browser.prepare()?;
                browsers.push(browser);
            }
        }
        for test in self.tests {
            let mut data = json!({});
            if test == "start" {
                data = startup(&browsers, &server, self.runs)?;
            } else {
                for browser in &browsers {
                    data[browser.name] = sample(&test, browser, &server, &wmi)?;
                }
            }
            println!("{test}: {data}");
            results[test] = data;
            fs::write(&path, serde_json::to_vec_pretty(&results)?)?;
        }
        Ok(())
    }
}
