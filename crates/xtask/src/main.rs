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

#[cfg(any(target_os = "windows", target_os = "linux"))]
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

#[cfg(target_os = "linux")]
fn bundle(release: bool) {
    use std::process::Command;

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let target = root.join("target");
    let profile = if release { "release" } else { "debug" };

    // Build the Linux binary (X11 backend, no Windows sandbox feature).
    let mut args = vec![
        "build".to_string(),
        "--bin".to_string(),
        "bam_dev".to_string(),
        "--no-default-features".to_string(),
        "--features".to_string(),
        "linux-x11".to_string(),
    ];
    if release {
        args.push("--release".to_string());
    }
    let status = Command::new("cargo")
        .args(&args)
        .current_dir(&root)
        .status();
    match status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("cargo build failed (exit {status})");
            std::process::exit(1);
        }
        Err(err) => {
            eprintln!("failed to run cargo: {err}");
            std::process::exit(1);
        }
    }

    let out = target.join("bundle-linux");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).expect("create bundle-linux");
    let profile_dir = target.join(profile);

    // Application binary.
    let src_bin = profile_dir.join("bam_dev");
    let dst_bin = out.join("bam");
    std::fs::copy(&src_bin, &dst_bin).unwrap_or_else(|err| {
        eprintln!("cannot copy {}: {err}", src_bin.display());
        std::process::exit(1);
    });
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dst_bin, std::fs::Permissions::from_mode(0o755));
    }

    // CEF runtime files copied next to the binary by cef-dll-sys.
    let keep_locales = ["en-US.pak", "en-GB.pak", "ru.pak", "ja.pak"];
    let data_files = [
        "chrome-sandbox",
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
        "resources.pak",
        "icudtl.dat",
        "v8_context_snapshot.bin",
        "snapshot_blob.bin",
        "vk_swiftshader_icd.json",
        "libcef.so",
        "libEGL.so",
        "libGLESv2.so",
        "libvk_swiftshader.so",
    ];
    let mut copied_cef = 0usize;
    if let Ok(entries) = std::fs::read_dir(&profile_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !entry.path().is_file() {
                continue;
            }
            let is_cef_lib = name.starts_with("lib")
                && (name.ends_with(".so") || name.contains(".so."));
            if is_cef_lib || data_files.contains(&name.as_str()) {
                if std::fs::copy(entry.path(), out.join(&name)).is_ok() {
                    copied_cef += 1;
                }
            }
        }
    }
    if copied_cef == 0 {
        eprintln!(
            "warning: no CEF runtime files found in {} (was the app built?)",
            profile_dir.display()
        );
    }
    let locales_src = profile_dir.join("locales");
    if let Ok(entries) = std::fs::read_dir(&locales_src) {
        let locales_dst = out.join("locales");
        let _ = std::fs::create_dir_all(&locales_dst);
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if keep_locales.contains(&name.as_str()) {
                let _ = std::fs::copy(entry.path(), locales_dst.join(&name));
            }
        }
    }

    // UI bundle.
    let ui_src = root.join("ui").join("dist");
    if !ui_src.join("index.html").is_file() {
        eprintln!(
            "UI bundle not found in {}: run `npm run build` in ui/ first",
            ui_src.display()
        );
        std::process::exit(1);
    }
    let ui_dst = out.join("ui");
    if let Err(err) = copy_dir(&ui_src, &ui_dst) {
        eprintln!("failed to copy UI bundle: {err}");
        std::process::exit(1);
    }

    // Filter lists.
    let lists_src = root.join("lists");
    if lists_src.is_dir() {
        if let Err(err) = copy_dir(&lists_src, &out.join("lists")) {
            eprintln!("failed to copy filter lists: {err}");
            std::process::exit(1);
        }
    }

    // Licenses.
    let licenses_src = root.join("LICENSES.txt");
    if licenses_src.is_file() {
        if let Err(err) = std::fs::copy(&licenses_src, out.join("LICENSES.txt")) {
            eprintln!("failed to copy LICENSES.txt: {err}");
            std::process::exit(1);
        }
    }

    // Tor runtime (fetched by scripts/fetch-tor.sh).
    let tor_src = root.join("vendor").join("tor-linux");
    if tor_src.join("tor").is_file() {
        let tor_dst = out.join("tor");
        let _ = std::fs::create_dir_all(&tor_dst);
        for rel in ["tor", "geoip", "geoip6", "libcrypto.so.3", "libevent-2.1.so.7", "libssl.so.3"] {
            let _ = std::fs::copy(tor_src.join(rel), tor_dst.join(rel));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(tor_dst.join("tor"), std::fs::Permissions::from_mode(0o755));
        }
        if let Ok(entries) = std::fs::read_dir(tor_src.join("licenses")) {
            let lic_dst = tor_dst.join("licenses");
            let _ = std::fs::create_dir_all(&lic_dst);
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    let _ = std::fs::copy(entry.path(), lic_dst.join(entry.file_name()));
                }
            }
        }
    } else {
        eprintln!(
            "warning: {} not found (run scripts/fetch-tor.sh), bundling without Tor mode",
            tor_src.display()
        );
    }

    println!("bundle ready: {}", dst_bin.display());
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn bundle(_release: bool) {
    eprintln!("bundle is only implemented for Windows and Linux");
    std::process::exit(2);
}
