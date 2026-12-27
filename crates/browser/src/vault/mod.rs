//! Accessible only from the trusted settings panel. Never register a vault
//! operation with the automation channel, extension API or a page WebView.
use anyhow::{anyhow, bail, ensure, Context, Result};
use bun_transfer::{password_key, seal, unseal};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

mod import;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
pub(crate) mod os;
pub(crate) mod sync;
pub(crate) use import::{CsvEncoding, ImportReport};

const FILE: &str = "vault.sqlite3";
const TIMEOUT: Duration = Duration::from_secs(300);
const WRAP: &[u8] = b"bun-vault/v1/password";
type Key = Zeroizing<[u8; 32]>;
type Bytes = Zeroizing<Vec<u8>>;
pub(crate) type Id = [u8; 16];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Mode {
    Disabled = 0,
    Normal = 1,
    Strong = 2,
    Password = 3,
}

impl Mode {
    fn parse(value: u8) -> Result<Self> {
        match value {
            0 => Ok(Self::Disabled),
            1 => Ok(Self::Normal),
            2 => Ok(Self::Strong),
            3 => Ok(Self::Password),
            _ => bail!("Unknown vault format"),
        }
    }
}

#[derive(Zeroize, ZeroizeOnDrop, serde::Serialize, serde::Deserialize)]
pub(crate) struct Login {
    pub origin: String,
    pub username: String,
    pub password: String,
}

impl Login {
    pub fn new(site: &str, user: &str, password: &str) -> Result<Self> {
        ensure!(
            !password.is_empty()
                && password.len() < 16384
                && user.len() < 4096
                && site.len() < 8192,
            "Invalid login"
        );
        let url = url::Url::parse(site).map_err(|_| anyhow!("Invalid website"))?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none(),
            "Expected an HTTP(S) website"
        );
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            username: user.into(),
            password: password.into(),
        })
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut value = [0; N];
    SystemRandom::new()
        .fill(&mut value)
        .map_err(|_| anyhow!("Secure randomness unavailable"))?;
    Ok(value)
}

#[derive(Default)]
struct Session {
    unlocked: Option<(Arc<Key>, Instant)>,
    generation: u64,
}

impl Session {
    fn lock(&mut self) {
        self.unlocked = None;
        self.generation = self.generation.wrapping_add(1);
    }

    fn expire(&mut self, now: Instant) {
        if self
            .unlocked
            .as_ref()
            .is_some_and(|(_, ts)| now.saturating_duration_since(*ts) >= TIMEOUT)
        {
            self.lock();
        }
    }
}

pub(crate) struct Vault {
    path: PathBuf,
    session: Mutex<Session>,
    locked: tokio::sync::watch::Sender<()>,
    #[cfg(windows)]
    window: std::sync::OnceLock<isize>,
    #[cfg(target_os = "linux")]
    subscriptions: std::sync::OnceLock<os::Subscriptions>,
}

fn crypto(_: String) -> anyhow::Error {
    anyhow!("Authentication failed or the vault is damaged")
}

