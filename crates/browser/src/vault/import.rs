//! Tolerant CSV import for Chrome/Edge/Opera and Firefox/Zen exports.
//! Parser errors never contain CSV data, and decoded/unescaped buffers are
//! zeroized before reuse. Imported records stay local and never sync.
use super::*;
use ring::digest::{Context, SHA256};
use std::collections::HashSet;
use zeroize::{Zeroize, Zeroizing};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMPORT: usize = 20_000;
const MAX_ROW_BYTES: usize = 1024 * 1024;
const MAX_FIELDS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CsvEncoding {
    Unicode,
    Cyrillic,
    Western,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImportReport {
    pub imported: usize,
    pub skipped: usize,
    pub malformed: usize,
    pub empty_url: usize,
    pub empty_password: usize,
    pub invalid_url: usize,
    pub too_long: usize,
    pub duplicate_file: usize,
    pub duplicate_vault: usize,
    pub limit: usize,
}

enum SkipReason {
    Malformed,
    EmptyUrl,
    EmptyPassword,
    InvalidUrl,
    TooLong,
    DuplicateFile,
    DuplicateVault,
    Limit,
}

impl ImportReport {
    fn skip(&mut self, reason: SkipReason) {
        self.skipped += 1;
        match reason {
            SkipReason::Malformed => self.malformed += 1,
            SkipReason::EmptyUrl => self.empty_url += 1,
            SkipReason::EmptyPassword => self.empty_password += 1,
            SkipReason::InvalidUrl => self.invalid_url += 1,
            SkipReason::TooLong => self.too_long += 1,
            SkipReason::DuplicateFile => self.duplicate_file += 1,
            SkipReason::DuplicateVault => self.duplicate_vault += 1,
            SkipReason::Limit => self.limit += 1,
        }
    }
}

#[derive(Clone, Copy)]
struct Columns {
    url: usize,
    username: usize,
    password: usize,
    len: usize,
}

impl Columns {
    fn parse(fields: &[&str]) -> Option<Self> {
        let names: Vec<_> = fields.iter().map(|field| normalize_header(field)).collect();
        let index = |aliases: &[&str]| {
            let mut matches = names
                .iter()
                .enumerate()
                .filter(|(_, s)| aliases.contains(&s.as_str()));
            let (index, _) = matches.next()?;
            matches.next().is_none().then_some(index)
        };
        Some(Self {
            url: index(&["url", "website", "origin", "origin_url"])?,
            username: index(&["username", "user name", "login"])?,
            password: index(&["password"])?,
            len: fields.len(),
        })
    }

    fn required_len(self) -> usize {
        self.url.max(self.username).max(self.password) + 1
    }
}

fn normalize_header(field: &str) -> String {
    field
        .trim()
        .trim_start_matches('\u{feff}')
        .trim()
        .to_ascii_lowercase()
}

/// A BOM is authoritative. Never guess a legacy code page from a malformed
/// password: the same bytes can be valid in both Windows-1251 and 1252.
fn decode_text(data: &[u8], encoding: CsvEncoding) -> Zeroizing<String> {
    if let Some(rest) = data.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = data.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    let bytes = if let Some(rest) = data.strip_prefix(b"\xef\xbb\xbf") {
        rest
    } else {
        match encoding {
            CsvEncoding::Unicode => {
                if let Some(little) = utf16_hint(data) {
                    return utf16(data, little);
                }
                data
            }
            CsvEncoding::Cyrillic | CsvEncoding::Western => {
                let codec = if encoding == CsvEncoding::Cyrillic {
                    encoding_rs::WINDOWS_1251
                } else {
                    encoding_rs::WINDOWS_1252
                };
                return Zeroizing::new(codec.decode_without_bom_handling(data).0.into_owned());
            }
        }
    };
    let mut text = Zeroizing::new(String::with_capacity(bytes.len()));
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            // NUL marks this row as malformed. Preserve all intact records.
            text.push('\0');
        }
    }
    text
}

fn utf16(bytes: &[u8], little: bool) -> Zeroizing<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    let units = pairs.iter().map(|&pair| {
        if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    });
    let mut text = Zeroizing::new(String::with_capacity(pairs.len() * 3 + 1));
    text.extend(char::decode_utf16(units).map(|unit| unit.unwrap_or('\0')));
    if !rest.is_empty() {
        text.push('\0');
    }
    text
}

