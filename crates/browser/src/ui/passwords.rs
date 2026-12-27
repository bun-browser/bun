use super::{Language, State};
use crate::vault::{
    sync::{self, Target},
    CsvEncoding, Id, ImportReport, Login, Mode, Vault,
};
use anyhow::{anyhow, ensure, Context, Result};
use dioxus::prelude::*;
use std::{
    io::Read,
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(super) const MODES: [(Mode, &str); 3] = [
    (Mode::Normal, "Normal · system protection"),
    (Mode::Strong, "Enhanced · system + master password"),
    (Mode::Disabled, "Maximum privacy · passwords off"),
];

impl State {
    fn passwords(&self) -> Result<Arc<Vault>> {
        ensure!(
            cfg!(any(windows, target_os = "linux"))
                && !self.desktop.ephemeral
                && !self.desktop.automated
                && !self.tabs.is_disposable(self.tabs.active().id),
            "Passwords disabled"
        );
        let vault = if let Some(vault) = self.vault.get() {
            vault.clone()
        } else {
            let vault = Arc::new(Vault::new(&self.desktop.db.root));
            #[cfg(any(windows, target_os = "linux"))]
            crate::vault::os::watch(&self.window, &vault)?;
            let _ = self.vault.set(vault.clone());
            vault
        };
        let previous = self.desktop.active_vault.replace(Arc::downgrade(&vault));
        if let Some(other) = previous.upgrade().filter(|v| !Arc::ptr_eq(v, &vault)) {
            other.lock();
        }
        Ok(vault)
    }
}

type Secret = Zeroizing<String>;
#[derive(Default)]
struct Inputs {
    master: Secret,
    username: Secret,
    password: Secret,
    website: Secret,
    code: Secret,
}

#[derive(Default)]
struct View {
    items: Option<Vec<(Id, String)>>,
    shown: Option<(Secret, Instant)>,
    message: String,
    fields: Inputs,
    busy: bool,
    revision: u64,
}

impl View {
    fn reset(&mut self) -> Inputs {
        self.shown = None;
        self.revision += 1;
        std::mem::take(&mut self.fields)
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Configure { mode: Mode, generation: u64 },
    Unlock { enable: bool, generation: u64 },
    Lock,
    Add,
    Delete(Id),
    View(Id),
    Import(CsvEncoding),
    Destination,
    Sync,
    Generate,
    Restore,
    Page(usize),
}

enum Outcome {
    None,
    Secret(Secret),
    Import(ImportReport),
}

fn import_summary(report: ImportReport, l: Language) -> String {
    let mut text = format!(
        "{} · {}",
        l.n("Imported: {n}", report.imported),
        l.n("Skipped: {n}", report.skipped)
    );
    let reasons = [
        (report.malformed, "Malformed rows: {n}"),
        (report.empty_url, "Empty website: {n}"),
        (report.empty_password, "Empty password: {n}"),
        (report.invalid_url, "Invalid website: {n}"),
        (report.too_long, "Fields too long: {n}"),
        (report.duplicate_file, "Duplicates in file: {n}"),
        (report.duplicate_vault, "Already in vault: {n}"),
        (report.limit, "Over import limit: {n}"),
    ];
    let parts: Vec<String> = reasons
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, key)| l.n(key, count))
        .collect();
    if !parts.is_empty() {
        text.push_str(" (");
        text.push_str(&parts.join("; "));
        text.push(')');
    }
    text
}

