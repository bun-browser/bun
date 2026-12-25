//! One check per desktop, shared by startup and the About panel.
use super::State;
use crate::service::NativeClient;
use anyhow::{ensure, Context, Result};
use dioxus::prelude::*;
use ring::digest::{self, Digest, SHA256};
use semver::Version;
use std::{
    fs::OpenOptions,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tokio::io::AsyncWriteExt;

const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const PACKAGE_EXT: &str = if cfg!(windows) { "exe" } else { "run" };
const RELEASES: &str = "https://github.com/bun-browser/bun/releases/latest";
const API: &str = "https://api.github.com/repos/bun-browser/bun/releases/latest";
const SITE: &str = "https://bun-browser.bun-browser.workers.dev";
const LEGACY: &str = "https://raw.githubusercontent.com/bun-browser/bun/updates";
// Choose the update path at build time. Portable files may be renamed or
// placed next to an installed copy.
pub(super) const PORTABLE: bool = cfg!(all(windows, not(bun_setup)));

fn package_name(version: &str) -> String {
    if cfg!(windows) {
        format!("BunSetup-{version}.exe")
    } else {
        format!("BunSetup-{version}-linux-x86_64.run")
    }
}

fn download_url(version: &str, name: &str) -> String {
    format!("https://github.com/bun-browser/bun/releases/download/v{version}/{name}")
}

#[derive(Clone, serde::Deserialize)]
struct Release {
    version: String,
    url: String,
    sha256: String,
    size: u64,
    notes: String,
}

impl Release {
    fn parse(bytes: &[u8]) -> Result<Self> {
        Self::validate(serde_json::from_slice(bytes)?)
    }

    fn validate(mut release: Self) -> Result<Self> {
        let version = Version::parse(
            release
                .version
                .strip_prefix('v')
                .unwrap_or(&release.version),
        )?;
        ensure!(
            version.pre.is_empty() && version.build.is_empty(),
            "expected stable version"
        );
        release.version = version.to_string();
        ensure!(
            release.url == download_url(&release.version, &package_name(&release.version)),
            "unexpected release URL"
        );
        ensure!(
            release.sha256.len() == 64 && release.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid package digest"
        );
        ensure!(
            (1..=MAX_PACKAGE).contains(&release.size),
            "invalid package size"
        );
        release.notes = release.notes.chars().take(4096).collect();
        Ok(release)
    }

    fn newer_than(&self, current: &str) -> Result<bool> {
        Ok(Version::parse(&self.version)?
            .cmp_precedence(&Version::parse(current)?)
            .is_gt())
    }

    fn verify(&self, size: u64, digest: Digest) -> Result<()> {
        ensure!(
            size > 0 && (self.size == 0 || size == self.size),
            "incomplete update"
        );
        let hash: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        ensure!(
            hash.eq_ignore_ascii_case(&self.sha256),
            "package checksum mismatch"
        );
        Ok(())
    }

    async fn save(
        &self,
        client: &NativeClient,
        stage: &tempfile::TempDir,
        mut progress: impl FnMut(u64),
    ) -> Result<PathBuf> {
        let mut response = client.request(&self.url).await?;
        let expected = response.content_length().unwrap_or(self.size);
        ensure!(
            (1..=MAX_PACKAGE).contains(&expected) && (self.size == 0 || self.size == expected),
            "unexpected package size"
        );
        // Reserve a fresh name atomically, even when retrying the same release.
        // The staging directory owns the verified file after the download.
        let file = tempfile::Builder::new()
            .prefix("bun-")
            .suffix(&format!(".{PACKAGE_EXT}"))
            .tempfile_in(stage.path())?;
        let (file, part) = file.into_parts();
        let mut out = tokio::fs::File::from_std(file);
        let mut digest = digest::Context::new(&SHA256);
        let mut bytes = 0;
        let mut last = 0;
        while let Some(chunk) = response.chunk().await? {
            bytes += chunk.len() as u64;
            ensure!(bytes <= expected, "oversized update");
            out.write_all(&chunk).await?;
            digest.update(&chunk);
            if bytes * 100 / expected > last {
                last = bytes * 100 / expected;
                progress(last);
            }
        }
        ensure!(bytes == expected, "incomplete update");
        self.verify(bytes, digest.finish())?;
        out.flush().await?;
        drop(out);
        Ok(part.keep()?)
    }

    fn launch(&self, path: &Path, profile: &Path) -> Result<()> {
        let exe = std::env::current_exe()?;
        let mut cmd = installer(path, &exe, profile)?;
        // Keep the verified file open until the OS has started the installer.
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1); // FILE_SHARE_READ: no writes or replacement
        }
        ensure!(path.is_file() && !path.is_symlink(), "invalid installer");
        let mut file = options.open(path)?;
        let mut digest = digest::Context::new(&SHA256);
        let mut buf = [0; 32768];
        let mut size = 0;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            ensure!(size <= MAX_PACKAGE, "oversized update");
            digest.update(&buf[..n]);
        }
        self.verify(size, digest.finish())?;
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::PermissionsExt};
            file.set_permissions(std::fs::Permissions::from_mode(0o700))?;
            // Execute the verified ELF even if its directory entry changes.
            let mut verified = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
            verified.args(cmd.get_args());
            cmd = verified;
        }
        cmd.stdin(Stdio::null()).stderr(Stdio::null());
        if PORTABLE {
            // Do not quit until the verified child holds our process handle
            // and has a complete replacement on the destination volume.
            let mut child = cmd.stdout(Stdio::piped()).spawn()?;
            let mut ready = [0];
            child
                .stdout
                .take()
                .context("missing update pipe")?
                .read_exact(&mut ready)?;
            ensure!(&ready == b"1", "update preparation failed");
        } else {
            cmd.stdout(Stdio::null())
                .spawn()
                .context("could not start Bun setup")?;
        }
        Ok(())
    }
}