fn utf16_hint(data: &[u8]) -> Option<bool> {
    if data.len() < 4 {
        return None;
    }
    let sample = &data[..data.len().min(36)];
    let (mut le, mut be, mut total) = (0usize, 0usize, 0usize);
    for pair in sample.as_chunks::<2>().0 {
        total += 1;
        if pair[0] != 0 && pair[1] == 0 {
            le += 1;
        } else if pair[0] == 0 && pair[1] != 0 {
            be += 1;
        }
    }
    if total >= 2 && le * 2 >= total && le > be * 2 {
        Some(true)
    } else if total >= 2 && be * 2 >= total && be > le * 2 {
        Some(false)
    } else {
        None
    }
}

struct Csv<'a> {
    data: &'a [u8],
    pos: usize,
    delim: u8,
}

struct Record {
    ranges: Vec<(usize, usize)>,
    malformed: bool,
}

impl Record {
    fn fields<'b>(&self, buf: &'b [u8]) -> Vec<&'b str> {
        self.ranges
            .iter()
            .map(|&(start, end)| std::str::from_utf8(&buf[start..end]).unwrap_or(""))
            .collect()
    }
}

impl Csv<'_> {
    fn consume_newline(&mut self) {
        if self.pos >= self.data.len() {
            return;
        }
        if self.data[self.pos] == b'\r' {
            self.pos += 1;
            if self.pos < self.data.len() && self.data[self.pos] == b'\n' {
                self.pos += 1;
            }
        } else if self.data[self.pos] == b'\n' {
            self.pos += 1;
        }
    }

    fn skip_physical_line(&mut self) {
        while self.pos < self.data.len()
            && self.data[self.pos] != b'\n'
            && self.data[self.pos] != b'\r'
        {
            self.pos += 1;
        }
        self.consume_newline();
    }

    fn recover(&mut self, first_newline: Option<usize>) {
        if let Some(next) = first_newline {
            if next < self.data.len() {
                self.pos = next;
                return;
            }
        }
        self.skip_physical_line();
    }

    fn next(&mut self, buf: &mut Zeroizing<Vec<u8>>) -> Option<Record> {
        if self.pos >= self.data.len() {
            return None;
        }
        let row_start = self.pos;
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(16);
        loop {
            let field_start = buf.len();
            let mut first_newline = None;
            if self.pos < self.data.len() && self.data[self.pos] == b'"' {
                self.pos += 1;
                let mut closed = false;
                while self.pos < self.data.len() && self.pos - row_start <= MAX_ROW_BYTES {
                    let byte = self.data[self.pos];
                    self.pos += 1;
                    if byte == b'"' {
                        if self.pos < self.data.len() && self.data[self.pos] == b'"' {
                            self.pos += 1;
                            buf.push(b'"');
                        } else {
                            closed = true;
                            break;
                        }
                    } else {
                        if byte == b'\n' {
                            if first_newline.is_none() {
                                first_newline = Some(self.pos);
                            }
                        } else if byte == b'\r'
                            && !(self.pos < self.data.len() && self.data[self.pos] == b'\n')
                            && first_newline.is_none()
                        {
                            first_newline = Some(self.pos);
                        }
                        buf.push(byte);
                    }
                }
                if !closed {
                    self.recover(first_newline);
                    return Some(Record {
                        ranges,
                        malformed: true,
                    });
                }
                while self.pos < self.data.len()
                    && self.data[self.pos] != self.delim
                    && matches!(self.data[self.pos], b' ' | b'\t')
                {
                    self.pos += 1;
                }
            } else {
                while self.pos < self.data.len() && self.pos - row_start <= MAX_ROW_BYTES {
                    let byte = self.data[self.pos];
                    if byte == self.delim || matches!(byte, b'\n' | b'\r' | b'"') {
                        break;
                    }
                    self.pos += 1;
                    buf.push(byte);
                }
            }
            ranges.push((field_start, buf.len()));
            if self.pos - row_start <= MAX_ROW_BYTES {
                match self.data.get(self.pos) {
                    Some(&byte) if byte == self.delim && ranges.len() < MAX_FIELDS => {
                        self.pos += 1;
                        continue;
                    }
                    None | Some(b'\r' | b'\n') => {
                        self.consume_newline();
                        return Some(Record {
                            ranges,
                            malformed: buf.contains(&0),
                        });
                    }
                    _ => {}
                }
            }
            self.recover(first_newline);
            return Some(Record {
                ranges,
                malformed: true,
            });
        }
    }
}

