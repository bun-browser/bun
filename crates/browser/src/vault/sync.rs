//! One immutable ID per login. Deletions win over stale copies; a concurrent
//! upload fails its precondition and is merged on the next explicit sync.
use super::*;
use reqwest::{header, StatusCode};
use ring::hmac;
use url::{Host, Url};

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_LOGINS: usize = 20_000;
const MAX_REMOVED: usize = 100_000;
const OVERHEAD: usize = 24 + 16; // XChaCha20 nonce and Poly1305 tag
const DESTINATION: &[u8] = b"bun-vault/v1/destination";
pub(crate) const OFFICIAL: Option<&str> = option_env!("BUN_SYNC_URL");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub(crate) enum Target {
    #[default]
    Off,
    Bun,
    Custom,
    Lan,
}

impl Target {
    fn endpoint(self, server: &str) -> Result<Url> {
        let value = match self {
            Self::Off => bail!("Sync disabled"),
            Self::Bun => OFFICIAL.context("Official endpoint unavailable in this build")?,
            _ => server,
        };
        let url = Url::parse(value).map_err(|_| anyhow!("Invalid server address"))?;
        ensure!(
            url.password().is_none()
                && url.username().is_empty()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.path() == "/"
                && url.host().is_some(),
            "Specify a server origin without credentials or path"
        );
        if self == Self::Lan {
            let local = match url.host() {
                Some(Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback(),
                Some(Host::Ipv6(ip)) => ip.is_unique_local() || ip.is_loopback(),
                _ => false,
            };
            ensure!(
                local && matches!(url.scheme(), "http" | "https"),
                "LAN requires a literal private IP address"
            );
        } else {
            ensure!(url.scheme() == "https", "HTTPS required");
        }
        Ok(url)
    }
}

pub(crate) fn new_code() -> Result<Zeroizing<String>> {
    let mut raw = Zeroizing::new([0; 32]);
    SystemRandom::new()
        .fill(raw.as_mut())
        .map_err(|_| anyhow!("Randomness unavailable"))?;
    Ok(Zeroizing::new(bun_transfer::to_hex(raw.as_ref())))
}

struct Owner {
    name: String,
    key: Key,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Snapshot {
    logins: Vec<(Id, Login)>,
    removed: Vec<Id>,
}

impl Owner {
    fn new(code: &str) -> Result<Self> {
        ensure!(
            code.len() == 64 && code.bytes().all(|c| c.is_ascii_hexdigit()),
            "Use the 64-character device pairing code"
        );
        let secret = Zeroizing::new(bun_transfer::from_hex(code).context("Invalid pairing code")?);
        let h = hmac::Key::new(hmac::HMAC_SHA256, &secret);
        let name = bun_transfer::to_hex(hmac::sign(&h, b"bun-sync/v1/object").as_ref());
        let mut key = Zeroizing::new([0; 32]);
        key.copy_from_slice(hmac::sign(&h, b"bun-sync/v1/content").as_ref());
        Ok(Self { name, key })
    }

    fn pack(&self, data: &Snapshot) -> Result<Vec<u8>> {
        ensure!(
            data.logins.len() <= MAX_LOGINS && data.removed.len() <= MAX_REMOVED,
            "Sync entry limit exceeded"
        );
        let bytes = Zeroizing::new(serde_json::to_vec(data)?);
        ensure!(bytes.len() <= LIMIT - OVERHEAD, "Sync size limit exceeded");
        seal(&self.key, self.name.as_bytes(), &bytes).map_err(crypto)
    }

    fn unpack(&self, data: &[u8]) -> Result<Snapshot> {
        let bytes = unseal(&self.key, self.name.as_bytes(), data).map_err(crypto)?;
        let snapshot: Snapshot =
            serde_json::from_slice(&bytes).map_err(|_| anyhow!("Invalid sync payload"))?;
        ensure!(
            snapshot.logins.len() <= MAX_LOGINS && snapshot.removed.len() <= MAX_REMOVED,
            "Sync entry limit exceeded"
        );
        Ok(snapshot)
    }
}

impl Vault {
    pub fn restore(&self, password: &str, code: &str, bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() <= LIMIT, "Archive exceeds 16 MiB");
        self.reauthenticate(password)?;
        let mut snapshot = Owner::new(code)?.unpack(bytes)?;
        // A recovery file may add logins, never delete local ones.
        snapshot.removed.clear();
        self.merge(snapshot)
    }

