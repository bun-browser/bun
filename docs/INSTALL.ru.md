# Bun Browser 2.0.3: установка и обновление

## Windows 10 и 11 x64

Сохраните [Bun-2.0.3.exe](https://github.com/bun-browser/bun/releases/download/v2.0.3/Bun-2.0.3.exe)
в папке с правом записи и откройте его. Первый запуск занимает больше времени:
Bun распаковывает собственный движок. Системный WebView2 не требуется.

Чтобы добавить Bun в меню «Пуск», запустите
[BunSetup-2.0.3.exe](https://github.com/bun-browser/bun/releases/download/v2.0.3/BunSetup-2.0.3.exe).
Лёгкий установщик содержит браузер для текущего пользователя. Этому варианту
нужен [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).

Закройте Bun и сделайте копию всей папки профиля перед первым запуском
портативной версии. Путь указан в разделе «О Bun». Портативный Bun переносит
профиль из `%LOCALAPPDATA%\Bun\profiles\default` в `%APPDATA%\Bun\profiles\default`
и оставляет ссылку по прежнему адресу для установленного браузера. Если перенос
невозможен, Bun продолжает использовать прежнюю папку. Два уже имеющихся
профиля остаются раздельными. Для выбора папки используйте `--profile-dir`.
Закрывайте один экземпляр перед запуском другого.

## Обновление

Портативный Bun для Windows проверяет обновления при запуске. Для ручной
проверки откройте «Настройки» → «О Bun» → «Проверить обновления». В версии
из лёгкого установщика и в пакете Linux `.run` подтвердите обновление.
Браузер сверяет размер и SHA-256, сохраняет окна и вкладки и перезапускается. Текст
незавершённых форм может пропасть. При ошибке проверьте сеть, прокси и
свободное место, завершите активные загрузки и перенос профиля и повторите проверку.

При ручной установке сравните SHA-256 скачанного файла со строкой для вашего
пакета в [SHA256SUMS](https://github.com/bun-browser/bun/releases/download/v2.0.3/SHA256SUMS).

## Linux x64

Нужны [WebKitGTK 4.1 и GTK 3](DEVELOPMENT.md#prerequisites).
Для установки в домашнюю папку с автообновлением скачайте
[BunSetup-2.0.3-linux-x86_64.run](https://github.com/bun-browser/bun/releases/download/v2.0.3/BunSetup-2.0.3-linux-x86_64.run).

```sh
chmod +x BunSetup-2.0.3-linux-x86_64.run
./BunSetup-2.0.3-linux-x86_64.run
```

Для [DEB](https://github.com/bun-browser/bun/releases/download/v2.0.3/bun_2.0.3_amd64.deb)
используйте `sudo apt install ./bun_2.0.3_amd64.deb`, для
[RPM](https://github.com/bun-browser/bun/releases/download/v2.0.3/bun-2.0.3-1.x86_64.rpm)
— `sudo dnf install ./bun-2.0.3-1.x86_64.rpm`. Для
[AppImage](https://github.com/bun-browser/bun/releases/download/v2.0.3/Bun-2.0.3-x86_64.AppImage)
разрешите выполнение файла в свойствах. Обновляйте эти варианты пакетом того же формата.

Браузер по умолчанию выбирается в системных настройках.
