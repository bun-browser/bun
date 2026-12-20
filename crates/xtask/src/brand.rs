//! Replaces the icon and version resources of the bundled `bam.exe`.
//!
//! On Windows the sandboxed app is loaded by CEF's generic `bootstrap.exe`
//! launcher, which `bundle` copies to `bam.exe`. Its PE resources still say
//! "CEF Bootstrap Application" and carry the CEF icon, so Task Manager (and
//! Explorer) show the wrong name and no Bam icon. This module rewrites the
//! icon group, the individual icon images and `VS_VERSIONINFO` in place.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE, LPARAM};
use windows_sys::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, EnumResourceLanguagesW, EnumResourceNamesW,
    LoadLibraryExW, UpdateResourceW, LOAD_LIBRARY_AS_DATAFILE,
};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const LANG_EN_US: u16 = 1033;
/// Group id used by CEF's bootstrap launcher for its main application icon.
const ICON_GROUP_ID: u16 = 32512;

fn id_ptr(id: u16) -> *const u16 {
    id as usize as *const u16
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

struct IcoImage {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    data: Vec<u8>,
}

/// Parses a Windows `.ico` file into its image entries (raw DIB/PNG payloads).
fn parse_ico(bytes: &[u8]) -> Result<Vec<IcoImage>, String> {
    if bytes.len() < 6 {
        return Err("icon file is too short".into());
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if reserved != 0 || kind != 1 || count == 0 {
        return Err("not a Windows .ico file".into());
    }
    if bytes.len() < 6 + count * 16 {
        return Err("truncated ICO directory".into());
    }
    let mut images = Vec::with_capacity(count);
    for index in 0..count {
        let entry = &bytes[6 + index * 16..6 + index * 16 + 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| "ICO image offset overflow".to_string())?;
        if end > bytes.len() {
            return Err("ICO image out of bounds".into());
        }
        images.push(IcoImage {
            width: entry[0],
            height: entry[1],
            color_count: entry[2],
            reserved: entry[3],
            planes: u16::from_le_bytes([entry[4], entry[5]]),
            bit_count: u16::from_le_bytes([entry[6], entry[7]]),
            data: bytes[offset..end].to_vec(),
        });
    }
    Ok(images)
}

/// Builds a `GRPICONDIR` payload referencing `RT_ICON` ids `1..=images.len()`.
fn icon_group(images: &[IcoImage]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + images.len() * 14);
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (index, image) in images.iter().enumerate() {
        out.push(image.width);
        out.push(image.height);
        out.push(image.color_count);
        out.push(image.reserved);
        out.extend_from_slice(&image.planes.to_le_bytes());
        out.extend_from_slice(&image.bit_count.to_le_bytes());
        out.extend_from_slice(&(image.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&((index + 1) as u16).to_le_bytes()); // resource id
    }
    out
}

fn utf16z_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

fn pad_dword(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Builds a `VS_VERSIONINFO` node: header, UTF-16 key, optional value block and
/// child nodes, all dword-aligned; `wLength` covers the whole node.
fn version_node(key: &str, value: &[u8], value_len: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    out.extend_from_slice(&value_len.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&utf16z_bytes(key));
    if !value.is_empty() {
        pad_dword(&mut out);
        out.extend_from_slice(value);
    }
    for child in children {
        pad_dword(&mut out);
        out.extend_from_slice(child);
    }
    pad_dword(&mut out);
    let len = out.len() as u16;
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn version_string(name: &str, value: &str) -> Vec<u8> {
    let encoded = utf16z_bytes(value);
    let len = encoded.len() as u16;
    version_node(name, &encoded, len, 1, &[])
}

fn version_table(strings: &[(&str, &str)]) -> Vec<u8> {
    let children: Vec<Vec<u8>> = strings
        .iter()
        .map(|(name, value)| version_string(name, value))
        .collect();
    version_node("040904B0", &[], 0, 1, &children)
}

fn fixed_file_info(version: [u16; 4]) -> Vec<u8> {
    let ms = ((version[0] as u32) << 16) | version[1] as u32;
    let ls = ((version[2] as u32) << 16) | version[3] as u32;
    let fields = [
        0xFEEF_04BDu32, // dwSignature
        0x0001_0000,    // dwStrucVersion
        ms,             // dwFileVersionMS
        ls,             // dwFileVersionLS
        ms,             // dwProductVersionMS
        ls,             // dwProductVersionLS
        0x3F,           // dwFileFlagsMask
        0,              // dwFileFlags
        0x0004_0004,    // dwFileOS: VOS_NT_WINDOWS32
        1,              // dwFileType: VFT_APP
        0,              // dwFileSubtype
        0,              // dwFileDateMS
        0,              // dwFileDateLS
    ];
    let mut out = Vec::with_capacity(52);
    for field in fields {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out
}

/// Builds the complete `VS_VERSIONINFO` resource for Bam.
fn version_info(version: &str) -> Vec<u8> {
    let mut parts = version.split('.').map(|part| part.parse::<u16>().unwrap_or(0));
    let numbers = [
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    ];
    let version_text = format!(
        "{}.{}.{}.{}",
        numbers[0], numbers[1], numbers[2], numbers[3]
    );
    let fixed = fixed_file_info(numbers);
    let strings = version_table(&[
        ("CompanyName", "Bam"),
        ("FileDescription", "Bam"),
        ("FileVersion", &version_text),
        ("InternalName", "Bam"),
        ("LegalCopyright", "Copyright © 2026 Bam"),
        ("OriginalFilename", "bam.exe"),
        ("ProductName", "Bam"),
        ("ProductVersion", &version_text),
    ]);
    let translation = version_node(
        "Translation",
        &[0x09, 0x04, 0xB0, 0x04],
        4,
        0,
        &[],
    );
    let children = [
        version_node("StringFileInfo", &[], 0, 1, &[strings]),
        version_node("VarFileInfo", &[], 0, 1, &[translation]),
    ];
    version_node(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        0,
        &children,
    )
}

#[derive(Clone)]
enum ResourceName {
    Id(u16),
    Str(Vec<u16>),
}

impl ResourceName {
    fn from_ptr(ptr: *const u16) -> Self {
        let raw = ptr as usize;
        if raw >> 16 == 0 {
            return ResourceName::Id((raw & 0xFFFF) as u16);
        }
        let mut len = 0usize;
        // String resource names are NUL-terminated UTF-16 in the loaded image.
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let mut owned: Vec<u16> = (0..len).map(|i| *ptr.add(i)).collect();
            owned.push(0);
            ResourceName::Str(owned)
        }
    }

    fn as_ptr(&self) -> *const u16 {
        match self {
            ResourceName::Id(id) => id_ptr(*id),
            ResourceName::Str(name) => name.as_ptr(),
        }
    }
}

unsafe extern "system" fn collect_names(
    _module: HMODULE,
    _ty: *const u16,
    name: *const u16,
    lparam: LPARAM,
) -> i32 {
    let names = &mut *(lparam as *mut Vec<*const u16>);
    names.push(name);
    1
}

unsafe extern "system" fn collect_languages(
    _module: HMODULE,
    _ty: *const u16,
    _name: *const u16,
    language: u16,
    lparam: LPARAM,
) -> i32 {
    let languages = &mut *(lparam as *mut Vec<u16>);
    languages.push(language);
    1
}

/// Rewrites the executable's icon group, icon images and version info so the
/// file identifies itself as Bam everywhere Windows reads PE resources.
pub fn brand_executable(exe: &Path, ico: &Path) -> Result<(), String> {
    let ico_bytes =
        std::fs::read(ico).map_err(|err| format!("failed to read {}: {err}", ico.display()))?;
    let images = parse_ico(&ico_bytes)?;
    if images.len() > u16::MAX as usize {
        return Err("icon has too many images".into());
    }
    let group = icon_group(&images);
    let version = version_info(env!("CARGO_PKG_VERSION"));
    let exe_wide = wide(exe.as_os_str());

    // Enumerate existing icon / version resources so we can delete them before
    // writing replacements (the bootstrap launcher ships its own set).
    let module = unsafe { LoadLibraryExW(exe_wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE) };
    if module.is_null() {
        return Err(format!(
            "LoadLibraryExW({}): {}",
            exe.display(),
            std::io::Error::last_os_error()
        ));
    }
    let mut existing: Vec<(u16, ResourceName, u16)> = Vec::new();
    for ty in [RT_ICON, RT_GROUP_ICON, RT_VERSION] {
        let mut names: Vec<*const u16> = Vec::new();
        unsafe {
            EnumResourceNamesW(
                module,
                id_ptr(ty),
                Some(collect_names),
                &mut names as *mut _ as LPARAM,
            );
        }
        for name_ptr in names {
            let mut languages: Vec<u16> = Vec::new();
            unsafe {
                EnumResourceLanguagesW(
                    module,
                    id_ptr(ty),
                    name_ptr,
                    Some(collect_languages),
                    &mut languages as *mut _ as LPARAM,
                );
            }
            let name = ResourceName::from_ptr(name_ptr);
            for language in languages {
                existing.push((ty, name.clone(), language));
            }
        }
    }
    unsafe {
        FreeLibrary(module);
    }

    let update = unsafe { BeginUpdateResourceW(exe_wide.as_ptr(), 0) };
    if update.is_null() {
        return Err(format!(
            "BeginUpdateResourceW({}): {}",
            exe.display(),
            std::io::Error::last_os_error()
        ));
    }

    let mut ok = true;
    unsafe {
        for (ty, name, language) in &existing {
            if UpdateResourceW(update, id_ptr(*ty), name.as_ptr(), *language, std::ptr::null(), 0)
                == 0
            {
                ok = false;
            }
        }
        for (index, image) in images.iter().enumerate() {
            let id = (index + 1) as u16;
            if UpdateResourceW(
                update,
                id_ptr(RT_ICON),
                id_ptr(id),
                LANG_EN_US,
                image.data.as_ptr() as *const core::ffi::c_void,
                image.data.len() as u32,
            ) == 0
            {
                ok = false;
            }
        }
        if UpdateResourceW(
            update,
            id_ptr(RT_GROUP_ICON),
            id_ptr(ICON_GROUP_ID),
            LANG_EN_US,
            group.as_ptr() as *const core::ffi::c_void,
            group.len() as u32,
        ) == 0
        {
            ok = false;
        }
        if UpdateResourceW(
            update,
            id_ptr(RT_VERSION),
            id_ptr(1),
            LANG_EN_US,
            version.as_ptr() as *const core::ffi::c_void,
            version.len() as u32,
        ) == 0
        {
            ok = false;
        }
        if !ok {
            EndUpdateResourceW(update, 1);
            return Err(format!(
                "UpdateResourceW failed for {}: {}",
                exe.display(),
                std::io::Error::last_os_error()
            ));
        }
        if EndUpdateResourceW(update, 0) == 0 {
            return Err(format!(
                "EndUpdateResourceW({}): {}",
                exe.display(),
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_ico_and_builds_group() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let bytes = std::fs::read(repo.join("ui").join("public").join("bam.ico")).unwrap();
        let images = parse_ico(&bytes).unwrap();
        assert!(images.len() >= 4);
        let group = icon_group(&images);
        assert_eq!(group.len(), 6 + images.len() * 14);
        assert_eq!(u16::from_le_bytes([group[4], group[5]]) as usize, images.len());
    }

    #[test]
    fn version_resource_is_well_formed() {
        let blob = version_info("0.1.0");
        assert_eq!(
            u16::from_le_bytes([blob[0], blob[1]]) as usize,
            blob.len(),
            "root wLength must cover the whole resource"
        );
        assert_eq!(blob.len() % 4, 0);
        let root_key: Vec<u16> = "VS_VERSION_INFO".encode_utf16().collect();
        let root_bytes: Vec<u8> = root_key.iter().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(&blob[6..6 + root_bytes.len()], &root_bytes[..]);
        let text = String::from_utf16_lossy(
            &blob
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        );
        assert!(text.contains("FileDescription"));
        assert!(text.contains("Bam"));
        assert!(text.contains("0.1.0.0"));
    }
}
