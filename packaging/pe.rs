//! Shared by the Windows build script and release tools. Never load a tested EXE as code.
use anyhow::{Context, Result};
use std::{fs::File, io::Read, path::Path};

pub fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| path.display().to_string())?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(digest
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(windows)]
pub fn version(path: &Path) -> Result<(String, String)> {
    use anyhow::ensure;
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Storage::FileSystem::*;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: all queried slices are views into the live version block; Win32
    // reports byte counts for binary fields and UTF-16 lengths for strings.
    unsafe {
        let len = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        ensure!(len > 0, "missing PE version");
        let mut buf = vec![0u8; len as usize];
        ensure!(
            GetFileVersionInfoW(path.as_ptr(), 0, len, buf.as_mut_ptr().cast()) != 0,
            "cannot read PE version"
        );
        let field = |key: &str| -> Result<_> {
            let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
            let mut data = ptr::null_mut();
            let mut size = 0;
            ensure!(
                VerQueryValueW(buf.as_ptr().cast(), key.as_ptr(), &mut data, &mut size) != 0
                    && !data.is_null(),
                "missing PE field"
            );
            Ok((data, size as usize))
        };
        let (fixed, n) = field("\\")?;
        ensure!(n >= size_of::<VS_FIXEDFILEINFO>(), "short version block");
        let fixed = fixed.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let (ms, ls) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
        let file = format!("{}.{}.{}.{}", ms >> 16, ms & 65535, ls >> 16, ls & 65535);
        let (languages, n) = field(r"\VarFileInfo\Translation")?;
        ensure!(n >= 4, "missing version language");
        let [lang, page] = languages.cast::<[u16; 2]>().read_unaligned();
        let (value, n) = field(&format!(
            r"\StringFileInfo\{lang:04x}{page:04x}\ProductVersion"
        ))?;
        let text = std::slice::from_raw_parts(value.cast::<u16>(), n);
        Ok((
            String::from_utf16(text)?
                .trim_end_matches('\0')
                .trim()
                .into(),
            file,
        ))
    }
}
