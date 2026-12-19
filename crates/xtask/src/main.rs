//! Small workspace task runner.
//!
//! Usage:
//!   cargo run -p kaze-xtask -- bundle [--release]
//!
//! `bundle` mirrors what `bundle-cef-app kaze -o target/bundle` does from the
//! upstream cef-rs repo: build the cdylib target, then assemble CEF runtime
//! files, `kaze.dll`, `kaze.exe` (the sandbox bootstrap launcher) and the
//! executable manifest under `target/bundle`.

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

    match cef::build_util::win::build_bundle(&out, "kaze", release) {
        Ok(exe) => println!("bundle ready: {}", exe.display()),
        Err(err) => {
            eprintln!("bundle failed: {err}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn bundle(_release: bool) {
    eprintln!("bundle is only implemented for Windows in M0");
    std::process::exit(2);
}
