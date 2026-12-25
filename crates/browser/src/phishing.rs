//! PhishTank is downloaded independently of navigation. The optional Safe
//! Browsing lookup is initiated by the user, never by a navigation callback.
use anyhow::{anyhow, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::digest::{self, SHA256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};
use url::Url;

const CACHE: &str = "phishing-v2.bin";
const ATTEMPT: &str = "phishing-update.time";
const DAY: Duration = Duration::from_secs(86400);
const MAX_FILE: usize = 64 * 1024 * 1024;
const MAX_DOMAINS: usize = 500_000;
pub(crate) const BLOCKED: &str = "Blocked by Bun: this address is on the phishing list.";
type Hash = [u8; 32];

fn domain_hash(value: &str) -> Option<Hash> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    let mut sha = digest::Context::new(&SHA256);
    sha.update(host.as_bytes());
    sha.update(b"/");
    sha.finish().as_ref().try_into().ok()
}

// On shared hosts a single reported form must not disable every tenant.
// Match the exact path and query; a listing for the root covers the host.
fn feed_hash(value: &str) -> Option<Hash> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mut sha = digest::Context::new(&SHA256);
    sha.update(url.host_str()?.trim_end_matches('.').as_bytes());
    sha.update(url[url::Position::BeforePath..url::Position::AfterQuery].as_bytes());
    sha.finish().as_ref().try_into().ok()
}

fn lookup_url(hash: &Hash) -> Url {
    let mut url = Url::parse("https://safebrowsing.googleapis.com/v5/hashes:search").unwrap();
    url.query_pairs_mut()
        .append_pair("hashPrefixes", &STANDARD.encode(&hash[..4]));
    url
}

// PhishTank issues a short-lived, signed CDN URL. Never follow arbitrary
// redirects or forward the original URL (which may contain an API key).
fn feed_redirect(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| anyhow!("Invalid feed redirect"))?;
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("cdn.phishtank.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/datadumps/verified_online.csv.gz",
        "Untrusted feed redirect"
    );
    Ok(url)
}

#[derive(Clone, Default)]
pub(crate) struct Database {
    hashes: Arc<RwLock<Vec<Hash>>>,
    lookup: Arc<tokio::sync::Mutex<Vec<Cached>>>,
    updates: tokio::sync::watch::Sender<usize>,
}

struct Cached {
    prefix: [u8; 4],
    until: Instant,
    matches: Vec<Hash>,
}

impl Database {
    pub fn changes(&self) -> tokio::sync::watch::Receiver<usize> {
        self.updates.subscribe()
    }

    pub fn len(&self) -> usize {
        self.hashes.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn contains(&self, hash: &Hash) -> bool {
        let rows = self.hashes.read().unwrap_or_else(|e| e.into_inner());
        let first = rows.partition_point(|h| h[..4] < hash[..4]);
        rows[first..]
            .iter()
            .take_while(|h| h[..4] == hash[..4])
            .any(|h| h == hash)
    }

    pub fn blocked(&self, url: &str) -> bool {
        self.len() != 0
            && (domain_hash(url).is_some_and(|hash| self.contains(&hash))
                || feed_hash(url).is_some_and(|hash| self.contains(&hash)))
    }

    fn load(&self, root: &Path) -> Result<Duration> {
        let file = std::fs::File::open(root.join(CACHE))?;
        let elapsed = file.metadata()?.modified()?.elapsed().unwrap_or(DAY);
        let mut bytes = Vec::new();
        file.take((32 * MAX_DOMAINS + 33) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() >= 64 && bytes.len().is_multiple_of(32),
            "Invalid phishing cache"
        );
        let (sum, rows) = bytes.split_at(32);
        ensure!(
            sum == digest::digest(&SHA256, rows).as_ref(),
            "Corrupt phishing cache"
        );
        let hashes = rows.as_chunks::<32>().0.to_vec();
        ensure!(hashes.is_sorted(), "Invalid index");
        self.replace(hashes);
        Ok(DAY.saturating_sub(elapsed))
    }

    fn replace(&self, hashes: Vec<Hash>) -> usize {
        let count = hashes.len();
        *self.hashes.write().unwrap_or_else(|e| e.into_inner()) = hashes;
        self.updates.send_replace(count);
        count
    }

    fn update(&self, root: Option<&Path>, bytes: &[u8]) -> Result<usize> {
        ensure!(bytes.len() <= MAX_FILE, "List too large");
        let mut columns = None;
        let mut hashes = Vec::new();
        crate::csv::rows(bytes, |row| {
            if let Some((site, valid, active, n)) = columns {
                ensure!(
                    n == row.len() && hashes.len() < MAX_DOMAINS,
                    "Malformed PhishTank list"
                );
                if row[valid] == "yes" && row[active] == "yes" {
                    if let Some(hash) = feed_hash(row[site]) {
                        hashes.push(hash);
                    }
                }
            } else {
                let column = |name| {
                    row.iter()
                        .position(|v| *v == name)
                        .context("Expected PhishTank CSV")
                };
                columns = Some((
                    column("url")?,
                    column("verified")?,
                    column("online")?,
                    row.len(),
                ));
            }
            Ok(())
        })?;
        ensure!(!hashes.is_empty(), "No verified domains");
        hashes.sort_unstable();
        hashes.dedup();
        if let Some(root) = root {
            let mut cache = Vec::with_capacity(32 + hashes.len() * 32);
            cache.extend_from_slice(digest::digest(&SHA256, hashes.as_flattened()).as_ref());
            cache.extend_from_slice(hashes.as_flattened());
            bun_transfer::write_file_atomic(&root.join(CACHE), &cache)
                .map_err(|_| anyhow!("Cannot save phishing database"))?;
        }
        Ok(self.replace(hashes))
    }

    pub fn import(&self, root: Option<&Path>, path: &Path) -> Result<usize> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Select a regular CSV file");
        let mut bytes = Vec::new();
        file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
        self.update(root, &bytes)
    }

