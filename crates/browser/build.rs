use std::{env, path::PathBuf, process::Command};

mod lists;

fn compile_filters() {
    // Keep expensive parsing off the end user's device. A separate packed
    // engine per list makes changing the active lists immediate.
    println!("cargo:rerun-if-changed=lists.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut index = String::from("&[");
    for (name, _) in lists::LISTS {
        let path = format!("../../lists/{name}");
        println!("cargo:rerun-if-changed={path}");
        let text = std::fs::read_to_string(path).unwrap();
        let (engine, generic) = lists::compile([text.as_str()]);
        let data = engine.serialize();
        let packed = miniz_oxide::deflate::compress_to_vec(&data, 6);
        std::fs::write(out.join(format!("{name}.deflate")), packed).unwrap();
        std::fs::write(out.join(format!("{name}.css")), generic).unwrap();
        index.push_str(&format!(
            "(include_bytes!(\"{name}.deflate\"),include_str!(\"{name}.css\")),"
        ));
    }
    index.push(']');
    std::fs::write(out.join("filters.rs"), index).unwrap();
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bun_setup)");
    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/bun.ico");
        println!("cargo:rerun-if-env-changed=BUN_SYSTEM_WEBVIEW2");
        let mut res = winresource::WindowsResource::new();
        if env::var("BUN_SYSTEM_WEBVIEW2").as_deref() == Ok("1") {
            println!("cargo:rustc-cfg=bun_setup");
        } else if env::var("PROFILE").as_deref() == Ok("release") {
            assert_eq!(env::var("CARGO_CFG_TARGET_ARCH").unwrap(), "x86_64");
            let script = "../../scripts/prepare-webview2.ps1";
            println!("cargo:rerun-if-changed={script}");
            let output = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "RemoteSigned",
                    "-File",
                    script,
                ])
                .stderr(std::process::Stdio::inherit())
                .output()
                .expect("prepare WebView2 Fixed Version");
            assert!(output.status.success(), "Fixed Version packaging failed");
            let info = String::from_utf8(output.stdout).unwrap();
            let (version, hash) = info
                .trim()
                .split_once(' ')
                .expect("engine version and hash");
            let file = format!("../../target/webview2-{version}.7z");
            println!("cargo:rerun-if-changed={file}");
            println!("cargo:rustc-env=BUN_FIXED_VERSION={version}");
            println!("cargo:rustc-env=BUN_FIXED_HASH={hash}");
            res.append_rc_content(&format!("BUNWEBVIEW RCDATA \"{file}\""));
        }
        // Windows requires a compatibility declaration for layered child windows.
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
            <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
                <application>
                    <supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"/>
                    <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
                    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
                </application>
            </compatibility>
        </assembly>"#,
        );
        res.set_icon("../../assets/bun.ico")
            .set("ProductName", "Bun Browser")
            .set("FileDescription", "Bun Browser")
            .set("CompanyName", "Bun")
            .compile_for("bun-browser")
            .expect("could not embed the Windows application icon and version");
    }
    compile_filters();
    // WebKitGTK loads send-request handlers in its web process. Build the
    // dependency-free Rust module for the target, then embed it in Bun.
    let source = "webkit/filter.rs";
    println!("cargo:rerun-if-changed={source}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let mut compiler = Command::new(env::var_os("RUSTC").unwrap());
    if let Some(linker) = env::var_os("RUSTC_LINKER") {
        compiler
            .arg("-C")
            .arg(format!("linker={}", linker.to_string_lossy()));
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("bun_filter.so");
    let result = compiler
        .args([
            "--crate-type=cdylib",
            "--edition=2021",
            "-Copt-level=s",
            "-Cstrip=symbols",
            "-Cpanic=abort",
            "--target",
        ])
        .arg(env::var_os("TARGET").unwrap())
        .arg(source)
        .arg("-o")
        .arg(output)
        .status()
        .expect("could not compile WebKitGTK request filter");
    assert!(result.success(), "WebKitGTK request filter build failed");
}
