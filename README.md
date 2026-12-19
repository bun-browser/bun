# Bam

Минималистичный браузер на CEF (Chromium) с оболочкой на Rust и UI на Svelte.
Цели v1: вкладки, адблок, приватность. Платформа v1: Windows x64.

## Статус

- **M0 — готово:** Win32-окно + CEF в sandbox-режиме (bootstrap → `bam.dll`),
  Svelte-UI, sandbox-процессы (renderer/GPU/storage), чистое закрытие, профиль в
  `%LOCALAPPDATA%\Bam\profiles\default`, лог хоста `logs/host.log`.
- **M1 — готово (базовый браузер):**
  - frameless-окно (перетаскивание за UI, изменение размера, maximize/restore по
    рабочей области монитора, DPI awareness Per-Monitor-V2, центрирование);
  - два CEF-браузера в одном окне: UI-браузер на весь клиент + контент-браузер
    активного таба поверх него в `Layout::content` (sidebar 256 / toolbar 44);
  - вкладки: создать / переключить / закрыть (последняя закрытая заменяется
    новой new-tab страницей), ленивое создание контент-браузера, скрытие
    неактивных (`was_hidden`), popup-окна (`target=_blank`) открываются в новой
    вкладке;
  - омнибокс: нормализация ввода (URL / localhost / IPv4 / поиск DuckDuckGo,
    `javascript:`/`data:` не проходят как URL);
  - IPC UI ↔ shell через `CefMessageRouter` (`cefQuery` + JSON-протокол
    `bam-ipc`, push событий через `__bamEmit`);
  - горячие клавиши (глобально, через `CefKeyboardHandler`): Ctrl+T, Ctrl+W,
    Ctrl+L, Ctrl+R/F5, Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+1…9, Alt+←/→;
  - закрытие приложения по ✕ из UI / Alt+F4 с чистым shutdown.
- **M1.5 — готово (restore + оптимизации):**
  - session restore: вкладки (title + url), активная вкладка и геометрия окна
    (нормальный прямоугольник + `maximized`) пишутся в
    `%LOCALAPPDATA%\Bam\profiles\default\session.json` атомарно (tmp + rename)
    после каждого изменения и при закрытии; `--url=` при старте отключает
    восстановление (открывается только указанный адрес);
  - ленивое восстановление: после запуска грузится только активная вкладка,
    остальные — «спящие» (в списке, с заголовком и тусклым значком), браузер
    создаётся при первом клике;
  - авто-засыпание: неактивные вкладки выгружаются после 5 минут простоя или
    когда живых контент-браузеров больше 8 (LRU); при активации страница
    перезагружается. Порог для тестов: `BAM_TAB_IDLE_SECS=<сек>`;
  - CEF-флаги против фоновой активности: `--disable-background-networking`,
    `--disable-component-update`, `--disable-domain-reliability`, `--no-pings`,
    `--disable-breakpad`, `--disable-sync`,
    `--disable-features=Translate,MediaRouter,OptimizationHints,AutofillServerCommunication,InterestFeedContentSuggestions`
    (минус: компоненты вроде CRLSet/Widevine больше не обновляются).
- **Оптимизации (M1.6):**
  - `--process-per-site`: вкладки одного сайта делят один renderer-процесс
    (3 вкладки example.com стоят как одна); разные сайты по-прежнему изолированы
    по процессам. Компромисс: падение renderer'а уносит все вкладки этого сайта,
    и вкладки одного сайта не изолированы друг от друга (как Chrome на Android);
  - отключён spare renderer Chromium (`SpareRendererForSitePerProcess`) —
    минус один процесс (~30 МБ) на каждом старте;
  - `panic = "abort"` в release-профиле; `host.log` с таймстампами `[+Nms]`
    для чтения фаз запуска;
  - замеры release-сборки (bundle, Windows 10, i5-1135G7, профиль с cold-кешем
    после пересборки / warm):

    | Сценарий | Окно | UI готов | Процессы | Renderer'ы | Working set | Private |
    |---|---|---|---|---|---|---|
    | 1 вкладка (cold) | 2.4 с | 2.7 с | 6 | 2 | 364 МБ | 214 МБ |
    | 1 вкладка (warm) | 0.24 с | 0.49 с | 6 | 2 | 365 МБ | 222 МБ |
    | 3 вкладки, один сайт | 0.35 с | 0.65 с | 6 | 2 | 368 МБ | 220 МБ |
    | 5 вкладок, 5 сайтов | 0.33 с | 0.67 с | 10 | 6 | 677 МБ | 382 МБ |

    (до оптимизаций: +1 renderer и +22 МБ WS на старте; 3 вкладки одного сайта —
    8 процессов / 4 renderer'а / 490 МБ WS / 282 МБ private; 5 разных сайтов —
    718 МБ WS / 408 МБ private).
