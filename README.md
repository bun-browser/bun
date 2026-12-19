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
    активного таба поверх него в `Layout::content` (размеры сайдбара и тулбара
    настраиваются и хранятся в `settings.json`, см. «Кастомизация»);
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
  - **UI:** Shield живёт в панели Widgets (лаунчер ▦ внизу сайдбара или ⋮ в
    тулбаре): счётчик заблокированных запросов активной страницы, пауза на
    сайте, пауза везде (мастер-переключатель) и тумблер «Pin Shield to the
    sidebar» для компактной карточки в сайдбаре (по умолчанию выключен). Кнопка-щит
    в тулбаре дублирует паузу для сайта, на лаунчере Widgets — бейдж-счётчик.
    Пауза хранится в `%LOCALAPPDATA%\Bam\profiles\default\settings.json`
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
- **M3 — готово (приватность):**
  - **сторонние cookies:** `CookieAccessFilter` (`can_send_cookie` /
    `can_save_cookie`) сравнивает сайт cookie с first-party сайтом запроса.
    Для main-frame навигаций берётся URL самой навигации (URL главного фрейма
    в этот момент ещё указывает на предыдущий документ — иначе first-party
    cookies нового сайта блокировались бы при каждом переходе), для
    подресурсов и подфреймов — URL верхнего документа. Свои cookies работают,
    чужие не отправляются и не сохраняются. Выключатель —
    `block_third_party_cookies` в `settings.json`;
  - **DNT / Sec-GPC:** каждый запрос контент-браузера получает `DNT: 1` и
    `Sec-GPC: 1` (`on_before_resource_load`, тумблер `send_dnt` в
    `settings.json`);
  - **WebRTC IP leak protection:** `--webrtc-ip-handling-policy=disable_non_proxied_udp`
    добавляется в browser-процесс и в каждый дочерний процесс
    (`on_before_child_process_launch`). В Chromium 156 старое имя
    `force-webrtc-ip-handling-policy` отсутствует в `libcef.dll`, а
    стандартный whitelist Chromium не пробрасывает свитч в renderer.
    Проверено: `RTCPeerConnection` не собирает ни host-, ни srflx-кандидатов
    (0 кандидатов, публичный IP не утекает);
  - **разрешения deny-by-default:** `PermissionHandler` — камера/микрофон
    (`on_request_media_access_permission` → cancel → `NotAllowedError`),
    геолокация, уведомления и остальные промпты (`on_show_permission_prompt`
    → `DENY`); отказы пишутся в `host.log`;
  - **`--ephemeral` (алиас `--private`):** временный профиль
    `%TEMP%\bam-ephemeral-<pid>`, постоянный профиль не читается и не пишется;
    после shutdown временный каталог удаляется;
  - **DNS-over-HTTPS:** в CEF 156 нет ни свитчей, ни API для DoH
    (chrome-свитчи `dns-over-https-*` отсутствуют в `libcef.dll`, DoH
    настраивается prefs chrome-слоя) — поэтому DoH не заявляется, см.
    «Известные ограничения».
