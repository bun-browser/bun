# Bun — разработка и заметки

Внутренний журнал разработки: архитектура, статус функций, сборка и тесты.
Пользовательская витрина и установка — в корневом [README](../README.md);
процесс релиза — в [RELEASING.md](RELEASING.md).

Минималистичный браузер на CEF (Chromium) с оболочкой на Rust и UI на Svelte.
Цели v1: вкладки, адблок, приватность. Платформы: Windows x64 и Linux x86_64 (X11/XWayland).

## Статус

- **M0 — готово:** Win32-окно + CEF в sandbox-режиме (bootstrap → `bun.dll`),
  Svelte-UI, sandbox-процессы (renderer/GPU/storage), чистое закрытие, профиль в
  `%LOCALAPPDATA%\Bun\profiles\default`, лог хоста `logs/host.log`.
- **M1 — готово (базовый браузер):**
  - frameless-окно (перетаскивание за UI, изменение размера, maximize/restore по
    рабочей области монитора, DPI awareness Per-Monitor-V2, центрирование);
  - CEF-браузеры в одном окне: UI-браузер на весь клиент + контент-браузер
    активного таба поверх него в `Layout::content` (по умолчанию — классическая
    полоса вкладок сверху + тулбар, как в обычных браузерах; сайдбар
    слева/справа и размеры настраиваются в `settings.json`, см.
    «Кастомизация»); меню «⋮» — отдельное маленькое popup-окно со своим
    CEF-браузером (роль `Menu`);
  - вкладки: создать / переключить / закрыть (последняя закрытая заменяется
    новой new-tab страницей), ленивое создание контент-браузера, скрытие
    неактивных (`was_hidden`), popup-окна (`target=_blank`) открываются в новой
    вкладке;
  - омнибокс: нормализация ввода (URL / localhost / IPv4 / поиск через
    выбранный поисковик, по умолчанию Google; `javascript:`/`data:` не проходят
    как URL);
  - IPC UI ↔ shell через `CefMessageRouter` (`cefQuery` + JSON-протокол
    `bun-ipc`, push событий через `__bunEmit`);
  - горячие клавиши (глобально, через `CefKeyboardHandler`): Ctrl+N, Ctrl+T,
    Ctrl+W, Ctrl+L, Ctrl+R/F5, Ctrl+, (Settings), Ctrl+B/H/J (закладки/история/
    загрузки), Ctrl+F (поиск по странице), Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+1…9,
    Alt+←/→, F11 (полноэкранный режим);
  - закрытие приложения по ✕ из UI / Alt+F4 с чистым shutdown.
- **M1.5 — готово (restore + оптимизации):**
  - session restore: вкладки (title + url), активная вкладка и геометрия окна
    (нормальный прямоугольник + `maximized`) пишутся в
    `%LOCALAPPDATA%\Bun\profiles\default\session.json` атомарно (tmp + rename)
    после каждого изменения и при закрытии; `--url=` при старте отключает
    восстановление (открывается только указанный адрес);
  - ленивое восстановление: после запуска грузится только активная вкладка,
    остальные — «спящие» (в списке, с заголовком и тусклым значком), браузер
    создаётся при первом клике;
  - авто-засыпание: неактивные вкладки выгружаются после 2 минут простоя или
    когда живых контент-браузеров больше 8 (LRU); вкладки, проигрывающие
    аудио/видео (внутристраничная проба шлёт `{type:"audible"}` через
    `cefQuery`), не выгружаются, пока звук играет; при активации страница
    перезагружается. Порог для тестов: `BUN_TAB_IDLE_SECS=<сек>`;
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
    `--lists=<dir>` / `BUN_LISTS_DIR`;
  - **сетевая блокировка:** `ResourceRequestHandler::OnBeforeResourceLoad`
    (IO-поток CEF) отменяет запрос (`RV_CANCEL`) при совпадении с правилом;
    главный фрейм никогда не блокируется; UI-браузер исключён из фильтрации;
  - **косметика:** при `on_load_end` в страницу инжектится бутстрап-скрипт:
    он собирает классы/id DOM и через `cefQuery` (отдельный обработчик
    `CosmeticHandler`, только для контент-браузеров) получает CSS —
    hostname-селекторы из `url_cosmetic_resources` + generic-правила из
    `hidden_class_id_selectors`; `MutationObserver` перезапрашивает CSS при
    появлении новых классов/id; стиль живёт в `<style id="bun-cosmetic">`;
  - движок собирается в фоновом потоке при старте (~1.3 с в debug); запросы
    до готовности проходят без фильтрации;
  - **UI:** Shield живёт в панели Widgets (лаунчер ▦ внизу сайдбара или ⋮ в
    тулбаре): счётчик заблокированных запросов активной страницы, пауза на
    сайте, пауза везде (мастер-переключатель) и тумблер «Pin Shield to the
    sidebar» для компактной карточки в сайдбаре (по умолчанию выключен). Кнопка-щит
    в тулбаре дублирует паузу для сайта, на лаунчере Widgets — бейдж-счётчик.
    Пауза хранится в `%LOCALAPPDATA%\Bun\profiles\default\settings.json`
    (`adblock_enabled`, `disabled_sites`), при переключении страница
    перезагружается. Счётчик сбрасывается на каждый новый документ,
    обновления UI троттлятся (250 мс); при `BUN_ADBLOCK_LOG=1` в `host.log`
    пишутся заблокированные URL и решения косметики;
  - **Shield до уровня uBlock — готово:**
    - bundle ресурсов `lists/resources.json` (26 scriptlet/redirect-ресурсов:
      `set-constant`, `abort-on-property-read/write`, `prevent-setTimeout/Interval`,
      `noeval`, `nowebrtc`, `addEventListener-defuser`, `remove-attr/class`,
      `json-prune`; redirect-ресурсы `noopjs/noop.txt/css/html/json`, `1x1.gif`,
      `noop-0.1s.mp3`, заглушки google-analytics/googletagservices/
      googlesyndication/adsbygoogle/doubleclick/amazon, `noop-vast2/3.xml`,
      `noop-vmap1.xml`); `adblock-rust` собран с feature `css-validation`;
    - **сетевые действия:** `$redirect` подменяет URL на `data:`-ресурс
      (`request.set_url`), `$removeparam` переписывает URL запроса (работает для
      document/subdocument/xhr — ограничение `adblock-rust`), обычная блокировка
      — `RV_CANCEL`;
    - **процедурные косметические фильтры:** `CosmeticHandler` возвращает JSON
      `{css, procedural, generichide}`; JS-бутстрап применяет CSS и процедурные
      операторы (`:has-text`, `:min-text-length`, `:upward`, `:matches-attr`,
      `:matches-css`/`-before`/`-after`, `:matches-path`, `:xpath`, `:remove`,
      `:style`, `:remove-attr`, `:remove-class`) с `MutationObserver`;
    - **скриплеты `##+js(...)`:** инжектятся в `on_load_end` (не на
      document-start — ограничение `CefFrame::ExecuteJavaScript`), поэтому
      страница может успеть выполнить часть скриптов до инъекции;
    - **UI Settings → Privacy & Security → Filter lists & My filters:**
      тумблеры 6 встроенных списков (`disabled_lists`), textarea «My filters»
      (`custom_filters`, uBlock-совместимые правила: сетевые, `$redirect`,
      `$removeparam`, косметика, процедурные, скриплеты), **Custom filter
      lists** (URL списка `.txt`: только `https://` или loopback, приватные
      хосты и HTTPS→HTTP редиректы блокируются; скачивание через WinHTTP с
      лимитом 8 МБ, кэш в `profile/lists-cache/<fnv>.txt`,
      тумблер/удаление/Refresh lists),
      **Block element…** (элемент-пикер/zapper: Ctrl+Shift+E или кнопка; правило
      `<host>##<селектор>` с одноразовым токеном добавляется в My filters и
      применяется сразу);
    - после изменения настроек движок пересобирается в фоне, активные страницы
      перезагружаются, конфиг рассылается во все окна (`shieldConfigChanged`);
    - **ограничения:** скриплеты не document-start; `$removeparam` — не для
      script; hostname-якорь с портом (`||127.0.0.1:8765/...`) в `adblock-rust`
      не матчится (использовать path-правила); `generichide` EasyList отключает
      generic-косметику на `127.0.0.1`/`localhost`; на страницах расширений и
      loopback-UI Shield не применяется; после паузы щита скрипты могут осесть в
      memory-кэше рендерера; косметика применяется после загрузки (возможна
      кратковременная вспышка).