fn github_release(data: &[u8]) -> Result<Release> {
    #[derive(serde::Deserialize)]
    struct Github {
        tag_name: String,
        draft: bool,
        prerelease: bool,
        assets: Vec<Asset>,
    }
    #[derive(serde::Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        size: u64,
        digest: Option<String>,
    }
    let github: Github = serde_json::from_slice(data)?;
    ensure!(!github.draft && !github.prerelease, "unpublished release");
    let version = github
        .tag_name
        .strip_prefix('v')
        .context("invalid release tag")?;
    let name = package_name(version);
    let asset = github
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .context("missing setup")?;
    let hash = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("missing GitHub digest")?;
    Release::validate(Release {
        version: version.into(),
        url: asset.browser_download_url,
        size: asset.size,
        sha256: hash.into(),
        notes: String::new(),
    })
}

fn select_release(github: Result<Release>, site: Result<Release>) -> Result<Release> {
    // The independently published manifest resolves conflicts, including a
    // deliberately delayed rollout. Never install a downgrade.
    site.or(github)
}

async fn metadata(client: &NativeClient, url: &str) -> Result<Vec<u8>> {
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        client.fetch(url, 256 * 1024),
    )
    .await?
}

async fn check(client: &NativeClient) -> Result<Release> {
    let github = metadata(client, API)
        .await
        .and_then(|data| github_release(&data));
    let name = format!("latest-{}.json", std::env::consts::OS);
    let site = metadata(client, &format!("{SITE}/{name}"))
        .await
        .and_then(|data| Release::parse(&data));
    match select_release(github, site) {
        Ok(item) => Ok(item),
        Err(_) => Release::parse(&metadata(client, &format!("{LEGACY}/{name}")).await?),
    }
}

#[cfg(windows)]
fn portable(release: &Release, sums: &[u8]) -> Result<Release> {
    let version = &release.version;
    let name = format!("Bun-{version}.exe");
    let sums = std::str::from_utf8(sums)?;
    let checksum = |name: &str| -> Result<&str> {
        let mut entries = sums.lines().filter_map(|line| {
            let (hash, file) = line.split_once("  ")?;
            (file == name).then_some(hash)
        });
        let hash = entries.next().context("missing release checksum")?;
        ensure!(
            entries.next().is_none()
                && hash.len() == 64
                && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid release checksum"
        );
        Ok(hash)
    };
    // The shared five-field manifest continues to identify the lightweight
    // installer. Require a matching set of sums, then fetch only portable Bun.
    ensure!(
        checksum(&package_name(version))?.eq_ignore_ascii_case(&release.sha256),
        "release checksum mismatch"
    );
    Ok(Release {
        version: version.clone(),
        url: download_url(version, &name),
        sha256: checksum(&name)?.into(),
        size: 0,
        notes: String::new(),
    })
}