fn run(
    vault: &Vault,
    op: Operation,
    fields: Inputs,
    destination: (Target, String),
) -> Result<Outcome> {
    match op {
        Operation::Configure { mode, generation } => {
            vault.configure_at(mode, &fields.master, generation)?
        }
        Operation::Unlock { enable, generation } => {
            vault.unlock_at(&fields.master, enable, generation)?
        }
        Operation::Lock => vault.lock(),
        Operation::Add => {
            vault.save(Login::new(
                &fields.website,
                &fields.username,
                &fields.password,
            )?)?;
        }
        Operation::Delete(id) => vault.delete(&id)?,
        Operation::View(id) => {
            let mut login = vault.reveal(&id, &fields.master)?;
            return Ok(Outcome::Secret(Secret::new(std::mem::take(
                &mut login.password,
            ))));
        }
        Operation::Import(encoding) => {
            #[cfg(test)]
            let file = std::env::var_os("BUN_TEST_CHROME_ROOT")
                .map(|dir| std::path::PathBuf::from(dir).join("import.csv"));
            #[cfg(not(test))]
            let file = rfd::FileDialog::new()
                .add_filter("Chrome / Edge / Opera / Firefox / Zen", &["csv"])
                .pick_file();
            if let Some(file) = file {
                let input = std::fs::File::open(file).context("Cannot read CSV")?;
                let info = input.metadata().context("Cannot read CSV")?;
                ensure!(info.is_file(), "Select a regular file");
                ensure!(info.len() <= 16 * 1024 * 1024, "CSV exceeds 16 MiB");
                let mut bytes = Zeroizing::new(Vec::with_capacity(info.len() as usize + 1));
                input
                    .take(16 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .context("Cannot read CSV")?;
                return Ok(Outcome::Import(vault.import_csv(&bytes, encoding)?));
            }
        }
        Operation::Destination => vault.set_destination(destination.0, &destination.1)?,
        Operation::Generate => return Ok(Outcome::Secret(sync::new_code()?)),
        Operation::Restore => {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Bun", &["bunvault"])
                .pick_file()
            {
                let mut bytes = Vec::new();
                let file = std::fs::File::open(path)?;
                ensure!(file.metadata()?.is_file(), "Select an encrypted archive");
                file.take(16 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
                vault.restore(&fields.master, &fields.code, &bytes)?;
            }
        }
        Operation::Page(_) => {}
        Operation::Sync => unreachable!(),
    }
    Ok(Outcome::None)
}

#[component]
pub(super) fn Passwords() -> Element {
    if !cfg!(any(windows, target_os = "linux")) {
        return rsx! {};
    }
    let state = use_context::<Signal<State>>();
    let ui = state.read();
    let l = ui.lang;
    if ui.desktop.ephemeral || ui.desktop.automated || ui.tabs.is_disposable(ui.tabs.active().id) {
        return rsx! {p {class:"privacy-ephemeral","{l.t(\"Maximum privacy · passwords off\")}"}};
    }
    rsx! {Manager {}}
}

#[component]
fn Manager() -> Element {
    let state = use_context::<Signal<State>>();
    let connection = use_hook(move || {
        state
            .peek()
            .passwords()
            .map_err(|_| "Session lock notifications unavailable")
    });
    let l = state.read().lang;
    let Ok(vault) = connection else {
        return rsx! {p {role:"alert","{l.t(\"Session lock notifications unavailable. Passwords are disabled.\")}"}};
    };
    let mut protection = use_signal(|| None);
    let mut selected = use_signal(|| state.peek().protection.unwrap_or(Mode::Disabled));
    let mut loading = use_signal(|| true);
    let source = vault.clone();
    use_future(move || {
        let vault = source.clone();
        async move {
            let current = tokio::task::spawn_blocking(move || vault.mode())
                .await
                .ok()
                .and_then(Result::ok);
            if let Some((mode, false)) = current {
                selected.set(mode);
            }
            protection.set(current);
            loading.set(false);
        }
    });
    let mut target = use_signal(Target::default);
    let mut server = use_signal(String::new);
    let mut saved = use_signal(|| (Target::Off, String::new()));
    let mut offset = use_signal(|| 0usize);
    let mut encoding = use_signal(|| CsvEncoding::Unicode);
    let mut view = use_signal(View::default);
    let close = vault.clone();
    use_drop(move || close.lock());
    let timer = vault.clone();
    use_future(move || {
        let vault = timer.clone();
        async move {
            let mut locks = vault.locks();
            loop {
                let locked = tokio::select! {
                    _=locks.changed()=>true,
                    _=tokio::time::sleep(Duration::from_secs(1))=>false,
                };
                let now = Instant::now();
                let expired = vault.expire(now);
                if locked || (view.peek().items.is_some() && expired) {
                    let mut data = view.write();
                    data.items = None;
                    data.reset();
                    saved.set((Target::Off, String::new()));
                    target.set(Target::Off);
                    server.set(String::new());
                } else if view.peek().shown.as_ref().is_some_and(|(_, time)| {
                    now.saturating_duration_since(*time) >= Duration::from_secs(20)
                }) {
                    view.write().shown = None;
                }
            }
        }
    });
    let execute = use_callback(move |op: Operation| {
        let Ok(vault) = state.peek().passwords() else {
            return;
        };
        if matches!(op, Operation::Lock) {
            vault.lock();
            saved.set((Target::Off, String::new()));
            server.set(String::new());
            target.set(Target::Off);
            let mut data = view.write();
            data.items = None;
            data.reset();
            return;
        }
        if view.peek().busy {
            return;
        }
        if let Operation::Page(start) = op {
            offset.set(start);
        } else if matches!(
            op,
            Operation::Unlock { .. }
                | Operation::Add
                | Operation::Import(_)
                | Operation::Restore
                | Operation::Delete(_)
        ) {
            offset.set(0);
        }
        let start = offset();
        let proxy = state.peek().desktop.route.port();
        let fields = {
            let mut data = view.write();
            data.busy = true;
            data.message.clear();
            data.reset()
        };
        let destination = (target(), server());
        let lang = l;
        spawn(async move {
            let worker = vault.clone();
            let result = if matches!(op, Operation::Sync) {
                worker
                    .sync(fields.code, fields.master, proxy)
                    .await
                    .map(|_| Outcome::None)
            } else {
                tokio::task::spawn_blocking(move || run(&worker, op, fields, destination))
                    .await
                    .unwrap_or_else(|_| Err(anyhow!("Password operation interrupted")))
            };
            let reader = vault.clone();
            let refresh = tokio::task::spawn_blocking(move || {
                let vault = reader;
                let mode = vault.mode().ok();
                let rows = vault.list(start);
                let destination = if rows.is_ok() {
                    vault.destination().ok()
                } else {
                    None
                };
                (mode, rows, destination)
            })
            .await;
            let mut data = view.write();
            data.busy = false;
            if let Ok((mode, items, destination)) = refresh {
                protection.set(mode);
                data.items = items.ok().filter(|_| !vault.expire(Instant::now()));
                if let Some((kind, url)) = destination.filter(|_| data.items.is_some()) {
                    saved.set((kind, url.clone()));
                    target.set(kind);
                    server.set(url);
                }
            }
            match result {
                Ok(Outcome::Secret(secret)) if data.items.is_some() => {
                    data.shown = Some((secret, Instant::now()))
                }
                Ok(Outcome::Import(report)) => data.message = import_summary(report, lang),
                Ok(_) => data.message = "Done".into(),
                Err(e) => data.message = e.to_string(),
            }
        });
    });
    if loading() {
        return rsx! {p {role:"status","…"}};
    }
    let Some((mode, disabled)) = protection() else {
        return rsx! {p {role:"alert","{l.t(\"Cannot open the encrypted vault\")}"}};
    };
    let data = view.read();
    let revision = data.revision;
    let session_generation = vault.generation();
    let modes = MODES
        .into_iter()
        .chain([(Mode::Password, "Separate master-password vault")]);
    let protection_label = modes
        .clone()
        .find(|(kind, _)| *kind == mode)
        .map_or("Disabled", |(_, label)| label);
    let has_master = matches!(mode, Mode::Password | Mode::Strong)
        || matches!(selected(), Mode::Password | Mode::Strong);
    rsx! {
        h3 {class:"set-group","{l.t(\"Passwords\")}"}
        for generation in [revision] {
        div {class:"set-card vault-fields password-manager",key:"{generation}",
            div {class:"vault-row",
                for (choice,label) in modes.clone() {
                    button {class:"btn",class:if selected()==choice {"primary"},aria_pressed:selected()==choice,
                        disabled:data.busy,onclick:move |_|selected.set(choice),"{l.t(label)}"}
                }
            }
            span {class:"set-row-hint","{l.t(\"System protection cannot stop malware running as you. If the keyring is unavailable, choose a separate vault or turn passwords off.\")}"}
            div {class:"vault-row",
                if has_master {
                    input {class:"transfer-input",r#type:"password",autocomplete:"new-password",aria_label:l.t("Master password"),
                        placeholder:l.t("Master password"),oninput:move |e|view.write().fields.master=Secret::new(e.value())}
                }
                button {class:"btn",disabled:data.busy||(!disabled&&selected()==mode),
                    onclick:move |_|execute.call(Operation::Configure{mode:selected(),generation:session_generation}),"{l.t(\"Apply protection\")}"}
                if data.items.is_some(){
                    button {class:"btn",onclick:move |_|execute.call(Operation::Lock),"{l.t(\"Lock\")}"}
                }else if mode!=Mode::Disabled {
                        button {class:"btn primary",disabled:data.busy,onclick:move |_|execute.call(Operation::Unlock{enable:disabled,generation:session_generation}),
                        if disabled {"{l.t(\"Enable existing vault\")}"}else {"{l.t(\"Unlock\")}"}}
                }
            }
            if has_master {
                span {class:"set-row-hint","{l.t(\"Use at least 12 characters. Enter the master password again to reveal, restore or sync.\")}"}
            }
            if disabled {span {class:"set-row-hint","{l.t(\"Disabled\")}"}} else {
                span {class:"set-row-hint","{l.t(\"Current protection\")}: {l.t(protection_label)} · {l.t(\"Locks after 5 minutes or when settings close.\")}"}
            }
            if let Some(items)=&data.items {
                div {class:"vault-row",
                    input {class:"transfer-input",autocomplete:"off",placeholder:"https://example.org",aria_label:l.t("Website"),oninput:move |e|view.write().fields.website=Secret::new(e.value())}
                    input {class:"transfer-input",autocomplete:"off",placeholder:l.t("Username"),aria_label:l.t("Username"),oninput:move |e|view.write().fields.username=Secret::new(e.value())}
                    input {class:"transfer-input",autocomplete:"new-password",r#type:"password",placeholder:l.t("Password"),aria_label:l.t("Password"),oninput:move |e|view.write().fields.password=Secret::new(e.value())}
                    button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::Add),"{l.t(\"Save\")}"}
                }
                div {class:"vault-row",
                    button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::Import(encoding())),"Chrome / Edge / Opera / Firefox / Zen · {l.t(\"Import\")} CSV"}
                    label {class:"set-row-hint",r#for:"csv-encoding",{l.t("CSV encoding")}}
                    select {id:"csv-encoding",class:"transfer-input",aria_label:l.t("CSV encoding"),disabled:data.busy,
                        onchange:move |event| encoding.set(match event.value().as_str() {
                            "1251"=>CsvEncoding::Cyrillic,
                            "1252"=>CsvEncoding::Western,
                            _=>CsvEncoding::Unicode,
                        }),
                        option {value:"unicode",selected:encoding()==CsvEncoding::Unicode,"UTF-8 / UTF-16"}
                        option {value:"1251",selected:encoding()==CsvEncoding::Cyrillic,"Windows-1251"}
                        option {value:"1252",selected:encoding()==CsvEncoding::Western,"Windows-1252"}
                    }
                    span {class:"set-row-hint","{l.t(\"Imported logins stay local. Delete the original CSV after import.\")}"}
                }
                if let Some((text,_))=&data.shown {
                    output {dir:"ltr",{text.as_str()}}
                    button {class:"btn",onclick:move |_|view.write().shown=None,"{l.t(\"Hide\")}"}
                }
                for (id,label) in items.iter().take(50).cloned() {
                    div {class:"vault-row",
                        span {style:"flex:1",dir:"auto","{label}"}
                        button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::View(id)),"{l.t(\"Reveal\")}"}
                        button {class:"btn",disabled:data.busy,onclick:move |_|{
                            if super::library::confirm(l.t("Passwords"),l.t("Delete login?")) {execute.call(Operation::Delete(id));}
                        },"{l.t(\"Delete\")}"}
                    }
                }
                if offset()>0 || items.len()>50 {
                    div {class:"vault-row",
                        button {class:"btn",disabled:data.busy||offset()==0,onclick:move |_|execute.call(Operation::Page(offset().saturating_sub(50))),"{l.t(\"Previous\")}"}
                        button {class:"btn",disabled:data.busy||items.len()<=50,onclick:move |_|execute.call(Operation::Page(offset()+50)),"{l.t(\"Next\")}"}
                    }
                }
                strong {"{l.t(\"Encrypted sync\")}"}
                if sync::OFFICIAL.is_none() {
                    span {class:"set-row-hint","{l.t(\"No official server is configured in this build.\")}"}
                }
                div {class:"vault-row",
                    for (kind,label) in [(Target::Off,"Disabled"),(Target::Bun,"Bun"),(Target::Custom,"Own server"),(Target::Lan,"LAN only")] {
                        button {class:"btn",class:if target()==kind {"primary"},disabled:data.busy||(kind==Target::Bun&&sync::OFFICIAL.is_none()),
                            onclick:move |_|target.set(kind),"{l.t(label)}"}
                    }
                    if matches!(target(),Target::Lan|Target::Custom) {
                        input {class:"transfer-input",aria_label:l.t("Server"),placeholder:"https://…",value:"{server}",oninput:move |e|server.set(e.value())}
                    }
                    button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::Destination),"{l.t(\"Save server\")}"}
                }
                span {class:"set-row-hint","{l.t(\"Save the server first. Keep your pairing code private.\")}"}
                div {class:"vault-row",
                    button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::Generate),"{l.t(\"New pairing code\")}"}
                    input {class:"transfer-input",r#type:"password",autocomplete:"new-password",placeholder:l.t("Pairing code"),aria_label:l.t("Pairing code"),
                        oninput:move |e|view.write().fields.code=Secret::new(e.value())}
                    button {class:"btn",disabled:data.busy||target()==Target::Off||saved()!=(target(),server()),onclick:move |_|execute.call(Operation::Sync),"{l.t(\"Sync now\")}"}
                    button {class:"btn",disabled:data.busy,onclick:move |_|execute.call(Operation::Restore),"{l.t(\"Restore\")} .bunvault"}
                }
            }
            span {role:"status",if data.busy {"…"}else {"{l.t(&data.message)}"}}
        }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_summary_shows_counts_and_only_nonzero_reasons() {
        let report = ImportReport {
            imported: 3,
            skipped: 4,
            malformed: 1,
            duplicate_file: 1,
            duplicate_vault: 2,
            ..Default::default()
        };
        let ru = import_summary(report, Language::new("ru"));
        assert!(ru.contains("Импортировано: 3"));
        assert!(ru.contains("Пропущено: 4"));
        assert!(ru.contains("Некорректные строки: 1"));
        assert!(ru.contains("Дубликаты в файле: 1"));
        assert!(ru.contains("Уже есть в хранилище: 2"));
        assert!(!ru.contains("Пустой пароль"));
        let en = import_summary(report, Language::new("en"));
        assert!(en.contains("Imported: 3"));
        assert!(en.contains("Skipped: 4"));
        assert!(en.contains("Malformed rows: 1"));
    }
}
