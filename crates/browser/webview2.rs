//! Windows x64 release builds only. Verify the pinned CAB before extracting it.
use crate::pe;
use anyhow::{ensure, Context, Result};
use std::{fs, os::windows::ffi::OsStrExt, path::Path, process::Command, ptr};
use windows_sys::Win32::Security::{Cryptography::*, WinTrust::*};

pub const VERSION: &str = "159.0.4402.78";
const BASE: &str = "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/bedba21e-005c-4139-81c2-3d01146d4940";
const EXPECTED: &str = "d54077f554cd2c9091184320396a4264dc21507c21c5985b487287ab9840682a";

fn microsoft_signature(cab: &Path) -> Result<()> {
    let path: Vec<u16> = cab.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: path and file outlive both calls. Borrow provider objects only
    // until WTD_STATEACTION_CLOSE, including on a failed verification.
    unsafe {
        let status = WinVerifyTrust(ptr::null_mut(), &mut action, (&raw mut data).cast());
        let mut name = [0u16; 256];
        let signer = (status == 0 && !data.hWVTStateData.is_null())
            .then(|| WTHelperProvDataFromStateData(data.hWVTStateData))
            .filter(|p| !p.is_null())
            .map(|p| WTHelperGetProvSignerFromChain(p, 0, 0, 0))
            .filter(|p| !p.is_null())
            .and_then(|s| WTHelperGetProvCertFromChain(s, 0).as_ref())
            .filter(|c| !c.pCert.is_null())
            .map(|c| {
                CertGetNameStringW(
                    c.pCert,
                    CERT_NAME_ATTR_TYPE,
                    0,
                    szOID_COMMON_NAME.cast(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                )
            })
            .unwrap_or(0);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(ptr::null_mut(), &mut action, (&raw mut data).cast());
        ensure!(
            status == 0
                && signer > 0
                && name[..signer as usize - 1]
                    .iter()
                    .copied()
                    .eq("Microsoft Corporation".encode_utf16()),
            "invalid Microsoft CAB signature ({status:#x})"
        );
    }
    Ok(())
}

pub fn prepare() -> Result<String> {
    let root = Path::new("../../target");
    fs::create_dir_all(root)?;
    let archive = root.join(format!("webview2-{VERSION}.7z"));
    let stamp = archive.with_extension("7z.sha256");
    if let Ok(saved) = fs::read_to_string(&stamp) {
        if archive.is_file() && saved.trim().eq_ignore_ascii_case(&pe::sha256(&archive)?) {
            return Ok(saved.trim().to_ascii_lowercase());
        }
    }
    let cab = archive.with_extension("cab");
    let temp = tempfile::tempdir_in(root)?;
    let work = temp.path().canonicalize()?;
    let folder = format!("Microsoft.WebView2.FixedVersionRuntime.{VERSION}.x64");
    if !cab.exists() {
        let part = work.join("runtime.cab");
        let status = Command::new("curl.exe")
            .args([
                "--fail",
                "--location",
                "--retry",
                "3",
                "--proto",
                "=https",
                "-sS",
                "-o",
            ])
            .arg(&part)
            .arg(format!("{BASE}/{folder}.cab"))
            .status()?;
        ensure!(
            status.success() && pe::sha256(&part)? == EXPECTED,
            "invalid WebView2 download"
        );
        fs::rename(part, &cab)?;
    } else {
        ensure!(pe::sha256(&cab)? == EXPECTED, "invalid WebView2 CAB hash");
    }
    microsoft_signature(&cab)?;
    let zip =
        std::path::PathBuf::from(std::env::var_os("ProgramFiles").context("missing ProgramFiles")?)
            .join("7-Zip/7z.exe");
    let zip = if zip.is_file() { zip } else { "7z.exe".into() };
    let unpack = Command::new(&zip)
        .arg("x")
        .arg(&cab)
        .arg(format!("-o{}", work.display()))
        .args(["-y", "-bso0"])
        .status()?;
    ensure!(unpack.success(), "cannot extract WebView2");
    let engine = work.join(folder);
    ensure!(
        pe::version(&engine.join("msedgewebview2.exe"))?.0 == VERSION,
        "wrong WebView2 version"
    );
    let packed = work.join("fixed.7z");
    let status = Command::new(zip)
        .current_dir(engine)
        .args([
            "a",
            "-t7z",
            "-mx=9",
            "-m0=BCJ",
            "-m1=LZMA2:d=128m",
            "-ms=on",
            "-mmt=2",
            "-mtc=off",
            "-mta=off",
            "-mtm=off",
            "-bso0",
        ])
        .arg(&packed)
        .arg("*")
        .status()?;
    ensure!(status.success(), "cannot compress WebView2");
    let hash = pe::sha256(&packed)?;
    fs::rename(packed, archive)?;
    fs::write(stamp, &hash)?;
    Ok(hash)
}