fn read_header(data: &[u8]) -> Result<(Csv<'_>, Columns)> {
    for delim in *b",;\t" {
        let mut csv = Csv {
            data,
            pos: 0,
            delim,
        };
        if data
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"sep="))
            && data.get(4) == Some(&delim)
            && matches!(data.get(5), Some(b'\r' | b'\n'))
        {
            csv.skip_physical_line();
        }
        let mut buf = Zeroizing::new(Vec::new());
        while let Some(record) = csv.next(&mut buf) {
            if record.malformed {
                break;
            }
            let blank = {
                let fields = record.fields(&buf);
                fields.iter().all(|field| field.trim().is_empty())
            };
            if blank {
                buf.as_mut_slice().zeroize();
                buf.clear();
                continue;
            }
            let columns = {
                let fields = record.fields(&buf);
                Columns::parse(&fields)
            };
            if let Some(columns) = columns {
                return Ok((csv, columns));
            }
            break;
        }
    }
    bail!("Expected CSV columns: url, username, password")
}

enum ParsedLogin {
    Blank,
    Skip(SkipReason),
    Login(Login),
}

fn parse_login(fields: &[&str], columns: Columns) -> ParsedLogin {
    if fields.iter().all(|field| field.trim().is_empty()) {
        return ParsedLogin::Blank;
    }
    let mut len = fields.len();
    if len > columns.len {
        if fields[columns.len..].iter().all(|field| field.is_empty()) {
            len = columns.len;
        } else {
            return ParsedLogin::Skip(SkipReason::Malformed);
        }
    }
    if len < columns.required_len() {
        return ParsedLogin::Skip(SkipReason::Malformed);
    }
    let url = fields[columns.url].trim();
    if url.is_empty() {
        return ParsedLogin::Skip(SkipReason::EmptyUrl);
    }
    let password = fields[columns.password];
    if password.is_empty() {
        return ParsedLogin::Skip(SkipReason::EmptyPassword);
    }
    let username = fields[columns.username];
    if url.len() >= 8192 || username.len() >= 4096 || password.len() >= 16384 {
        return ParsedLogin::Skip(SkipReason::TooLong);
    }
    match Login::new(url, username, password) {
        Ok(login) => ParsedLogin::Login(login),
        Err(_) => ParsedLogin::Skip(SkipReason::InvalidUrl),
    }
}

fn identity(origin: &str, username: &str, password: &str) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    for part in [origin, username, password] {
        context.update(&(part.len() as u64).to_be_bytes());
        context.update(part.as_bytes());
    }
    let digest = context.finish();
    let mut value = [0u8; 32];
    value.copy_from_slice(digest.as_ref());
    value
}