fn installation(exe: &Path) -> Result<&Path> {
    let dir = exe.parent().context("missing installation directory")?;
    #[cfg(windows)]
    let supported = exe.is_absolute()
        && exe.is_file()
        && !exe.is_symlink()
        && (PORTABLE || exe.ends_with("bun.exe"))
        && exe
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    #[cfg(target_os = "linux")]
    let supported = exe.ends_with("bun") && dir != Path::new("/opt/bun");
    #[cfg(not(any(windows, target_os = "linux")))]
    let supported = false;
    ensure!(
        supported && (PORTABLE || dir.join("Bun-Browser-NOTICES.txt").is_file()),
        "use the matching package from GitHub"
    );
    Ok(dir)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn installer(_: &Path, _: &Path, _: &Path) -> Result<Command> {
    anyhow::bail!("use the matching package from GitHub")
}

#[cfg(any(windows, target_os = "linux"))]
fn installer(package: &Path, exe: &Path, profile: &Path) -> Result<Command> {
    let dir = installation(exe)?;
    ensure!(
        package.is_absolute() && package.extension().is_some_and(|s| s == PACKAGE_EXT),
        "expected a .{PACKAGE_EXT} installer"
    );
    let mut command = Command::new(package);
    let pid = std::process::id().to_string();
    #[cfg(windows)]
    if PORTABLE {
        command.args(["--apply-portable-update", &pid]).arg(profile);
    } else {
        command
            .args(["/SILENT", "/NORESTART", "/NOCLOSEAPPLICATIONS"])
            .arg(format!("/DIR={}", dir.display()))
            .arg(format!("/BUNWAITPID={pid}"))
            .arg(format!("/BUNPROFILE={}", profile.display()));
        if !dir.join("unins000.exe").is_file() {
            command.args(["/PORTABLE=1", "/NOICONS"]);
        }
    }
    #[cfg(target_os = "linux")]
    command
        .args([
            "--silent",
            "--update",
            "--relaunch",
            "--wait-pid",
            &pid,
            "--dir",
        ])
        .arg(dir)
        .arg("--profile-dir")
        .arg(profile);
    Ok(command)
}

pub(super) fn install(
    ui: &State,
    confirmed: bool,
    start: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if !confirmed {
        return Ok(());
    }
    let desktop = &ui.desktop;
    ensure!(!desktop.is_quitting(), "Bun is already closing");
    ensure!(
        !desktop.ephemeral && !desktop.automated,
        "use a regular browser window"
    );
    let _guard = desktop
        .transferring
        .try_lock()
        .context("profile transfer in progress")?;
    ensure!(
        !desktop.downloads.busy(),
        "finish current downloads before updating"
    );
    ui.save_window()?;
    desktop.db.save_session(&desktop.session())?;
    start()?;
    desktop.quit(&ui.window);
    Ok(())
}

fn update_error(l: super::Language, error: anyhow::Error) -> String {
    let detail = if l.code() == "ru" {
        if error.is::<reqwest::Error>() || error.is::<tokio::time::error::Elapsed>() {
            "Не удалось связаться с сервером. Проверьте подключение и настройки прокси.".into()
        } else if error.is::<std::io::Error>() {
            "Не удалось сохранить или запустить обновление. Проверьте место на диске и права записи.".into()
        } else if error.to_string().contains("in progress")
            || error.to_string().contains("downloads")
        {
            "Завершите загрузки и перенос профиля, затем повторите проверку.".into()
        } else {
            "Не удалось проверить версию, размер или SHA-256 файла. Повторите проверку позже."
                .into()
        }
    } else {
        error.to_string()
    };
    l.t("Update error: {detail}").replace("{detail}", &detail)
}

async fn run(state: Signal<State>) -> Result<String> {
    let desktop = state.peek().desktop.clone();
    let l = state.peek().lang;
    let client = NativeClient::updates(desktop.route.port())?;
    let item = check(&client).await?;
    let current = env!("CARGO_PKG_VERSION");
    if !item.newer_than(current)? {
        return Ok(l
            .t("You have the latest version ({version})")
            .replace("{version}", current));
    }
    let exe = std::env::current_exe()?;
    if desktop.ephemeral || desktop.automated || installation(&exe).is_err() {
        return Ok(l
            .t("Update {version} is available")
            .replace("{version}", &item.version));
    }
    if !PORTABLE {
        let available = l
            .t("Update {version} is available")
            .replace("{version}", &item.version);
        let message = format!(
            "{available}\n\n{}",
            l.t("Installing update and restarting…")
        );
        if !super::library::confirm(l.t("Download and install"), &message) {
            return Ok(available);
        }
    }
    // Fail while the browser can still display an error, e.g. a portable
    // executable on a read-only volume or in a protected directory.
    let dir = installation(&exe)?;
    drop(tempfile::NamedTempFile::new_in(dir)?);
    if exe.metadata()?.permissions().readonly() {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
    }
    ensure!(!desktop.downloads.busy(), "finish downloads");
    ensure!(
        desktop.transferring.try_lock().is_ok(),
        "transfer in progress"
    );
    #[cfg(windows)]
    let stage = tempfile::Builder::new()
        .prefix("bun-update-")
        .tempdir_in(update_cache()?)?;
    #[cfg(not(windows))]
    let stage = tempfile::Builder::new().prefix("bun-update-").tempdir()?;
    #[cfg(windows)]
    let item = if PORTABLE {
        let sums = metadata(&client, &download_url(&item.version, "SHA256SUMS")).await?;
        portable(&item, &sums)?
    } else {
        item
    };
    let progress = |percent: u64| {
        desktop.update.send_replace((
            true,
            l.t("Downloading update… {progress}%")
                .replace("{progress}", &percent.to_string()),
        ));
    };
    progress(0);
    let path = item.save(&client, &stage, progress).await?;
    let message = l.t("Installing update and restarting…").to_owned();
    desktop.update.send_replace((true, message.clone()));
    install(&state.read(), true, || item.launch(&path, &desktop.db.root))?;
    // Windows keeps the staged executable mapped until replacement finishes.
    #[cfg(windows)]
    let _ = stage.keep();
    Ok(message)
}

#[cfg(windows)]
fn update_cache() -> Result<std::path::PathBuf> {
    let path = dirs::data_local_dir()
        .context("missing LocalAppData")?
        .join("Bun/Updates");
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

#[cfg(windows)]
fn clean_updates() -> Result<()> {
    // The updater outlives the browser. Restrict cleanup to stale staging
    // directories inside Bun's own cache, never a user's download folder.
    for entry in std::fs::read_dir(update_cache()?)?.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("bun-update-")
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry
                .metadata()?
                .modified()?
                .elapsed()
                .is_ok_and(|age| age.as_secs() > 86400)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

pub(super) fn start(state: Signal<State>) {
    if state.peek().desktop.db.is_isolated() {
        return;
    }
    let update = state.peek().desktop.update.clone();
    let l = state.peek().lang;
    if update.borrow().0 {
        return;
    }
    update.send_replace((true, l.t("Checking for updates…").into()));
    // Keep the task alive when the user closes Settings. A window that closes
    // during the check must release the busy state for other windows.
    struct Busy(tokio::sync::watch::Sender<(bool, String)>);
    impl Drop for Busy {
        fn drop(&mut self) {
            self.0.send_modify(|s| s.0 = false);
        }
    }
    let busy = Busy(update.clone());
    #[cfg(windows)]
    tokio::task::spawn_blocking(clean_updates);
    dioxus::dioxus_core::spawn_forever(async move {
        let _busy = busy;
        let message = run(state).await.unwrap_or_else(|e| update_error(l, e));
        update.send_replace((false, message));
    });
}

#[component]
pub(super) fn Updates() -> Element {
    let state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let sender = ui.desktop.update.clone();
    let mut status = use_signal(|| sender.borrow().clone());
    use_future(move || {
        let mut changes = sender.subscribe();
        async move {
            loop {
                status.set(changes.borrow_and_update().clone());
                if changes.changed().await.is_err() {
                    break;
                }
            }
        }
    });
    let (busy, mut message) = status();
    if message.is_empty() {
        message = l.t("Check for a newer version of Bun").into();
    }
    rsx! {
        div {class:"set-row",
            div {class:"set-row-text",span {class:"set-row-label","{l.t(\"Updates\")}"}
                span {class:"set-row-hint",role:"status","{message}"}
            }
            div {class:"about-inline-actions",
                if !cfg!(target_os="macos"){
                    button {class:"btn",disabled:busy||ui.desktop.db.is_isolated(),onclick:move |_|start(state),"{l.t(\"Check for updates\")}"}
                }
                button {class:"btn",onclick:move |_|state.read().act(bun_automation::Action::NewTab(Some(RELEASES.into()))),"GitHub"}
            }
        }
    }
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn repeated_updates_leave_existing_files_intact() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = axum::Router::new().route("/", axum::routing::get(|| async { "fixture" }));
        tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let release = Release {
            version: "2.1.0".into(),
            url,
            sha256: "f16d05ec6b29248d2c61adb1e9263f78e4f7bace1b955014a2d17872cfe4064d".into(),
            size: 7,
            notes: String::new(),
        };
        let client = NativeClient::direct().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let existing = stage.path().join(package_name(&release.version));
        std::fs::write(&existing, b"keep me").unwrap();
        let first = release.save(&client, &stage, |_| {}).await.unwrap();
        let second = release.save(&client, &stage, |_| {}).await.unwrap();
        assert_ne!(first, second);
        for path in [first, second] {
            assert_eq!(path.parent(), Some(stage.path()));
            assert_eq!(path.extension().unwrap(), PACKAGE_EXT);
            assert_eq!(std::fs::read(path).unwrap(), b"fixture");
        }
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");

        let mut bad = release;
        bad.sha256 = "0".repeat(64);
        let err = bad.save(&client, &stage, |_| {}).await.unwrap_err();
        assert_eq!(err.to_string(), "package checksum mismatch");
        assert_eq!(std::fs::read_dir(stage.path()).unwrap().count(), 3);
    }

    #[test]
    fn github_tag_must_match_asset_and_manifest_wins_conflicts() {
        let name = package_name("3.1.0");
        let mut api = serde_json::json!({
            "tag_name":"v3.1.0", "draft":false, "prerelease":false,
            "assets":[{"name":name, "size":42, "digest":format!("sha256:{}", "a".repeat(64)),
                       "browser_download_url":download_url("3.1.0", &name)}]
        });
        let parse = |value: &serde_json::Value| github_release(&serde_json::to_vec(value).unwrap());
        let git = parse(&api).unwrap();
        let mut site = git.clone();
        site.sha256 = "b".repeat(64);
        assert_eq!(
            select_release(Ok(git.clone()), Ok(site.clone()))
                .unwrap()
                .sha256,
            site.sha256
        );
        assert_eq!(
            select_release(Ok(git.clone()), Err(anyhow::anyhow!("timeout")))
                .unwrap()
                .size,
            42
        );
        api["tag_name"] = "v3.2.0".into();
        assert!(parse(&api).is_err());
        assert_eq!(
            select_release(parse(&api), Ok(site)).unwrap().version,
            "3.1.0"
        );
        api["tag_name"] = "v3.1.0".into();
        api["prerelease"] = true.into();
        assert!(parse(&api).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn portable_digest_is_exact_and_unambiguous() {
        let setup = Release {
            version: "3.1.0".into(),
            url: download_url("3.1.0", "BunSetup-3.1.0.exe"),
            sha256: "b".repeat(64),
            size: 10,
            notes: String::new(),
        };
        let manifest = format!("{}  BunSetup-3.1.0.exe\n", setup.sha256);
        let line = format!("{}  Bun-3.1.0.exe\n", "a".repeat(64));
        let check = |s: &str| portable(&setup, s.as_bytes());
        let browser = check(&format!("{manifest}{line}")).unwrap();
        assert_eq!(browser.url, download_url("3.1.0", "Bun-3.1.0.exe"));
        assert_eq!(browser.sha256, "a".repeat(64));
        assert!(check(&format!("{manifest}{line}{line}")).is_err());
        assert!(check(&format!("{manifest}{}", line.replace("3.1.0", "3.1.1"))).is_err());
        assert!(check(&format!("{}{line}", manifest.replace('b', "c"))).is_err());
        assert!(check(&line).is_err());
    }

    #[cfg(all(windows, not(bun_setup)))]
    #[test]
    fn portable_starts_a_separate_copy_with_the_callers_pid_and_profile() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("My Bun.exe");
        std::fs::write(&exe, []).unwrap();
        let update = temp.path().join("Bun-3.1.0.exe");
        let cmd = installer(&update, &exe, temp.path()).unwrap();
        assert_eq!(cmd.get_program(), update);
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args[0], "--apply-portable-update");
        assert_eq!(args[1], std::process::id().to_string().as_str());
        assert_eq!(args[2], temp.path());
    }

    #[cfg(all(windows, not(bun_setup)))]
    #[test]
    fn portable_next_to_uninstall_files_still_updates_itself() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for name in ["bun.exe", "unins000.exe", "Bun-Browser-NOTICES.txt"] {
            std::fs::write(dir.join(name), []).unwrap();
        }
        let cmd = installer(&dir.join("Bun-3.1.0.exe"), &dir.join("bun.exe"), dir).unwrap();
        assert!(cmd
            .get_args()
            .all(|a| !a.to_string_lossy().starts_with('/')));
    }

    #[test]
    fn setup_targets_the_running_copy_and_the_same_profile() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("Bun installation");
        let profile = root.path().join("My profile");
        let exe = app.join(if cfg!(windows) { "bun.exe" } else { "bun" });
        let package = root.path().join(if cfg!(windows) {
            "setup.exe"
        } else {
            "setup.run"
        });
        std::fs::create_dir(&app).unwrap();
        std::fs::write(&exe, []).unwrap();
        #[cfg(any(target_os = "linux", bun_setup))]
        assert!(installer(&package, &exe, &profile).is_err());
        std::fs::write(app.join("Bun-Browser-NOTICES.txt"), []).unwrap();
        assert!(installer(&package.with_extension("zip"), &exe, &profile).is_err());
        assert!(installer(&package, &app.join("other"), &profile).is_err());
        let cmd = installer(&package, &exe, &profile).unwrap();
        assert_eq!(cmd.get_program(), package);
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_string_lossy()).collect();
        #[cfg(all(windows, not(bun_setup)))]
        assert_eq!(args[2], profile.to_string_lossy());
        #[cfg(bun_setup)]
        {
            for arg in [
                format!("/DIR={}", app.display()),
                format!("/BUNWAITPID={}", std::process::id()),
                format!("/BUNPROFILE={}", profile.display()),
                "/NOCLOSEAPPLICATIONS".into(),
                "/PORTABLE=1".into(),
                "/NOICONS".into(),
            ] {
                assert!(args.iter().any(|a| a == &arg), "missing {arg}");
            }
            std::fs::write(app.join("unins000.exe"), []).unwrap();
            let cmd = installer(&package, &exe, &profile).unwrap();
            assert!(!cmd.get_args().any(|arg| arg == "/PORTABLE=1"));
        }
        #[cfg(target_os = "linux")]
        {
            for (key, value) in [
                ("--dir", app.display().to_string()),
                ("--wait-pid", std::process::id().to_string()),
                ("--profile-dir", profile.display().to_string()),
            ] {
                assert!(args.windows(2).any(|a| a[0] == key && a[1] == value));
            }
            assert_eq!(args.iter().filter(|a| *a == "--relaunch").count(), 1);
            assert!(installer(&package, Path::new("/opt/bun/bun"), &profile).is_err());
        }
    }

    #[test]
    fn update_feed_checks_version_url_and_package_before_saving() {
        let payload = b"fixture";
        let mut feed = serde_json::json!({
            "version":"v2.1.0", "url":download_url("2.1.0",&package_name("2.1.0")),
            "size":payload.len(), "notes":"New release",
            "sha256":"f16d05ec6b29248d2c61adb1e9263f78e4f7bace1b955014a2d17872cfe4064d"
        });
        let parse = |value: &serde_json::Value| Release::parse(&serde_json::to_vec(value).unwrap());
        let release = parse(&feed).unwrap();
        assert!(release.newer_than("2.0.0-dev").unwrap());
        assert!(!release.newer_than("2.1.0").unwrap());
        assert!(!release.newer_than("2.10.0").unwrap());
        let verify = |data: &[u8]| release.verify(data.len() as u64, digest::digest(&SHA256, data));
        assert!(verify(payload).is_ok());
        assert!(verify(b"changed").is_err());
        assert!(verify(b"").is_err());
        for key in ["version", "size", "url", "sha256", "notes"] {
            let mut partial = feed.clone();
            partial.as_object_mut().unwrap().remove(key);
            assert!(parse(&partial).is_err(), "missing {key}");
        }
        for size in [0, MAX_PACKAGE + 1] {
            let mut bad = feed.clone();
            bad["size"] = size.into();
            assert!(parse(&bad).is_err());
        }
        for (key, value) in [
            ("version", "invalid"),
            ("url", "http://example.test/update"),
            ("url", "https://example.test/BunSetup-2.1.0.exe"),
            ("url", "https://guest@example.test/update"),
            ("url", "file:///tmp/update"),
            ("sha256", "abc"),
        ] {
            let original = feed[key].take();
            feed[key] = value.into();
            assert!(parse(&feed).is_err(), "{key}: {value}");
            feed[key] = original;
        }
    }
}
