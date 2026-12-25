use super::{Bytes, Id, Vault};
use anyhow::{ensure, Context, Result};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::Arc,
};
use zeroize::Zeroizing;

const UNAVAILABLE:&str = "Secret Service unavailable. Install secret-tool, choose a separate master-password vault or disable passwords.";

fn tool(operation: &str) -> Command {
    let mut cmd = Command::new("/usr/bin/secret-tool");
    cmd.arg(operation).stderr(Stdio::null());
    cmd
}

pub(super) fn protect(salt: &Id, input: &[u8]) -> Result<Vec<u8>> {
    let mut child = tool("store")
        .args([
            "--label=Bun Browser",
            "application",
            "bun-browser",
            "vault",
            &bun_transfer::to_hex(salt),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context(UNAVAILABLE)?;
    let secret = Zeroizing::new(bun_transfer::to_hex(input));
    let result = child
        .stdin
        .take()
        .context(UNAVAILABLE)?
        .write_all(secret.as_bytes());
    let status = child.wait()?;
    ensure!(result.is_ok() && status.success(), UNAVAILABLE);
    // The secret stays in the user's keyring. Only the random lookup ID is stored.
    Ok(salt.to_vec())
}

pub(super) fn unprotect(salt: &Id, input: &[u8]) -> Result<Bytes> {
    ensure!(input == salt, "Invalid key reference");
    let output = tool("lookup")
        .args([
            "application",
            "bun-browser",
            "vault",
            &bun_transfer::to_hex(salt),
        ])
        .stdin(Stdio::null())
        .output()
        .context(UNAVAILABLE)?;
    let bytes = Zeroizing::new(output.stdout);
    ensure!(output.status.success(), UNAVAILABLE);
    let text = std::str::from_utf8(&bytes).context(UNAVAILABLE)?;
    Ok(Zeroizing::new(
        bun_transfer::from_hex(text.trim_end()).context(UNAVAILABLE)?,
    ))
}

pub(super) fn verify(_: &Vault) -> Result<()> {
    // Include process start time and UID to avoid PID reuse during a prompt.
    let stat = std::fs::read_to_string("/proc/self/stat")?;
    let start = stat
        .rsplit_once(')')
        .and_then(|(_, tail)| tail.split_whitespace().nth(19))
        .context("Missing process identity")?;
    // SAFETY: getuid has no preconditions.
    let subject = format!("{},{},{}", std::process::id(), start, unsafe {
        libc::getuid()
    });
    let required = "Authentication required. Check the Bun polkit policy.";
    let ok = Command::new("/usr/bin/pkcheck")
        .args([
            "--action-id",
            "org.bunbrowser.passwords.reveal",
            "--allow-user-interaction",
            "--process",
            &subject,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context(required)?;
    ensure!(ok.success(), required);
    Ok(())
}

#[test]
fn missing_secret_service_does_not_enable_an_unprotected_vault() {
    use super::Mode;
    // Keep the test away from the calling user's keyring and D-Bus session.
    const ISOLATED: &str = "unix:path=/dev/null/bun-no-session-bus";
    if std::env::var("DBUS_SESSION_BUS_ADDRESS").as_deref() != Ok(ISOLATED) {
        let status = Command::new(std::env::current_exe().unwrap())
            .env("DBUS_SESSION_BUS_ADDRESS", ISOLATED)
            .args([
                "--exact",
                "vault::os::missing_secret_service_does_not_enable_an_unprotected_vault",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::new(dir.path());
    assert_eq!(
        vault.configure(Mode::Normal, "").unwrap_err().to_string(),
        UNAVAILABLE
    );
    assert_eq!(vault.mode().unwrap(), (Mode::Disabled, true));
    assert!(vault.list(0).is_err());
}

pub(super) struct Subscriptions(Vec<(gtk::gio::DBusConnection, gtk::gio::SignalSubscriptionId)>);

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for (bus, id) in self.0.drain(..) {
            bus.signal_unsubscribe(id);
        }
    }
}

pub(crate) fn watch(_: &dioxus_desktop::DesktopContext, vault: &Arc<Vault>) -> Result<()> {
    use gtk::gio::{bus_get_sync, BusType, Cancellable, DBusSignalFlags};
    let system = bus_get_sync(BusType::System, None::<&Cancellable>)?;
    let session = bus_get_sync(BusType::Session, None::<&Cancellable>)?;
    let mut subscriptions = Subscriptions(Vec::new());
    for (bus, interface, event) in [
        (&system, "org.freedesktop.login1.Manager", "PrepareForSleep"),
        (&system, "org.freedesktop.login1.Session", "Lock"),
        (&session, "org.freedesktop.ScreenSaver", "ActiveChanged"),
        (&session, "org.gnome.ScreenSaver", "ActiveChanged"),
        (&session, "org.mate.ScreenSaver", "ActiveChanged"),
        (&session, "org.xfce.ScreenSaver", "ActiveChanged"),
    ] {
        let weak = Arc::downgrade(vault);
        let id = bus.signal_subscribe(
            None,
            Some(interface),
            Some(event),
            None,
            None,
            DBusSignalFlags::NONE,
            move |_, _, _, _, _, _| {
                if let Some(vault) = weak.upgrade() {
                    vault.lock()
                }
            },
        );
        subscriptions.0.push((bus.clone(), id));
    }
    let weak = Arc::downgrade(vault);
    let id = system.signal_subscribe(
        Some("org.freedesktop.login1"),
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        None,
        Some("org.freedesktop.login1.Session"),
        DBusSignalFlags::NONE,
        move |_, _, _, _, _, params| {
            if let Some(changes) = params.try_child_value(1) {
                if gtk::glib::VariantDict::new(Some(&changes)).contains("LockedHint") {
                    if let Some(vault) = weak.upgrade() {
                        vault.lock();
                    }
                }
            }
        },
    );
    subscriptions.0.push((system, id));
    ensure!(
        vault.subscriptions.set(subscriptions).is_ok(),
        "Already watching session events"
    );
    Ok(())
}