pub(super) fn load(vault: &Vault, data: &[u8], encoding: CsvEncoding) -> Result<ImportReport> {
    ensure!(data.len() <= MAX_BYTES, "CSV exceeds 16 MiB");
    vault.access(|key, tx| {
        let text = decode_text(data, encoding);
        let (mut csv, columns) = read_header(text.as_bytes())?;
        let mut existing = HashSet::new();
        {
            let mut statement = tx.prepare("SELECT id,local,encrypted FROM logins")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let id: Id = row.get(0)?;
                let local: bool = row.get(1)?;
                let encrypted = Zeroizing::new(row.get::<_, Vec<u8>>(2)?);
                let login = decode(key, &id, local, &encrypted)?;
                existing.insert(identity(&login.origin, &login.username, &login.password));
            }
        }
        let mut seen = HashSet::new();
        let mut report = ImportReport::default();
        let mut data_rows = 0usize;
        let mut buf = Zeroizing::new(Vec::with_capacity(text.len().min(MAX_ROW_BYTES + 1)));
        while let Some(record) = csv.next(&mut buf) {
            if record.malformed {
                data_rows += 1;
                report.skip(SkipReason::Malformed);
            } else {
                let parsed = {
                    let fields = record.fields(&buf);
                    parse_login(&fields, columns)
                };
                match parsed {
                    ParsedLogin::Blank => {}
                    ParsedLogin::Skip(reason) => {
                        data_rows += 1;
                        report.skip(reason);
                    }
                    ParsedLogin::Login(login) => {
                        data_rows += 1;
                        let key_id = identity(&login.origin, &login.username, &login.password);
                        if !seen.insert(key_id) {
                            report.skip(SkipReason::DuplicateFile);
                        } else if existing.contains(&key_id) {
                            report.skip(SkipReason::DuplicateVault);
                        } else if report.imported >= MAX_IMPORT {
                            report.skip(SkipReason::Limit);
                        } else {
                            Vault::insert(tx, key, random()?, &login, true)?;
                            report.imported += 1;
                        }
                    }
                }
            }
            buf.as_mut_slice().zeroize();
            buf.clear();
        }
        ensure!(data_rows > 0, "No passwords in file");
        Ok(report)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const MASTER: &str = "a local test passphrase";

    fn open_vault(root: &Path) -> Vault {
        let vault = Vault::new(root);
        vault.configure(Mode::Password, MASTER).unwrap();
        vault.unlock(MASTER).unwrap();
        vault
    }

    fn logins(vault: &Vault) -> Vec<(String, String, String)> {
        let mut values: Vec<_> = vault
            .list(0)
            .unwrap()
            .into_iter()
            .map(|(id, _)| {
                let login = vault.reveal(&id, MASTER).unwrap();
                (
                    login.origin.clone(),
                    login.username.clone(),
                    login.password.clone(),
                )
            })
            .collect();
        values.sort();
        values
    }

    #[test]
    fn browser_exports_round_trip_through_the_local_vault() {
        // Chrome: exported example in Mozilla's CsvPasswordsFileParserTest.kt.
        // Zen: LoginExport.sys.mjs from the installed Zen, using test logins.
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        for (bytes, count) in [
            (
                include_bytes!("../../tests/fixtures/chrome.csv").as_slice(),
                1,
            ),
            (include_bytes!("../../tests/fixtures/zen.csv").as_slice(), 2),
        ] {
            let result = vault.import(bytes).unwrap();
            assert_eq!((result.imported, result.skipped), (count, 0));
            assert_eq!(vault.import(bytes).unwrap().duplicate_vault, count);
        }
        assert_eq!(
            logins(&vault),
            vec![
                (
                    "https://zen.test".into(),
                    "test,имя".into(),
                    "fixture,\"✓\"".into()
                ),
                (
                    "https://zen2.test".into(),
                    String::new(),
                    "fixture,\"✓\"".into()
                ),
                (
                    "https://zoom.us".into(),
                    "firefox-test".into(),
                    "test1234".into()
                ),
            ]
        );
        assert!(vault.access(Vault::outgoing).unwrap().is_empty());
    }

    #[test]
    fn distinct_passwords_are_not_overwritten_or_exposed_in_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        // Chromium PasswordCSVWriterTest.SerializePasswords_SinglePassword,
        // including the quoted multiline note and Windows line endings.
        let csv = "name,url,username,password,note\r\nexample.com,https://example.com/,Someone,Secret,\"Note Line 1\r\nNote Line 2\"\r\n";
        assert_eq!(vault.import(csv.as_bytes()).unwrap().imported, 1);
        let report = vault.import(b"password,url,username\r\nSecret,https://example.com/a,Someone\r\nChanged,https://example.com/b,Someone").unwrap();
        assert_eq!((report.imported, report.duplicate_vault), (1, 1));
        let diagnostic = format!("{report:?}");
        for secret in ["Someone", "Secret", "Changed"] {
            assert!(!diagnostic.contains(secret));
        }
        assert_eq!(vault.list(0).unwrap().len(), 2);
    }

    #[test]
    fn headers_are_unambiguous_and_corrupt_fields_never_change_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let data = b"\xef\xbb\xbf\"Website\";\"User Name\";\"Password\"\r\n\
                     https://one.test;user;\"a;b\"\r\n\
                     https://bad.test;user;invalid\xff\r\n\
                     https://oops.test;user;bare\"quote\r\n\
                     https://two.test;user;\"fixture\"\r\n";
        let result = vault.import(data).unwrap();
        assert_eq!((result.imported, result.malformed), (2, 2));
        assert!(vault
            .import(b"url,password,username,password\nhttps://x.test,a,b,c")
            .is_err());
        let tsv = b"origin\tlogin\tpassword\n\"https://tabs.test\"\t\"name\"\t\" Secret \"";
        assert_eq!(vault.import(tsv).unwrap().imported, 1);
        let values = logins(&vault);
        assert_eq!(values[0].2, "a;b");
        assert_eq!(values[1].2, " Secret ");
    }

    #[test]
    fn chrome_edge_opera_headers_quotes_newlines_and_skips_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let input = concat!(
            "\u{feff}name,url,username,password,note\r\n",
            "\"Example, One\",https://one.test/login,alice,\"p,w\"\"x\",note\r\n",
            "\"Example, One\",https://one.test/login,alice,\"p,w\"\"x\",note\r\n",
            "No pass,https://two.test/,bob,,note\r\n",
            "No site,  ,carol,secret,note\r\n",
            "https://short.test/,dave\r\n",
            "Broken,file:///bad,erin,secret,note\r\n",
            "Multi,https://three.test/,frank,\"line1\nline2\",note\r\n",
            "NoNote,https://four.test/,grace,secret\r\n",
            "Extra,https://five.test/,heidi,secret,note,extra\r\n",
            "NoUser,https://six.test/,,secret,note\r\n",
            "\r\n",
        );
        let report = vault.import(input.as_bytes()).unwrap();
        assert_eq!(report.imported, 4);
        assert_eq!(report.skipped, 6);
        assert_eq!(report.duplicate_file, 1);
        assert_eq!(report.empty_password, 1);
        assert_eq!(report.empty_url, 1);
        assert_eq!(report.malformed, 2);
        assert_eq!(report.invalid_url, 1);
        assert_eq!(report.duplicate_vault, 0);
        assert_eq!(
            logins(&vault),
            vec![
                ("https://four.test".into(), "grace".into(), "secret".into()),
                ("https://one.test".into(), "alice".into(), "p,w\"x".into()),
                ("https://six.test".into(), String::new(), "secret".into()),
                (
                    "https://three.test".into(),
                    "frank".into(),
                    "line1\nline2".into()
                ),
            ]
        );
        assert!(vault.access(Vault::outgoing).unwrap().is_empty());

        let again = vault.import(input.as_bytes()).unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.duplicate_vault, 4);
        assert_eq!(again.duplicate_file, 1);
        assert_eq!(again.skipped, 10);
        assert_eq!(logins(&vault).len(), 4);
    }

    #[test]
    fn firefox_and_zen_headers_extra_columns_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let zen = concat!(
            "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n",
            "\"https://zen.test/login\",\"zoe\",\"s,e\"\"c\",\"\",\"https://zen.test\",\"{one}\",1,2,3\n",
            "\"https://zen.test/login\",\"zoe\",\"s,e\"\"c\",\"\",\"https://zen.test\",\"{one}\",1,2,3\n",
            "\"https://zen.test/other-path\",\"zoe\",\"s,e\"\"c\",\"Realm\",\"https://zen.test\",\"{two}\",4,5,6\n",
            "\"https://firefox.test/\",\"fred\",\"secret\",\"Realm\",\"https://firefox.test\",\"{three}\",7,8,9\n",
        );
        let report = vault.import(zen.as_bytes()).unwrap();
        assert_eq!(report.imported, 2);
        assert_eq!(report.duplicate_file, 2);
        assert_eq!(report.skipped, 2);
        assert_eq!(
            logins(&vault),
            vec![
                (
                    "https://firefox.test".into(),
                    "fred".into(),
                    "secret".into()
                ),
                ("https://zen.test".into(), "zoe".into(), "s,e\"c".into()),
            ]
        );

        let old_firefox = concat!(
            "URL, Username, Password, httpRealm, formActionOrigin\r\n",
            "https://old.test/,old,secret,,\r\n",
        );
        let report = vault.import(old_firefox.as_bytes()).unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(report.skipped, 0);
    }

    #[test]
    fn utf16_boms_bomless_utf16_and_explicit_windows_encodings_are_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let le_text = "url,username,password\r\nhttps://le.test/,тест,пароль\r\n";
        let mut le = vec![0xFF, 0xFE];
        for unit in le_text.encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        let report = vault.import(&le).unwrap();
        assert_eq!(report.imported, 1);

        let be_text = "url,username,password\nhttps://be.test/,用户,密码\n";
        let mut be = vec![0xFE, 0xFF];
        for unit in be_text.encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        let report = vault.import(&be).unwrap();
        assert_eq!(report.imported, 1);

        let mut no_bom = Vec::new();
        for unit in "url,username,password\nhttps://nobom.test/,café,cørrect\n".encode_utf16() {
            no_bom.extend_from_slice(&unit.to_le_bytes());
        }
        let report = vault.import(&no_bom).unwrap();
        assert_eq!(report.imported, 1);

        let cp = b"url,username,password,httpRealm\nhttps://latin.test/,caf\xe9,secret,\n";
        assert_eq!(vault.import(cp).unwrap().malformed, 1);
        let report = vault.import_csv(cp, CsvEncoding::Western).unwrap();
        assert_eq!(report.imported, 1);
        let ru = b"sep=;\r\nurl;username;password\r\nhttps://ru.test;\xe8\xec\xff;\xef\xe0\xf0\xee\xeb\xfc\r\n";
        assert_eq!(
            vault
                .import_csv(ru, CsvEncoding::Cyrillic)
                .unwrap()
                .imported,
            1
        );

        let found = logins(&vault);
        assert!(found.contains(&("https://le.test".into(), "тест".into(), "пароль".into())));
        assert!(found.contains(&("https://be.test".into(), "用户".into(), "密码".into())));
        assert!(found.contains(&("https://nobom.test".into(), "café".into(), "cørrect".into())));
        assert!(found.contains(&("https://latin.test".into(), "café".into(), "secret".into())));
        assert!(found.contains(&("https://ru.test".into(), "имя".into(), "пароль".into())));
    }

    #[test]
    fn broken_rows_do_not_abort_valid_rows_or_abort_the_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let input = concat!(
            "url,username,password\n",
            "https://ok.test/,a,one\n",
            "\"https://broken.test/,b,two\n",
            "https://next.test/,c,three\n",
            "\"https://junk.test/\"junk,d,four\n",
            "https://after.test/,e,five\n",
        );
        let report = vault.import(input.as_bytes()).unwrap();
        assert_eq!(report.imported, 3);
        assert_eq!(report.malformed, 2);
        assert_eq!(report.skipped, 2);
        assert_eq!(
            logins(&vault)
                .into_iter()
                .map(|entry| entry.0)
                .collect::<Vec<_>>(),
            vec![
                "https://after.test".to_string(),
                "https://next.test".to_string(),
                "https://ok.test".to_string(),
            ]
        );
        assert!(vault.import(b"url,username,password\n").is_err());
        assert!(vault
            .import(b"url,password\nhttps://x.test/,secret\n")
            .is_err());
        let all_bad = vault
            .import(b"url,username,password\nfile:///bad,a,b\n")
            .unwrap();
        assert_eq!(all_bad.imported, 0);
        assert_eq!(all_bad.invalid_url, 1);
        assert_eq!(all_bad.skipped, 1);
    }

    #[test]
    fn field_limits_are_reported_without_stopping_other_rows() {
        let dir = tempfile::tempdir().unwrap();
        let vault = open_vault(dir.path());
        let mut input = String::from("url,username,password\n");
        let long_password = "x".repeat(16384);
        input.push_str(&format!("https://long.test/,a,{long_password}\n"));
        input.push_str("https://fine.test/,b,ok\n");
        let report = vault.import(input.as_bytes()).unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(report.too_long, 1);
        assert_eq!(logins(&vault).len(), 1);
    }
}