- **M3 — готово (приватность):**
  - **сторонние cookies:** `CookieAccessFilter` (`can_send_cookie` /
    `can_save_cookie`) сравнивает сайт cookie с first-party сайтом запроса.
    Для main-frame навигаций берётся URL самой навигации (URL главного фрейма
    в этот момент ещё указывает на предыдущий документ — иначе first-party
    cookies нового сайта блокировались бы при каждом переходе), для
    подресурсов и подфреймов — URL верхнего документа. Свои cookies работают,
    чужие не отправляются и не сохраняются. Выключатель — тумблер **Block
    third-party cookies** в Settings → Privacy & Security
    (`block_third_party_cookies` в `settings.json`); переключение сохраняет
    настройку и перезагружает активные страницы;
  - **DNT / Sec-GPC:** каждый запрос контент-браузера получает `DNT: 1` и
    `Sec-GPC: 1` (`on_before_resource_load`, тумблер **Send tracking opt-out
    signals** в Privacy & Security / `send_dnt` в `settings.json`);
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
    `%TEMP%\bun-ephemeral-<pid>-<random>`, постоянный профиль не читается и не
    пишется; после shutdown временный каталог удаляется, а при старте
    подчищаются `bun-ephemeral-*` старше недели (от упавших запусков);
  - **DNS-over-HTTPS (DoH):** имя хоста резолвится локальным роутером Bun
    (`DohResolver`, RFC 8484 поверх WinHTTP с HTTP/2 — Quad9 требует HTTP/2):
    CEF-браузеры ходят через локальный SOCKS5-прокси
    (`--proxy-server=socks5://127.0.0.1:<port>`), а внутренние WinHTTP-клиенты
    (favicon/фильтры/расширения) — через локальный HTTP CONNECT-прокси; оба
    резолвят через общий `DohResolver`. По умолчанию Quad9 (`9.9.9.9`), пресеты
    Cloudflare (`1.1.1.1`), Google (`dns.google`) и Custom URL; в строгом
    режиме (strict) fallback на системный DNS запрещён, иначе при недоступности
    резолвера происходит fallback с предупреждением. Закрыты DNS/QUIC/WebRTC
    утечки: `--disable-quic`, `--dns-prefetch-disable`, `--proxy-bypass-list`
    (только loopback), расширенный `--disable-features` (NetworkPrediction,
    PreconnectToSearch, UseDnsHttpsSvcb); WinHTTP-клиенты — через
    `WINHTTP_ACCESS_TYPE_NAMED_PROXY` (без обхода системного DNS). Внешний
    upstream через Tor SOCKS5 — следующий этап.
- **Кастомизация и UI — готово:**
  - **классическая раскладка по умолчанию:** горизонтальная полоса вкладок
    сверху (`sidebarSide: "top"`), под ней тулбар; контент начинается под ними.
    Слева/справа — вертикальный сайдбар (`"left"` / `"right"`), в том числе с
    перетаскиванием ширины за внутренний край (180–480 px, двойной клик — 256,
    стрелки ←/→ — ±12 px; WAI-ARIA `separator`). В Top-режиме ручки ресайза
    нет, а высота полосы вкладок задаётся «Tab height» (28–48 px);
  - классические кнопки окна (свернуть / развернуть / закрыть) — в правом
    верхнем углу: в Top-режиме они живут в полосе вкладок (её правый отступ
    142 px), в боковых режимах — в тулбаре/верхней строке сайдбара; при узком
    сайдбаре справа бренд сворачивается до иконки;
  - **меню «⋮»:** кнопка в тулбаре открывает отдельное popup-окно (WS_POPUP
    поверх главного, без рамки, со скруглённой областью; отдельный
    CEF-браузер роли `Menu` со страницей `menu.html` из того же UI-бандла,
    сервится тем же loopback-сервером). Пункты: New Tab (Ctrl+T), New Window
    (Ctrl+N), History (Ctrl+H), Downloads (Ctrl+J), Extensions, Widgets,
    Settings (Ctrl+,), About Bun, Exit (Alt+F4); Ctrl+B открывает окно
    закладок (см. ниже); навигация стрелками/Home/End,
    Esc закрывает, потеря активации (клик вне меню) закрывает; страница сама
    сообщает высоту (`ResizeMenu`), окно подстраивается и прижимается к
    рабочей области монитора;
  - **Settings — модальное окно поверх всего браузера** (не вкладка и не
    «второй браузер»): затемнённый фон, центрированное окно 1040×700 со своей
    навигацией; открывается из меню «⋮» или по Ctrl+,; активный
    контент-браузер скрывается (`SetOverlay`), закрытие — X, Esc, клик по
    фону; при смене вкладки/навигации диалог закрывается;
    - General: язык интерфейса и документации (**Language**) и выбор
      поисковика (**Search engine**);
    - Appearance: вся визуальная кастомизация в одном разделе — тема/акцент/
      поверхность, **выбор раскладки карточками-превью** (Top tabs / Sidebar
      left / Sidebar right — миниатюры окна, как в Zen), ширина сайдбара,
      высота тулбара 36–64 px, высота вкладок 28–48 px, переключатели «Show
      the new tab button», «New tab button at the bottom» (переносит
      «+ New tab» вниз сайдбара в Left/Right-раскладках; в Top остаётся в
      полосе вкладок), «Always show tab close buttons», «Show support button»
      и «Restore default layout»;
    - Widgets: карточка Shield (счётчик, пауза на сайте / везде, статус),
      «Pin Shield to the sidebar»;
    - Privacy & Security: мастер-переключатель Shield, сводка защит, «Filter
      lists & My filters» (тумблеры списков, My filters, custom lists, picker);
    - Shortcuts: реальные горячие клавиши; About: движок и стек;
    - поиск фильтрует строки по всем разделам, Esc очищает поиск / закрывает;
  - значения `ui` (`sidebarSide`, `sidebarWidth`, `toolbarHeight`, `tabHeight`,
    `sidebarShieldWidget`, `showNewTabButton`, `newTabButtonBottom`,
    `alwaysShowTabClose`) клампятся
    на стороне shell (180–480 / 36–64 / 28–48) и сохраняются в `settings.json`.