- **M2 — готово (Shield: адблок и антитрекинг):**
  - движок `adblock-rust` 0.13.9 (тот же, что в Brave); списки в `lists/`
    (EasyList, EasyPrivacy, uBlock filters / privacy / quick-fixes / unbreak,
    ~4.6 МБ) — `xtask bundle` копирует их в `<bundle>/lists`; свой каталог:
    `--lists=<dir>` / `BAM_LISTS_DIR`;
  - **сетевая блокировка:** `ResourceRequestHandler::OnBeforeResourceLoad`
    (IO-поток CEF) отменяет запрос (`RV_CANCEL`) при совпадении с правилом;
    главный фрейм никогда не блокируется; UI-браузер исключён из фильтрации;
  - **косметика:** при `on_load_end` в страницу инжектится бутстрап-скрипт:
    он собирает классы/id DOM и через `cefQuery` (отдельный обработчик
    `CosmeticHandler`, только для контент-браузеров) получает CSS —
    hostname-селекторы из `url_cosmetic_resources` + generic-правила из
    `hidden_class_id_selectors`; `MutationObserver` перезапрашивает CSS при
    появлении новых классов/id; стиль живёт в `<style id="bam-cosmetic">`;
  - движок собирается в фоновом потоке при старте (~1.3 с в debug); запросы
    до готовности проходят без фильтрации;
  - **UI:** карточка Shield в сайдбаре показывает счётчик заблокированных
    запросов для активной страницы и тумблер паузы для сайта; кнопка-щит в
    тулбаре дублирует тумблер. Пауза хранится в
    `%LOCALAPPDATA%\Bam\profiles\default\settings.json`
    (`adblock_enabled`, `disabled_sites`), при переключении страница
    перезагружается. Счётчик сбрасывается на каждый новый документ,
    обновления UI троттлятся (250 мс); при `BAM_ADBLOCK_LOG=1` в `host.log`
    пишутся заблокированные URL и решения косметики;
  - **ограничения:** scriptlets (`##+js(...)`) не исполняются (нет ресурсов
    scriptlet-движка), `$redirect` игнорируется (запрос просто блокируется),
    косметика применяется после загрузки (возможна кратковременная вспышка),
    на `localhost`/`127.0.0.1` generic-косметика отключена самим EasyList
    (`$generichide`-исключение), после паузы щита скрипты могут осесть в
    memory-кэше рендерера.
- **Следующее:** приватность (M3), упаковка (M4).

## Структура

```
bam/
├─ crates/
│  ├─ app/      бинарь bam: CEF-хост, окно Win32, вкладки, IPC-мост, UI-сервер
│  ├─ core/     профили, нормализация URL, маппинг путей UI-бандла
│  ├─ shell/    геометрия раскладки (sidebar + toolbar + content)
│  ├─ ipc/      типизированный протокол UI <-> shell (serde, camelCase)
│  └─ xtask/    сборка бандла `cargo run -p bam-xtask -- bundle [--release]`
├─ ui/          Svelte 5 + Vite 8 + TypeScript
├─ lists/       фильтр-листы adblock (*.txt), копируются в <bundle>/lists
└─ Cargo.toml
```

**Бренд:** Bam — белый контурный заяц на прозрачном фоне. Ассеты в
`ui/public/`: `bam-icon.png` (заяц для сайдбара и new-tab экрана),
`bam-logo.png` (горизонтальный логотип), `bam.ico` (многоразмерный 16…256 px).
Иконка окна (панель задач, Alt+Tab) ставится в рантайме через `WM_SETICON` из
`<bundle>/ui/bam.ico`: исполняемый файл бандла — это CEF `bootstrap.exe`, в
ресурсы которого свой значок не встроить.

## Как устроено

```
┌─ главное окно Win32 (frameless, WM_NCCALCSIZE→0, resize в WM_NCHITTEST) ─┐
│ ┌─ CEF-браузер UI (весь клиент, z-низ) ─────────────────────────────────┐ │
│ │  Svelte: sidebar (табы), toolbar (омнибокс), new-tab фон             │ │
│ │  ┌─ CEF-браузер контента активного таба (z-верх) ──────────────────┐  │ │
│ │  │  страница (Layout::content: x=256, y=44, остальное)            │  │ │
│ │  └────────────────────────────────────────────────────────────────┘  │ │
│ └───────────────────────────────────────────────────────────────────────┘ │
└────────────────────────────────────────────────────────────────────────────┘
```

- **UI-бандл** (`ui/dist`) отдаётся крошечным loopback-HTTP-сервером внутри
  браузерного процесса: `http://127.0.0.1:<эпhemeral-port>/s/<random-token>/`.
  Так UI получает нормальный origin (ES-модули работают без флагов), а сервер
  недоступен извне и не угадывается другими локальными процессами.
