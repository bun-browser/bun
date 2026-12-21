//! Small workspace task runner.
//!
//! Usage:
//!   cargo run -p bam-xtask -- bundle [--release]
//!
//! `bundle` mirrors what `bundle-cef-app bam -o target/bundle` does from the
//! upstream cef-rs repo: build the cdylib target, then assemble CEF runtime
//! files, `bam.dll`, `bam.exe` (the sandbox bootstrap launcher) and the
//! executable manifest under `target/bundle`. The built UI (`ui/dist`,
//! including the icons) is copied to `target/bundle/ui`, where the loopback
//! UI server and the window icon loader pick it up.

#[cfg(target_os = "windows")]
mod brand;

fn main() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let release = args.any(|a| a == "--release");

    match cmd.as_str() {
        "bundle" => bundle(release),
        "" => {
            eprintln!("usage: xtask bundle [--release]");
            std::process::exit(2);
        }
        other => {
            eprintln!("unknown task `{other}` (expected: bundle [--release])");
            std::process::exit(2);
        }
    }
}

#[cfg(target_os = "windows")]
fn bundle(release: bool) {
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("bundle");
    std::fs::create_dir_all(&out).expect("failed to create target/bundle");

    let exe = match cef::build_util::win::build_bundle(&out, "bam", release) {
        Ok(exe) => exe,
        Err(err) => {
            eprintln!("bundle failed: {err}");
            std::process::exit(1);
        }
    };

    // Never ship build-system or debug artifacts: PDB symbols expose function
    // names/source paths, debug.log leaks local profile paths, and the import
    // library / CMake metadata are only needed while building CEF apps.
    for stale in ["bam.pdb", "debug.log", "libcef.lib", "CMakeLists.txt", "archive.json"] {
        let _ = std::fs::remove_file(out.join(stale));
    }
    if let Ok(entries) = std::fs::read_dir(&out) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".pdb") || name.ends_with(".log") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    // Trim the CEF runtime: drop the hundreds of Chromium locale paks the
    // custom UI does not need (keep the main fallback locales), and drop the
    // D3D12/DXIL shader compiler (ANGLE's D3D11 path uses d3dcompiler_47.dll;
    // dxcompiler.dll is only for D3D12/WebGPU shader compilation).
    const KEEP_LOCALES: &[&str] = &["en-US.pak", "en-GB.pak", "ru.pak", "ja.pak"];
    if let Ok(entries) = std::fs::read_dir(out.join("locales")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let keep = name
                .to_str()
                .map(|s| KEEP_LOCALES.contains(&s))
                .unwrap_or(false);
            if !keep && entry.path().is_file() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let _ = std::fs::remove_file(out.join("dxcompiler.dll"));

    // The UI bundle (`ui/dist`) is served by the loopback UI server from
    // `<bundle>/ui`; `bam.ico` from the same directory becomes the window
    // (taskbar) icon.
    let ui_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("ui")
        .join("dist");
    if !ui_src.join("index.html").is_file() {
        eprintln!(
            "UI bundle not found in {}: run `npm run build` in ui/ first",
            ui_src.display()
        );
        std::process::exit(1);
    }
    let ui_dst = out.join("ui");
    // Drop stale hashed assets from previous UI builds before copying.
    let _ = std::fs::remove_dir_all(&ui_dst);
    if let Err(err) = copy_dir(&ui_src, &ui_dst) {
        eprintln!("failed to copy UI bundle: {err}");
        std::process::exit(1);
    }

    // Adblock filter lists (`lists/*.txt`) are read from `<bundle>/lists`.
    let lists_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("lists");
    let lists_dst = out.join("lists");
    if lists_src.is_dir() {
        let _ = std::fs::remove_dir_all(&lists_dst);
        if let Err(err) = copy_dir(&lists_src, &lists_dst) {
            eprintln!("failed to copy filter lists: {err}");
            std::process::exit(1);
        }
    } else {
        eprintln!("warning: {} not found, bundling without filter lists", lists_src.display());
    }

    // Built-in Tor mode: bundle tor.exe + geoip databases + licenses fetched
    // by scripts/fetch-tor.ps1 (vendor/tor, gitignored). Tor runs as a
    // separate lazily started helper process; nothing Tor-related is linked
    // into bam.exe/bam.dll.
    let tor_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("vendor")
        .join("tor");
    let tor_dst = out.join("tor");
    if tor_src.join("tor.exe").is_file() {
        let _ = std::fs::remove_dir_all(&tor_dst);
        let mut files = vec!["tor.exe".to_string(), "geoip".to_string(), "geoip6".to_string()];
        if let Ok(entries) = std::fs::read_dir(tor_src.join("licenses")) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    files.push(format!("licenses/{}", entry.file_name().to_string_lossy()));
                }
            }
        }
        let mut failed = None;
        for rel in &files {
            let src = tor_src.join(rel);
            let dst = tor_dst.join(rel);
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(err) = std::fs::copy(&src, &dst) {
                failed = Some(format!("{}: {err}", src.display()));
                break;
            }
        }
        if let Some(err) = failed {
            eprintln!("failed to copy Tor runtime: {err}");
            std::process::exit(1);
        }
    } else {
        eprintln!(
            "warning: {} not found (run scripts/fetch-tor.ps1), bundling without Tor mode",
            tor_src.display()
        );
    }

    // The launcher is CEF's generic bootstrap.exe renamed to bam.exe; replace
    // its CEF icon and version info with Bam's so Task Manager and Explorer
    // show "Bam" and the bunny icon.
    let ico = ui_src.join("bam.ico");
    if ico.is_file() {
        if let Err(err) = brand::brand_executable(std::path::Path::new(&exe), &ico) {
            eprintln!("failed to brand bam.exe: {err}");
            std::process::exit(1);
        }
    } else {
        eprintln!("warning: {} not found, bam.exe keeps the CEF icon/version", ico.display());
    }

    // Third-party license attribution (LICENSES.txt) next to the executable.
    let licenses_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("LICENSES.txt");
    let licenses_dst = out.join("LICENSES.txt");
    if licenses_src.is_file() {
        if let Err(err) = std::fs::copy(&licenses_src, &licenses_dst) {
            eprintln!("failed to copy LICENSES.txt: {err}");
            std::process::exit(1);
        }
    } else {
        eprintln!("warning: {} not found, bundling without license file", licenses_src.display());
    }

    println!(
        "bundle ready: {} (UI copied to {}, filter lists to {})",
        exe.display(),
        ui_dst.display(),
        lists_dst.display()
    );
}

#[cfg(target_os = "windows")]
fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn bundle(_release: bool) {
    eprintln!("bundle is only implemented for Windows in M0");
    std::process::exit(2);
}
