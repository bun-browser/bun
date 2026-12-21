(() => {
  'use strict';

  // Lightweight client-side localization for the Bun site.
  // Default language is Russian (the language already present in the HTML);
  // the chosen language is remembered locally in localStorage (never sent anywhere).

  const STORAGE_KEY = 'bun.lang';
  const SUPPORTED = ['ru', 'en', 'ja', 'zh'];
  const CODES = { ru: 'RU', en: 'EN', ja: 'JA', zh: 'ZH' };

  const DICTS = {
    ru: {
      'page.index.title': 'Bun — тихий браузер для Windows и Linux',
      'page.index.desc': 'Bun — тихий браузер для Windows и Linux x64: блокирует рекламу и трекеры, не просит аккаунт и не мешает.',
      'page.privacy.title': 'Конфиденциальность — Bun',
      'page.privacy.desc': 'Какие данные обрабатывает сайт Bun: никаких аккаунтов, форм и cookies — только общий счётчик визитов.',
      'skip': 'К содержимому',
      'brand.home': 'Bun — в начало страницы',
      'lang.aria': 'Язык сайта',
      'nav.aria': 'Разделы страницы',
      'nav.demo': 'Демо',
      'nav.features': 'Возможности',
      'nav.support': 'Поддержка',
      'header.github': 'Bun на GitHub',
      'header.download': 'Скачать',
      'header.support': 'Поддержать Bun',
      'hero.titleA': 'Bun — тихий ',
      'hero.titleB': 'браузер для Windows и Linux.',
      'hero.lead': 'Блокирует рекламу и трекеры. Не просит аккаунт. Не мешает.',
      'hero.download': 'Скачать для Windows',
      'hero.demo': 'Смотреть демо',
      'hero.micro': 'Бесплатно · Windows и Linux x64 · без аккаунта',
      'hero.imgAlt': 'Окно Bun с темой Glass и вкладками слева: новая вкладка с белым контурным кроликом и надписью Bun',
      'demo.label': 'Демо',
      'demo.title': 'Настоящий интерфейс.',
      'demo.lead': 'Кадры из самого браузера. Выберите сцену.',
      'demo.chipsAria': 'Что на кадре',
      'scenes.aria': 'Сцены демо',
      'scene.newtab.alt': 'Окно Bun с темой Matte и вкладками сверху: новая вкладка с белым контурным кроликом, надписью Bun и подписью a quiet browser',
      'scene.newtab.title': 'Новая вкладка',
      'scene.newtab.text': 'Тихий старт: кролик, Bun и ничего лишнего.',
      'scene.newtab.chip1': 'Вкладки сверху',
      'scene.glass.alt': 'Окно Bun с темой Glass и вкладками слева: новая вкладка с белым контурным кроликом и надписью Bun',
      'scene.glass.title': 'Glass и сайдбар',
      'scene.glass.text': 'Стеклянные панели и вкладки сбоку.',
      'scene.glass.chip1': 'Сайдбар слева',
      'scene.pastel.alt': 'Окно Bun со светлой темой Pastel и вкладками слева: новая вкладка с тёмным контурным кроликом и надписью Bun',
      'scene.pastel.text': 'Светлая кремово-розовая тема.',
      'scene.pastel.chip1': 'Сайдбар слева',
      'scene.privacy.alt': 'Настройки Bun, раздел Privacy & Security: Secure DNS (DoH) с провайдером Quad9, строгий режим, переключатель Hide my IP with Tor и блок Privacy protections',
      'scene.privacy.title': 'Приватность',
      'scene.privacy.text': 'DNS-over-HTTPS, строгий режим и Tor. Cookies и WebRTC-утечки закрыты.',
      'scene.privacy.chip1': 'Режим Tor',
      'scene.shield.alt': 'Настройки Bun, раздел Widgets: карточка Shield со статусом active и кнопками Pause on this site, Pause everywhere и Block element',
      'scene.shield.text': 'Счётчик, пауза на сайте или везде, блокировка элемента.',
      'scene.shield.chip1': 'Пауза на сайте',
      'scene.shield.chip2': 'Пауза везде',
      'scene.shield.chip3': 'Блокировка элемента',
      'scene.look.alt': 'Настройки Bun, раздел Appearance: цвета акцента, поверхности Matte, Glass, Pastel и Ribbed, раскладки Top tabs, Sidebar left и Sidebar right',
      'scene.look.title': 'Оформление',
      'scene.look.text': 'Акцент, Matte / Glass / Pastel / Ribbed и три раскладки вкладок.',
      'scene.look.chip1': '8 акцентов и свой',
      'scene.look.chip2': '4 поверхности',
      'scene.look.chip3': '3 раскладки',
      'scene.support.alt': 'Окно Bun с темой Matte и вкладками сверху: страница Support Bun с карточками Bitcoin и Ethereum, QR-кодами и кнопками Copy address',
      'scene.support.title': 'Поддержка',
      'scene.support.text': 'Bun бесплатный. Поддержать — Bitcoin или Ethereum.',
      'scene.support.chip1': 'QR и адрес',
      'tab.newtab': 'Новая вкладка',
      'tab.glass': 'Glass и сайдбар',
      'tab.privacy': 'Приватность',
      'tab.look': 'Оформление',
      'tab.support': 'Поддержка',
      'get.title': 'Скачайте Bun',
      'get.lead': 'Бесплатно. Без аккаунта, телеметрии и облачной синхронизации.',
      'get.linux': 'Для Linux',
      'get.micro': 'Windows x64 · без аккаунта',
      'linux.title': 'Bun работает и на Linux.',
      'linux.leadA': 'Одна команда — без root. Установщик кладёт браузер в ',
      'linux.leadB': ' и добавляет его в меню приложений.',
      'linux.alt': 'Нужны пакеты? Добавь --system для .deb или .rpm, --appimage для AppImage. Все сборки — в ',
      'linux.altLink': 'релизах Bun',
      'linux.altEnd': '.',
      'features.label': 'Возможности',
      'features.title': 'Только то, что нужно.',
      'feat.privacy.title': 'Приватность',
      'feat.privacy.text': 'Shield блокирует рекламу и трекеры. Сторонние cookies и WebRTC-утечки закрыты, разрешения запрещены.',
      'feat.ease.title': 'Удобство',
      'feat.ease.text': 'Вкладки сверху, слева или справа, спящие вкладки и горячие клавиши. Закладки и перенос настроек.',
      'feat.light.title': 'Лёгкость',
      'feat.light.text': 'Неактивные вкладки засыпают и освобождают память. Фоновая сетевая активность отключена.',
      'feat.guard.title': 'Защита',
      'feat.guard.text': 'DNS-over-HTTPS (Quad9) со строгим режимом. Режим Tor скрывает IP-адрес — весь трафик идёт через Tor.',
      'support.title': 'Bun бесплатный.',
      'support.lead': 'Поддержать разработку можно Bitcoin или Ethereum.',
      'support.button': 'Поддержать',
      'dialog.title': 'Поддержать Bun',
      'dialog.close': 'Закрыть',
      'dialog.text': 'Bun бесплатный и сделан с заботой. Если хотите поддержать разработку, отправьте Bitcoin или Ethereum на один из адресов ниже.',
      'qr.btc.alt': 'QR-код адреса Bitcoin',
      'qr.eth.alt': 'QR-код адреса Ethereum',
      'copy.address': 'Скопировать адрес',
      'copy.command': 'Скопировать команду',
      'copy.copied': 'Скопировано',
      'copy.selected': 'Выделено — Ctrl+C',
      'copy.address.ok': 'Адрес скопирован в буфер обмена',
      'copy.address.fail': 'Адрес выделен, нажмите Ctrl+C',
      'copy.command.ok': 'Команда скопирована в буфер обмена',
      'copy.command.fail': 'Команда выделена, нажмите Ctrl+C',
      'footer.note': 'Тихий браузер для Windows и Linux. Бесплатно, без аккаунта.',
      'footer.navAria': 'Ссылки внизу страницы',
      'footer.privacy': 'Конфиденциальность',
      'footer.font': 'Шрифт Rubik · OFL',
      'visits.label': 'Посещений: ',
      'privacy.brandAria': 'Bun — на главную',
      'privacy.home': 'На главную',
      'privacy.h1': 'Конфиденциальность',
      'privacy.lead': 'Коротко: сайт Bun не собирает персональные данные посетителей. Мы считаем только общее число визитов.',
      'privacy.what.h': 'Что мы не собираем',
      'privacy.what.p': 'На сайте нет аккаунтов, форм, комментариев, рекламных трекеров, аналитических cookie и профилирования. Мы не просим имя, почту или телефон и не передаём данные третьим лицам.',
      'privacy.counter.h': 'Счётчик визитов',
      'privacy.counter.p': 'При загрузке главной страницы браузер отправляет запрос на наш собственный адрес /api/hit. Сервер увеличивает общее число визитов.',
      'privacy.counter.li1': 'IP-адрес, User-Agent и cookie не сохраняются;',
      'privacy.counter.li2': 'постоянные идентификаторы посетителей не создаются;',
      'privacy.counter.li3': 'хранится только итоговое число визитов;',
      'privacy.counter.li4': 'выбранный язык интерфейса хранится локально в браузере (localStorage) и не отправляется на сервер.',
      'privacy.hosting.h': 'Хостинг и скачивание',
      'privacy.hosting.p': 'Сайт размещён в Cloudflare Workers: Cloudflare обрабатывает технические данные запросов как CDN-провайдер по собственной политике конфиденциальности. Установщики для Windows и Linux скачиваются с GitHub Releases и регулируются политикой GitHub. Переход по этим ссылкам — твой выбор.',
      'privacy.support.h': 'Поддержка',
      'privacy.support.p': 'Адреса Bitcoin и Ethereum — публичные реквизиты. Мы не видим, кто и сколько отправил, и не связываем платежи с посетителями сайта.',
      'privacy.changes.h': 'Изменения',
      'privacy.changes.p': 'Актуальная версия всегда доступна на этой странице.',
      'privacy.updated': 'Обновлено: 21 декабря 2026 г.',
      'privacy.back': 'Вернуться на главную',
    },

    en: {
      'page.index.title': 'Bun — a quiet browser for Windows and Linux',
      'page.index.desc': 'Bun is a quiet browser for Windows and Linux x64: blocks ads and trackers, asks for no account and stays out of your way.',
      'page.privacy.title': 'Privacy — Bun',
      'page.privacy.desc': 'What data the Bun website processes: no accounts, forms or cookies — just an aggregate visit counter.',
      'skip': 'Skip to content',
      'brand.home': 'Bun — back to top',
      'lang.aria': 'Site language',
      'nav.aria': 'Site sections',
      'nav.demo': 'Demo',
      'nav.features': 'Features',
      'nav.support': 'Support',
      'header.github': 'Bun on GitHub',
      'header.download': 'Download',
      'header.support': 'Support Bun',
      'hero.titleA': 'Bun — a quiet ',
      'hero.titleB': 'browser for Windows and Linux.',
      'hero.lead': 'Blocks ads and trackers. No account required. Stays out of your way.',
      'hero.download': 'Download for Windows',
      'hero.demo': 'See the demo',
      'hero.micro': 'Free · Windows and Linux x64 · no account',
      'hero.imgAlt': 'Bun window with the Glass theme and left sidebar: a new tab with a white outline bunny and the Bun wordmark',
      'demo.label': 'Demo',
      'demo.title': 'The real interface.',
      'demo.lead': 'Real screenshots from the browser. Pick a scene.',
      'demo.chipsAria': "What's in the shot",
      'scenes.aria': 'Demo scenes',
      'scene.newtab.alt': 'Bun window with the Matte theme and top tabs: a new tab with a white outline bunny, the Bun wordmark and the a quiet browser tagline',
      'scene.newtab.title': 'New tab',
      'scene.newtab.text': 'A quiet start: a bunny, Bun, and nothing extra.',
      'scene.newtab.chip1': 'Top tabs',
      'scene.glass.alt': 'Bun window with the Glass theme and left sidebar: a new tab with a white outline bunny and the Bun wordmark',
      'scene.glass.title': 'Glass and sidebar',
      'scene.glass.text': 'Frosted panels with tabs on the side.',
      'scene.glass.chip1': 'Sidebar left',
      'scene.pastel.alt': 'Bun window with the light Pastel theme and left sidebar: a new tab with a dark outline bunny and the Bun wordmark',
      'scene.pastel.text': 'A light cream-and-rose theme.',
      'scene.pastel.chip1': 'Sidebar left',
      'scene.privacy.alt': 'Bun settings, Privacy & Security: Secure DNS (DoH) with the Quad9 provider, strict mode, the Hide my IP with Tor switch and the Privacy protections block',
      'scene.privacy.title': 'Privacy',
      'scene.privacy.text': 'DNS-over-HTTPS, strict mode and Tor. Third-party cookies and WebRTC leaks are blocked.',
      'scene.privacy.chip1': 'Tor mode',
      'scene.shield.alt': 'Bun settings, Widgets: the Shield card with the active badge and the Pause on this site, Pause everywhere and Block element buttons',
      'scene.shield.text': 'A counter, pause on this site or everywhere, and element blocking.',
      'scene.shield.chip1': 'Pause on this site',
      'scene.shield.chip2': 'Pause everywhere',
      'scene.shield.chip3': 'Block element',
      'scene.look.alt': 'Bun settings, Appearance: accent colors, the Matte, Glass, Pastel and Ribbed surfaces, and the Top tabs, Sidebar left and Sidebar right layouts',
      'scene.look.title': 'Appearance',
      'scene.look.text': 'Accent color, Matte / Glass / Pastel / Ribbed, and three tab layouts.',
      'scene.look.chip1': '8 accents + custom',
      'scene.look.chip2': '4 surfaces',
      'scene.look.chip3': '3 layouts',
      'scene.support.alt': 'Bun window with the Matte theme and top tabs: the Support Bun page with Bitcoin and Ethereum cards, QR codes and Copy address buttons',
      'scene.support.title': 'Support',
      'scene.support.text': 'Bun is free. Support it with Bitcoin or Ethereum.',
      'scene.support.chip1': 'QR & address',
      'tab.newtab': 'New tab',
      'tab.glass': 'Glass and sidebar',
      'tab.privacy': 'Privacy',
      'tab.look': 'Appearance',
      'tab.support': 'Support',
      'get.title': 'Get Bun',
      'get.lead': 'Free. No account, no telemetry, no cloud sync.',
      'get.linux': 'For Linux',
      'get.micro': 'Windows x64 · no account',
      'linux.title': 'Bun works on Linux too.',
      'linux.leadA': 'One command, no root needed. The installer puts the browser in ',
      'linux.leadB': ' and adds it to your app menu.',
      'linux.alt': 'Need packages? Add --system for .deb or .rpm, --appimage for AppImage. All builds are in ',
      'linux.altLink': 'Bun releases',
      'linux.altEnd': '.',
      'features.label': 'Features',
      'features.title': 'Only what you need.',
      'feat.privacy.title': 'Privacy',
      'feat.privacy.text': 'Shield blocks ads and trackers. Third-party cookies and WebRTC leaks are blocked, permissions are denied.',
      'feat.ease.title': 'Convenience',
      'feat.ease.text': 'Tabs on top, left or right, sleeping tabs and keyboard shortcuts. Bookmarks and settings transfer.',
      'feat.light.title': 'Lightweight',
      'feat.light.text': 'Idle tabs go to sleep and free up memory. Background network activity is disabled.',
      'feat.guard.title': 'Protection',
      'feat.guard.text': 'DNS-over-HTTPS (Quad9) with strict mode. Tor mode hides your IP address — all traffic goes through Tor.',
      'support.title': 'Bun is free.',
      'support.lead': 'You can support development with Bitcoin or Ethereum.',
      'support.button': 'Support',
      'dialog.title': 'Support Bun',
      'dialog.close': 'Close',
      'dialog.text': "Bun is free and built with care. If you'd like to support its development, send Bitcoin or Ethereum to one of the addresses below.",
      'qr.btc.alt': 'Bitcoin address QR code',
      'qr.eth.alt': 'Ethereum address QR code',
      'copy.address': 'Copy address',
      'copy.command': 'Copy command',
      'copy.copied': 'Copied',
      'copy.selected': 'Selected — press Ctrl+C',
      'copy.address.ok': 'Address copied to clipboard',
      'copy.address.fail': 'Address selected, press Ctrl+C',
      'copy.command.ok': 'Command copied to clipboard',
      'copy.command.fail': 'Command selected, press Ctrl+C',
      'footer.note': 'A quiet browser for Windows and Linux. Free, no account.',
      'footer.navAria': 'Footer links',
      'footer.privacy': 'Privacy',
      'footer.font': 'Rubik font · OFL',
      'visits.label': 'Visits: ',
      'privacy.brandAria': 'Bun — home',
      'privacy.home': 'Home',
      'privacy.h1': 'Privacy',
      'privacy.lead': "In short: the Bun website does not collect visitors' personal data. We only count total visits.",
      'privacy.what.h': 'What we do not collect',
      'privacy.what.p': 'The site has no accounts, forms, comments, ad trackers, analytics cookies or profiling. We do not ask for your name, email or phone number and do not share data with third parties.',
      'privacy.counter.h': 'Visit counter',
      'privacy.counter.p': 'When the home page loads, the browser sends a request to our own endpoint /api/hit. The server increments the total visit count.',
      'privacy.counter.li1': 'IP address, User-Agent and cookies are not stored;',
      'privacy.counter.li2': 'no persistent visitor identifiers are created;',
      'privacy.counter.li3': 'only the final visit count is stored;',
      'privacy.counter.li4': 'your interface language choice is stored locally in the browser (localStorage) and is not sent to the server.',
      'privacy.hosting.h': 'Hosting and downloads',
      'privacy.hosting.p': "The site is hosted on Cloudflare Workers: Cloudflare processes technical request data as a CDN provider under its own privacy policy. Windows and Linux installers are downloaded from GitHub Releases and are governed by GitHub's policy. Following those links is your choice.",
      'privacy.support.h': 'Support',
      'privacy.support.p': 'Bitcoin and Ethereum addresses are public details. We cannot see who sent what or how much, and we do not link payments to site visitors.',
      'privacy.changes.h': 'Changes',
      'privacy.changes.p': 'The current version is always available on this page.',
      'privacy.updated': 'Updated: December 21, 2026',
      'privacy.back': 'Back to home',
    },

    ja: {
      'page.index.title': 'Bun — Windows と Linux のための静かなブラウザ',
      'page.index.desc': 'Bun は Windows / Linux x64 向けの静かなブラウザ。広告とトラッカーをブロックし、アカウント不要で邪魔をしません。',
      'page.privacy.title': 'プライバシー — Bun',
      'page.privacy.desc': 'Bun のサイトが扱うデータ：アカウント、フォーム、Cookie はなく、合計訪問数のカウンターのみ。',
      'skip': '本文へスキップ',
      'brand.home': 'Bun — ページ先頭へ',
      'lang.aria': 'サイトの言語',
      'nav.aria': 'ページ内のセクション',
      'nav.demo': 'デモ',
      'nav.features': '機能',
      'nav.support': 'サポート',
      'header.github': 'GitHub で Bun を見る',
      'header.download': 'ダウンロード',
      'header.support': 'Bun を支援する',
      'hero.titleA': 'Bun — 静かな ',
      'hero.titleB': 'Windows と Linux のためのブラウザ。',
      'hero.lead': '広告とトラッカーをブロック。アカウント不要。邪魔をしません。',
      'hero.download': 'Windows 版をダウンロード',
      'hero.demo': 'デモを見る',
      'hero.micro': '無料 · Windows / Linux x64 · アカウント不要',
      'hero.imgAlt': 'Glass テーマと左サイドバーの Bun ウィンドウ：白い線画のうさぎと Bun のロゴがある新しいタブ',
      'demo.label': 'デモ',
      'demo.title': '本物のインターフェース。',
      'demo.lead': 'ブラウザ本体の実際の画面です。シーンを選んでください。',
      'demo.chipsAria': '画面の内容',
      'scenes.aria': 'デモシーン',
      'scene.newtab.alt': 'Matte テーマと上部タブの Bun ウィンドウ：白い線画のうさぎ、Bun のロゴ、a quiet browser のタグラインがある新しいタブ',
      'scene.newtab.title': '新しいタブ',
      'scene.newtab.text': '静かなスタート：うさぎと Bun、余計なものは何もなし。',
      'scene.newtab.chip1': '上部タブ',
      'scene.glass.alt': 'Glass テーマと左サイドバーの Bun ウィンドウ：白い線画のうさぎと Bun のロゴがある新しいタブ',
      'scene.glass.title': 'Glass とサイドバー',
      'scene.glass.text': 'すりガラスのパネルとサイドのタブ。',
      'scene.glass.chip1': '左サイドバー',
      'scene.pastel.alt': '明るい Pastel テーマと左サイドバーの Bun ウィンドウ：濃い線画のうさぎと Bun のロゴがある新しいタブ',
      'scene.pastel.text': '明るいクリームとローズのテーマ。',
      'scene.pastel.chip1': '左サイドバー',
      'scene.privacy.alt': 'Bun の設定、Privacy & Security：Quad9 を使う Secure DNS (DoH)、厳格モード、Hide my IP with Tor スイッチ、Privacy protections ブロック',
      'scene.privacy.title': 'プライバシー',
      'scene.privacy.text': 'DNS-over-HTTPS、厳格モード、Tor。サードパーティ Cookie と WebRTC のリークを防ぎます。',
      'scene.privacy.chip1': 'Tor モード',
      'scene.shield.alt': 'Bun の設定、Widgets：active バッジ付きの Shield カードと Pause on this site、Pause everywhere、Block element ボタン',
      'scene.shield.text': 'カウンター、サイト単位または全体での一時停止、要素のブロック。',
      'scene.shield.chip1': 'このサイトで一時停止',
      'scene.shield.chip2': 'すべてで一時停止',
      'scene.shield.chip3': '要素をブロック',
      'scene.look.alt': 'Bun の設定、Appearance：アクセントカラー、Matte / Glass / Pastel / Ribbed のサーフェス、Top tabs / Sidebar left / Sidebar right のレイアウト',
      'scene.look.title': '外観',
      'scene.look.text': 'アクセントカラー、Matte / Glass / Pastel / Ribbed、3 つのタブ配置。',
      'scene.look.chip1': '8 色＋カスタム',
      'scene.look.chip2': '4 つのサーフェス',
      'scene.look.chip3': '3 つのレイアウト',
      'scene.support.alt': 'Matte テーマと上部タブの Bun ウィンドウ：Bitcoin と Ethereum のカード、QR コード、Copy address ボタンがある Support Bun ページ',
      'scene.support.title': 'サポート',
      'scene.support.text': 'Bun は無料です。Bitcoin や Ethereum で支援できます。',
      'scene.support.chip1': 'QR とアドレス',
      'tab.newtab': '新しいタブ',
      'tab.glass': 'Glass とサイドバー',
      'tab.privacy': 'プライバシー',
      'tab.look': '外観',
      'tab.support': 'サポート',
      'get.title': 'Bun をダウンロード',
      'get.lead': '無料。アカウント不要、テレメトリなし、クラウド同期なし。',
      'get.linux': 'Linux 版',
      'get.micro': 'Windows x64 · アカウント不要',
      'linux.title': 'Bun は Linux でも使えます。',
      'linux.leadA': 'コマンド 1 つで root 不要。インストーラーはブラウザを',
      'linux.leadB': 'に置き、アプリメニューに追加します。',
      'linux.alt': 'パッケージが必要ですか？ .deb / .rpm には --system、AppImage には --appimage を。すべてのビルドは',
      'linux.altLink': 'Bun のリリース',
      'linux.altEnd': 'から入手できます。',
      'features.label': '機能',
      'features.title': '必要なものだけ。',
      'feat.privacy.title': 'プライバシー',
      'feat.privacy.text': 'Shield が広告とトラッカーをブロック。サードパーティ Cookie と WebRTC リークを防ぎ、権限は拒否されます。',
      'feat.ease.title': '使いやすさ',
      'feat.ease.text': 'タブは上・左・右に配置でき、スリープタブやショートカットも。ブックマークと設定の移行も可能。',
      'feat.light.title': '軽さ',
      'feat.light.text': '非アクティブなタブはスリープしてメモリを解放。バックグラウンドの通信もオフ。',
      'feat.guard.title': '保護',
      'feat.guard.text': '厳格モード付き DNS-over-HTTPS (Quad9)。Tor モードは IP アドレスを隠し、すべての通信を Tor 経由にします。',
      'support.title': 'Bun は無料です。',
      'support.lead': 'Bitcoin や Ethereum で開発を支援できます。',
      'support.button': '支援する',
      'dialog.title': 'Bun を支援する',
      'dialog.close': '閉じる',
      'dialog.text': 'Bun は無料で、丁寧に作られています。開発を支援したい場合は、以下のいずれかのアドレスに Bitcoin または Ethereum を送ってください。',
      'qr.btc.alt': 'Bitcoin アドレスの QR コード',
      'qr.eth.alt': 'Ethereum アドレスの QR コード',
      'copy.address': 'アドレスをコピー',
      'copy.command': 'コマンドをコピー',
      'copy.copied': 'コピーしました',
      'copy.selected': '選択済み — Ctrl+C',
      'copy.address.ok': 'アドレスをクリップボードにコピーしました',
      'copy.address.fail': 'アドレスを選択しました。Ctrl+C を押してください',
      'copy.command.ok': 'コマンドをクリップボードにコピーしました',
      'copy.command.fail': 'コマンドを選択しました。Ctrl+C を押してください',
      'footer.note': 'Windows と Linux のための静かなブラウザ。無料、アカウント不要。',
      'footer.navAria': 'フッターリンク',
      'footer.privacy': 'プライバシー',
      'footer.font': 'フォント Rubik · OFL',
      'visits.label': '訪問数: ',
      'privacy.brandAria': 'Bun — ホームへ',
      'privacy.home': 'ホームへ',
      'privacy.h1': 'プライバシー',
      'privacy.lead': '要約：Bun のサイトは訪問者の個人データを収集しません。合計訪問数のみを数えます。',
      'privacy.what.h': '収集しないもの',
      'privacy.what.p': 'サイトにはアカウント、フォーム、コメント、広告トラッカー、分析用 Cookie、プロファイリングはありません。氏名、メール、電話番号は求めず、第三者にも提供しません。',
      'privacy.counter.h': '訪問カウンター',
      'privacy.counter.p': 'トップページを読み込むと、ブラウザは自前のエンドポイント /api/hit にリクエストを送ります。サーバーが合計訪問数を増やします。',
      'privacy.counter.li1': 'IP アドレス、User-Agent、Cookie は保存されません。',
      'privacy.counter.li2': '訪問者を識別する永続的な ID は作成されません。',
      'privacy.counter.li3': '保存されるのは合計訪問数のみです。',
      'privacy.counter.li4': '選択した表示言語はブラウザ内（localStorage）にのみ保存され、サーバーには送信されません。',
      'privacy.hosting.h': 'ホスティングとダウンロード',
      'privacy.hosting.p': 'サイトは Cloudflare Workers で公開されています。Cloudflare は CDN プロバイダーとして、自社のプライバシーポリシーに従って技術的なリクエストデータを処理します。Windows / Linux のインストーラーは GitHub Releases からダウンロードされ、GitHub のポリシーが適用されます。これらのリンクを開くかどうかはあなたの選択です。',
      'privacy.support.h': 'サポート',
      'privacy.support.p': 'Bitcoin と Ethereum のアドレスは公開された送金先です。誰がいくら送ったかは分からず、支払いをサイト訪問者と結び付けることもありません。',
      'privacy.changes.h': '変更',
      'privacy.changes.p': '最新版は常にこのページで確認できます。',
      'privacy.updated': '更新日：2026 年 12 月 21 日',
      'privacy.back': 'ホームへ戻る',
    },

    zh: {
      'page.index.title': 'Bun — 适用于 Windows 和 Linux 的安静浏览器',
      'page.index.desc': 'Bun 是一款适用于 Windows 和 Linux x64 的安静浏览器：拦截广告和跟踪器，无需账号，不打扰你。',
      'page.privacy.title': '隐私政策 — Bun',
      'page.privacy.desc': 'Bun 网站处理哪些数据：没有账号、表单或 Cookie——只有一个汇总访问计数器。',
      'skip': '跳到内容',
      'brand.home': 'Bun — 返回页面顶部',
      'lang.aria': '网站语言',
      'nav.aria': '页面导航',
      'nav.demo': '演示',
      'nav.features': '功能',
      'nav.support': '支持',
      'header.github': '在 GitHub 上查看 Bun',
      'header.download': '下载',
      'header.support': '支持 Bun',
      'hero.titleA': 'Bun — 安静的',
      'hero.titleB': '适用于 Windows 和 Linux 的浏览器。',
      'hero.lead': '拦截广告和跟踪器。无需账号。不打扰你。',
      'hero.download': '下载 Windows 版',
      'hero.demo': '查看演示',
      'hero.micro': '免费 · Windows 和 Linux x64 · 无需账号',
      'hero.imgAlt': '采用 Glass 主题和左侧边栏的 Bun 窗口：新标签页上有白色线条兔子和 Bun 标志',
      'demo.label': '演示',
      'demo.title': '真实的界面。',
      'demo.lead': '来自浏览器本身的真实截图。选择场景。',
      'demo.chipsAria': '画面内容',
      'scenes.aria': '演示场景',
      'scene.newtab.alt': '采用 Matte 主题和顶部标签页的 Bun 窗口：新标签页上有白色线条兔子、Bun 标志和 a quiet browser 标语',
      'scene.newtab.title': '新标签页',
      'scene.newtab.text': '安静的开始：兔子、Bun，别无他物。',
      'scene.newtab.chip1': '顶部标签页',
      'scene.glass.alt': '采用 Glass 主题和左侧边栏的 Bun 窗口：新标签页上有白色线条兔子和 Bun 标志',
      'scene.glass.title': 'Glass 与侧边栏',
      'scene.glass.text': '磨砂玻璃面板与侧边标签页。',
      'scene.glass.chip1': '左侧边栏',
      'scene.pastel.alt': '采用明亮 Pastel 主题和左侧边栏的 Bun 窗口：新标签页上有深色线条兔子和 Bun 标志',
      'scene.pastel.text': '明亮的奶油玫瑰色主题。',
      'scene.pastel.chip1': '左侧边栏',
      'scene.privacy.alt': 'Bun 设置中的 Privacy & Security：使用 Quad9 的 Secure DNS (DoH)、严格模式、Hide my IP with Tor 开关以及 Privacy protections 区块',
      'scene.privacy.title': '隐私',
      'scene.privacy.text': 'DNS-over-HTTPS、严格模式和 Tor。拦截第三方 Cookie 与 WebRTC 泄漏。',
      'scene.privacy.chip1': 'Tor 模式',
      'scene.shield.alt': 'Bun 设置中的 Widgets：带有 active 标记的 Shield 卡片，以及 Pause on this site、Pause everywhere 和 Block element 按钮',
      'scene.shield.text': '计数器、按站点或全局暂停，以及元素拦截。',
      'scene.shield.chip1': '在此站点暂停',
      'scene.shield.chip2': '全局暂停',
      'scene.shield.chip3': '拦截元素',
      'scene.look.alt': 'Bun 设置中的 Appearance：强调色、Matte / Glass / Pastel / Ribbed 表面，以及 Top tabs、Sidebar left 和 Sidebar right 布局',
      'scene.look.title': '外观',
      'scene.look.text': '强调色、Matte / Glass / Pastel / Ribbed 四种表面，以及三种标签页布局。',
      'scene.look.chip1': '8 种强调色 + 自定义',
      'scene.look.chip2': '4 种表面',
      'scene.look.chip3': '3 种布局',
      'scene.support.alt': '采用 Matte 主题和顶部标签页的 Bun 窗口：Support Bun 页面上有 Bitcoin 和 Ethereum 卡片、二维码和 Copy address 按钮',
      'scene.support.title': '支持',
      'scene.support.text': 'Bun 是免费的。可以用 Bitcoin 或 Ethereum 支持开发。',
      'scene.support.chip1': '二维码与地址',
      'tab.newtab': '新标签页',
      'tab.glass': 'Glass 与侧边栏',
      'tab.privacy': '隐私',
      'tab.look': '外观',
      'tab.support': '支持',
      'get.title': '下载 Bun',
      'get.lead': '免费。无需账号、无遥测、无云同步。',
      'get.linux': 'Linux 版',
      'get.micro': 'Windows x64 · 无需账号',
      'linux.title': 'Bun 同样支持 Linux。',
      'linux.leadA': '一条命令，无需 root。安装程序会把浏览器放到',
      'linux.leadB': '，并添加到应用菜单。',
      'linux.alt': '需要安装包？添加 --system 使用 .deb 或 .rpm，添加 --appimage 使用 AppImage。所有版本都在',
      'linux.altLink': 'Bun 的发布页',
      'linux.altEnd': '。',
      'features.label': '功能',
      'features.title': '只保留必要的东西。',
      'feat.privacy.title': '隐私',
      'feat.privacy.text': 'Shield 拦截广告和跟踪器。拦截第三方 Cookie 和 WebRTC 泄漏，默认拒绝权限请求。',
      'feat.ease.title': '易用',
      'feat.ease.text': '标签页可置于顶部、左侧或右侧，支持休眠标签页和快捷键。还有书签与设置迁移。',
      'feat.light.title': '轻量',
      'feat.light.text': '闲置标签页会自动休眠并释放内存。后台网络活动已关闭。',
      'feat.guard.title': '防护',
      'feat.guard.text': '支持严格模式的 DNS-over-HTTPS（Quad9）。Tor 模式可隐藏 IP 地址——所有流量都经过 Tor。',
      'support.title': 'Bun 是免费的。',
      'support.lead': '可以通过 Bitcoin 或 Ethereum 支持开发。',
      'support.button': '支持',
      'dialog.title': '支持 Bun',
      'dialog.close': '关闭',
      'dialog.text': 'Bun 是免费的，并且是用心打造的。如果你想支持开发，可以向下面的任意地址发送 Bitcoin 或 Ethereum。',
      'qr.btc.alt': 'Bitcoin 地址二维码',
      'qr.eth.alt': 'Ethereum 地址二维码',
      'copy.address': '复制地址',
      'copy.command': '复制命令',
      'copy.copied': '已复制',
      'copy.selected': '已选中 — 按 Ctrl+C',
      'copy.address.ok': '地址已复制到剪贴板',
      'copy.address.fail': '已选中地址，请按 Ctrl+C',
      'copy.command.ok': '命令已复制到剪贴板',
      'copy.command.fail': '已选中命令，请按 Ctrl+C',
      'footer.note': '适用于 Windows 和 Linux 的安静浏览器。免费，无需账号。',
      'footer.navAria': '页脚链接',
      'footer.privacy': '隐私政策',
      'footer.font': '字体 Rubik · OFL',
      'visits.label': '访问次数：',
      'privacy.brandAria': 'Bun — 返回首页',
      'privacy.home': '返回首页',
      'privacy.h1': '隐私政策',
      'privacy.lead': '简而言之：Bun 网站不会收集访客的个人数据，只统计总访问次数。',
      'privacy.what.h': '我们不会收集的内容',
      'privacy.what.p': '网站没有账号、表单、评论、广告跟踪器、分析 Cookie 或用户画像。我们不会索取姓名、邮箱或电话，也不会向第三方提供数据。',
      'privacy.counter.h': '访问计数器',
      'privacy.counter.p': '加载首页时，浏览器会向我们自己的地址 /api/hit 发送请求。服务器会将总访问次数加一。',
      'privacy.counter.li1': '不会保存 IP 地址、User-Agent 和 Cookie；',
      'privacy.counter.li2': '不会创建持久的访客标识符；',
      'privacy.counter.li3': '只保存最终的访问次数；',
      'privacy.counter.li4': '你选择的界面语言只保存在浏览器本地（localStorage），不会发送到服务器。',
      'privacy.hosting.h': '托管与下载',
      'privacy.hosting.p': '网站托管在 Cloudflare Workers 上：Cloudflare 作为 CDN 提供商，按照其隐私政策处理技术性请求数据。Windows 和 Linux 安装包从 GitHub Releases 下载，适用 GitHub 的政策。是否访问这些链接由你决定。',
      'privacy.support.h': '支持',
      'privacy.support.p': 'Bitcoin 和 Ethereum 地址是公开的收款信息。我们看不到是谁转了多少，也不会把付款与网站访客关联起来。',
      'privacy.changes.h': '变更',
      'privacy.changes.p': '最新版本始终在本页面提供。',
      'privacy.updated': '更新于：2026 年 12 月 21 日',
      'privacy.back': '返回首页',
    },
  };

  let current = 'ru';

  function t(key) {
    const dict = DICTS[current] || DICTS.ru;
    if (Object.prototype.hasOwnProperty.call(dict, key)) return dict[key];
    return Object.prototype.hasOwnProperty.call(DICTS.ru, key) ? DICTS.ru[key] : key;
  }

  function readStored() {
    try {
      const value = localStorage.getItem(STORAGE_KEY);
      return SUPPORTED.includes(value) ? value : null;
    } catch (_) {
      return null;
    }
  }

  function writeStored(lang) {
    try {
      localStorage.setItem(STORAGE_KEY, lang);
    } catch (_) {
      /* storage may be disabled: language still works for this page */
    }
  }

  function applyLang(lang, options) {
    if (!SUPPORTED.includes(lang)) lang = 'ru';
    current = lang;
    const dict = DICTS[lang];
    document.documentElement.lang = lang;
    if (!options || options.persist !== false) writeStored(lang);

    document.querySelectorAll('[data-i18n]').forEach((el) => {
      const key = el.getAttribute('data-i18n');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) el.textContent = dict[key];
    });
    document.querySelectorAll('[data-i18n-aria]').forEach((el) => {
      const key = el.getAttribute('data-i18n-aria');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) el.setAttribute('aria-label', dict[key]);
    });
    document.querySelectorAll('[data-i18n-title]').forEach((el) => {
      const key = el.getAttribute('data-i18n-title');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) el.setAttribute('title', dict[key]);
    });
    document.querySelectorAll('[data-i18n-alt]').forEach((el) => {
      const key = el.getAttribute('data-i18n-alt');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) el.setAttribute('alt', dict[key]);
    });
    document.querySelectorAll('[data-i18n-content]').forEach((el) => {
      const key = el.getAttribute('data-i18n-content');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) el.setAttribute('content', dict[key]);
    });

    document.querySelectorAll('[data-copy-label-key]').forEach((btn) => {
      btn.classList.remove('is-done');
      const label = btn.querySelector('.copy-text');
      if (label) label.textContent = t(btn.getAttribute('data-copy-label-key'));
    });
    const status = document.getElementById('copy-status');
    if (status) status.textContent = '';

    document.querySelectorAll('[data-lang-code]').forEach((el) => {
      el.textContent = CODES[lang] || 'RU';
    });
    document.querySelectorAll('[data-lang]').forEach((el) => {
      el.setAttribute('aria-checked', String(el.getAttribute('data-lang') === lang));
    });

    document.dispatchEvent(new CustomEvent('bun:langchange', { detail: { lang } }));
  }

  function initSwitcher() {
    const wrap = document.querySelector('[data-lang-switcher]');
    if (!wrap) return;
    const button = wrap.querySelector('.lang-btn');
    const menu = wrap.querySelector('.lang-menu');
    if (!button || !menu) return;
    const items = () => Array.from(wrap.querySelectorAll('[data-lang]'));

    const open = () => {
      menu.hidden = false;
      button.setAttribute('aria-expanded', 'true');
      const itemsList = items();
      const selected = itemsList.find((item) => item.getAttribute('aria-checked') === 'true') || itemsList[0];
      if (selected) selected.focus();
    };
    const close = (refocus) => {
      if (menu.hidden) return;
      menu.hidden = true;
      button.setAttribute('aria-expanded', 'false');
      if (refocus) button.focus();
    };

    button.addEventListener('click', (event) => {
      event.stopPropagation();
      if (menu.hidden) open();
      else close(false);
    });

    items().forEach((item) => {
      item.addEventListener('click', () => {
        applyLang(item.getAttribute('data-lang'));
        close(true);
      });
      item.addEventListener('keydown', (event) => {
        const list = items();
        const index = list.indexOf(item);
        let next = -1;
        if (event.key === 'ArrowDown') next = (index + 1) % list.length;
        else if (event.key === 'ArrowUp') next = (index - 1 + list.length) % list.length;
        else if (event.key === 'Home') next = 0;
        else if (event.key === 'End') next = list.length - 1;
        else if (event.key === 'Escape') {
          event.preventDefault();
          close(true);
          return;
        } else if (event.key === 'Tab') {
          close(false);
          return;
        }
        if (next >= 0) {
          event.preventDefault();
          list[next].focus();
        }
      });
    });

    document.addEventListener('click', (event) => {
      if (!wrap.contains(event.target)) close(false);
    });
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') close(false);
    });
  }

  window.BunI18n = {
    t,
    setLang(lang) { applyLang(lang); },
    get lang() { return current; },
    supported: SUPPORTED.slice(),
  };

  applyLang(readStored() || 'ru', { persist: false });
  initSwitcher();
})();