- **Почему не `bam://`:** в CEF 156 и 158 (проверено, sandbox и non-sandbox)
  регистрация *любой* кастомной схемы ломает network service
  (`NetworkContext` → `VALIDATION_ERROR_DESERIALIZATION_FAILED`), и страницы
  перестают грузиться. Вернёмся к схеме, когда баг уйдёт в CEF.
- **Почему CEF 156.7.0, а не 158.1.1:** та же история с кастомными схемами
  воспроизводится и на 158; 156 — последний стабильный релиз с рабочим
  поведением. Версия крейта закреплена в `Cargo.toml`; каждый бамп — это
  обновление безопасности Chromium, после бампа прогонять сценарии из
  «Проверки».
- **IPC:** UI → shell — `window.cefQuery({request: JSON(UiCommand), onSuccess,
  onFailure})`; shell → UI — `Frame::ExecuteJavaScript("window.__bamEmit(...)")`.
  Команды выполняются отложенной задачей на UI-потоке: `cef-rs`-роутер держит
  свои мьютексы во время `on_query_str`, и синхронные вызовы CEF изнутри
  (например `LoadURL` → `OnBeforeBrowse`) приводили бы к самодедлоку.
- **Закрытие вкладки:** уничтожается HWND контент-браузера (`DestroyWindow`),
  CEF шлёт `on_before_close` только ему. `CefBrowserHost::CloseBrowser` для
  Alloy child-браузеров закрывает всё окно-владелец, поэтому не используется.

## Сборка (Windows)

Нужно: Rust (stable, MSVC), Visual Studio Build Tools 2022 с workload C++,
CMake, Ninja, Node.js LTS.

```powershell
# 1. UI (после изменений в ui/)
cd ui
npm.cmd install
npm.cmd run build          # -> ui/dist/index.html

# 2. Бандл: target/bundle/{bam.exe (bootstrap), bam.dll, CEF 156, bam.exe.manifest, ui/}
cd ..
cargo run -p bam-xtask -- bundle          # debug; добавь --release для релиза

# 3. Запуск
.\target\bundle\bam.exe
.\target\bundle\bam.exe --url=https://example.com/   # открыть URL при старте
```

Полезные ключи: `--ui=<dir>` / `BAM_UI_DIR` — свой каталог UI;
`--remote-debugging-port=9333` — CDP для отладки обеих страниц
(`http://127.0.0.1:9333/json/list`); `BAM_TAB_IDLE_SECS=<сек>` — сократить
таймаут засыпания вкладок для тестов; `--url=<url>` — стартовать с указанной
страницы без восстановления сессии.

Лог хоста: `%LOCALAPPDATA%\Bam\profiles\default\logs\host.log`
(создание/закрытие браузеров, команды, старт/выход). CEF-лог (WARNING+):
`logs\cef.log`.

## Тесты

```powershell
cargo test -p bam-core -p bam-ipc -p bam-shell
```

`bam-core`: профили, нормализация URL (поиск/URL/localhost/IP, опасные схемы),
извлечение хоста и ключ сайта (`example.co.uk` и т.п.), разбор путей UI, сессия
(round-trip, битый/чужой файл → нет сессии, атомарная замена файла), настройки
профиля (дефолты, частичный/битый файл, тумблер сайтов); `bam-ipc`: round-trip
и точный JSON-формат команд (camelCase, `tabId`, `toggleShield`); `bam-shell`:
геометрия раскладки и DPI. Всего 48 тестов.

## Известные ограничения

- Нет поиска по странице, зума, контекстного меню (стандартное Chromium-меню
  CEF ещё не отключено), скачивания идут дефолтной логикой CEF.
- История навигации (back/forward) после засыпания/восстановления вкладки
  теряется — сохраняются только URL вкладки.
- Session restore не хранит состояние скролла/форм (это делает только
  полноценный bfcache-снапшот, в планах).
- `--process-per-site`: вкладки одного сайта живут в одном renderer-процессе
  (память vs изоляция). Если нужна строгая изоляция каждой вкладки — убрать
  switch `process-per-site` из `on_before_command_line_processing`.
- `--renderer-process-limit` в CEF не ограничивает число рендереров (проверено:
  5 сайтов + лимит 3 → всё равно 6 рендереров); фактический предел задаёт
  наше засыпание вкладок (8 живых контент-браузеров).
- Drag-регион: перетаскивание начинается с движения мыши по brand-row /
  toolbar / пустому месту сайдбара; на элементах управления — обычные клики.
- UI-сервер слушает loopback с токеном в пути; это не криптографическая защита,
  а защита от случайного доступа соседних процессов.