- **Transfer & Backup (готово):** перенос браузера между устройствами без аккаунтов и
  облака — вручную, через файл `.bun` (zip с читаемым `manifest.json`). Раздел
  **Settings → Transfer & Backup** (⋮ → Settings) с двумя уровнями:
  - **Settings key (лёгкий ключ):** `manifest.json` + `settings.json` +
    `session.json` (раскладка, Shield, паузы сайтов, приватность, открытые
    вкладки и геометрия окон) + `bookmarks.json`, если в профиле есть закладки
    (в `contents` появляется `"bookmarks"`). Без секретов и без шифрования,
    ~1 КБ. Экспорт и импорт через системные Save/Open-диалоги; после выбора
    файла показывается предпросмотр (дата, версия Bun, число вкладок/пауз,
    раскладка, список вкладок) и выбор: применить настройки (сразу, с
    перезагрузкой активных страниц если изменился статус Shield), **заменить
    закладки** (если они есть в ключе) и вкладки — **добавить** (спящими) или
    **заменить все** (активная вкладка из ключа загружается сразу);
  - **Full snapshot (полный снимок):** всё то же + **cookies** (через глобальный
    CEF `CookieManager`: имена, значения, домены, пути, Secure/HttpOnly, срок,
    SameSite — включая HttpOnly-сессии) + данные сайтов из
    `profile/data/Default` (`Local Storage`, `IndexedDB`, `Session Storage`,
    `WebStorage`) + `History` + собственные файлы Bun из корня профиля
    (`bookmarks.json`, `history.jsonl`, `downloads.json` — в архиве лежат под
    `storage/Bun Library/...`, в манифесте `contents` содержит `"library"`).
    Кэши (`Cache`, `Code Cache`, GPU-кэши и т.п.) не переносятся. Снимок
    **всегда шифруется паролем** (Argon2id: 19 456 КиБ, t=2, p=1, случайная
    соль + XChaCha20-Poly1305); без пароля экспорт отклоняется. `manifest.json`
    остаётся читаемым для предпросмотра, шифрованный payload лежит в
    `payload.bin`. При импорте: предпросмотр
    (дата, версия, счётчики, вкладки), ввод пароля (ошибка «Wrong password or
    corrupted snapshot» без побочных эффектов), подтверждение в два шага;
  - **снимок делается на закрытом CEF:** экспорт собирает cookies и снимок
    настроек в памяти, затем окно закрывается; после `shutdown()` (файлы
    SQLite/LevelDB согласованы) `host::run_post_shutdown()` пишет архив и
    перезапускает `bun.exe` (без `--url`/`--ephemeral`). Импорт так же:
    бэкап текущего профиля в `backups/before-import-<stamp>/` (settings,
    session, bookmarks, history.jsonl, downloads.json, cookies, storage;
    хранятся 3 последних), замена `settings.json` / `session.json`, данных
    сайтов, `History` и файлов `Bun Library` (старые снимки без `"library"`
    закладки/историю/загрузки не трогают), запись `pending-cookies.json`;
    при следующем старте cookies импортируются **до** открытия вкладок
    (удалить все → установить → `flush_store`, затем `open_start_url`) и файл
    удаляется; результат показывается баннером в разделе (хранится в
    `transfer-state.json` до закрытия);
  - защита при чтении чужих файлов: проверка `format`/`formatVersion`, запрет
    абсолютных путей, `..`, дисков и управляющих символов в именах, лимит
    записей (20 000) и распаковки (1 ГиБ), проверка параметров KDF, whitelist
    каталогов профиля; ошибки не применяют частично; размер `.bun` и
    `pending-cookies.json` ограничивается до чтения; при импорте сессии/вкладок
    допускаются только URL схем `http`/`https` и new-tab; scriptlet-правила
    (`##+js(`, `#%#`) из импортируемых `custom_filters` вырезаются; файлы
    `Bun Library` применяются только если они реально присутствуют в
    (аутентифицированной при шифровании) секции `storage`, а не по флагу
    манифеста; WinHTTP-загрузки (иконки, списки, CRX) не допускают
    HTTPS→HTTP-редиректов;
  - `--ephemeral`: полные снимки отключены (лёгкий ключ работает); для
    тестов/автоматизации диалогов есть dev-хук `BUN_DIALOG_PATH=<файл>` —
    Save/Open-диалоги сразу возвращают этот путь.
