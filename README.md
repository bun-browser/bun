# Kaze

Минималистичный браузер на CEF (Chromium 158) с оболочкой на Rust и UI на Svelte.
Цели v1: вкладки, адблок, приватность. Платформа v1: Windows x64.

## Статус

- **M0 — готово (Windows):** окно Win32 + CEF 158 в sandbox-режиме (bootstrap →
  `kaze.dll`), загрузка Svelte-UI, рабочие sandbox-процессы (renderer, GPU,
  storage), чистое закрытие окна, профиль в `%LOCALAPPDATA%\Kaze\profiles\default`,
  лог хоста `logs/host.log`. 13 юнит-тестов (core/ipc/shell).
- **M1 — следующий шаг:** frameless-окно, второй CEF-браузер под контент в
  `Layout::content`, `CefMessageRouter` (UI ↔ shell), модель табов, навигация,
  схема `kaze://` для UI вместо `file://` (убрать флаг
  `--allow-file-access-from-files`), session restore.

## Структура

```
kaze/
├─ crates/
│  ├─ app/      бинарь kaze: CEF-хост, окно Win32, реестр браузеров, entry points
│  ├─ core/     профили и пути (%LOCALAPPDATA%\Kaze\profiles\default), настройки
│  ├─ shell/    геометрия раскладки (sidebar + toolbar + content), UI-модель
│  └─ ipc/      типизированный протокол UI <-> shell (serde)
├─ ui/          Svelte + Vite + TypeScript (собирается в ui/dist)
├─ Cargo.toml   workspace
└─ rust-toolchain.toml
```

## Как устроено окно (M0)

```
┌─ главное окно Win32 ────────────────────────────────┐
│ ┌─ CEF-браузер UI (весь клиент) ───────────────────┐ │
│ │  Svelte: sidebar, toolbar, фон, new-tab          │ │
│ │  ┌─ CEF-браузер контента (rect) ── (M1) ──────┐  │ │
│ │  │  страница активной вкладки                 │  │ │
│ │  └────────────────────────────────────────────┘  │ │
│ └──────────────────────────────────────────────────┘ │
└──────────────────────────────────────────────────────┘
```

Оба браузера — дочерние окна главного окна (CEF Alloy runtime style, без
хромовой рамки). UI-браузер лежит ниже, контент-браузер — поверх него в
прямоугольнике `Layout::content`; со временем туда переедет страница.

## Сборка (Windows)

Нужно: Rust (stable, MSVC), Visual Studio Build Tools 2022 с workload C++,
CMake, Ninja, Node.js LTS.

```powershell
# 1. UI (один раз и после изменений в ui/)
cd ui
npm install
npm run build          # -> ui/dist/index.html

# 2. Сборка бандла: kaze.exe (bootstrap), kaze.dll (хост), CEF, manifest
cd ..
cargo run -p kaze-xtask -- bundle          # debug; добавь --release для релиза

# 3. Запуск: UI берётся из ui/dist, если не передан --ui / KAZE_UI_DIR
target\bundle\kaze.exe
# или конкретная страница:
target\bundle\kaze.exe --url=https://example.com/
# или конкретный каталог с UI:
target\bundle\kaze.exe --ui=C:\path\to\ui\dist
```

`xtask bundle` использует `cef::build_util::win::build_bundle`: собирает
cdylib-цель `kaze.dll`, кладёт в `target/bundle` CEF DLL/ресурсы, `kaze.dll`,
`bootstrap.exe` под именем `kaze.exe` и манифест `kaze.exe.manifest`.

Лог хоста (создание/закрытие браузеров, старт и выход): `%LOCALAPPDATA%\Kaze\profiles\default\logs\host.log`.

Примечание M0: UI грузится из `ui/dist` по `file://`, поэтому хост временно
добавляет Chromium-флаг `--allow-file-access-from-files` (иначе ES-модули
блокируются CORS). В M1 UI будет отдаваться через схему `kaze://`, флаг уйдёт.

## Тесты

```powershell
cargo test -p kaze-core -p kaze-ipc -p kaze-shell
```

## Обновление CEF

Версия `cef` закреплена в `Cargo.toml` (`=158.1.1`). Каждый бамп — это
обновление безопасности Chromium: поднимаем версию, пересобираем бандл,
прогоняем ручной чек-лист (открытие страниц, вкладки, адблок, приватность).
