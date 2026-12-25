#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{bail, ensure, Context, Result};
use bun_automation::{channel, web_url};
use bun_browser::{profile::Profile, service::LocalService, ui};
use std::path::PathBuf;

#[cfg(windows)]
mod fixed;
#[cfg(all(windows, not(bun_setup)))]
mod portable_update;

const HELP: &str = "bun-browser --ephemeral [--] [URL]  (requires Tor)\nbun-browser [--profile-dir DIR] [--mcp stdio | --mcp http [--port PORT]] [--] [URL]\nbun-browser --register | --set-default";

#[test]
fn private_launch_rejects_external_access() {
    for pair in [
        ["--mcp", "stdio"],
        ["--mcp", "http"],
        ["--profile-dir", "."],
    ] {
        assert!(parse(
            ["--ephemeral", pair[0], pair[1]]
                .map(String::from)
                .into_iter()
        )
        .is_err());
    }
}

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
    parse(std::env::args().skip(1))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options> {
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
                // The Linux installer validates the staged binary using this line.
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
        ensure!(!options.ephemeral, "MCP is disabled in private sessions");
        ensure!(
            cfg!(feature = "MCP-server"),
            "rebuild with --features MCP-server"
        );
    }
    Ok(options)
}

fn run() -> Result<()> {
    #[cfg(all(windows, not(bun_setup)))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--apply-portable-update")
    {
        return portable_update::apply();
    }
    if std::env::args_os().len() == 2 {
        match std::env::args().nth(1).as_deref() {
            Some("--register") => return bun_browser::registration::register(false),
            Some("--set-default") => return bun_browser::registration::register(true),
            _ => {}
        }
    }
    let options = options()?;
    #[cfg(windows)]
    if let Err(error) = fixed::prepare() {
        let message = format!("Не удалось подготовить движок Bun. Проверьте свободное место и права записи.\nBun could not prepare the browser engine. Check free space and write access.\nBun の起動に必要な空き容量と書き込み権限を確認してください。\n\n{error:#}");
        if options.transport.is_none() {
            rfd::MessageDialog::new()
                .set_title("Bun Browser")
                .set_description(&message)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        bail!("{message}");
    }
    // Implicit temporary MCP workspaces are distinct from --ephemeral.
    let temp = if options.ephemeral || (options.transport.is_some() && options.profile.is_none()) {
        Some(bun_browser::isolation::PrivateDir::create()?)
    } else {
        None
    };
    #[cfg(windows)]
    let local = dirs::data_local_dir()
        .context("no local data directory")?
        .join("Bun/profiles/default");
    let root = match (&temp, options.profile) {
        (Some(tmp), _) => tmp.path().to_owned(),
        #[cfg(windows)]
        (_, ref path) if !cfg!(bun_setup) && path.as_ref().is_none_or(|p| p == &local) => {
            fixed::profile(
                &local,
                &dirs::data_dir()
                    .context("no AppData")?
                    .join("Bun/profiles/default"),
            )?
        }
        (_, Some(path)) => std::path::absolute(path)?,
        _ => dirs::data_local_dir()
            .context("no local data directory")?
            .join("Bun/profiles/default"),
    };
    #[cfg(target_os = "linux")]
    if temp.is_some() {
        // Do this before starting GTK, WebKit or any worker threads. Wry
        // configures the WebKit data path, but leaves its cache path to XDG.
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        if options.ephemeral {
            std::env::remove_var("WEBKIT_INSPECTOR_SERVER");
            std::env::remove_var("WEBKIT_INSPECTOR_HTTP_SERVER");
        }
    }
    if temp.is_some() {
        // Debug builds of Dioxus persist window geometry on close.
        std::env::set_var("DIOXUS_SESSION_CACHE_DIR", &root);
    }
    #[cfg(windows)]
    if options.ephemeral {
        for key in [
            "WEBVIEW2_USER_DATA_FOLDER",
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
            "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER",
        ] {
            std::env::remove_var(key);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("bun-io")
        .build()?;
    let _guard = runtime.enter();
    runtime.spawn_blocking(bun_browser::isolation::cleanup_abandoned);
    let profile = if options.ephemeral {
        Profile::isolated(&root)?
    } else {
        Profile::open(&root)?
    };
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
        if std::env::args_os().any(|a| a == "--ephemeral" || a == "--private") {
            let message = "Private session unavailable. Check engine isolation, temporary storage and Tor. MCP and persistent profiles are disabled.";
            if !std::env::args_os().any(|a| a == "--mcp") {
                rfd::MessageDialog::new()
                    .set_title("Bun Browser")
                    .set_description(message)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            }
            eprintln!("{message}");
        } else {
            eprintln!("Bun Browser: {e:#}");
        }
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