- **Bun Extensions (мини-движок расширений) — готово:** CEF 156 не даёт
  публичного API Chrome-расширений, поэтому поверх content-слоя сделан
  совместимый слой для простых расширений (блокировщики по-прежнему делает
  встроенный Shield, CRX uBlock Origin не ставится):
  - **форматы:** unpacked-папка (`Load unpacked…`), `.zip`, `.crx` (CRX2 и
    CRX3: заголовок, protobuf-парсер, **криптографическая проверка подписи**
    через `ring` — RSA PKCS#1 SHA-256 и ECDSA P-256 ASN.1 DER; в CRX3
    проверяется `signed_header_data` и подпись `"CRX3 SignedData\0" + len +
    signed_header_data + zip`, в CRX2 — подпись над zip; id расширения =
    первые 16 байт SHA-256 встроенного публичного ключа, для CRX — с
    проверкой совпадения с запрошенным id; подменённый/неподписанный CRX
    отклоняется; безопасная распаковка zip с лимитами 64 МБ/100 МБ/5000
    файлов и ограничением фактически записанных байт; `Install from file`
    проверяет размер файла до чтения; `Load unpacked` не перезаписывает
    расширение с тем же id, установленное из store/файла;
  - **Chrome Web Store:** на `https://chromewebstore.google.com/*` в main-frame
    инжектится helper-скрипт с кнопкой **Install in Bun**: id берётся из URL,
    CRX скачивается с официального update-сервиса Google
    (`clients2.google.com/service/update2/crx`, WinHTTP), затем в UI
    показывается модалка подтверждения (иконка, версия, описание, разрешения
    и хосты) → `ConfirmExtensionInstall`; расширение кладётся в
    `profile/extensions/<id>/`, состояние — `extensions.json`, storage —
    `ext-storage/<id>.json` (in-memory кэш на время работы, атомарная запись
    при изменениях); запрос `storeInstall` принимается только от main-frame на
    `https://chromewebstore.google.com/`;
  - **манифест (MV2/MV3-подмножество):** `content_scripts` (`matches`/
    `exclude_matches`, `js`, `css`; порт в host-паттерне игнорируется),
    `action`/`browser_action` (`default_popup`, `default_icon`, `default_title`),
    `background` (`scripts`/`service_worker`/`page`), `icons`, `permissions`,
    `host_permissions`, локализация `__MSG_*__` через `_locales`;
  - **изоляция origin:** UI-бандл и страницы расширений отдаются **разными**
    loopback-серверами: UI — `127.0.0.1:<port>/s/<token>/`, расширения —
    отдельный сервер на `127.0.0.2:<port>/s/<server-token>/x/<extSecret>/...`
    (fallback `127.0.0.1` только если 127/8 недоступен), у каждого расширения
    свой случайный секрет в пути; UI-сервер больше не обслуживает `ext-*`;
    разные origin/site → отдельный renderer-процесс; оба сервера проверяют
    заголовок `Host`, отдают CSP (UI) и не принимают методы кроме GET/HEAD;
    токены генерируются через `getrandom`;
  - **content scripts:** инжектятся в main frame на `on_load_end`; код
    расширения оборачивается в IIFE с локальными `chrome`/`browser`, поэтому
    на странице не появляются `window.chrome`, `window.browser` и
    `window.__bunExtDispatchMessage`; `runtime` (sendMessage/onMessage/
    getManifest/getURL/id), `storage` (local/sync/session get/set/remove/clear
    + onChanged; требуется разрешение `storage`, квота 5 МиБ на расширение),
    `tabs` (query/sendMessage/create; `tabs.query` без разрешения `tabs` не
    отдаёт URL/title, `tabs.sendMessage` требует `tabs`), `action`/
    `browserAction` (setBadgeText и др.), `i18n`, `extension`,
    `alarms`/`notifications`/`contextMenus` (заглушки); приём сообщений из
    background идёт через скрытый read-only приёмник со случайным именем и
    секретом (per-document capability, привязанный к browser id + URL
    страницы; закрывается при уходе со страницы/закрытии браузера);
  - **авторизация RPC:** для content-скриптов — capability из
    `CONTENT_CAPS` (ext id + cap + URL документа + browser id); для
    popup/background — проверка роли, ext id, main-frame и URL собственной
    страницы расширения; `ExtRpc` от страницы/чужого расширения/с неверным
    cap отклоняется (`denied`, запись в `host.log`); ответы на
    `tabs.sendMessage` используют случайные reply-токены с TTL 45 с и
    проверкой отправителя; навигация extension-браузеров на внешние URL
    блокируется в `on_before_browse`;
  - **popup:** отдельное frameless WS_POPUP-окно `BunExtPopupWindow`
    (роль `ExtPopup`), страница `ext-page/<id>/<popup>` отдаётся
    extension-сервером под секретным префиксом с инжектом `ext-shim.js`;
    popup сам подгоняет размер под контент (`popup.resize`), закрывается при
    потере активации/смене вкладки/навигации/открытии меню или overlay;
  - **фон (ленивый):** скрытый дочерний CEF-браузер (`Role::ExtBackground`) с
    `ext-bg/<id>.html` (шим + background scripts/service worker как page
    script) на extension-origin; один background на расширение. Он **не
    запускается при старте браузера**: первый `chrome.runtime.sendMessage`
    (из content/popup) или открытие popup расширения стартует его, а
    сообщения, пришедшие до `on_load_end` background-страницы, ставятся в
    очередь и доставляются после загрузки скриптов; если background уже
    работал, при закрытии окна-родителя он переезжает в другое окно;
    `chrome.runtime.sendMessage` из popup/content ходит в background и
    возвращает ответ (callback/Promise), `chrome.tabs.sendMessage` — обратно в
    content; бейдж из `action.setBadgeText` появляется после первого запуска
    background (лениво);
  - **UI:** иконки включённых расширений в тулбаре (иконка или буква, бейдж из
    `action.setBadgeText`; клик открывает popup у иконки, без popup — страницу
    Extensions), пункт **Extensions** в меню «⋮» и страница Extensions:
    список (иконка, имя, версия, источник, описание, permissions, ошибки),
    `Open`, `Reload`, удаление, тумблер вкл/выкл, `Load unpacked…`,
    `Install from file…`; ошибки загрузки показываются модалкой;
  - **IPC:** `ExtensionInfo`, `ExtensionInstallPrompt`, команды
    `RequestExtensions`, `SetExtensionEnabled`, `RemoveExtension`,
    `ReloadExtension`, `LoadUnpackedExtension`, `InstallExtensionFile`,
    `ConfirmExtensionInstall`, `CancelExtensionInstall`, `OpenExtensionPopup`,
    `CloseExtensionPopup`, `ResizeExtensionPopup`, события
    `extensionsChanged`/`extensionInstallPrompt`; команды shell доступны
    только доверенным UI-браузерам, `extRpc`/`storeInstall` — только
    контент-браузерам и поверхностям расширений (`ExtRpcHandler`);
  - **ограничения:** нет isolated worlds (content scripts и шим работают в
    main world страницы, как и косметика Shield; страница теоретически может
    перехватить `cefQuery`/встроенные функции до инъекции шима — остаточный
    риск main-world подхода), нет полноценного Chrome API (webRequest,
    declarativeNetRequest, identity, offscreen, nativeMessaging и т.п.
    отсутствуют или заглушены), background — страница, а не ServiceWorker
    (MV3 service worker запускается как обычный скрипт), content scripts не
    инжектятся в подфреймы, `on_load_end` вместо `document_start`; в
    `--ephemeral` расширения отключены, Transfer их не переносит.
- **Темы, шрифт и акцентный цвет — готово:** Settings → Appearance → «Color & finish»:
  выбор акцентного цвета (8 мягких пастельных свотчей + `<input type=color>` +
  hex-поле; значение нормализуется в `#rrggbb` и хранится в `ui.accentColor`) и
  4 стиля поверхности `ui.surfaceStyle`: **Matte** (по умолчанию), **Glass**
  (полупрозрачные панели с blur), **Pastel** (приятная светлая кремово-розовая
  и тёмная сливово-сумеречная палитры, `ui.pastelMode` = `light`/`dark`;
  на светлой пастели акцент затемняется, приглушённый текст и danger/success
  имеют контраст ≥ 4.5:1), **Ribbed** (мягкая ребристая текстура). Все градиенты
  переведены на плавные многоточечные переходы с широкими мягкими остановками
  без резких стыков; радиусы скругления увеличены и унифицированы по всем
  элементам (карточка контента 16 px, меню/попапы 18 px, кнопки/поля 11–14 px,
  плитки закладок 15–19 px). Шрифт — локально встроенный **Rubik** (OFL,
  латиница + кириллица, вариативные веса 300–700, `ui/src/assets/fonts/`),
  слегка скруглённый и минималистичный; сетевых запросов за шрифтом нет.
  Токены темы — в `ui/src/app.css` (`--panel-grad`, `--sidebar-grad`,
  `--backdrop-grad`, `--chrome-blur`, `--ribs`, `--grain`, `--accent` и
  производные через `color-mix`); общий `ui/src/lib/theme.ts` вычисляет
  `--accent`, `--accent-text` (контрастный акцент для текста/иконок на
  выбранной поверхности) и `--accent-ink` (цвет текста на заливке акцентом),
  поэтому светлые/тёмные акценты остаются читаемыми в любой теме.
  Popup-страницы (`menu.html`, `findbar.html`, `bookmarks.html`) — отдельные
  документы и получают тему и язык (`lang`) через query-параметры URL. Новая
  вкладка:
  один мягкий полукруглый ореол вокруг кролика + четыре плавных угловых
  свечения (без пересекающихся кругов и `drop-shadow` у иконки). Кнопка
  «Reset to defaults» возвращает тему и раскладку.
- **Поддержка проекта — готово:** нежно-красное сердечко-кнопка рядом с
  закладками (справа от них в левом сайдбаре и Top-тулбаре; в right-sidebar
  зеркально — со стороны окна/контента). Открывает новую вкладку **Support
  Bun** (`bun://donate`, рендерится UI как newtab — без контент-браузера) с
  QR-кодами и адресами Bitcoin
  (`bc1qa3m59rqdjmp9h9tqs0x9xvllm496qlmmkdqf6q`) и Ethereum
  (`0x1c3845135961be92b7586c32751B729B5d558fa3`) и кнопками копирования;
  QR-картинки локальные (`ui/public/support/`), закодированы ровно из этих
  адресов. Скрытие сохраняется в `UiState.showSupportButton` (по умолчанию
  `true`, старые `settings.json` без поля совместимы) и возвращается тумблером
  **Show support button** в Settings → Appearance → Interface.
- **Языки и локализация — готово:** интерфейс и вся встроенная документация
  переведены на **30 самых распространённых языков** (`ui/src/i18n/locales/
  <code>.json`): `en`, `zh-CN`, `hi`, `es`, `ar`, `fr`, `bn`, `ru`, `pt-BR`,
  `ur`, `id`, `de`, `ja`, `sw`, `mr`, `te`, `tr`, `ta`, `ko`, `vi`, `fa`,
  `it`, `th`, `pl`, `uk`, `nl`, `ms`, `fil`, `gu`, `kn`; английский — источник
  и fallback по каждому ключу. Settings → **General** → **Language** предлагает «System
  default» (определяется по языку Chromium/ОС с маппингом `zh-*` → `zh-CN`,
  `pt-*` → `pt-BR`, `tl` → `fil`) и 30 языков с названиями на родном языке;
  выбор хранится в `settings.json` (`language`, по умолчанию `system`;
  нормализация и алиасы в `bun_core::settings::normalize_language`), применяется
  сразу через `UiCommand::SetLanguage` + `uiChanged.language` и передаётся в
  popup-окна (`menu.html`, `findbar.html`, `bookmarks.html`) query-параметром
  `lang`. Для `ar`/`ur`/`fa` включается `dir="rtl"` (зеркалится сетка и
  сайдбар, поправлены отступы под кнопки окна, шорткаты остаются LTR). Шрифт —
  Rubik для латиницы/кириллицы + системные fallback-стеки для CJK, индийских,
  тайского и арабского письма. Даты/время форматируются через `Intl` с выбранной
  локалью. Строки оболочки (Transfer/Extensions errors) локализуются в UI по
  коду сообщения; в `bun-ui` добавлены тесты паритета ключей и скрипт проверки
  плейсхолдеров.
- **Welcome при первом запуске — готово:** при первом запуске после установки
  (и только тогда) показывается полноэкранный оверлей **Welcome to Bun** с
  `ui/public/bun-logo.png` на тёмной hero-плитке с акцентным свечением, тремя
  преимуществами (Shield, приватность, тихий дизайн), пометкой о предрелизе и
  кнопками **Open Help & Guide** / **Get started** (Esc тоже закрывает;
  `prefers-reduced-motion` отключает анимацию). Факт показа хранится **не в
  профиле**, а в реестре Windows: `HKCU\Software\Bun` → `WelcomeVersion=1`
  (`crates/app/src/shared/welcome.rs`), поэтому очистка профиля/настроек/
  истории/закладок, сброс настроек, импорт снимка и `--ephemeral` больше не
  возвращают окно; повторно оно появится только на новой установке/другом
  пользователе Windows. Тексты Welcome локализованы на все 30 языков.
- **Встроенная документация — готово:** Settings → **Help & Guide** (и пункт
  **Help & Guide** в меню «⋮»): 15 разделов с оглавлением-чипами — начало
  работы, вкладки/раскладки/split, maximize vs F11 и панель задач, Shield,
  Privacy & Security, закладки/история/загрузки, расширения и ограничения,
  Transfer & Backup, поисковики, оформление и новая вкладка, поддержка,
  языки/RTL, полный список горячих клавиш, FAQ/известные ограничения,
  сообщение о проблеме. Settings → **About** расширен: hero с логотипом,
  версия/движок, кнопки **Open profile folder** / **Open logs
  folder** (`OpenProfileFolder`/`OpenLogsFolder`), **Copy diagnostics**
  (версия, движок, язык, ephemeral, состояние Shield, список расширений, ОС/UA —
  без URL, паролей и адресов), ссылки на Help/Language и блок Credits &
  licenses. В Privacy & Security добавлена пояснительная карточка «What Bun
  does / What Bun does not do», включая примечание, что DoH защищает
  DNS-запросы, но не скрывает IP-адрес; в `--ephemeral` в шапке сайдбара
  показывается бейдж **Ephemeral**, а в
  Privacy — баннер. В Extensions — постоянная плашка о поддерживаемом
  подмножестве API со ссылкой на Help; пустые состояния History/Downloads/
  Bookmarks/Extensions объясняют, что здесь появится. В Shortcuts перечислены
  все реальные сочетания (включая Ctrl+Shift+E, F3/Shift+F3, F11, Alt+F4).
- **Поисковики — готово:** Settings → **General** → **Search engine**: карточки
  Google (по умолчанию), DuckDuckGo, Startpage, Swisscows, Perplexity,
  Yahoo! JAPAN. Выбор сохраняется в `settings.json` (`search_engine`), shell
  использует его для не-URL запросов из омнибокса (`bun_core::url::
  normalize_input_with`); поиск по настройкам находит раздел по слову
  «search engine».
- **Окно: maximize в рабочую область + F11 — готово:** кнопка развёртывания и
  двойной клик по шапке (`MaximizeToggle`) только разворачивают обычное окно в
  пределах рабочей области (`rcWork`, `WM_GETMINMAXINFO` + `WM_NCCALCSIZE`
  учитывают `WS_MAXIMIZE`), не трогая fullscreen-состояние — панель задач и
  UI-хром остаются на месте. **Полноэкранный режим включается только F11:**
  окно сохраняет нормальную геометрию/maximized, покрывает весь монитор
  (`rcMonitor`) без `HWND_TOPMOST` (панель задач может всплывать/отображаться
  поверх), UI-хром скрывается (`.shell.fullscreen`), контент занимает весь
  клиент; повторный F11 или Esc возвращает всё как было. Минимальный размер
  окна — 420×280.
- **Поиск по странице (Ctrl+F) — готово:** отдельное frameless popup-окно
  (`BunFindBarWindow`, 356×46 CSS px, роль `FindBar`, страница `findbar.html`)
  в правом верхнем углу контент-области; в нём поле ввода, счётчик `n/m` /
  «No results», кнопка `Aa` (учёт регистра), стрелки «предыдущий/следующий» и
  закрытие. Ctrl+F открывает/фокусирует бар (текст выделяется), ввод ищет с
  задержкой 90 мс, Enter / Shift+Enter и F3 / Shift+F3 переходят по совпадениям,
  Esc закрывает; бар закрывается при смене вкладки, открытии Settings/страниц
  библиотеки и создании вкладки. Подсветка и счётчик — через
  `BrowserHost::find` / `stop_finding` и `FindHandler::on_find_result`; бар
  привязан к окну (у каждого окна свой) и переезжает при resize.
- **Закладки — готово:** звезда в тулбаре добавляет/убирает текущую страницу
  (`ToggleBookmark`; подсвечена, если страница в закладках). Все закладки
  открываются из маленькой кнопки-закладки в левом нижнем углу сайдбара
  (раскладки Left/Right) или слева в тулбаре (Top-раскладка); Ctrl+B или
  кнопка открывают отдельное компактное popup-окно `BunBookmarksWindow`
  (роль `Role::Bookmarks`, страница `bookmarks.html` / `Bookmarks.svelte`,
  WS_POPUP поверх контента, закрывается по Esc/клику вне окна/смене вкладки):
  сетка **3×3** (3 закладки в ширину, 3 ряда видны одновременно; квадратные
  иконки 56×56 с названием под каждой, новые сверху); при >9 закладках —
  вертикальная прокрутка внутри сетки (высота окна фиксируется на 3 рядах), при
  ≤9 — окно подстраивается по высоте до 3 рядов. Рамка попапа — 18 px
  (`apply_popup_region` синхронизирован с CSS), фокус-обводка всей панели
  отключена (`outline: none`), фокус остаётся на плитках. Клик по
  плитке открывает сайт в новой активной вкладке; правый клик — **Rename**
  (инлайн-поле, Enter/blur — сохранить, Esc — отмена) и **Delete**; кнопка `+`
  в шапке добавляет/убирает текущую страницу. Название подставляется
  автоматически из `document.title` (fallback — домен) и обновляется при
  следующих посещениях, пока закладку не переименовали вручную
  (`customTitle: true`). Иконка сайта берётся из `<link rel="icon">` /
  `apple-touch-icon` (страница сообщает URL через `pageIcon`-запрос) либо из
  `<origin>/favicon.ico`, скачивается один раз через WinHTTP (лимит 32 КБ,
  общая WinHTTP-сессия, до 4 параллельных загрузок) и кэшируется как `data:`
  URL в отдельном файле `bookmark-icons.json` (ключ — URL закладки), поэтому
  `bookmarks.json` остаётся маленьким и не перезаписывается при кэшировании
  иконок; при недоступности — буква на цветной плитке. Старые `bookmarks.json`
  с inline `icon`/без `customTitle` читаются и при первом обращении
  мигрируются в `bookmark-icons.json`; иконки догружаются лениво при открытии
  окна/посещении. Панель закладок под тулбаром и полная страница Bookmarks
  удалены (`showBookmarksBar` убран из `UiState`); `bookmarksChanged`
  рассылается в UI и открытое окно закладок, `bookmarks.json`
  (`id/title/url/createdAt/customTitle`) переносится Transfer'ом; иконки —
  локальный кэш и после импорта догружаются заново.
- **История — готово:** собственный журнал `history.jsonl` в корне профиля
  (append-only JSON lines; запись при смене заголовка веб-страницы, дедуп
  повторов в пределах 10 с, компакция при размере > 4 МБ до 4000 последних
  записей, битые строки пропускаются). Страница **History** (Ctrl+H или меню):
  группировка по дням («Today», «Yesterday», дата), поиск, удаление записи,
  «Clear all», открытие в текущей/новой вкладке. `bun://`-страницы не пишутся.
- **Менеджер загрузок — готово:** `DownloadHandler` в CEF-клиенте
  (`can_download` → 1, `on_before_download`, `on_download_updated`). По умолчанию
  показывается системный Save-диалог с предложенным именем и папкой Downloads
  (`window::save_file_dialog`); галочка «Always ask where to save files» на
  странице Downloads (или `settings.json` `downloads_ask`) выключает диалог —
  файлы автоматически сохраняются в `%USERPROFILE%\Downloads` с уникальным
  именем (`name (1).ext`). Список — `downloads.json` (id/url/filename/path/
  totalBytes/receivedBytes/state/startedAt/finishedAt; при старте незавершённые
  помечаются `interrupted`). Страница **Downloads** (Ctrl+J или меню): прогресс
  и состояние, пауза/продолжить/отмена (через `DownloadItemCallback`), «Повторить»
  (повторное открытие URL), «Open» (проводник), «Folder» (`/select`), удаление из
  списка, «Clear finished». Прогресс рассылается с троттлингом 150 мс.
- **Несколько окон — готово:** реестр окон (`WindowId`) в `tabs.rs`: у каждого
  окна свои вкладки, активная вкладка, overlay-флаг, split и свои popup-меню/
  findbar; настройки, закладки, история, загрузки — общие (события `uiChanged`,
  `bookmarksChanged`, `historyChanged`, `downloadsChanged`, `transferStatus`
  рассылаются во все UI-браузеры, `tabsChanged` — только своему окну). Новое
  окно: Ctrl+N или меню «⋮» → **New Window** (каскадом +32 px от активного,
  свежая new-tab страница, свой UI-браузер `Role::Ui(WindowId)`; контент-браузеры
  `Role::Content(tab_id)` с глобально уникальными id; меню/findbar —
  `Role::Menu(WindowId)` / `Role::FindBar(WindowId)`). Закрытие окна убирает его
  из сессии; закрытие последнего окна сохраняет его вкладки для restore.
  **Сессия v2:** `session.json` = `{ version: 2, windows: [ { window, active,
  tabs } ] }`; v1-файлы читаются и мигрируют в одно окно; Exit (меню) сохраняет
  все окна и закрывает их; после перезапуска восстанавливаются все окна с
  вкладками и геометрией (спящие вкладки грузятся по клику).
- **Zen-панель — готово:** в раскладках Left/Right сайдбар, тулбар и панель
  закладок объединены в единую панель (`--chrome-panel`: цвет от стиля темы с
  тонировкой акцентом — Matte/Glass/Pastel/Ribbed, светлая/тёмная пастель),
  без разделительных линий; контент-страница — скруглённая карточка
  (`CONTENT_GAP = 8`, `CONTENT_RADIUS = 12`, HWND-регион `CreateRoundRectRgn`)
  с фоном `--bg` и тонким кольцом; контент-браузеры инсетятся в
  `host::current_layout`; Top-раскладка не изменена, F11/fullscreen
  сбрасывает регион и отступы; смена стиля/акцента
  сразу перекрашивает панель (реактивные токены темы в `ui/src/app.css`).
- **Split view (Zen-style) — готово:** окно делится на две панели: активная
  вкладка слева, вторая (`split.second`) справа, между ними зазор 6 CSS px, в
  котором UI рисует перетаскиваемый разделитель (контент-браузеры — отдельные
  HWND, поэтому ручка живёт в зазоре и не перекрыта). Создание: перетащить
  вкладку на левую/правую треть другой вкладки (drop-зоны на вкладках: левая
  треть — split слева, правая треть — split справа, середина — reorder) или
  контекстное меню вкладки → **Split with this tab**. Разделитель: drag — пропорция
  15–85 % (shell клампит, контент-браузеры переезжают на лету), двойной клик —
  50/50, перетаскивание за край (<6 % / >94 %) или на «Remove from split» /
  сброс вкладки на пустую часть полосы — unsplit. Клик по вкладке правой панели
  меняет панели местами; клик по любой другой вкладке закрывает split. Закрытие
  правой панели расширяет активную вкладку, закрытие активной — поднимает
  правую; закрытие фоновой вкладки сохраняет split. Панели split не усыпляются
  idle-таймером; под overlay (Settings/библиотека) скрываются оба браузера.
- **Следующее:** упаковка (M4).

## Структура

```
bun/
├─ crates/
│  ├─ app/      бинарь bun: CEF-хост, окно Win32, вкладки, IPC-мост, UI-сервер, расширения
│  ├─ core/     профили, настройки/темы, сессия v2, URL/поисковики, библиотека (закладки/история/загрузки)
│  ├─ shell/    геометрия раскладки (sidebar + toolbar + content, Zen-инсет/радиус)
│  ├─ ipc/      типизированный протокол UI <-> shell (serde, camelCase)
│  ├─ transfer/ формат .bun: ключ настроек (+закладки), полный снимок (+Bun Library), Argon2id + XChaCha20
│  └─ xtask/    сборка бандла `cargo run -p bun-xtask -- bundle [--release]`
├─ ui/          Svelte 5 + Vite 8 + TypeScript (index.html — UI, menu.html — меню «⋮», findbar.html — поиск по странице, bookmarks.html — окно закладок)
├─ lists/       фильтр-листы adblock (*.txt) + resources.json (scriptlet/redirect), копируются в <bundle>/lists
└─ Cargo.toml
```

**Бренд:** Bun — белый контурный заяц на прозрачном фоне. Ассеты в
`ui/public/`: `bun-icon.png` (заяц для сайдбара и new-tab экрана),
`bun-logo.png` (горизонтальный логотип), `bun.ico` (многоразмерный 16…256 px).
Иконка окна (панель задач, Alt+Tab) ставится в рантайме через `WM_SETICON` из
`<bundle>/ui/bun.ico`: исполняемый файл бандла — это CEF `bootstrap.exe`, в
ресурсы которого свой значок не встроить.

## Как устроено

```
┌─ главное окно Win32 (frameless, WM_NCCALCSIZE→0, resize в WM_NCHITTEST) ─┐
│ ┌─ CEF-браузер UI (весь клиент, z-низ) ─────────────────────────────────┐ │
│ │  Svelte: полоса вкладок (top) / сайдбар, тулбар (омнибокс), backdrop │ │
│ │  ┌─ CEF-браузер контента активного таба (z-верх) ──────────────────┐  │ │
│ │  │  страница (Layout::content: под полосой вкладок и тулбаром)     │  │ │
│ │  └────────────────────────────────────────────────────────────────┘  │ │
│ └───────────────────────────────────────────────────────────────────────┘ │
└────────────────────────────────────────────────────────────────────────────┘
   ┌─ popup-окно меню «⋮» (WS_POPUP, CEF-браузер Menu, menu.html) ─────┐
   │  New Tab/Window · History · Downloads · Extensions · Settings…     │
   └────────────────────────────────────────────────────────────────────┘
   ┌─ popup-окно закладок (WS_POPUP, CEF-браузер Bookmarks) ────────────┐
   │  сетка квадратных иконок сайтов с подписями (клик — новая вкладка) │
   └────────────────────────────────────────────────────────────────────┘
   ┌─ popup-окно find bar (WS_POPUP, CEF-браузер FindBar) ─────────┐
   │  [🔍 Find in page   0/4  Aa  ^  v  ×]  (правый верх контента) │
   └───────────────────────────────────────────────────────────────┘
```

Окон может быть несколько: у каждого свой Win32-топ-левел, свой UI-браузер
(`Role::Ui(WindowId)`), свой набор контент-браузеров и свои popup-окна меню и
find bar; общий реестр окон и глобальные настройки живут в `tabs.rs`
(`Registry`). В split view контент-область делится на две панели с зазором
6 px, в котором UI-страница рисует разделитель. Попап-страницы (`menu.html`,
`findbar.html`, `bookmarks.html`) не могут быть частью UI-документа:
контент-браузеры — отдельные
HWND поверх UI-браузера, поэтому меню и find bar — собственные окна с
собственными CEF-браузерами.

`sidebarSide: "top"` (по умолчанию) — полоса вкладок на всю ширину сверху,
тулбар под ней, контент с `y = tab_h + toolbar_h`. `"left"` / `"right"` —
вертикальный сайдбар: контент занимает `x=0 .. w-sidebar_w` (или со смещением
`sidebar_w`) под тулбаром; кнопки окна всегда в правом верхнем углу. Меню — не
часть UI-страницы: контент-браузер лежит отдельным HWND поверх UI-браузера,
поэтому меню рисуется в собственном popup-окне поверх всего.

- **UI-бандл** (`ui/dist`) отдаётся loopback-HTTP-сервером внутри браузерного
  процесса: `http://127.0.0.1:<ephemeral-port>/s/<random-token>/`. Фиксированный
  пул из 4 воркеров на каждый loopback-сервер и ограниченная очередь (64
  соединения) исключают неограниченное создание потоков; UI-ответы несут CSP,
  `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `nosniff`. Так UI
  получает нормальный origin (ES-модули работают без флагов), а сервер
  недоступен извне и не угадывается другими локальными процессами.
- **Дистрибутив без исходников и отладочных утечек:** production-сборка UI
  минифицируется без source maps/комментариев; `xtask bundle` удаляет из
  `target/bundle` `*.pdb`, `debug.log`, `libcef.lib`, `CMakeLists.txt`,
  `archive.json`; release-сборка компилируется с `--remap-path-prefix`
  (абсолютные пути пользователя/`.cargo`/`.rustup` не попадают в `bun.dll`),
  `strip = true`, `panic = "abort"`. `env!("CARGO_MANIFEST_DIR")` из runtime
  убран. Секреты/API-ключи в репозиторий и бандл не встраиваются: `.env*`,
  `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*.secret`, `*.credentials`, `*.crx`,
  `*.bun`, `*.pdb`, `*.log`, локальный `/docs` — в `.gitignore`; серверные
  токены/секреты расширений генерируются CSPRNG в рантайме и не логируются.
  Перед запуском CEF из окружения браузерного процесса удаляются переменные с
  именами, похожими на API-ключи/секреты (`*KEY*`, `*TOKEN*`, `*SECRET*`,
  `*PASS*`, `*CREDENTIAL*`, `*AUTH*`), чтобы они не наследовались
  renderer/GPU/utility-процессами и не попадали в crash-дампы.
  `debug.log` рядом с exe от старых сборок удаляется при старте, а
  `root_cache_path`/`cache_path` настроены корректно (кэш CEF снова работает
  на диске, без ошибок в лог).
- **Горячий путь IO-потока:** проверки Shield/приватности
  (`shield_active_for_url`, `block_third_party_cookies`, `send_dnt`) читают
  неизменяемый `Arc`-снапшот настроек через отдельный `RwLock`, а счётчик
  заблокированных запросов — `AtomicU32` по `browser_id`; мьютекс основного
  реестра окон на CEF IO-потоке больше не берётся. Storage расширений
  зеркалируется в памяти (`STORAGE_CACHE`) с атомарной записью на диск.
- **Почему не `bun://`:** в CEF 156 и 158 (проверено, sandbox и non-sandbox)
  регистрация *любой* кастомной схемы ломает network service
  (`NetworkContext` → `VALIDATION_ERROR_DESERIALIZATION_FAILED`), и страницы
  перестают грузиться. Вернёмся к схеме, когда баг уйдёт в CEF.
- **Почему CEF 156.7.0, а не 158.1.1:** та же история с кастомными схемами
  воспроизводится и на 158; 156 — последний стабильный релиз с рабочим
  поведением. Версия крейта закреплена в `Cargo.toml`; каждый бамп — это
  обновление безопасности Chromium, после бампа прогонять сценарии из
  «Проверки».
- **IPC:** UI → shell — `window.cefQuery({request: JSON(UiCommand), onSuccess,
  onFailure})`; shell → UI — `Frame::ExecuteJavaScript("window.__bunEmit(...)")`.
  Команды выполняются отложенной задачей на UI-потоке: `cef-rs`-роутер держит
  свои мьютексы во время `on_query_str`, и синхронные вызовы CEF изнутри
  (например `LoadURL` → `OnBeforeBrowse`) приводили бы к самодедлоку.
  `ShellHandler` принимает запросы только от доверенных UI-браузеров
  (основной UI, меню-попап, find bar и окно закладок) и выполняет команду в контексте окна,
  которому принадлежит этот браузер; контент-страницы команды shell не видят.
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

# 2. Бандл: target/bundle/{bun.exe (bootstrap), bun.dll, CEF 156, bun.exe.manifest, ui/}
cd ..
# Релиз для распространения: минифицирует UI, собирает release с
# --remap-path-prefix и вычищает PDB/debug.log/lib/CMake/archive из бандла.
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
# Для локальной debug-сборки: cargo run -p bun-xtask -- bundle

# 3. Запуск
.\target\bundle\bun.exe
.\target\bundle\bun.exe --url=https://example.com/   # открыть URL при старте
```

Полезные ключи: `--ui=<dir>` / `BUN_UI_DIR`, `--lists=<dir>` /
`BUN_LISTS_DIR`, `BUN_TAB_IDLE_SECS=<сек>`, `BUN_ADBLOCK_LOG=1`,
`BUN_DIALOG_PATH=<файл|папка>` — dev-хуки для отладки и автотестов. В
release-сборке они игнорируются при обычном запуске и включаются только в
debug-бинарнике или при явном `--remote-debugging-port=...` (тесты/E2E);
рандомный пользовательский env не может подменить UI или каталог списков.
`--remote-debugging-port=9333` — CDP для отладки обеих страниц
(`http://127.0.0.1:9333/json/list`); `--url=<url>` — стартовать с указанной
страницы без восстановления сессии; `--ephemeral` (или `--private`) —
одноразовый профиль в `%TEMP%`, удаляется после выхода. `BUN_DIALOG_PATH`
подменяет диалоги Transfer, `Load unpacked…` и `Install from file…` (для
автотестов).

Лог хоста: `%LOCALAPPDATA%\Bun\profiles\default\logs\host.log`
(создание/закрытие браузеров, команды, старт/выход). CEF-лог (WARNING+):
`logs\cef.log`.

## Тесты

```powershell
cargo test -p bun-core -p bun-ipc -p bun-shell -p bun-transfer
cargo test -p bun --lib            # adblock (Shield) + extensions
```

`bun-core`: профили, нормализация URL (поиск/URL/localhost/IP, опасные схемы),
извлечение хоста и ключ сайта (`example.co.uk` и т.п.), разбор путей UI
(включая отказ от `..`/`...`/хвостовых пробелов и точек), сессия
v2 (несколько окон, миграция v1, битый/чужой файл, атомарная замена),
настройки профиля (дефолты и приватность, частичный/битый файл, тумблер
сайтов, поисковики, `UiState` и его клампы 180–480 / 36–64 / 28–48,
`sidebarSide` top/left/right, темы/акцент, `showSupportButton` (дефолт true,
скрытие сохраняется, старые файлы без поля совместимы), `language`
(`system`/30 локалей, алиасы `zh-*`/`pt-*`/`tl`/`in`, нормализация при
загрузке), паритет ключей и плейсхолдеров всех 30 каталогов локалей
(бренды `Bun`/`Shield` сохраняются, нет пустых строк и служебных токенов),
camelCase),
библиотека (`bookmarks.json`: toggle/rename/remove, `customTitle` и
авто-обновление заголовка, legacy-файлы с inline `icon` читаются, но больше
не сериализуются; отдельный кэш `bookmark-icons.json` round-trip/set/clear/
retain; `history.jsonl`: append/load/remove/clear/prune, `downloads.json`:
round-trip и `interrupted` при загрузке), нормализация URL для всех 6
поисковиков;
`bun-ipc`: round-trip
и точный JSON-формат команд (camelCase, `tabId`, `toggleShield`,
`setShieldEnabled`, `updateUi`, `setOverlay`, `setSearchEngine`, `setLanguage`,
`openProfileFolder`/`openLogsFolder`, `menuAction` (`help`), `toggleMenu`,
`closeMenu`, `menuAction`, `resizeMenu`, `toggleBookmarksPanel`,
`closeBookmarksPanel`, `resizeBookmarksPanel`, `requestBookmarks`,
`pickExportKey`, `applyKey`, `setPrivacy`,
`pickExportSnapshot`, `decryptSnapshot`, `find`/`closeFind`, `newWindow`,
`splitTab`/`unsplitTab`/`setSplitRatio`/`unsplit`/`moveTab`, библиотечные
команды), события `tabsChanged` (со `split`), `uiChanged` (включая
`thirdPartyCookies`/`sendDnt`/`language`/`ephemeral`),
`bookmarksChanged`/`historyChanged`/`downloadsChanged`, `transferPreview`,
`transferStatus`; `bun-shell`: геометрия раскладки (классическая полоса
вкладок сверху, sidebar слева/справа, кастомные sidebar/toolbar/tab, DPI);
`bun-transfer`: формат `.bun` (round-trip ключа, ключа с закладками и снимка,
`Bun Library` в снимке, шифрование/неверный пароль/подмена шифртекста,
вредоносные KDF-параметры, допустимые схемы URL в импортируемой сессии,
zip-slip, лимиты, сбор/применение данных профиля с исключением кэшей,
идемпотентная замена данных). `bun` lib: Shield-движок
(блокировка/`$redirect`/`$removeparam`, скриплеты и процедурные фильтры),
Bun Extensions (match-паттерны, SHA-256/base64, id, парсинг манифеста,
проверка ECDSA-подписи CRX3 и отказ при подмене zip/отсутствии
`signed_header_data`, привязка content-capability к browser/URL/расширению),
фильтр URL для иконок закладок (SSRF), фильтр URL custom lists, санитизация
импортируемых настроек (scriptlet-правила) и URL вкладок, redaction
shell-логов, проверка заголовка Host, отказ HTTPS→HTTP-редиректов, CSPRNG
токены; вспомогательные функции иконок закладок (sniff/data URL, origin, кэш
pageIcon); DoH-резолвер (сборка/разбор DNS-запроса и ответа RFC 8484, отказ
на compression-циклы, URL провайдеров и кэш).
Всего 49 + 10 + 13 + 17 + 22 = 111 тестов (bun lib запускается дважды как
lib и bin-таргет с одинаковым набором).

## Известные ограничения

- **DNS-over-HTTPS:** реализован через локальный роутер Bun (Quad9 по
  умолчанию, пресеты Cloudflare/Google/Custom, строгий режим без fallback).
  DoH защищает DNS-запросы, но не скрывает IP-адрес; внешний upstream через
  Tor SOCKS5 пока не реализован (только локальный loopback-роутер).
- **Блокировка сторонних cookies** сравнивает упрощённый ключ сайта
  (`bun_core::url::site_key_from_host`: registrable-домен, для IP — сам IP).
  Это надмножество «third-party» по eTLD+1, но не Public Suffix List целиком;
  для `example.co.uk`-подобных доменов сайт определяется по последним двум
  меткам. Выключатель — тумблер **Block third-party cookies** в Settings →
  Privacy & Security (хранится в `settings.json` как
  `block_third_party_cookies`).
- **WebRTC:** политика `disable_non_proxied_udp` блокирует host/srflx-кандидаты
  и утечку IP, но заодно отключает прямой P2P по UDP (остаются relay/TURN и
  TCP при наличии прокси) — это осознанный компромисс приватности.
- **Transfer & Backup:** полный снимок заменяет профиль целиком (объединения
  site storage/истории/закладок/загрузок нет; лёгкий ключ умеет добавлять
  вкладки к текущим и заменять закладки);
  полный снимок всегда шифруется паролем (экспорт без пароля отклоняется);
  `History` переносится одним файлом после штатного закрытия CEF, кэши не
  переносятся; между разными версиями Chromium часть site storage может быть
  несовместима (манифест фиксирует версию Bun/формата, но не блокирует импорт);
  хранятся 3 последних автобэкапа в `backups/`; диалоги можно подменить
  dev-хуком `BUN_DIALOG_PATH` (только debug или запуск с
  `--remote-debugging-port`, для автотестов).
- **Закладки:** иконка сайта скачивается один раз через WinHTTP из
  `<link rel="icon">`/`/favicon.ico` (лимит 32 КБ; PNG/ICO/JPEG/GIF/WebP/SVG;
  общая WinHTTP-сессия, до 4 параллельных загрузок) и хранится отдельно в
  `bookmark-icons.json`, а не в `bookmarks.json`. Если сайт недоступен или
  иконка больше лимита — буква на цветной плитке. Окно закладок — ещё один
  CEF-браузер (как меню), поэтому на время его открытия появляется
  дополнительный renderer.
- **Narrow-сайдбар:** при ширине < 240 px и сайдбаре справа (или в Top-режиме)
  бренд «Bun» скрывается (остаётся иконка), чтобы не пересекаться с кнопками окна.
- **Меню «⋮» и Settings:** меню — отдельное popup-окно с CEF-браузером (на
  время открытия в процессах появляется ещё один renderer); Settings — модальный
  оверлей внутри UI-браузера, поэтому активный контент-браузер на это время
  скрывается (страница не видна за затемнением). Горячие клавиши Ctrl+T/W/L/R
  из открытого меню закрывают его и выполняют действие.
- **Top-режим:** кнопки окна занимают правый край полосы вкладок (резерв
  142 px), вкладки сжимаются до 92 px и далее прокручиваются горизонтально;
  «Pin Shield to the sidebar» показывает компактную иконку+переключатель в
  полосе вкладок.
- Нет зума и стандартного контекстного меню страницы (Chromium-меню CEF ещё не
  отключено); контекстное меню вкладок своё (Split with this tab / Remove from
  split / Close tab).
- **Split view:** не сохраняется в сессии (после перезапуска вкладки
  открываются в одном окне) и не переносится ключом; drag-зоны split/reorder —
  только на вкладках полосы/сайдбара (контент-браузеры перекрывают UI, поэтому
  нельзя бросить вкладку на произвольную точку страницы).
- **Загрузки:** пауза/возобновление работают, если сервер поддерживает Range;
  «Повторить» открывает URL заново (файл скачивается заново); при авто-сохранении
  имя уникализируется (`name (1).ext`), если файл уже существует.
- **Find bar:** поиск идёт по активной (левой) вкладке; в правой панели split
  подсветка не запускается.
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
- UI-сервер и сервер расширений слушают loopback с 128-битными случайными
  токенами в пути (`getrandom`) и проверкой `Host`; это не криптографическая
  граница против процессов того же пользователя, а защита от случайного
  доступа/угадывания URL соседними процессами и веб-страницами (плюс CSP и
  разные origin для UI и расширений).

## Tor mode and in-browser updates

- **Tor mode** (Settings -> Privacy & Security -> Network & DNS -> "Hide my IP with Tor") routes all browser and internal HTTP traffic through the bundled Tor Expert Bundle. The runtime is fetched and verified by `scripts/fetch-tor.ps1` into `vendor/tor` (gitignored) and copied to `target/bundle/tor` by `xtask bundle`. Tor runs as a separate, lazily started helper process; while it is disabled nothing Tor-related runs. While enabled the local router only tunnels through Tor's loopback SOCKS5 port (kill switch: no direct fallback) and existing tunnels are closed when the mode is toggled.
- **Updates**: Settings -> About -> Updates checks a platform-specific JSON manifest (`latest-windows.json` or `latest-linux.json`: `version`, `url`, `sha256`, optional `size`, `notes`), downloads the installer to `%LOCALAPPDATA%\\Bun\\profiles\\<profile>\\updates` (or the Linux equivalent), verifies SHA-256, then runs the per-user installer silently; Restart Manager (Windows) or wait-pid/relaunch (Linux) closes Bun, saves the session and relaunches it after installation. The built-in feed URLs (`BUILTIN_UPDATE_FEED` in `crates/app/src/shared/updater.rs`) point to `https://raw.githubusercontent.com/bun-browser/bun/updates/latest-{windows,linux}.json` (the internal `updates` branch); override per profile with `settings.json` -> `{"updates":{"feedUrl":"https://..."}}`. `BUN_UPDATE_FEED` is honoured only in development/test runs (`--remote-debugging-port` or debug build).

## Linux build and installers

Linux support uses an X11/XWayland window backend (frameless EWMH window, override-redirect resize grips, CEF Alloy child browsers, initial pointer-based CEF pump loop) and a reqwest/rustls HTTP + DoH stack routed through the same local SOCKS5/HTTP router (with Tor mode support). Build on a Linux machine (Ubuntu 22.04+ recommended) with the packages listed at the top of `scripts/build-linux.sh`:

``
bash scripts/build-linux.sh
``

Artifacts are written to `dist/linux`:
- `BunSetup-<ver>-linux-x86_64.run` — per-user self-extracting installer (no root): extracts to `~/.local/opt/bun`, creates `~/.local/bin/bun`, desktop entry and icon; `--uninstall [--purge]`; used for in-browser updates on Linux;
- `bun_<ver>_amd64.deb` — Debian/Ubuntu/Mint package (installs to `/opt/bun`; requires `dpkg-deb`);
- `bun-<ver>-1.x86_64.rpm` — Fedora/RHEL package (requires `rpmbuild`);
- `Bun-<ver>-x86_64.AppImage` — universal single file when `appimagetool` is available (`APPIMAGETOOL=/path/to/appimagetool`).

Run `bash scripts/linux/verify-packages.sh <ver>` with all four packages present. It checks the CEF runtime and library resolution in each package, then launches the per-user install under Xvfb with a temporary home directory. Install `rpm2cpio`, `cpio`, `xvfb`, `xauth` and `xdotool` first. When updating CEF, review `scripts/linux/cef-runtime.txt` against the new Linux distribution.

Linux builds use CEF's `linux-x11` feature and no Windows sandbox bootstrap (CEF runs with `--no-sandbox` on Linux via the app's `no_sandbox` setting); the bundled Tor Expert Bundle for Linux is fetched by `scripts/fetch-tor.sh` (pinned SHA-256) into `vendor/tor-linux`.

