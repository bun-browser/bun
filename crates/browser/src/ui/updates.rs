//! Manual release checks. No request is made when the panel opens.
use super::{library::confirm, State};
use crate::service::NativeClient;
use anyhow::{ensure, Context, Result};
use bun_automation::web_url;
use dioxus::prelude::*;
use ring::digest::{self, Digest, SHA256};
use semver::Version;
use std::path::Path;
use tokio::io::AsyncWriteExt;

const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const RELEASES: &str = "https://github.com/bun-browser/bun/releases/latest";

#[derive(Clone, serde::Deserialize)]
struct Release {
    version: String,
    url: String,
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    notes: String,
}

impl Release {
    fn parse(bytes: &[u8]) -> Result<Self> {
        let mut release: Self = serde_json::from_slice(bytes)?;
        release.version = Version::parse(release.version.trim_start_matches('v'))?.to_string();
        release.url = web_url(&release.url)?;
        ensure!(release.url.starts_with("https://"), "update requires HTTPS");
        ensure!(
            release.sha256.len() == 64 && release.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid package digest"
        );
        ensure!(release.size <= MAX_PACKAGE, "package exceeds 512 MiB");
        release.notes = release.notes.chars().take(4096).collect();
        Ok(release)
    }

    fn newer_than(&self, current: &str) -> Result<bool> {
        Ok(Version::parse(&self.version)?
            .cmp_precedence(&Version::parse(current)?)
            .is_gt())
    }

    fn verify(&self, size: u64, digest: Digest) -> Result<()> {
        ensure!(
            size > 0 && (self.size == 0 || size == self.size),
            "incomplete update"
        );
        let hash: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        ensure!(
            hash.eq_ignore_ascii_case(&self.sha256),
            "package checksum mismatch"
        );
        Ok(())
    }

    async fn save(
        &self,
        client: &NativeClient,
        path: &Path,
        mut progress: impl FnMut(u64),
    ) -> Result<()> {
        ensure!(!path.try_exists()?, "choose a new file");
        let mut response = client.request(&self.url).await?;
        let expected = response.content_length().unwrap_or(self.size);
        ensure!(
            expected <= MAX_PACKAGE && (self.size == 0 || self.size == expected),
            "unexpected package size"
        );
        let file =
            tempfile::NamedTempFile::new_in(path.parent().context("missing update folder")?)?;
        let (file, part) = file.into_parts();
        let mut out = tokio::fs::File::from_std(file);
        let mut digest = digest::Context::new(&SHA256);
        let mut bytes = 0;
        let mut last = 0;
        while let Some(chunk) = response.chunk().await? {
            bytes += chunk.len() as u64;
            ensure!(
                bytes <= MAX_PACKAGE && (expected == 0 || bytes <= expected),
                "oversized update"
            );
            out.write_all(&chunk).await?;
            digest.update(&chunk);
            if expected > 0 && bytes * 100 / expected > last {
                last = bytes * 100 / expected;
                progress(last);
            }
        }
        self.verify(bytes, digest.finish())?;
        out.flush().await?;
        drop(out);
        part.persist_noclobber(path)?;
        Ok(())
    }
}

async fn check(proxy: Option<u16>) -> Result<Release> {
    let url = format!(
        "https://raw.githubusercontent.com/bun-browser/bun/updates/latest-{}.json",
        std::env::consts::OS
    );
    let data = NativeClient::routed(proxy)?.fetch(&url, 256 * 1024).await?;
    Release::parse(&data)
}

