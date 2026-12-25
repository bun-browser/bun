//! Standalone per-user Linux package. The 1.x updater invokes this executable
//! directly after checking the download. Keep it independent of GTK/WebKit so
//! a missing runtime cannot prevent the old browser from being recovered.
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{symlink, DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const APP: &[u8] = include_bytes!(env!("BUN_RELEASE_BINARY"));
const LICENSES: &[u8] = include_bytes!(env!("BUN_RELEASE_NOTICES"));
const POLICY: &str = "org.bunbrowser.passwords.policy";
const VERSION: &str = env!("BUN_RELEASE_VERSION");

#[derive(Default)]
struct Options {
    dir: Option<PathBuf>,
    profile: Option<PathBuf>,
    wait: Option<u32>,
    update: bool,
    silent: bool,
    relaunch: bool,
}

fn options() -> Result<Options, String> {
    let mut args = env::args_os().skip(1);
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--silent") => opts.silent = true,
            Some("--update") => opts.update = true,
            Some("--relaunch") => opts.relaunch = true,
            Some("--dir") => {
                opts.dir = Some(args.next().ok_or("missing --dir path")?.into());
            }
            Some("--profile-dir") => {
                opts.profile = Some(args.next().ok_or("missing profile path")?.into());
            }
            Some("--wait-pid") => {
                opts.wait = Some(
                    args.next()
                        .and_then(|n| n.to_str()?.parse().ok())
                        .filter(|&n| n > 0)
                        .ok_or("invalid process ID")?,
                );
            }
            Some("--help" | "-h") => {
                println!("Bun Browser {VERSION} [--dir PATH] [--relaunch] [--silent]\nDefault: ~/.local/opt/bun. No sudo required.");
                std::process::exit(0);
            }
            Some("--version") => {
                println!("Bun Browser setup {VERSION}");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown option: {}", arg.to_string_lossy())),
        }
    }
    Ok(opts)
}

fn stage(dir: &Path) -> io::Result<PathBuf> {
    let path = dir.join(format!(".bun-stage-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

// Linux permits renaming a running executable, but refuses a non-truncating
// write handle (ETXTBSY). Keep that handle until replacement to prevent a
// second launch of the old image. The kernel can release the file slightly
// after /proc/PID/exe disappears.
fn wait_for_exit(browser: &Path, pid: Option<u32>) -> io::Result<fs::File> {
    let process = pid.map(|pid| PathBuf::from(format!("/proc/{pid}/exe")));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let running = match &process {
            Some(path) => path.try_exists()?,
            None => false,
        };
        if !running {
            match fs::OpenOptions::new().write(true).open(browser) {
                Err(e) if pid.is_some() && e.kind() == io::ErrorKind::ExecutableFileBusy => {}
                result => return result,
            }
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn install(opts: Options) -> Result<(), Box<dyn std::error::Error>> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is unset")?);
    let dir = opts.dir.unwrap_or_else(|| home.join(".local/opt/bun"));
    if opts.profile.as_ref().is_some_and(|p| !p.is_absolute()) {
        return Err("choose an absolute profile directory".into());
    }
    if !home.is_absolute() || !dir.is_absolute() || dir == home || dir.parent().is_none() {
        return Err("choose an absolute application directory".into());
    }
    let browser = dir.join("bun");
    let marker = dir.join("Bun-Browser-NOTICES.txt");
    let legacy = dir.join("ui/bun-icon-256.png").is_file() && dir.join("LICENSES.txt").is_file();
    if opts.update && !browser.is_file() {
        return Err("cannot find the installed browser; check --dir".into());
    }
    if browser.is_symlink() || (browser.try_exists()? && !legacy && !marker.is_file()) {
        return Err(format!("refusing to replace an unknown file: {}", browser.display()).into());
    }
    if !opts.silent {
        println!("Installing Bun Browser {VERSION} in {}", dir.display());
    }
    fs::create_dir_all(&dir)?;
    let install_dir = fs::File::open(&dir)?;
    install_dir.try_lock()?;
    let staging = stage(&dir)?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let next = staging.join("bun");
        let mut file = fs::File::create_new(&next)?;
        file.write_all(APP)?;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
        file.sync_all()?;
        drop(file);
        let check = Command::new(&next).arg("--version").output()?;
        if !check.status.success()
            || String::from_utf8_lossy(&check.stdout).trim() != format!("Bun Browser {VERSION}")
        {
            return Err(format!(
                "Could not start Bun. Check WebKitGTK 4.1 and GTK 3. {}",
                String::from_utf8_lossy(&check.stderr)
            )
            .into());
        }
        fs::write(staging.join("licenses"), LICENSES)?;
        // Per-user installers never write to /usr. A system administrator can
        // install this optional action for password confirmation via polkit.
        fs::write(
            staging.join(POLICY),
            include_bytes!("org.bunbrowser.passwords.policy"),
        )?;
        let _previous = browser
            .try_exists()?
            .then(|| wait_for_exit(&browser, opts.wait))
            .transpose()
            .map_err(|e| {
                format!(
                    "Close Bun and retry the update. Cannot replace {}: {e}",
                    browser.display()
                )
            })?;
        fs::rename(staging.join("licenses"), marker)?;
        fs::rename(staging.join(POLICY), dir.join(POLICY))?;
        fs::rename(next, &browser)?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(staging);
    result?;

    // Keep an existing 1.x launcher and its associations. The original
    // ~/.local/bin/bun symlink continues to point to this same executable.
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let retained = fs::read_to_string(data.join("applications/bun.desktop")).is_ok_and(|entry| {
        entry
            .lines()
            .any(|line| line.starts_with("Exec=") && line.contains(&*browser.to_string_lossy()))
    });
    if !retained && !Command::new(&browser).arg("--register").status()?.success() {
        return Err("installed, but could not register the application launcher".into());
    }
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin)?;
    let link = bin.join("bun-browser");
    if let Err(e) = symlink(&browser, &link) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e.into());
        }
        if fs::read_link(&link).ok().as_ref() != Some(&browser) {
            eprintln!("Kept the existing {} launcher.", link.display());
        }
    }
    if !opts.silent {
        println!(
            "Installed. Start Bun from the applications menu or {}",
            browser.display()
        );
    }
    if opts.relaunch {
        let mut command = Command::new(browser);
        if let Some(profile) = opts.profile {
            command.arg("--profile-dir").arg(profile);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(error) = options().map_err(Into::into).and_then(install) {
        eprintln!("Bun Browser setup: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
