#[cfg(windows)]
use crate::pe;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LEGACY: &str = "bb776ce216c77a0ce9159cdc7f1bbd328ca83756ba30f5017feafe5beed9dc11";
const LIMIT: u64 = 512 * 1024 * 1024;

#[derive(clap::Args, Default)]
pub struct Check {
    #[arg(long, conflicts_with = "sync")]
    print: bool,
    #[arg(long)]
    sync: bool,
    #[arg(long)]
    tag: Option<String>,
    #[arg(long)]
    site: Option<PathBuf>,
    #[arg(long)]
    artifacts: Option<PathBuf>,
    #[arg(long)]
    feed: Option<PathBuf>,
    #[arg(long)]
    ci: bool,
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn site() -> Option<PathBuf> {
    let dir = root().join("site-deploy/release");
    dir.is_dir()
        .then(|| dir.join(format!("bun-{VERSION}/site")))
}

pub fn packages(v: &str) -> [String; 6] {
    [
        format!("Bun-{v}.exe"),
        format!("BunSetup-{v}.exe"),
        format!("BunSetup-{v}-linux-x86_64.run"),
        format!("bun_{v}_amd64.deb"),
        format!("bun-{v}-1.x86_64.rpm"),
        format!("Bun-{v}-x86_64.AppImage"),
    ]
}

fn url(file: &str) -> String {
    format!("https://github.com/bun-browser/bun/releases/download/v{VERSION}/{file}")
}

fn check_ci() -> Result<()> {
    if env::var("GITHUB_REF_TYPE").as_deref() == Ok("tag") {
        ensure!(
            env::var("GITHUB_REF_NAME")? == format!("v{VERSION}"),
            "tag differs from Cargo"
        );
    }
    if env::var("GITHUB_EVENT_NAME").as_deref() == Ok("release") {
        let event: Value = serde_json::from_slice(&fs::read(env::var("GITHUB_EVENT_PATH")?)?)?;
        let release = &event["release"];
        ensure!(
            release["name"] == format!("Bun Browser {VERSION}")
                && release["tag_name"] == format!("v{VERSION}"),
            "release mismatch"
        );
        let assets = release["assets"].as_array().context("missing assets")?;
        for name in packages(VERSION).into_iter().chain(["SHA256SUMS".into()]) {
            let asset = assets
                .iter()
                .find(|a| a["name"] == name)
                .with_context(|| format!("missing {name}"))?;
            if name == "BunSetup-2.0.2.exe" {
                ensure!(
                    asset["digest"] == format!("sha256:{LEGACY}"),
                    "original installer changed"
                );
            }
        }
    }
    Ok(())
}

fn update_versions(text: &str, version: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(Bun (?:Browser )?|bun[-_]|BunSetup-|/bun/releases/(?:tag|download)/v|\?v=|"softwareVersion":\s*")\d+\.\d+\.\d+"#).unwrap()
    });
    RE.replace_all(text, |c: &regex::Captures| {
        let rest = &text[c.get(0).unwrap().end()..];
        if rest
            .strip_prefix('.')
            .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
        {
            c[0].to_owned()
        } else {
            format!("{}{version}", &c[1])
        }
    })
    .into_owned()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: String,
    url: String,
    sha256: String,
    size: u64,
    notes: String,
}