    pub fn destination(&self) -> Result<(Target, String)> {
        self.access(|key, db| {
            let data: Option<Vec<u8>> = db
                .query_row("SELECT encrypted FROM destination WHERE id=1", [], |row| {
                    row.get(0)
                })
                .optional()?;
            let Some(data) = data else {
                return Ok((Target::Off, String::new()));
            };
            let plain = unseal(key, DESTINATION, &data).map_err(crypto)?;
            Ok(serde_json::from_slice(&plain)?)
        })
    }

    pub fn set_destination(&self, target: Target, server: &str) -> Result<()> {
        let value = if target == Target::Off {
            String::new()
        } else {
            target.endpoint(server)?.to_string()
        };
        self.access(|key, db| {
            let encrypted =
                seal(key, DESTINATION, &serde_json::to_vec(&(target, value))?).map_err(crypto)?;
            db.execute(
                "INSERT OR REPLACE INTO destination VALUES (1,?1)",
                [encrypted],
            )?;
            Ok(())
        })
    }

    pub(super) fn outgoing(key: &Key, db: &Connection) -> Result<Vec<(Id, Login)>> {
        // SQLite can measure BLOBs without reading their contents. Bound the
        // plaintext before collecting records, then check the full wire size in pack.
        let (count, bytes, removed): (i64, i64, i64) = db.query_row(
            "SELECT count(*), coalesce(sum(max(length(encrypted)-?1, 0)), 0),
                    (SELECT count(*) FROM removed) FROM logins WHERE local=0",
            [OVERHEAD as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        ensure!(
            count <= MAX_LOGINS as i64 && removed <= MAX_REMOVED as i64,
            "Sync entry limit exceeded"
        );
        ensure!(
            bytes <= (LIMIT - OVERHEAD) as i64,
            "Sync size limit exceeded"
        );
        let mut items = Vec::with_capacity(count as usize);
        let mut stmt = db.prepare("SELECT id,encrypted FROM logins WHERE local=0")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            items.push((id, decode(key, &id, false, row.get_ref(1)?.as_blob()?)?));
        }
        Ok(items)
    }

    fn snapshot(&self) -> Result<Snapshot> {
        // Read records and deletion markers at the same database revision.
        self.access(|key, db| {
            let logins = Self::outgoing(key, db)?;
            let mut query = db.prepare("SELECT id FROM removed")?;
            let removed = query
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Snapshot { logins, removed })
        })
    }

    fn merge(&self, remote: Snapshot) -> Result<()> {
        self.access(|key, tx| {
            for id in remote.removed {
                tx.execute("INSERT OR IGNORE INTO removed VALUES(?1)", [id])?;
                tx.execute("DELETE FROM logins WHERE id=?1 AND local=0", [id])?;
            }
            let mut known = tx.prepare(
                "SELECT EXISTS(SELECT 1 FROM removed WHERE id=?1
                               UNION ALL SELECT 1 FROM logins WHERE id=?1)",
            )?;
            for (id, login) in remote.logins {
                if !known.query_row([id], |r| r.get::<_, bool>(0))? {
                    let checked = Login::new(&login.origin, &login.username, &login.password)?;
                    Self::insert(tx, key, id, &checked, false)?;
                }
            }
            Ok(())
        })
    }