    async fn download(&self, root: Option<PathBuf>, proxy: Option<u16>) -> Result<()> {
        let key = if root.is_some() {
            std::env::var("BUN_PHISHTANK_KEY").unwrap_or_default()
        } else {
            String::new()
        };
        ensure!(
            key.bytes().all(|b| b.is_ascii_alphanumeric()),
            "Invalid application key"
        );
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}/")
        };
        let location = format!("https://data.phishtank.com/data/{prefix}online-valid.csv.gz");
        let client = client(proxy)?;
        let get = |url: Url| {
            client
                .get(url)
                .header("User-Agent", "phishtank/BunBrowser")
                .send()
        };
        let mut reply = get(Url::parse(&location)?)
            .await
            .map_err(|_| anyhow!("Feed unreachable"))?;
        if reply.status().is_redirection() {
            let location = reply
                .headers()
                .get(reqwest::header::LOCATION)
                .context("Missing feed redirect")?;
            reply = get(feed_redirect(location.to_str()?)?)
                .await
                .map_err(|_| anyhow!("Feed CDN unreachable"))?;
        }
        let bytes = limited(reply, 16 * 1024 * 1024).await?;
        let db = self.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut plain = Vec::new();
            flate2::read::GzDecoder::new(&bytes[..])
                .take(MAX_FILE as u64 + 1)
                .read_to_end(&mut plain)?;
            db.update(root.as_deref(), &plain)?;
            Ok(())
        })
        .await?
    }

    pub fn start(&self, root: Option<PathBuf>, proxy: Option<u16>) {
        let db = self.clone();
        let local = db.clone();
        let path = root.clone();
        tokio::spawn(async move {
            let delay = tokio::task::spawn_blocking(move || {
                let Some(path) = path else {
                    return Duration::ZERO;
                };
                let cache = local.load(&path).unwrap_or_default();
                cache.max(next_attempt(&path))
            })
            .await
            .unwrap_or_default();
            tokio::time::sleep(delay.max(Duration::from_secs(4))).await;
            loop {
                let dir = root.clone();
                let remaining = tokio::task::spawn_blocking(move || {
                    let Some(dir) = dir else {
                        return Duration::ZERO;
                    };
                    let delay = next_attempt(&dir);
                    if delay.is_zero() {
                        // Do not retry on every restart after a rate limit.
                        let _ = bun_transfer::write_file_atomic(&dir.join(ATTEMPT), b"");
                    }
                    delay
                })
                .await
                .unwrap_or(DAY);
                if remaining.is_zero() {
                    if db.download(root.clone(), proxy).await.is_err() {
                        eprintln!("Bun: phishing update failed; keeping previous list");
                    }
                    tokio::time::sleep(DAY).await;
                } else {
                    tokio::time::sleep(remaining).await;
                }
            }
        });
    }

    pub async fn check_prefix(&self, site: &str, proxy: Option<u16>) -> Result<bool> {
        let hash = domain_hash(site).context("No active website")?;
        let prefix: [u8; 4] = hash[..4].try_into().unwrap();
        let mut cache = self.lookup.lock().await;
        cache.retain(|row| row.until > Instant::now());
        if let Some(row) = cache.iter().find(|row| row.prefix == prefix) {
            return Ok(row.matches.contains(&hash));
        }
        let api =
            std::env::var("BUN_SAFE_BROWSING_KEY").context("Safe Browsing API key unavailable")?;
        let reply = client(proxy)?
            .get(lookup_url(&hash))
            .header("X-Goog-Api-Key", api)
            .send()
            .await
            .map_err(|_| anyhow!("Lookup failed"))?;
        let json: serde_json::Value = serde_json::from_slice(&limited(reply, 512 * 1024).await?)?;
        let seconds = json["cacheDuration"]
            .as_str()
            .and_then(|v| v.strip_suffix('s'))
            .and_then(|v| v.parse::<f64>().ok())
            .context("Missing lookup lifetime")?;
        ensure!(
            (0.0..=604800.0).contains(&seconds),
            "Invalid cache lifetime"
        );
        let mut matches = Vec::new();
        for item in json["fullHashes"].as_array().into_iter().flatten() {
            let social = item["fullHashDetails"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|d| {
                    d["threatType"] == "SOCIAL_ENGINEERING"
                        && d["attributes"].as_array().is_none_or(Vec::is_empty)
                });
            if social {
                let full: Hash = STANDARD
                    .decode(item["fullHash"].as_str().context("Missing hash")?)?
                    .try_into()
                    .map_err(|_| anyhow!("Bad hash"))?;
                if full[..4] == prefix {
                    matches.push(full);
                }
            }
        }
        let found = matches.contains(&hash);
        if cache.len() >= 256 {
            cache.remove(0);
        }
        cache.push(Cached {
            prefix,
            until: Instant::now() + Duration::from_secs_f64(seconds),
            matches,
        });
        Ok(found)
    }
}