fn check_feed(path: &Path, name: &str, expected: Option<&(String, u64)>) -> Result<()> {
    let bytes = fs::read(path).with_context(|| path.display().to_string())?;
    let m: Manifest = serde_json::from_slice(&bytes)?;
    let fields: indexmap::IndexMap<String, serde::de::IgnoredAny> = serde_json::from_slice(&bytes)?;
    ensure!(
        fields
            .keys()
            .map(String::as_str)
            .eq(["version", "url", "sha256", "size", "notes"])
            && m.version == VERSION
            && m.url == url(name)
            && (1..=LIMIT).contains(&m.size)
            && m.sha256.len() == 64
            && m.sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid manifest: {}",
        path.display()
    );
    if let Some((hash, len)) = expected {
        ensure!(
            &m.sha256 == hash && m.size == *len,
            "manifest mismatch: {name}"
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn verify(_: &Path) -> Result<BTreeMap<String, (String, u64)>> {
    anyhow::bail!("Windows is required for PE validation")
}

#[cfg(windows)]
fn verify(dir: &Path) -> Result<BTreeMap<String, (String, u64)>> {
    let files = packages(VERSION);
    let count = if dir.join(&files[2]).exists() { 6 } else { 2 };
    let mut actual = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            actual.push(entry.file_name());
        }
    }
    let sums = fs::read_to_string(dir.join("SHA256SUMS"))?;
    ensure!(
        actual.len() == count + 1 && sums.lines().count() == count,
        "incomplete or mixed release"
    );
    let mut result = BTreeMap::new();
    for name in &files[..count] {
        let path = dir.join(name);
        ensure!(actual.iter().any(|f| f == name.as_str()), "missing {name}");
        if name.ends_with(".exe") {
            ensure!(
                pe::version(&path)? == (VERSION.into(), format!("{VERSION}.0")),
                "PE version mismatch: {name}"
            );
        }
        let hash = pe::sha256(&path)?;
        ensure!(
            sums.lines().any(|l| l == format!("{hash}  {name}")),
            "unverified {name}"
        );
        ensure!(
            name != "BunSetup-2.0.2.exe" || hash == LEGACY,
            "original installer changed"
        );
        result.insert(name.clone(), (hash, fs::metadata(path)?.len()));
    }
    Ok(result)
}

impl Check {
    pub fn run(self) -> Result<()> {
        if self.print {
            println!("{VERSION}");
            return Ok(());
        }
        if let Some(tag) = self.tag {
            ensure!(
                tag == format!("v{VERSION}"),
                "tag {tag} differs from Cargo v{VERSION}"
            );
        }
        if self.ci {
            check_ci()?;
        }
        let metadata = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(root())
            .args(["metadata", "--format-version", "1", "--locked", "--no-deps"])
            .output()?;
        ensure!(
            metadata.status.success(),
            "{}",
            String::from_utf8_lossy(&metadata.stderr)
        );
        let workspace: Value = serde_json::from_slice(&metadata.stdout)?;
        let cargo: toml::Table = fs::read_to_string(root().join("Cargo.toml"))?.parse()?;
        ensure!(
            cargo["workspace"]["package"]["version"].as_str() == Some(VERSION),
            "workspace version mismatch"
        );
        let lock: toml::Table = fs::read_to_string(root().join("Cargo.lock"))?.parse()?;
        let locked = lock["package"]
            .as_array()
            .context("missing lockfile packages")?;
        for p in workspace["packages"]
            .as_array()
            .context("missing workspace packages")?
        {
            ensure!(
                p["version"] == VERSION
                    && locked
                        .iter()
                        .any(|l| l["name"].as_str() == p["name"].as_str()
                            && l["version"].as_str() == Some(VERSION)),
                "version mismatch: {}",
                p["name"]
            );
        }
        let site = self.site.or_else(site);
        let mut paths = ["README.md", "docs/INSTALL.ru.md", "docs/MCP.md"]
            .map(|p| root().join(p))
            .to_vec();
        paths.push(root().join(format!("docs/releases/{VERSION}.md")));
        if let Some(dir) = &site {
            paths.extend(["index.html", "privacy.html", "i18n.js"].map(|p| dir.join(p)));
        }
        for path in paths {
            let text = fs::read_to_string(&path).with_context(|| path.display().to_string())?;
            let updated = update_versions(&text, VERSION);
            if text != updated {
                ensure!(self.sync, "version mismatch in {}", path.display());
                fs::write(path, updated)?;
            }
        }
        let package = root().join("package.json");
        if package.exists() {
            ensure!(
                serde_json::from_slice::<Value>(&fs::read(package)?)?["version"] == VERSION,
                "package.json mismatch"
            );
        }
        let artifacts = self.artifacts.as_deref().map(verify).transpose()?;
        let feed = self.feed.or_else(|| {
            self.artifacts
                .as_ref()
                .and_then(|d| d.parent())
                .map(|p| p.join("updates"))
        });
        let mut dirs = Vec::new();
        if let Some(dir) = &feed {
            dirs.extend([dir.clone(), dir.join(format!("v{VERSION}"))]);
            if let Some(ref artifacts) = self.artifacts {
                let expected = fs::read(artifacts.join("SHA256SUMS"))?;
                for d in &dirs {
                    ensure!(
                        fs::read(d.join("SHA256SUMS"))? == expected,
                        "checksum copies differ"
                    );
                }
            }
        }
        if !self.sync {
            let files = packages(VERSION);
            for (os, name) in [("windows", &files[1]), ("linux", &files[2])] {
                if artifacts.as_ref().is_some_and(|a| !a.contains_key(name)) {
                    continue;
                }
                let file = format!("latest-{os}.json");
                for dir in dirs.iter().chain(
                    site.iter()
                        .filter(|d| artifacts.is_some() || d.join(&file).exists()),
                ) {
                    check_feed(
                        &dir.join(&file),
                        name,
                        artifacts.as_ref().and_then(|a| a.get(name)),
                    )?;
                    if let Some(ref f) = feed {
                        ensure!(
                            fs::read(dir.join(&file))? == fs::read(f.join(&file))?,
                            "feed copies differ"
                        );
                    }
                }
            }
        }
        println!("Bun {VERSION} OK");
        Ok(())
    }
}

#[cfg(windows)]
fn check_package_input(input: &Path, out: &Path) -> Result<()> {
    ensure!(
        input.is_dir(),
        "missing package directory: {}",
        input.display()
    );
    ensure!(
        !out.exists() || input.canonicalize()? != out.canonicalize()?,
        "choose a separate package directory"
    );
    for name in &packages(VERSION)[1..] {
        ensure!(input.join(name).is_file(), "missing {name}");
    }
    Ok(())
}

#[cfg(windows)]
pub fn package(input: Option<&Path>) -> Result<()> {
    ensure!(
        env::var("BUN_SYSTEM_WEBVIEW2").as_deref() != Ok("1"),
        "unset BUN_SYSTEM_WEBVIEW2"
    );
    let parent = root().join("dist/candidate");
    let out = parent.join(format!("v{VERSION}"));
    if let Some(input) = input {
        check_package_input(input, &out)?;
    }
    Check::default().run()?;
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(root())
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "bun-browser",
            "--features",
            "MCP-server",
        ])
        .status()?;
    ensure!(status.success(), "portable build failed");
    let files = packages(VERSION);
    let portable = root().join("target/release/bun-browser.exe");
    ensure!(
        fs::metadata(&portable)?.len() <= LIMIT,
        "portable file too large"
    );
    fs::create_dir_all(&out)?;
    fs::copy(portable, out.join(&files[0]))?;
    let Some(input) = input else {
        println!("Portable: {}", out.join(&files[0]).display());
        return Ok(());
    };
    for name in &files[1..] {
        fs::copy(input.join(name), out.join(name))?;
    }
    let mut sums = String::new();
    let mut names = files.clone();
    names.sort();
    for name in names {
        sums.push_str(&format!("{}  {name}\n", pe::sha256(&out.join(&name))?));
    }
    fs::write(out.join("SHA256SUMS"), &sums)?;
    let verified = verify(&out)?;
    let feed = parent.join("updates");
    let dated = feed.join(format!("v{VERSION}"));
    fs::create_dir_all(&dated)?;
    for dir in [&feed, &dated] {
        fs::write(dir.join("SHA256SUMS"), &sums)?;
    }
    let windows_notes = "Windows x64. Setup requires Microsoft Edge WebView2 Runtime. \
                         Finish downloads and save your work before updating.";
    for (os, name, notes) in [
        ("windows", &files[1], windows_notes),
        ("linux", &files[2], "Linux x64 (GTK 3, WebKitGTK 4.1)"),
    ] {
        let (sha256, size) = verified[name].clone();
        let manifest = Manifest {
            version: VERSION.into(),
            url: url(name),
            sha256,
            size,
            notes: format!("Bun Browser {VERSION} - {notes}"),
        };
        let bytes = serde_json::to_string_pretty(&manifest)? + "\n";
        for dir in [&feed, &dated]
            .into_iter()
            .chain(site().iter().filter(|d| d.is_dir()))
        {
            fs::write(dir.join(format!("latest-{os}.json")), &bytes)?;
        }
    }
    Check {
        artifacts: Some(out),
        feed: Some(feed),
        ..Default::default()
    }
    .run()
}