    pub async fn sync(
        self: Arc<Self>,
        code: Zeroizing<String>,
        password: Zeroizing<String>,
        proxy: Option<u16>,
    ) -> Result<()> {
        let expected = self.session().generation;
        let vault = self.clone();
        let (target, server) = tokio::task::spawn_blocking(move || {
            vault.reauthenticate(&password)?;
            vault.destination()
        })
        .await??;
        let owner = Owner::new(&code)?;
        drop(code);
        ensure!(self.generation() == expected, "Sync cancelled");
        let mut url = target.endpoint(&server)?;
        url.set_path(&format!("/v1/{}", owner.name));
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30));
        if let Some(port) = proxy.filter(|_| target != Target::Lan) {
            builder = builder.proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}"))?);
        }
        let client = builder.build()?;
        let mut response = client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| anyhow!("Sync server unavailable"))?;
        let mut data = Vec::new();
        let mut upload = client.put(url);
        if response.status() == StatusCode::NOT_FOUND {
            upload = upload.header(header::IF_NONE_MATCH, "*");
        } else {
            ensure!(response.status() == StatusCode::OK, "Sync download refused");
            let etag = response
                .headers()
                .get(header::ETAG)
                .context("Sync server requires ETag support")?;
            upload = upload.header(header::IF_MATCH, etag.clone());
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| anyhow!("Sync read failed"))?
            {
                ensure!(
                    chunk.len() <= LIMIT - data.len(),
                    "Sync size limit exceeded"
                );
                data.extend_from_slice(&chunk);
            }
            ensure!(!data.is_empty(), "Missing encrypted content");
        }
        let vault = self.clone();
        let encrypted = tokio::task::spawn_blocking(move || -> Result<_> {
            ensure!(vault.session().generation == expected, "Sync cancelled");
            ensure!(
                vault.destination()? == (target, server),
                "Sync settings changed"
            );
            if !data.is_empty() {
                vault.merge(owner.unpack(&data)?)?;
            }
            owner.pack(&vault.snapshot()?)
        })
        .await??;
        ensure!(self.session().generation == expected, "Sync cancelled");
        let response = upload
            .body(encrypted)
            .send()
            .await
            .map_err(|_| anyhow!("Sync upload failed"))?;
        ensure!(
            response.status().is_success(),
            "Sync conflict or rejected upload. Sync again."
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lan_round_trip_requires_reauthentication_and_never_uploads_local_logins() {
        use axum::{body::Bytes, response::IntoResponse, routing::get, Router};
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", socket.local_addr().unwrap());
        let storage = Arc::new(Mutex::new(Vec::<u8>::new()));
        let read = storage.clone();
        let write = storage.clone();
        let app = Router::new().route(
            "/v1/{id}",
            get(move || async move {
                let data = read.lock().unwrap().clone();
                if data.is_empty() {
                    StatusCode::NOT_FOUND.into_response()
                } else {
                    ([(header::ETAG, "\"one\"")], data).into_response()
                }
            })
            .put(move |body: Bytes| async move {
                *write.lock().unwrap() = body.to_vec();
                StatusCode::NO_CONTENT
            }),
        );
        let task = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        let root = tempfile::tempdir().unwrap();
        let vault = Arc::new(Vault::new(root.path()));
        let master = "correct master passphrase";
        vault.configure(Mode::Password, master).unwrap();
        vault.unlock(master).unwrap();
        let code = new_code().unwrap();
        let sync = |password: &str| {
            vault
                .clone()
                .sync(code.clone(), Zeroizing::new(password.to_string()), None)
        };
        assert!(sync(master).await.is_err());
        vault.set_destination(Target::Lan, &url).unwrap();
        assert!(!std::fs::read(root.path().join(FILE))
            .unwrap()
            .windows(url.len())
            .any(|s| s == url.as_bytes()));
        let shared = vault
            .save(Login::new("https://shared.example/", "name", "shared password").unwrap())
            .unwrap();
        vault
            .import(b"url,username,password\nhttps://local.example,local,confidential\n")
            .unwrap();
        assert!(sync("wrong").await.is_err());
        assert!(storage.lock().unwrap().is_empty());
        sync(master).await.unwrap();
        let data = storage.lock().unwrap().clone();
        assert!(!data.windows(7).any(|s| s == b"example"));
        let owner = Owner::new(&code).unwrap();
        let snapshot = owner.unpack(&data).unwrap();
        assert_eq!(snapshot.logins.len(), 1);
        assert_eq!(snapshot.logins[0].1.origin, "https://shared.example");
        sync(master).await.unwrap();
        storage.lock().unwrap()[0] ^= 1;
        let damaged = storage.lock().unwrap().clone();
        assert!(sync(master).await.is_err());
        assert_eq!(*storage.lock().unwrap(), damaged);
        // Build a sealed recovery package through internal sync structures:
        // the production API can restore such files but can no longer create them.
        let restored_id = [7u8; 16];
        let archive = owner
            .pack(&Snapshot {
                logins: vec![(
                    restored_id,
                    Login::new("https://restored.example/", "name", "restored password").unwrap(),
                )],
                removed: vec![shared],
            })
            .unwrap();
        assert!(!archive.windows(8).any(|s| s == b"restored"));
        let package_owner = Owner::new(&code).unwrap();
        let package = package_owner.unpack(&archive).unwrap();
        assert_eq!(package.logins.len(), 1);
        assert_eq!(package.removed, vec![shared]);
        assert!(vault.restore("bad", &code, &archive).is_err());
        assert!(vault
            .restore(master, &new_code().unwrap(), &archive)
            .is_err());
        assert!(vault.restore(master, &code, &damaged).is_err());
        vault.restore(master, &code, &archive).unwrap();
        let items = vault.list(0).unwrap();
        assert_eq!(items.len(), 3);
        assert!(
            items.iter().any(|(id, _)| *id == shared),
            "restore ignored a deletion marker"
        );
        assert!(items.iter().any(|(id, _)| *id == restored_id));
        let restored = vault.reveal(&restored_id, master).unwrap();
        assert_eq!(restored.origin, "https://restored.example");
        assert_eq!(restored.password, "restored password");
        let outgoing = vault.access(Vault::outgoing).unwrap();
        assert_eq!(outgoing.len(), 2);
        assert!(outgoing
            .iter()
            .all(|(_, login)| login.origin != "https://local.example"));
        vault.restore(master, &code, &archive).unwrap();
        assert_eq!(vault.list(0).unwrap().len(), 3);
        assert_eq!(vault.access(Vault::outgoing).unwrap().len(), 2);
        task.abort();
    }

    #[test]
    fn lan_is_literal_private_only_and_server_requires_tls() {
        assert!(Target::Lan.endpoint("https://example.test/").is_err());
        assert!(Target::Lan.endpoint("http://8.8.8.8/").is_err());
        assert!(Target::Lan.endpoint("http://192.168.0.2:8080/").is_ok());
        assert!(Target::Custom.endpoint("http://example.test/").is_err());
        assert!(Target::Custom
            .endpoint("https://user:pw@example.test")
            .is_err());
        assert!(Target::Off.endpoint("https://example.test").is_err());
    }

    #[test]
    fn ciphertext_is_owner_bound_and_merge_is_idempotent() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = Vault::new(a.path());
        let second = Vault::new(b.path());
        for vault in [&first, &second] {
            vault
                .configure(Mode::Password, "test owner password")
                .unwrap();
            vault.unlock("test owner password").unwrap();
        }
        let id = first
            .save(Login::new("https://first.test", "abc", "fixture secret").unwrap())
            .unwrap();
        first
            .import(b"url,username,password\nhttps://local.test,a,private\n")
            .unwrap();
        let code = new_code().unwrap();
        let owner = Owner::new(&code).unwrap();
        let blob = owner.pack(&first.snapshot().unwrap()).unwrap();
        assert!(!blob.windows(7).any(|s| s == b"fixture"));
        assert!(Owner::new(&new_code().unwrap())
            .unwrap()
            .unpack(&blob)
            .is_err());
        for _ in 0..2 {
            second.merge(owner.unpack(&blob).unwrap()).unwrap();
        }
        assert_eq!(second.list(0).unwrap().len(), 1);
        first.delete(&id).unwrap();
        second.merge(first.snapshot().unwrap()).unwrap();
        assert!(second.list(0).unwrap().is_empty());
        second.merge(owner.unpack(&blob).unwrap()).unwrap();
        assert!(
            second.list(0).unwrap().is_empty(),
            "a stale sync restored a deletion"
        );
    }

    #[test]
    fn sync_limit_is_checked_before_collecting_or_decrypting_rows() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault
            .configure(Mode::Password, "test owner password")
            .unwrap();
        vault.unlock("test owner password").unwrap();
        // Simulate an oversized vault without creating thousands of logins.
        let db = vault.open().unwrap();
        db.execute(
            "INSERT INTO logins VALUES (randomblob(16), 0, zeroblob(?1))",
            [(LIMIT + OVERHEAD + 1) as i64],
        )
        .unwrap();
        assert_eq!(
            vault.snapshot().err().unwrap().to_string(),
            "Sync size limit exceeded"
        );
        db.execute("UPDATE logins SET local=1", []).unwrap();
        assert!(vault.snapshot().unwrap().logins.is_empty());
    }
}