- **Кастомизация и UI — готово:**
  - классические кнопки окна (свернуть / развернуть / закрыть) — в правом
    верхнем углу окна; при узком сайдбаре справа бренд сворачивается до
    иконки, чтобы не пересекаться с кнопками;
  - **ширина сайдбара меняется перетаскиванием его внутреннего края**
    (ручка 8 px внутри сайдбара, подсвечивается акцентом при наведении и
    перетаскивании): 180–480 px, раскладка и контент-браузер следуют за краем
    в реальном времени (обновления UI→shell троттлятся ~33 мс, финальное —
    на отпускании). Двойной клик по ручке — сброс к 256 px, стрелки ←/→ при
    фокусе — ±12 px (WAI-ARIA `separator` c `aria-valuenow`);
  - **панель настроек в стиле Zen** (лаунчер Customize в сайдбаре или ⋮ в
    тулбаре → Widgets): слева навигация с поиском (General, Appearance,
    Privacy & Security, Shortcuts, About), справа — крупный заголовок и
    секции-карточки со строками и переключателями:
    - General: сторона сайдбара (Left/Right), ширина сайдбара (ползунок),
      «Pin Shield to the sidebar», «Reset to defaults»;
    - Appearance: высота тулбара 36–64 px, высота вкладок 28–48 px;
    - Privacy & Security: мастер-переключатель Shield и сводка активных защит
      (сторонние cookies, DNT+GPC, WebRTC, фильтр-листы, deny-by-default
      разрешения, `--ephemeral`);
    - Shortcuts: реальные горячие клавиши; About: движок и стек;
    - поиск фильтрует строки по всем разделам, Esc очищает поиск или
      закрывает панель;
  - значения `ui` (`sidebarSide`, `sidebarWidth`, `toolbarHeight`, `tabHeight`,
    `sidebarShieldWidget`) клампятся на стороне shell (180–480 / 36–64 /
    28–48) и сохраняются в `settings.json`;
  - панели Widgets / Customize открываются поверх viewport: активный
    контент-браузер скрывается (`UiCommand::SetOverlay`), при закрытии, смене
    вкладки, навигации или клике по активной вкладке — возвращается.
- **Следующее:** упаковка (M4).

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
│ │  Svelte: sidebar (табы), toolbar (омнибокс), new-tab фон, панели     │ │
│ │  ┌─ CEF-браузер контента активного таба (z-верх) ──────────────────┐  │ │
│ │  │  страница (Layout::content: x=sidebar_w, y=toolbar_h, остальное)│  │ │
│ │  └────────────────────────────────────────────────────────────────┘  │ │
│ └───────────────────────────────────────────────────────────────────────┘ │
└────────────────────────────────────────────────────────────────────────────┘
```

Сайдбар может быть слева или справа (`sidebarSide`): тогда контент-браузер
занимает `x=0 .. w-sidebar_w`, а тулбар — левую часть окна; кнопки окна всегда
остаются в правом верхнем углу.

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
страницы без восстановления сессии; `--ephemeral` (или `--private`) —
одноразовый профиль в `%TEMP%`, удаляется после выхода;
`BAM_ADBLOCK_LOG=1` — подробный лог блокировок и косметики.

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
профиля (дефолты и приватность, частичный/битый файл, тумблер сайтов,
`UiState` и его клампы 180–480 / 36–64 / 28–48, camelCase); `bam-ipc`:
round-trip и точный JSON-формат команд (camelCase, `tabId`, `toggleShield`,
`setShieldEnabled`, `updateUi`, `setOverlay`, событие `uiChanged` с
`adblockEnabled`); `bam-shell`: геометрия раскладки (sidebar слева/справа,
кастомные sidebar/toolbar, DPI). Всего 53 теста.

## Известные ограничения

- **DNS-over-HTTPS не настроен:** в CEF 156 нет API/свитчей для DoH
  (`dns-over-https-mode` / `dns-over-https-templates` — свитчи chrome-слоя,
  в `libcef.dll` их нет; DoH включается prefs `dns_over_https.*`, недоступными
  в CEF). Используется системный резолвер ОС; строки DoH в Privacy-панели
  намеренно нет. Если CEF добавит API — включить secure DoH (Quad9) и вернуть
  строку в статус.
- **Блокировка сторонних cookies** сравнивает упрощённый ключ сайта
  (`bam_core::url::site_key_from_host`: registrable-домен, для IP — сам IP).
  Это надмножество «third-party» по eTLD+1, но не Public Suffix List целиком;
  для `example.co.uk`-подобных доменов сайт определяется по последним двум
  меткам. Выключатель `block_third_party_cookies` есть только в
  `settings.json` (в UI-панели — информационная строка).
- **WebRTC:** политика `disable_non_proxied_udp` блокирует host/srflx-кандидаты
  и утечку IP, но заодно отключает прямой P2P по UDP (остаются relay/TURN и
  TCP при наличии прокси) — это осознанный компромисс приватности.
- **Narrow-сайдбар:** при ширине < 240 px и сайдбаре справа бренд «Bam»
  скрывается (остаётся иконка), чтобы не пересекаться с кнопками окна.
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
