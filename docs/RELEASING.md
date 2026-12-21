# Релизы Bam

Как устроена публикация сборок в `bam-browser/bam` и что видит обычный пользователь.

## Что видит пользователь

На странице GitHub Release лежат **только установщики**:

| Файл | Для кого |
|---|---|
| `BamSetup-<ver>.exe` | Windows 10/11 x64, per-user установка без прав администратора |
| `BamSetup-<ver>-linux-x86_64.run` | Linux x64, per-user установщик (его же скачивает `install.sh`) |
| `bam_<ver>_amd64.deb` | Debian / Ubuntu / Mint |
| `bam-<ver>-1.x86_64.rpm` | Fedora / RHEL / openSUSE |
| `Bam-<ver>-x86_64.AppImage` | Универсальный один файл |

Текст релиза берётся из шаблона [`.github/release-notes.md`](../.github/release-notes.md): баннер, кнопки загрузки, скриншот, короткий список возможностей и команда для Linux. Шаблон намеренно написан без технических подробностей и без пометки «pre-release».

GitHub сам добавляет в конец страницы ссылки **Source code (zip/tar.gz)** — это стандартное поведение, убрать их нельзя.

## Скрытые служебные файлы

Манифесты обновлений и контрольные суммы **не прикрепляются к релизу**. Они публикуются в отдельную ветку `updates` и доступны только по прямым ссылкам:

```
updates/
  latest-linux.json        # последняя версия для Linux (install.sh и апдейтер)
  latest-windows.json      # последняя версия для Windows (апдейтер)
  SHA256SUMS               # суммы всех ассетов последнего релиза
  v<version>/
    latest-linux.json      # версия для install.sh --version <version>
    latest-windows.json
    SHA256SUMS
```

Прямые URL:

- `https://raw.githubusercontent.com/bam-browser/bam/updates/latest-linux.json`
- `https://raw.githubusercontent.com/bam-browser/bam/updates/latest-windows.json`
- `https://raw.githubusercontent.com/bam-browser/bam/updates/v<version>/SHA256SUMS`

Эти URL зашиты в `crates/app/src/shared/updater.rs` (`BUILTIN_UPDATE_FEED`) и используются по умолчанию в `install.sh` (`FEED_URL`, переопределяется `BAM_FEED_URL` для тестов/зеркал). В `latest-*.json` поле `url` указывает на ассет релиза (`releases/download/v<version>/...`).

Ветку `updates` пишет только workflow релиза (бот `github-actions[bot]`); вручную её править не нужно. `raw.githubusercontent.com` кэширует файлы до ~5 минут, поэтому после релиза фид может обновиться не мгновенно.

## Workflow

Файл: [`.github/workflows/release.yml`](../.github/workflows/release.yml). Запускается:

- пушем тега `v*` (например, `v0.1.0`);
- вручную через **Actions → Release → Run workflow** с указанием версии без `v` (например, `0.1.0`).

Шаги:

1. **linux** (`ubuntu-22.04`) — собирает UI, качает `appimagetool`, запускает `scripts/build-linux.sh` (Tor Expert Bundle + CEF + бандл + пакеты), проверяет наличие `.run`, `.deb`, `.rpm`, AppImage и загружает их как артефакт `linux-dist`.
2. **windows** (`windows-latest`) — собирает UI, качает Tor (`scripts/fetch-tor.ps1`), собирает бандл (`scripts/build-release.ps1 -SkipUi`, CEF скачивается автоматически), ставит Inno Setup, компилирует `scripts/installer/bam.iss` с `/DAppVersion=<version>` (получается `BamSetup-<version>.exe`) и загружает артефакт `windows-dist`.
3. **publish** (`ubuntu-latest`) — складывает все ассеты в `dist/release`, запускает `scripts/gen-manifests.sh`, пушит манифесты и `SHA256SUMS` в ветку `updates`, подставляет версию в шаблон `.github/release-notes.md` и создаёт/обновляет GitHub Release (`contents: write`).

Нужные права у workflow уже есть (`permissions: contents: write`); отдельных секретов не требуется — используется `github.token`.

## Версия

Версия берётся из тега (или ручного ввода) и должна совпадать с версией в `Cargo.toml` (`[workspace.package] version`), иначе имена файлов и `latest-*.json` разойдутся с тем, что ждёт апдейтер. Перед тегом:

1. Поднять версию в `Cargo.toml` (и `Cargo.lock` через `cargo check`/`cargo metadata`).
2. Для Windows `AppVersion` в `scripts/installer/bam.iss` подставляется workflow автоматически; локально `scripts/build-installer.ps1` тоже читает версию из `Cargo.toml`. При ручной компиляции без `/DAppVersion` используется значение по умолчанию из `bam.iss` — держите его синхронным с `Cargo.toml`.
3. Проверить `bash -n install.sh scripts/gen-manifests.sh scripts/build-linux.sh scripts/package-linux.sh scripts/linux/installer.sh` и `scripts/build-linux.sh` на Linux-машине/в CI.
4. Закоммитить, поставить тег `v<version>` и запушить тег (или запустить workflow вручную).

## Локальная проверка

`gen-manifests.sh`:

```bash
RELEASE_BASE="https://github.com/bam-browser/bam/releases" \
  bash scripts/gen-manifests.sh dist/release 0.1.0 "" bam-browser/bam
```

`install.sh` можно прогнать без GitHub: поднять локальный HTTP-сервер с раскладкой
`/latest/download/latest-linux.json`, `/download/v<ver>/...` (или использовать `BAM_FEED_URL` + `BAM_BASE_URL`) и запустить с `BAM_TEST_OS=Linux BAM_TEST_ARCH=x86_64` (см. `install.sh --dry-run`).

## Оформление репозитория

- Баннер, карточка соцсети, кнопки, значки и скриншоты для README лежат в `docs/assets/`.
- `docs/assets/social-card.png` (1280×640) стоит загрузить в **Settings → General → Social preview** репозитория, чтобы ссылка красиво выглядела в соцсетях и мессенджерах.
- `docs/research/` и локальные заметки в репозиторий не коммитятся (см. `.gitignore`).