#[component]
pub(super) fn Updates() -> Element {
    let state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    let proxy = ui.desktop.route.port();
    let mut status = use_signal(|| l.t("Check for a newer version of Bun").to_owned());
    let mut available = use_signal(|| None::<Release>);
    let mut busy = use_signal(|| false);
    let release = available();
    let error = move |e: anyhow::Error| {
        l.t("Update error: {detail}")
            .replace("{detail}", &e.to_string())
    };
    rsx! {
        div {class:"set-row",
            div {class:"set-row-text",span {class:"set-row-label","{l.t(\"Updates\")}"}
                span {class:"set-row-hint",role:"status","{status}"}
            }
            div {class:"about-inline-actions",
                if !cfg!(target_os="macos"){
                    if let Some(item)=release.clone(){
                        button {class:"btn primary",disabled:busy(),onclick:move |_|{
                            let item=item.clone();
                            async move{
                                let suffix=url::Url::parse(&item.url).ok().and_then(|u|Path::new(u.path()).extension()?.to_str().map(str::to_owned))
                                    .filter(|s|matches!(s.as_str(),"exe"|"msi"|"zip"|"deb"|"rpm"|"run"|"AppImage"|"gz")).unwrap_or_else(||"bin".into());
                                let Some(path)=rfd::FileDialog::new().set_file_name(format!("bun-{}.{suffix}",item.version)).save_file() else {return};
                                busy.set(true);
                                let result=async{
                                    let client=NativeClient::routed(proxy)?;
                                    item.save(&client,&path,|percent|status.set(l.t("Downloading update… {progress}%").replace("{progress}",&percent.to_string()))).await
                                }.await;
                                busy.set(false);
                                match result{
                                    Ok(())=>{
                                        available.set(None);
                                        status.set(format!("✓ {}",path.display()));
                                        // Never run an installer silently or run a command from a feed.
                                        if confirm(l.t("Open"),&path.display().to_string()){
                                            if let Err(e)=open::that(&path){status.set(error(e.into()));}
                                        }
                                    }
                                    Err(e)=>status.set(error(e)),
                                }
                            }
                        },"{l.t(\"Download and install\")}"}
                    } else {
                        button {class:"btn",disabled:busy(),onclick:move |_|async move{
                            busy.set(true);
                            status.set(l.t("Checking for updates…").into());
                            match check(proxy).await.and_then(|r|Ok((r.newer_than(env!("CARGO_PKG_VERSION"))?,r))){
                                Ok((newer,item))=>{
                                    let message=if newer {"Update {version} is available"}else{"You have the latest version ({version})"};
                                    status.set(l.t(message).replace("{version}",&item.version));
                                    if newer {available.set(Some(item));}
                                }
                                Err(e)=>status.set(error(e))
                            }
                            busy.set(false);
                        },"{l.t(\"Check for updates\")}"}
                    }
                }
                button {class:"btn",onclick:move |_|state.read().act(bun_automation::Action::NewTab(Some(RELEASES.into()))),"GitHub"}
            }
        }
        if let Some(item)=release {
            p {class:"update-notes","{item.notes}"}
        }
    }
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn update_feed_checks_version_url_and_package_before_saving() {
        let payload = b"fixture";
        let mut feed = serde_json::json!({
            "version":"v2.1.0", "url":"https://example.test/portable.zip",
            "size":payload.len(), "notes":"New release",
            "sha256":"f16d05ec6b29248d2c61adb1e9263f78e4f7bace1b955014a2d17872cfe4064d"
        });
        let parse = |value: &serde_json::Value| Release::parse(&serde_json::to_vec(value).unwrap());
        let release = parse(&feed).unwrap();
        assert!(release.newer_than("2.0.0-dev").unwrap());
        assert!(!release.newer_than("2.1.0").unwrap());
        assert!(!release.newer_than("2.10.0").unwrap());
        let verify = |data: &[u8]| release.verify(data.len() as u64, digest::digest(&SHA256, data));
        assert!(verify(payload).is_ok());
        assert!(verify(b"changed").is_err());
        assert!(verify(b"").is_err());
        for (key, value) in [
            ("version", "invalid"),
            ("url", "http://example.test/update"),
            ("url", "https://guest@example.test/update"),
            ("url", "file:///tmp/update"),
            ("sha256", "abc"),
        ] {
            let original = feed[key].take();
            feed[key] = value.into();
            assert!(parse(&feed).is_err(), "{key}: {value}");
            feed[key] = original;
        }
    }
}