fn next_attempt(root: &Path) -> Duration {
    std::fs::metadata(root.join(ATTEMPT))
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|stamp| stamp.elapsed().ok())
        .map_or(Duration::ZERO, |elapsed| DAY.saturating_sub(elapsed))
}

fn client(proxy: Option<u16>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .timeout(Duration::from_secs(90))
        .redirect(reqwest::redirect::Policy::none());
    if let Some(port) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}"))?);
    }
    Ok(builder.build()?)
}

async fn limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Source returned an error"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| anyhow!("Read failed"))? {
        ensure!(chunk.len() <= limit - bytes.len(), "Response too large");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIST:&[u8]=b"phish_id,url,verified,online\n1,https://Bad.EXAMPLE/,yes,yes\n2,https://bad.example/,yes,yes\n3,https://old.example,no,yes\n4,https://shared.example/form?id=12,yes,yes\n";

    #[test]
    fn feed_only_accepts_the_signed_distribution_path() {
        let cdn = "https://cdn.phishtank.com/datadumps/verified_online.csv.gz?Signature=fixture";
        assert!(feed_redirect(cdn).is_ok());
        for value in [
            "http://cdn.phishtank.com",
            "https://cdn.phishtank.com.invalid",
            "https://cdn.phishtank.com:8080",
            "https://secret@cdn.phishtank.com",
        ] {
            assert!(feed_redirect(&cdn.replace("https://cdn.phishtank.com", value)).is_err());
        }
        assert!(feed_redirect(&cdn.replace("verified_online", "other")).is_err());
    }

    #[tokio::test]
    #[ignore = "explicit network check against the live, rate-limited PhishTank feed"]
    async fn live_feed() {
        let db = Database::default();
        db.download(None, None).await.unwrap();
        assert!(db.len() > 0);
        eprintln!("Verified PhishTank entries: {}", db.len());
    }

    #[test]
    fn offline_refresh_is_atomic_and_uses_full_hash_after_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::default();
        db.update(Some(dir.path()), LIST).unwrap();
        assert!(db.blocked("http://bad.example.:8080/other"));
        assert!(!db.blocked("https://bad.example.test/"));
        assert!(!db.blocked("https://old.example/"));
        assert!(db.blocked("https://shared.example/form?id=12#anchor"));
        assert!(!db.blocked("https://shared.example/form?id=13"));
        assert!(db.update(Some(dir.path()), b"<html>check</html>").is_err());
        let other = Database::default();
        assert!(other.load(dir.path()).is_ok());
        assert!(other.blocked("https://bad.example/"));
        assert_eq!(other.len(), 2);
        let mut collision = domain_hash("https://bad.example/").unwrap();
        collision[31] ^= 1;
        assert!(!other.contains(&collision));
        let stored = std::fs::read(dir.path().join(CACHE)).unwrap();
        assert!(!stored.windows(7).any(|s| s == b"example"));
        std::fs::write(dir.path().join(CACHE), [0; 64]).unwrap();
        assert!(other.load(dir.path()).is_err());
        assert!(other.blocked("https://bad.example/"));
        assert!(next_attempt(dir.path()).is_zero());
        std::fs::write(dir.path().join(ATTEMPT), []).unwrap();
        assert!(next_attempt(dir.path()) > DAY - Duration::from_secs(30));
    }

    #[test]
    fn online_query_contains_only_four_bytes() {
        let hash = domain_hash("https://test.example/sensitive?q=password").unwrap();
        let url = lookup_url(&hash);
        assert_eq!(url.query_pairs().count(), 1);
        let (_, prefix) = url.query_pairs().next().unwrap();
        assert_eq!(STANDARD.decode(prefix.as_bytes()).unwrap(), hash[..4]);
    }
}
