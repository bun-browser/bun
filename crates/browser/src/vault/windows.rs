use super::{Bytes, Id, Vault};
use anyhow::{ensure, Context, Result};
use std::sync::Arc;
use windows_sys::Win32::{
    Foundation::{LocalFree, HWND, LPARAM, LRESULT, WPARAM},
    Security::Cryptography::*,
    System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use zeroize::{Zeroize, Zeroizing};

fn dpapi(salt: &Id, input: &[u8], encrypt: bool) -> Result<Bytes> {
    use std::ptr::{null, null_mut};
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: salt.len() as u32,
        pbData: salt.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads both borrowed blobs synchronously and allocates its
    // result with LocalAlloc. Clear that allocation before returning it.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &data,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        ensure!(
            ok != 0 && !output.pbData.is_null(),
            "DPAPI unavailable. Use a separate master-password vault or disable passwords."
        );
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

pub(super) fn protect(salt: &Id, input: &[u8]) -> Result<Vec<u8>> {
    Ok(dpapi(salt, input, true)?.to_vec())
}

pub(super) fn unprotect(salt: &Id, input: &[u8]) -> Result<Bytes> {
    dpapi(salt, input, false)
}

pub(super) fn verify(vault: &Vault) -> Result<()> {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::IAsyncOperation;
    let handle = vault.window.get().context("No trusted owner window")?;
    let factory = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    // SAFETY: this is the HWND of the trusted settings window, registered
    // on the GUI thread. Closing it also locks and invalidates the session.
    let operation: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        factory.RequestVerificationForWindowAsync(
            windows::Win32::Foundation::HWND(*handle as HWND),
            &"Bun · Passwords".into(),
        )?
    };
    let result = operation.get()?;
    ensure!(
        result == UserConsentVerificationResult::Verified,
        "Windows Hello authentication required"
    );
    Ok(())
}

// Each registration owns one strong reference until WM_NCDESTROY. Windows
// invokes this subclass only on the window thread.
unsafe extern "system" fn notify(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let vault = data as *const Vault;
    if msg == WM_WTSSESSION_CHANGE || msg == WM_POWERBROADCAST && matches!(w, 4 | 7 | 18) {
        (*vault).lock();
    }
    if msg == WM_NCDESTROY {
        (*vault).lock();
        RemoveWindowSubclass(hwnd, Some(notify), id);
        WTSUnRegisterSessionNotification(hwnd);
        drop(Arc::from_raw(vault));
    }
    DefSubclassProc(hwnd, msg, w, l)
}

pub(crate) fn watch(window: &dioxus_desktop::DesktopContext, vault: &Arc<Vault>) -> Result<()> {
    use dioxus_desktop::tao::platform::windows::WindowExtWindows;
    let hwnd = window.hwnd() as HWND;
    vault
        .window
        .set(hwnd as isize)
        .map_err(|_| anyhow::anyhow!("Window already registered"))?;
    // SAFETY: called once on the window owner thread, before publishing the
    // vault to settings. On failure reclaim the Arc immediately.
    unsafe {
        ensure!(
            WTSRegisterSessionNotification(hwnd, 0) != 0,
            "Session notifications unavailable"
        );
        let data = Arc::into_raw(vault.clone());
        if SetWindowSubclass(hwnd, Some(notify), data as usize, data as usize) == 0 {
            WTSUnRegisterSessionNotification(hwnd);
            drop(Arc::from_raw(data));
            anyhow::bail!("Power notifications unavailable");
        }
    }
    Ok(())
}

#[test]
fn normal_mode_cannot_reveal_or_restore_without_a_trusted_window() {
    use super::{sync, Login, Mode};
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::new(dir.path());
    vault.configure(Mode::Normal, "").unwrap();
    vault.unlock("").unwrap();
    let id = vault
        .save(Login::new("https://example.test", "login", "local").unwrap())
        .unwrap();
    assert!(vault.reveal(&id, "").is_err());
    assert!(vault.restore("", &sync::new_code().unwrap(), b"").is_err());
}

#[test]
fn protected_key_is_bound_to_salt_and_two_layers() {
    use super::Mode;
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::new(dir.path());
    vault
        .configure(Mode::Strong, "two different factors")
        .unwrap();
    assert!(vault.unlock("another password").is_err());
    vault.unlock("two different factors").unwrap();
    vault.lock();
    vault
        .open()
        .unwrap()
        .execute("UPDATE vault SET envelope=randomblob(80)", [])
        .unwrap();
    assert!(vault.unlock("two different factors").is_err());
}
