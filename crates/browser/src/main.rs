#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{bail, ensure, Context, Result};
use bun_automation::{channel, web_url};
use bun_browser::{profile::Profile, service::LocalService, ui};
use std::path::PathBuf;

const HELP: &str = "bun-browser [--ephemeral | --profile-dir DIR] [--mcp stdio | --mcp http [--port PORT]] [--] [URL]\nbun-browser --register | --set-default";

#[derive(Default)]
struct Options {
    profile: Option<PathBuf>,
    ephemeral: bool,
    resume_transfer: bool,
    transport: Option<String>,
    port: Option<u16>,
    url: Option<String>,
}

fn options() -> Result<Options> {
    let mut args = std::env::args().skip(1);
    let mut options = Options::default();
    let mut positional = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--help" | "-h" if !positional => {
                println!("{HELP}");
                std::process::exit(0);
            }
            "--version" if !positional => {
                println!("Bun Browser {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--profile-dir" if !positional => {
                options.profile = Some(args.next().context("missing profile directory")?.into());
            }
            "--ephemeral" | "--private" if !positional => options.ephemeral = true,
            "--resume-transfer" if !positional => options.resume_transfer = true,
            "--mcp" if !positional => {
                ensure!(options.transport.is_none(), "choose one MCP transport");
                let mode = args.next().context("missing transport")?;
                ensure!(
                    matches!(mode.as_str(), "stdio" | "http"),
                    "expected stdio or http"
                );
                options.transport = Some(mode);
            }
            "--port" if !positional => {
                options.port = Some(args.next().context("missing port")?.parse()?)
            }
            _ if options.url.is_none() => options.url = Some(web_url(&arg).context(HELP)?),
            _ => bail!(HELP),
        }
    }
    ensure!(
        options.port.is_none() || options.transport.as_deref() == Some("http"),
        "--port requires --mcp http"
    );
    ensure!(
        !(options.ephemeral && options.profile.is_some()),
        "choose a temporary or a persistent profile"
    );
    if options.resume_transfer {
        ensure!(
            options.profile.is_some() && options.transport.is_none() && options.url.is_none(),
            "snapshot restart requires a dedicated profile and stdin"
        );
    }
    if options.transport.is_some() {
        ensure!(
            cfg!(feature = "MCP-server"),
            "rebuild with --features MCP-server"
        );
        options.ephemeral = options.profile.is_none();
    }
    Ok(options)
}

fn run() -> Result<()> {
    if std::env::args_os().len() == 2 {
        match std::env::args().nth(1).as_deref() {
            Some("--register") => return bun_browser::registration::register(false),
            Some("--set-default") => return bun_browser::registration::register(true),
            _ => {}
        }
    }
    let options = options()?;
    #[cfg(windows)]
    if let Err(error) = wry::webview_version() {
        const MISSING:&str="Bun requires Microsoft Edge WebView2 Runtime. Install or repair the Evergreen Runtime, then restart Bun.";
        if options.transport.is_none() {
            rfd::MessageDialog::new()
                .set_title("Bun Browser")
                .set_description(MISSING)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        bail!("{MISSING} ({error})");
    }
    let temp = if options.ephemeral {
        let mut builder = tempfile::Builder::new();
        builder.prefix("bun-private-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        Some(builder.tempdir()?)
    } else {
        None
    };
    let root = match (&temp, options.profile) {
        (Some(tmp), _) => tmp.path().to_owned(),
        (_, Some(path)) => std::path::absolute(path)?,
        _ => dirs::data_local_dir()
            .context("no local data directory")?
            .join("Bun/profiles/default"),
    };
    #[cfg(target_os = "linux")]
    if options.ephemeral {
        // Do this before starting GTK, WebKit or any worker threads. Wry
        // configures the WebKit data path, but leaves its cache path to XDG.
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("bun-io")
        .build()?;
    let _guard = runtime.enter();
    let profile = Profile::open(&root)?;
    let service = runtime.block_on(LocalService::start(&profile))?;
    let (commands, inbox) = channel();
    let automation = options.transport.is_some();
    #[cfg(feature = "MCP-server")]
    if let Some(mode) = options.transport {
        use bun_automation::mcp;
        if mode == "stdio" {
            runtime.spawn(async move {
                if let Err(e) = mcp::stdio(commands).await {
                    eprintln!("MCP stdio: {e:#}");
                }
            });
        } else {
            let server = runtime.block_on(mcp::HttpServer::bind(
                options.port.unwrap_or(39847),
                commands,
            ))?;
            eprintln!("MCP http://{}/mcp", server.address()?);
            runtime.spawn(async move {
                if let Err(e) = server.run().await {
                    eprintln!("MCP HTTP: {e}");
                }
            });
        }
    }
    #[cfg(not(feature = "MCP-server"))]
    drop(commands);
    ui::launch(
        profile,
        service,
        temp,
        options.url,
        automation.then_some(inbox),
        options.resume_transfer,
    )
}

fn main() -> std::process::ExitCode {
    if let Err(e) = run() {
        eprintln!("Bun Browser: {e:#}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