## Download and install (GitHub Releases)

Public repository: `https://github.com/bun-browser/bun`. Подробный процесс релиза — в [RELEASING.md](RELEASING.md).

Releases are published by the `Release` GitHub Actions workflow (`.github/workflows/release.yml`) on `v*` tags or manually via `workflow_dispatch`: it builds Linux packages on Ubuntu and the Windows installer on Windows, then publishes one GitHub Release with only user-facing downloads (`.exe`, `.run`, `.deb`, `.rpm`, AppImage). Internal files (`latest-linux.json`, `latest-windows.json`, `SHA256SUMS`) are generated by `scripts/gen-manifests.sh` and pushed to the `updates` branch instead of being attached to the public Release.

Linux one-line install (per-user, no root):

```
curl -fsSL https://raw.githubusercontent.com/bun-browser/bun/main/install.sh | bash
```

Options: `--system` (install `.deb` via apt or `.rpm` via dnf/zypper/yum), `--appimage`, `--version x.y.z`, `--dir <path>`, `--uninstall [--purge]`, `--dry-run`. The script reads `latest-linux.json` from the `updates` feed, downloads `BunSetup-<ver>-linux-x86_64.run`, verifies its SHA-256 and runs the installer silently.

The in-browser updater uses `latest-linux.json` on Linux and `latest-windows.json` on Windows; per-version copies (`v<version>/…`) in the `updates` branch serve `install.sh --version`.