#[cfg(windows)]
#[test]
fn packaging_requires_separate_complete_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path();
    let out = input.join("output");
    assert!(check_package_input(input, &out).is_err());
    for name in &packages(VERSION)[1..] {
        fs::write(input.join(name), b"fixture").unwrap();
    }
    check_package_input(input, &out).unwrap();
    assert!(check_package_input(input, &input.join(".")).is_err());
    assert!(!out.exists());
}

#[test]
fn sync_updates_release_references_and_preserves_ips() {
    assert_eq!(update_versions("Bun Browser 1.0.0 BunSetup-1.0.0.exe bun_1.0.0_amd64.deb ?v=1.0.0 Bun 127.0.0.1 HTTP 1.2.3","2.1.0"),
        "Bun Browser 2.1.0 BunSetup-2.1.0.exe bun_2.1.0_amd64.deb ?v=2.1.0 Bun 127.0.0.1 HTTP 1.2.3");
}

#[test]
fn feeds_require_the_release_fields_in_order_and_matching_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("latest-windows.json");
    let name = &packages(VERSION)[1];
    let hash = "a".repeat(64);
    let expected = (hash.clone(), 42);
    let m = Manifest {
        version: VERSION.into(),
        url: url(name),
        sha256: hash,
        size: 42,
        notes: "stable".into(),
    };
    fs::write(&path, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    assert!(check_feed(&path, name, Some(&expected)).is_ok());
    assert!(check_feed(&path, name, Some(&(expected.0.clone(), 43))).is_err());
    let wrong_order = format!(
        r#"{{"url":"{}","version":"{VERSION}","sha256":"{}","size":42,"notes":"stable"}}"#,
        m.url, m.sha256
    );
    fs::write(&path, wrong_order).unwrap();
    assert!(check_feed(&path, name, Some(&expected)).is_err());
}
