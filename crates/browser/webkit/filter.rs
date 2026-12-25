//! WebKitGTK 4.1 web process module. No browser APIs are exposed to JavaScript.
//! send-request runs synchronously *before* Soup sends a request. The UI
//! process's resource-load-started signal is too late to cancel the request.
use std::{
    ffi::{c_char, c_int, c_ulong, c_void, CStr, OsStr},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, net::UnixStream},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

type Object = *mut c_void;

#[link(name = "webkit2gtk-4.1")]
extern "C" {
    fn webkit_web_page_get_uri(page: Object) -> *const c_char;
    fn webkit_web_page_get_id(page: Object) -> u64;
    fn webkit_uri_request_get_uri(request: Object) -> *const c_char;
    fn webkit_uri_request_get_http_method(request: Object) -> *const c_char;
    fn webkit_uri_request_get_http_headers(request: Object) -> Object;
}

#[link(name = "soup-3.0")]
extern "C" {
    fn soup_message_headers_replace(headers: Object, name: *const c_char, value: *const c_char);
    fn soup_message_headers_remove(headers: Object, name: *const c_char);
    fn soup_message_headers_get_one(headers: Object, name: *const c_char) -> *const c_char;
}

#[link(name = "gobject-2.0")]
extern "C" {
    fn g_signal_connect_data(
        object: Object,
        signal: *const c_char,
        callback: *const c_void,
        data: Object,
        destroy: Object,
        flags: c_int,
    ) -> c_ulong;
}

#[repr(C)]
struct LibraryInfo {
    filename: *const c_char,
    base: Object,
    symbol: *const c_char,
    address: Object,
}

#[link(name = "dl")]
extern "C" {
    fn dladdr(address: *const c_void, info: *mut LibraryInfo) -> c_int;
}

static SOCKET: OnceLock<PathBuf> = OnceLock::new();

/// # Safety
/// Called once by WebKit with its live WebKitWebExtension. The signal argument
/// layouts below are the native `page-created` and `send-request` signatures.
#[no_mangle]
pub unsafe extern "C" fn webkit_web_extension_initialize(extension: Object) {
    let mut info: LibraryInfo = std::mem::zeroed();
    if dladdr(webkit_web_extension_initialize as *const _, &mut info) != 0
        && !info.filename.is_null()
    {
        let path = Path::new(OsStr::from_bytes(CStr::from_ptr(info.filename).to_bytes()));
        let _ = SOCKET.set(path.with_file_name("requests.sock"));
    }
    g_signal_connect_data(
        extension,
        c"page-created".as_ptr(),
        created as *const _,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        0,
    );
}

unsafe extern "C" fn created(_: Object, page: Object, _: Object) {
    g_signal_connect_data(
        page,
        c"send-request".as_ptr(),
        request as *const _,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        0,
    );
}

unsafe extern "C" fn request(page: Object, req: Object, _: Object, _: Object) -> c_int {
    // The returned C strings belong to WebKit and are consumed within this
    // callback. No GLib object is retained across the synchronous exchange.
    let url = webkit_uri_request_get_uri(req);
    if url.is_null() {
        return 0;
    }
    let url = CStr::from_ptr(url).to_bytes();
    if !url.starts_with(b"https://") && !url.starts_with(b"http://") {
        return 0;
    }
    let headers = webkit_uri_request_get_http_headers(req);
    let source = webkit_web_page_get_uri(page);
    let site = if source.is_null() {
        url
    } else {
        CStr::from_ptr(source).to_bytes()
    };
    let mut dest: &[u8] = b"";
    if !headers.is_null() {
        let value = soup_message_headers_get_one(headers, c"Sec-Fetch-Dest".as_ptr());
        if !value.is_null() {
            dest = CStr::from_ptr(value).to_bytes();
        }
    }
    let method = webkit_uri_request_get_http_method(req);
    let method = if method.is_null() {
        b"GET".as_slice()
    } else {
        CStr::from_ptr(method).to_bytes()
    };
    let Ok([deny, dnt]) = decide(webkit_web_page_get_id(page), [url, site, dest, method]) else {
        return 1;
    };
    if dnt & 2 != 0 && !headers.is_null() {
        soup_message_headers_remove(headers, c"Referer".as_ptr());
    }
    if dnt & 1 != 0 && !headers.is_null() {
        for key in [c"DNT", c"Sec-GPC"] {
            soup_message_headers_replace(headers, key.as_ptr(), c"1".as_ptr());
        }
    }
    c_int::from(deny != 0)
}

fn decide(page: u64, fields: [&[u8]; 4]) -> io::Result<[u8; 2]> {
    let path = SOCKET.get().ok_or(io::ErrorKind::NotConnected)?;
    let mut packet = page.to_be_bytes().to_vec();
    for field in fields {
        let len = u16::try_from(field.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        packet.extend_from_slice(&len.to_be_bytes());
        packet.extend_from_slice(field);
    }
    let mut socket = UnixStream::connect(path)?;
    let limit = Some(Duration::from_secs(5));
    socket.set_write_timeout(limit)?;
    socket.set_read_timeout(limit)?;
    socket.write_all(&packet)?;
    let mut reply = [0; 2];
    socket.read_exact(&mut reply)?;
    Ok(reply)
}