impl Vault {
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join(FILE),
            session: Mutex::default(),
            locked: Default::default(),
            #[cfg(windows)]
            window: Default::default(),
            #[cfg(target_os = "linux")]
            subscriptions: Default::default(),
        }
    }

    fn session(&self) -> std::sync::MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn lock(&self) {
        self.session().lock();
        self.locked.send_replace(());
    }

    pub fn locks(&self) -> tokio::sync::watch::Receiver<()> {
        self.locked.subscribe()
    }

    pub fn expire(&self, now: Instant) -> bool {
        let mut session = self.session();
        session.expire(now);
        session.unlocked.is_none()
    }

    fn access<T>(&self, action: impl FnOnce(&Key, &Connection) -> Result<T>) -> Result<T> {
        // Do the expensive part without the session mutex. Only the final
        // generation check and commit need to be atomic with respect to lock.
        let (key, generation) = {
            let mut session = self.session();
            session.expire(Instant::now());
            (
                session.unlocked.as_ref().context("Vault locked")?.0.clone(),
                session.generation,
            )
        };
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another window may have disabled or replaced the vault since unlock.
        let (mode, proof) = tx
            .query_row(
                "SELECT mode,proof FROM vault WHERE id=1 AND disabled=0",
                [],
                |row| Ok((row.get::<_, u8>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?
            .context("Vault disabled")?;
        ensure!(
            unseal(&key, &[mode], &proof).map_err(crypto)?.as_slice() == b"bun-vault/v1",
            "Vault changed"
        );
        let result = action(&key, &tx)?;
        {
            let mut session = self.session();
            let now = Instant::now();
            session.expire(now);
            ensure!(generation == session.generation, "Vault locked");
            let unlocked = session.unlocked.as_mut().context("Vault locked")?;
            tx.commit()?;
            unlocked.1 = now;
        }
        Ok(result)
    }

    fn open(&self) -> Result<Connection> {
        let db = Connection::open(&self.path)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;
            CREATE TABLE IF NOT EXISTS vault(id INTEGER PRIMARY KEY CHECK(id=1), mode INTEGER NOT NULL,
                salt BLOB NOT NULL, envelope BLOB NOT NULL, proof BLOB NOT NULL, disabled INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS logins(id BLOB PRIMARY KEY, local INTEGER NOT NULL, encrypted BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS removed(id BLOB PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS destination(id INTEGER PRIMARY KEY CHECK(id=1), encrypted BLOB NOT NULL);")?;
        Ok(db)
    }

    /// Delete encrypted records in place, even if the vault was never
    /// unlocked this session. Keep its protection settings and keys.
    pub(crate) fn clear_logins(&self) -> Result<()> {
        if self.path.try_exists()? {
            self.lock();
            let db = self.open()?;
            if db.execute("DELETE FROM logins", [])? > 0 {
                crate::profile::compact(&db)?;
            }
        }
        Ok(())
    }

    pub fn mode(&self) -> Result<(Mode, bool)> {
        if !self.path.try_exists()? {
            return Ok((Mode::Disabled, true));
        }
        let (value, disabled) = self
            .open()?
            .query_row("SELECT mode,disabled FROM vault WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .unwrap_or((0, true));
        Ok((Mode::parse(value)?, disabled))
    }

    #[cfg(test)]
    fn configure(&self, mode: Mode, password: &str) -> Result<()> {
        self.configure_at(mode, password, self.generation())
    }

    pub fn configure_at(&self, mode: Mode, password: &str, expected: u64) -> Result<()> {
        let generation = {
            let mut session = self.session();
            ensure!(
                session.generation == expected,
                "Protection change cancelled"
            );
            session.lock();
            session.generation
        };
        self.locked.send_replace(());
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if mode == Mode::Disabled {
            tx.execute("UPDATE vault SET disabled=1 WHERE id=1", [])?;
            let session = self.session();
            ensure!(
                session.generation == generation,
                "Protection change cancelled"
            );
            return Ok(tx.commit()?);
        }
        let populated: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM logins)", [], |r| r.get(0))?;
        ensure!(
            !populated,
            "Vault contains logins. Unlock with the original protection and remove them before changing mode."
        );
        let salt = random::<16>()?;
        let mut key = Zeroizing::new([0; 32]);
        SystemRandom::new()
            .fill(key.as_mut())
            .map_err(|_| anyhow!("Secure randomness unavailable"))?;
        let mut payload = Zeroizing::new(key.to_vec());
        if mode != Mode::Normal {
            ensure!(
                password.chars().count() >= 12,
                "Use a master password of at least 12 characters"
            );
            let derived = password_key(password, &salt).map_err(crypto)?;
            payload = Zeroizing::new(seal(&derived, WRAP, &payload).map_err(crypto)?);
        }
        let proof = seal(&key, &[mode as u8], b"bun-vault/v1").map_err(crypto)?;
        let envelope = match mode {
            Mode::Password => payload,
            #[cfg(any(windows, target_os = "linux"))]
            Mode::Normal | Mode::Strong => Zeroizing::new(os::protect(&salt, &payload)?),
            _ => bail!("Vault disabled"),
        };
        tx.execute(
            "INSERT OR REPLACE INTO vault VALUES(1,?1,?2,?3,?4,0)",
            params![mode as u8, salt, envelope.as_slice(), proof],
        )?;
        tx.execute("DELETE FROM destination", [])?;
        // An OS prompt or a password derivation may outlive the settings panel.
        let session = self.session();
        ensure!(
            session.generation == generation,
            "Protection change cancelled"
        );
        tx.commit()?;
        Ok(())
    }

    fn reauthenticate(&self, password: &str) -> Result<Key> {
        let generation = {
            let mut session = self.session();
            session.expire(Instant::now());
            ensure!(session.unlocked.is_some(), "Vault locked");
            session.generation
        };
        let key = self.authenticate(password, true, false)?;
        let mut session = self.session();
        session.expire(Instant::now());
        ensure!(session.generation == generation, "Vault locked");
        Ok(key)
    }

    fn authenticate(&self, password: &str, viewing: bool, enabling: bool) -> Result<Key> {
        let db = self.open()?;
        let (mode, salt, blob, proof, disabled) = db.query_row(
            "SELECT mode,salt,envelope,proof,disabled FROM vault WHERE id=1",
            [],
            |r| {
                Ok((
                    r.get::<_, u8>(0)?,
                    r.get::<_, Id>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                    r.get::<_, bool>(4)?,
                ))
            },
        )?;
        let mode = Mode::parse(mode)?;
        ensure!(
            mode != Mode::Disabled && (!disabled || enabling),
            "Vault disabled"
        );
        let mut payload = match (mode, viewing) {
            (Mode::Password, _) => Zeroizing::new(blob),
            #[cfg(any(windows, target_os = "linux"))]
            (Mode::Normal | Mode::Strong, _) => {
                if viewing && mode == Mode::Normal {
                    os::verify(self)?;
                }
                os::unprotect(&salt, &blob)?
            }
            _ => bail!("Vault disabled"),
        };
        if mode != Mode::Normal {
            ensure!(!password.is_empty(), "Master password required");
            let derived = password_key(password, &salt).map_err(crypto)?;
            payload = unseal(&derived, WRAP, &payload).map_err(crypto)?;
        }
        ensure!(payload.len() == 32, "Invalid key");
        let mut key = Zeroizing::new([0; 32]);
        key.copy_from_slice(&payload);
        ensure!(
            unseal(&key, &[mode as u8], &proof)
                .map_err(crypto)?
                .as_slice()
                == b"bun-vault/v1",
            "Invalid vault"
        );
        Ok(key)
    }

    pub fn generation(&self) -> u64 {
        self.session().generation
    }

    #[cfg(test)]
    fn unlock(&self, password: &str) -> Result<()> {
        self.unlock_at(password, false, self.generation())
    }

    pub fn unlock_at(&self, password: &str, enable: bool, generation: u64) -> Result<()> {
        ensure!(self.generation() == generation, "Unlock cancelled");
        let key = self.authenticate(password, false, enable)?;
        if !enable {
            let mut session = self.session();
            ensure!(session.generation == generation, "Unlock cancelled");
            session.unlocked = Some((Arc::new(key), Instant::now()));
            return Ok(());
        }
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (mode, proof) = tx.query_row(
            "SELECT mode,proof FROM vault WHERE id=1 AND disabled=1",
            [],
            |r| Ok((r.get::<_, u8>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )?;
        ensure!(
            unseal(&key, &[mode], &proof).map_err(crypto)?.as_slice() == b"bun-vault/v1",
            "Vault changed"
        );
        tx.execute("UPDATE vault SET disabled=0 WHERE id=1", [])?;
        let mut session = self.session();
        ensure!(session.generation == generation, "Unlock cancelled");
        tx.commit()?;
        session.unlocked = Some((Arc::new(key), Instant::now()));
        Ok(())
    }

    fn insert(db: &Connection, key: &Key, id: Id, login: &Login, local: bool) -> Result<()> {
        let plaintext = Zeroizing::new(serde_json::to_vec(login)?);
        let encrypted = seal(key, &aad(&id, local), &plaintext).map_err(crypto)?;
        db.execute(
            "INSERT INTO logins VALUES(?1,?2,?3)",
            params![id, local, encrypted],
        )?;
        Ok(())
    }

    pub fn save(&self, login: Login) -> Result<Id> {
        self.access(|key, db| {
            let id = random()?;
            Self::insert(db, key, id, &login, false)?;
            Ok(id)
        })
    }

    pub fn delete(&self, id: &Id) -> Result<()> {
        self.access(|_, tx| {
            tx.execute(
                "INSERT OR IGNORE INTO removed SELECT id FROM logins WHERE id=?1 AND local=0",
                [id],
            )?;
            tx.execute("DELETE FROM logins WHERE id=?1", [id])?;
            Ok(())
        })
    }

    #[cfg(test)]
    fn import(&self, data: &[u8]) -> Result<ImportReport> {
        self.import_csv(data, CsvEncoding::Unicode)
    }

    pub fn import_csv(&self, data: &[u8], encoding: CsvEncoding) -> Result<ImportReport> {
        import::load(self, data, encoding)
    }

    pub fn list(&self, offset: usize) -> Result<Vec<(Id, String)>> {
        self.access(|key, db| {
            let mut items = Vec::new();
            let mut stmt = db.prepare(
                "SELECT id,local,encrypted FROM logins ORDER BY rowid DESC LIMIT 51 OFFSET ?1",
            )?;
            let mut rows = stmt.query([i64::try_from(offset)?])?;
            while let Some(row) = rows.next()? {
                let id = row.get(0)?;
                let login = decode(key, &id, row.get(1)?, row.get_ref(2)?.as_blob()?)?;
                items.push((id, format!("{} · {}", login.origin, login.username)));
            }
            Ok(items)
        })
    }

    pub fn reveal(&self, id: &Id, password: &str) -> Result<Login> {
        let fresh = self.reauthenticate(password)?;
        self.access(|_, db| {
            let (local, data) = db.query_row(
                "SELECT local,encrypted FROM logins WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)),
            )?;
            decode(&fresh, id, local, &data)
        })
    }
}

fn aad(id: &Id, local: bool) -> [u8; 17] {
    let mut bytes = [0; 17];
    bytes[..16].copy_from_slice(id);
    bytes[16] = local as u8;
    bytes
}

fn decode(key: &Key, id: &Id, local: bool, data: &[u8]) -> Result<Login> {
    let bytes = unseal(key, &aad(id, local), data).map_err(crypto)?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow!("Invalid encrypted record"))
}

#[cfg(test)]
mod tests {
    use super::*;
    const MASTER: &str = "a local test passphrase";

    #[test]
    fn exit_cleanup_works_while_locked_and_keeps_the_protection_mode() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.clear_logins().unwrap();
        assert!(!dir.path().join(FILE).exists());
        vault.configure(Mode::Password, MASTER).unwrap();
        vault.unlock(MASTER).unwrap();
        vault
            .save(Login::new("https://example.test", "user", "fixture").unwrap())
            .unwrap();
        let large = "x".repeat(12_000);
        vault
            .save(Login::new("https://example.test", "another", &large).unwrap())
            .unwrap();
        let before = vault.path.metadata().unwrap().len();
        vault.lock();
        vault.clear_logins().unwrap();
        assert!(vault.path.metadata().unwrap().len() < before);
        assert_eq!(vault.mode().unwrap().0, Mode::Password);
        vault.unlock(MASTER).unwrap();
        assert!(vault.list(0).unwrap().is_empty());
    }

    #[test]
    fn no_plaintext_or_silent_fallback_and_lock_at_five_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        assert!(vault.unlock(MASTER).is_err());
        vault.configure(Mode::Password, MASTER).unwrap();
        assert!(vault.unlock("incorrect").is_err());
        vault.unlock(MASTER).unwrap();
        let id = vault
            .save(Login::new("https://example.test/private", "reader", "secret-marker").unwrap())
            .unwrap();
        assert!(vault.reveal(&id, "wrong passphrase").is_err());
        assert_eq!(vault.reveal(&id, MASTER).unwrap().password, "secret-marker");
        assert!(!vault.expire(Instant::now() + Duration::from_secs(299)));
        assert!(vault.expire(Instant::now() + Duration::from_secs(300)));
        assert!(vault.list(0).is_err());
        assert!(vault.configure(Mode::Normal, "").is_err());
        vault.unlock(MASTER).unwrap();
        vault.lock();
        assert!(vault.list(0).is_err());
        let bytes = std::fs::read(dir.path().join(FILE)).unwrap();
        for word in ["secret-marker", "example.test", "reader", MASTER] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()));
        }
    }

    #[test]
    fn importer_supports_quotes_and_never_syncs_imported_entries() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.configure(Mode::Password, MASTER).unwrap();
        vault.unlock(MASTER).unwrap();
        assert_eq!(vault.import(b"name,url,username,password,note\r\ntest,https://one.test/a,alice,\"a,\"\"b\",skipped\r\n").unwrap().imported,1);
        assert_eq!(vault.import(b"\"url\",\"username\",\"password\",\"httpRealm\"\nhttps://two.test,bob,\"new\nline\",\n").unwrap().imported,1);
        assert!(vault
            .import(b"url,password\nhttps://one.test,broken")
            .is_err());
        let partial = vault
            .import(b"url,username,password\nhttps://ok.test,a,b\nfile:///bad,a,b")
            .unwrap();
        assert_eq!(
            (partial.imported, partial.invalid_url, partial.skipped),
            (1, 1, 1)
        );
        let items = vault.list(0).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(vault.reveal(&items[2].0, MASTER).unwrap().password, "a,\"b");
        assert!(vault.access(Vault::outgoing).unwrap().is_empty());
        vault
            .open()
            .unwrap()
            .execute("UPDATE logins SET local=0", [])
            .unwrap();
        assert!(vault.access(Vault::outgoing).is_err());
    }

    #[test]
    fn disabled_and_in_flight_sessions_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.configure(Mode::Password, MASTER).unwrap();
        vault.unlock(MASTER).unwrap();
        let update = vault.access(|_, db| {
            db.execute("INSERT INTO removed VALUES(randomblob(16))", [])?;
            vault.lock();
            Ok(())
        });
        assert!(update.is_err());
        vault.unlock(MASTER).unwrap();
        assert_eq!(
            vault
                .open()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM removed", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        Vault::new(dir.path())
            .configure(Mode::Disabled, "")
            .unwrap();
        assert!(vault
            .save(Login::new("https://a.test", "test", "test").unwrap())
            .is_err());
        assert!(vault
            .unlock_at("wrong password", true, vault.generation())
            .is_err());
        assert!(vault.mode().unwrap().1);
        let pending = vault.generation();
        vault.lock();
        assert!(vault.unlock_at(MASTER, true, pending).is_err());
        assert!(vault.mode().unwrap().1);
        vault.unlock_at(MASTER, true, vault.generation()).unwrap();
        assert!(vault.list(0).unwrap().is_empty());
    }

    #[test]
    fn a_stale_settings_panel_cannot_replace_or_reopen_a_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        let old = vault.generation();
        vault.lock();
        assert!(vault.configure_at(Mode::Password, MASTER, old).is_err());
        assert!(!dir.path().join(FILE).exists());
        vault.configure(Mode::Password, MASTER).unwrap();
        vault.unlock(MASTER).unwrap();
        let old = vault.generation();
        vault.lock();
        assert!(vault.configure_at(Mode::Disabled, "", old).is_err());
        assert_eq!(vault.mode().unwrap(), (Mode::Password, false));
        assert!(vault.unlock_at(MASTER, false, old).is_err());
        assert!(vault.list(0).is_err());
    }

    #[test]
    fn locked_vault_rejects_reauthentication_before_opening_storage() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        assert!(vault.reveal(&[0; 16], MASTER).is_err());
        assert!(vault
            .restore(MASTER, &sync::new_code().unwrap(), b"")
            .is_err());
        assert!(!dir.path().join(FILE).exists());
    }
}
