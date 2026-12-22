//! Per-user URL handlers. Registration never overrides a protected Windows
//! UserChoice key, edits system files or takes ownership on first launch.
use anyhow::{ensure, Context, Result};
use std::process::Command;

pub struct Registration<'a>(&'a str);

impl<'a> Registration<'a> {
    pub fn new(executable: &'a str) -> Result<Self> {
        ensure!(
            !executable.is_empty()
                && !executable.contains('"')
                && !executable.chars().any(char::is_control),
            "invalid executable path"
        );
        Ok(Self(executable))
    }

    pub fn windows_command(&self) -> String {
        format!("\"{}\" -- \"%1\"", self.0)
    }

    pub fn linux_entry(&self) -> String {
        // Desktop Entry decoding happens before Exec tokenization.
        let exe = self
            .0
            .replace('\\', r"\\\\")
            .replace('$', r"\\$")
            .replace('`', r"\\`")
            .replace('%', "%%");
        format!("[Desktop Entry]\nType=Application\nName=Bun Browser\nExec=\"{exe}\" -- %u\nIcon=bun-browser\nTerminal=false\nCategories=Network;WebBrowser;\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n")
    }

    pub fn mac_info() -> &'static str {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Bun Browser</string>
<key>CFBundleIdentifier</key><string>org.bun-browser.bun</string>
<key>CFBundleExecutable</key><string>bun-browser</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>2</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleURLTypes</key><array><dict>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>CFBundleURLName</key><string>Web URL</string>
<key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array>
</dict></array></dict></plist>"#
    }

    #[cfg(windows)]
    fn register(&self, choose: bool) -> Result<()> {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let base = r"Software\Clients\StartMenuInternet\BunBrowser";
        let app = user.create_subkey(base)?.0;
        app.set_value("", &"Bun Browser")?;
        let icon = format!("\"{}\",0", self.0);
        app.create_subkey("DefaultIcon")?.0.set_value("", &icon)?;
        app.create_subkey(r"shell\open\command")?
            .0
            .set_value("", &format!("\"{}\"", self.0))?;
        let caps = app.create_subkey("Capabilities")?.0;
        caps.set_value("ApplicationName", &"Bun Browser")?;
        caps.set_value("ApplicationDescription", &"Bun web browser")?;
        caps.set_value("ApplicationIcon", &icon)?;
        let urls = caps.create_subkey("URLAssociations")?.0;
        let prog = user.create_subkey(r"Software\Classes\BunBrowser.URL")?.0;
        prog.set_value("", &"Bun Browser URL")?;
        prog.set_value("URL Protocol", &"")?;
        prog.create_subkey("DefaultIcon")?.0.set_value("", &icon)?;
        prog.create_subkey(r"shell\open\command")?
            .0
            .set_value("", &self.windows_command())?;
        for scheme in ["http", "https"] {
            urls.set_value(scheme, &"BunBrowser.URL")?;
        }
        user.create_subkey(r"Software\RegisteredApplications")?
            .0
            .set_value("BunBrowser", &format!(r"{base}\Capabilities"))?;
        if choose {
            Command::new("explorer.exe")
                .arg("ms-settings:defaultapps")
                .spawn()?;
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn register(&self, choose: bool) -> Result<()> {
        let data = dirs::data_dir().context("missing user data directory")?;
        let dir = data.join("applications");
        let icons = data.join("icons/hicolor/256x256/apps");
        std::fs::create_dir_all(&dir)?;
        std::fs::create_dir_all(&icons)?;
        std::fs::write(
            icons.join("bun-browser.png"),
            include_bytes!("../../../assets/bun-icon-256.png"),
        )?;
        std::fs::write(dir.join("bun-browser.desktop"), self.linux_entry())?;
        if choose {
            for scheme in ["x-scheme-handler/http", "x-scheme-handler/https"] {
                ensure!(
                    Command::new("xdg-mime")
                        .args(["default", "bun-browser.desktop", scheme])
                        .status()?
                        .success(),
                    "xdg-mime failed for {scheme}"
                );
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn register(&self, choose: bool) -> Result<()> {
        let app = dirs::home_dir()
            .context("missing home directory")?
            .join("Applications/Bun Browser.app");
        let contents = app.join("Contents");
        let exe = contents.join("MacOS/bun-browser");
        std::fs::create_dir_all(contents.join("MacOS"))?;
        if exe != std::path::Path::new(self.0) {
            std::fs::copy(self.0, &exe)?;
        }
        std::fs::write(contents.join("Info.plist"), Self::mac_info())?;
        ensure!(Command::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
            .arg("-f").arg(app).status()?.success(),"Launch Services registration failed");
        if choose {
            Command::new("open")
                .arg("x-apple.systempreferences:com.apple.Desktop-Settings.extension")
                .spawn()?;
        }
        Ok(())
    }
}

pub fn register(choose: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    Registration::new(exe.to_str().context("executable path is not UTF-8")?)?.register(choose)
}
