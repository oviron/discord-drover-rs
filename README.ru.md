<div align="center">

<a href="https://github.com/oviron/discord-drover-rs"><img src="https://raw.githubusercontent.com/oviron/oviron/main/brand/banner-discord-drover-rs.jpg" alt="Discord Drover (Rust): прокси для Discord на Windows в одном файле drover.exe" width="100%"></a>

# Discord Drover (Rust)

[English](README.md) · **Русский**

[![Релиз](https://img.shields.io/github/v/release/oviron/discord-drover-rs?style=flat-square&color=9D90FF&labelColor=162B3D)](https://github.com/oviron/discord-drover-rs/releases/latest)
[![Сборка](https://img.shields.io/github/actions/workflow/status/oviron/discord-drover-rs/release.yml?branch=main&style=flat-square&label=build&labelColor=162B3D)](https://github.com/oviron/discord-drover-rs/actions/workflows/release.yml)
[![Windows 10+](https://img.shields.io/badge/Windows-10%2B%2064--bit-2B6CB0?style=flat-square&labelColor=162B3D)](#требования)
[![Лицензия: MIT](https://img.shields.io/badge/license-MIT-2B6CB0?style=flat-square&labelColor=162B3D)](LICENSE)

[Скачать `drover.exe`](https://github.com/oviron/discord-drover-rs/releases/latest) · [Командная строка](#командная-строка) · [Как это работает](#как-это-работает) · [Если что-то не так](#если-что-то-не-так)

</div>

В Discord для Windows нет настроек прокси, а системный прокси он для большей части трафика не использует. Discord Drover заставляет его работать через выбранный HTTP- или SOCKS5-прокси, в том числе голос и видео, если прокси умеет передавать UDP. Он может помочь и там, где заблокирован только голосовой чат, совсем без прокси.

Программа работает внутри процессов самого Discord: без драйвера, без TUN-интерфейса и без VPN на всю систему. Другие программы она не затрагивает.

Это написанный с нуля на Rust вариант [hdrover/discord-drover](https://github.com/hdrover/discord-drover), собранный в один файл `drover.exe`. Есть и [поддерживаемый форк оригинала](#какой-выбрать).

**Статус:** v1.1.1, проект поддерживается. Каждая сборка проверяется на Windows с имитацией Discord, 64-битной и 32-битной. С настоящим Discord и живым звонком версия 1.1.1 не проверялась.

<p align="center"><img src="docs/screenshots/window.png" width="360" alt="Окно Discord Drover: выбор HTTP, SOCKS5 или Direct, адрес и порт, логин и пароль, флажок для голоса и видео через прокси, кнопки Install и Uninstall"></p>

## Возможности

- **TCP через прокси**: чат, установка голосового соединения и обновления идут через HTTP-прокси, с логином или без него, либо через SOCKS5-прокси.
- **Голос, видео и демонстрация экрана через SOCKS5**: по желанию. Пока режим включён, голос никогда не уходит напрямую: то, что нельзя передать через прокси, отклоняется.
- **Режим Direct**: без прокси, только несколько дополнительных UDP-пакетов перед голосовым соединением. Помогает в некоторых сетях, где заблокирован голосовой чат.
- **Один файл**: в `drover.exe` есть всё, что он устанавливает, для 64-битного и 32-битного Discord; нужный вариант для каждой папки он выбирает сам.
- **Окно и командная строка**: нажмите **Install** или используйте в скриптах `--install` и `--uninstall`.
- **Оба клиента Discord**: классический на Electron (папки `app-*`) и новый на Rust, Phoenix (папки `phoenix-*`), в каналах stable, Canary и PTB.
- **Переживает обновления Discord**: Drover остаётся на месте, когда Discord обновляет себя, и обновления тоже идут через прокси.

## Какой выбрать

| | [discord-drover-rs](https://github.com/oviron/discord-drover-rs) (этот) | [discord-drover](https://github.com/oviron/discord-drover) |
| --- | --- | --- |
| Что это | Переписан на Rust | Форк исходного кода на Pascal, в который вливаются релизы оригинала |
| Загрузка | Один `drover.exe` | Архив: `drover.exe` и нужные ему файлы рядом |
| Установка | Окно или командная строка | Окно или копирование файлов вручную |
| Режимы прокси | HTTP, SOCKS5, SOCKS5 с голосом (UDP), Direct | Те же |
| Discord | 64-битный и 32-битный, Electron и Phoenix | То же |
| Лицензия | MIT | Нет: автор оригинала её не опубликовал |

Берите этот, если нужны один файл, командная строка или открытая лицензия. Берите форк, если предпочитаете исходный код оригинала или хотите разложить файлы сами. Не ставьте оба сразу: чтобы перейти, нажмите **Uninstall** в одном, затем **Install** в другом.

## Установка

### Требования

- 64-битная Windows 10 или новее. Сам Discord может быть 64-битным или 32-битным.
- Официальное приложение Discord: stable, Canary или PTB. Другие клиенты, например Vesktop, не поддерживаются.
- Для режима с прокси нужен работающий HTTP- или SOCKS5-прокси. Сам Drover прокси не предоставляет.
- Права администратора не нужны: Drover пишет только в папку Discord в вашем профиле.

### Шаги

1. Скачайте **`drover.exe`** из [последнего релиза](https://github.com/oviron/discord-drover-rs/releases/latest).
2. Полностью закройте Discord, включая значок в области уведомлений.
3. Запустите `drover.exe` и выберите режим:
   - **HTTP** или **SOCKS5**: укажите адрес и порт. Логин и пароль работают только с HTTP-прокси.
   - **Direct**: без прокси, только помощь при заблокированном голосовом чате.
4. Чтобы через прокси шли ещё голос, видео и демонстрация экрана, выберите **SOCKS5** и включите **Voice and video through the proxy (UDP)**. Прокси должен поддерживать `UDP ASSOCIATE` (например, входящее подключение Xray или sing-box с включённым UDP) и работать без логина. Если он недоступен, звонки не соединятся.
5. Нажмите **Install** и запустите Discord как обычно. Держать `drover.exe` открытым не нужно.

У программы нет цифровой подписи. Чтобы проверить загрузку, сравните её хеш с файлом `drover.exe.sha256` из того же релиза:

```powershell
Get-FileHash .\drover.exe -Algorithm SHA256
```

## Командная строка

```powershell
# SOCKS5-прокси для всех найденных установок Discord
.\drover.exe --install --proxy socks5://127.0.0.1:1080

# То же, но голос, видео и демонстрация экрана (UDP) тоже идут через прокси
.\drover.exe --install --proxy socks5://127.0.0.1:1080 --udp

# HTTP-прокси с логином
.\drover.exe --install --proxy http://user:pass@127.0.0.1:8080

# Режим Direct: без прокси, только помощь при заблокированном голосовом чате
.\drover.exe --install --direct

# Одна конкретная папка Discord вместо поиска всех
.\drover.exe --install --direct --dir "$env:LOCALAPPDATA\Discord"

# Вернуть Discord в исходное состояние
.\drover.exe --uninstall
```

| Параметр | Значение |
| --- | --- |
| `--install` | Установить Drover. Нужен `--proxy` или `--direct`. |
| `--uninstall` | Удалить Drover и восстановить Discord. |
| `--proxy <url>` | `http://host:port`, `http://login:password@host:port` или `socks5://host:port`. |
| `--udp` | Передавать через SOCKS5-прокси ещё голос, видео и демонстрацию экрана. |
| `--direct` | Установить без прокси. |
| `--dir <path>` | Корневая папка Discord, например `%LOCALAPPDATA%\Discord`. Можно указать несколько раз. Отключает автоматический поиск. |
| `-V`, `--version` | Показать версию. |
| `-h`, `--help` | Показать справку. |

`drover.exe` — оконное приложение, поэтому PowerShell не ждёт его завершения. Если скрипту нужен результат, дождитесь процесса и прочитайте код выхода: 0 — успех, 1 — действие не удалось, 2 — неверные аргументы.

```powershell
$p = Start-Process .\drover.exe -ArgumentList '--install', '--direct' -Wait -PassThru
$p.ExitCode
```

## Настройка

Настройки лежат в файле `drover.ini` в корневой папке Discord, обычно `%LOCALAPPDATA%\Discord`. После правки перезапустите Discord.

```ini
[drover]
proxy = socks5://127.0.0.1:1080
proxy-udp = 1
```

- **`proxy`**: `http://` или `socks5://` с адресом и портом. Пустое значение — режим Direct. Если значение есть, но разобрать его нельзя, например адрес без порта, соединение Discord блокируется. Если строки `proxy` нет или файл не читается, Discord соединяется напрямую, как в режиме Direct.
- **`proxy-udp`**: `1` направляет через прокси голос, видео и демонстрацию экрана. Нужен прокси `socks5://` без логина, заданный адресом IPv4 или именем хоста.

Логин и пароль HTTP-прокси хранятся в этом файле открытым текстом.

### `drover-packet.bin`

В режиме Direct и всегда, когда голос идёт не через прокси, Drover отправляет несколько пакетов перед запросом IP discovery, который открывает новое голосовое соединение: содержимое `drover-packet.bin`, затем `0x00`, затем `0x01`, после чего ждёт 50 мс. Файл `drover-packet.bin` по умолчанию устанавливается вместе с программой. Его можно заменить в корневой папке Discord, не закрывая Discord: следующее голосовое соединение возьмёт новый. Повторная установка вернёт файл по умолчанию.

## Как это работает

- Исходный `Discord.exe` в корневой папке переименовывается в `Discord_orig.exe`, а его место занимает небольшой загрузчик. Он запускает Discord с загруженной `version.dll` от Drover. Это нужно для Phoenix, который не загружает DLL, лежащие рядом с его исполняемым файлом.
- DLL сама загружается в клиент, `discord_media.exe` и программу обновления. Классический клиент, кроме того, находит её копию в своей папке `app-*`.
- Внутри этих процессов она перехватывает функции Windows с помощью MinHook: сообщает Discord прокси через переменные окружения, `--proxy-server` и настройки прокси Windows, какими их видит Discord, и переводит HTTP `CONNECT` в SOCKS5. Настоящие настройки Windows не меняются.
- При `proxy-udp = 1` она передаёт UDP через SOCKS5 `UDP ASSOCIATE`, включая дублированные сокеты Phoenix и сегментированную отправку видео.
- Когда Discord обновляет себя, новый исходный файл попадает в `Discord_orig.exe`, загрузчик остаётся на месте, а новые папки `app-*` получают свою копию DLL.

```
crates/
├── drover-common/    Разбор прокси, drover.ini, разрядность PE, формат SOCKS5, внедрение DLL, установка и удаление
├── drover-dll/       DLL с перехватами, x64 и x86: 17 переходов в системную version.dll, прокси для TCP и UDP
├── drover-launcher/  Занимает место корневого Discord.exe
├── drover-testhost/  Сквозной тест, который изображает Discord в CI; в релиз не входит
└── drover/           drover.exe: окно, командная строка и встроенные файлы
assets/               Значок и drover-packet.bin по умолчанию
```

## Ограничения

- Только Windows.
- С HTTP-прокси, а также с SOCKS5 при выключенном флажке UDP голос и видео по-прежнему идут напрямую, с вашего IP-адреса.
- SOCKS5-прокси с логином не поддерживаются. Возьмите SOCKS5 без логина, например локальный переходник, или HTTP-прокси с логином.
- Когда голос идёт через прокси, адреса IPv6 отклоняются, а сам прокси должен иметь адрес IPv4 или имя хоста.
- Режим Direct ничего не скрывает и не шифрует и помогает не во всех сетях.

## Обновление и удаление

Чтобы **обновить** Drover, закройте Discord, запустите новый `drover.exe` и нажмите **Install**. Окно покажет первые найденные настройки; в командной строке укажите их заново.

**Install** записывает одни и те же настройки во все найденные Discord: stable, Canary и PTB. Если у вас они разные, обновляйте каждый отдельно через `--dir` с его параметрами.

Чтобы **удалить**, закройте Discord, запустите `drover.exe` и нажмите **Uninstall** либо используйте `--uninstall`. Исходный `Discord.exe` вернётся на место, а файлы Drover исчезнут из папок Discord, в том числе `drover.ini` с логином прокси. Служб Drover не ставит и в реестр ничего не пишет, поэтому после этого остаётся удалить только сам `drover.exe`.

## Если что-то не так

- **«Discord is currently running»**: закройте Discord через значок в области уведомлений и повторите.
- **Голос не соединяется**: если заблокирован только голос, попробуйте **Direct**. Если ваш SOCKS5-прокси поддерживает UDP, включите **Voice and video through the proxy (UDP)**. В некоторых сетях помогает другой `drover-packet.bin`.
- **Голос не соединяется с включённым флажком UDP**: прокси недоступен или не разрешает UDP. В Xray для входящего SOCKS нужно `"udp": true`.
- **На ярлыке Discord значок Drover**: новые ярлыки берут значок из `Discord.exe`. В свойствах ярлыка нажмите **Сменить значок** и выберите `Discord_orig.exe` в той же папке.
- **Ругается антивирус**: Drover загружает DLL в Discord и не имеет подписи, и [эвристические сканеры могут на это реагировать](https://github.com/hdrover/discord-drover/issues/95). Проверьте хеш загрузки или [соберите программу сами](#разработка).
- **«... is missing, unreadable, or invalid»**: исходный загрузчик Discord потерян. Переустановите Discord, затем снова установите Drover.

## Разработка

Нужны стабильный Rust (редакция 2024) и инструменты сборки MSVC:

```powershell
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc

cargo build --locked --release -p drover-dll -p drover-launcher -p drover-testhost --target x86_64-pc-windows-msvc
cargo build --locked --release -p drover-dll -p drover-launcher -p drover-testhost --target i686-pc-windows-msvc

$env:DROVER_DLL_X64 = "$PWD\target\x86_64-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_DLL_X86 = "$PWD\target\i686-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_LAUNCHER_X64 = "$PWD\target\x86_64-pc-windows-msvc\release\drover-launcher.exe"
$env:DROVER_LAUNCHER_X86 = "$PWD\target\i686-pc-windows-msvc\release\drover-launcher.exe"
cargo build --locked --release -p drover --target x86_64-pc-windows-msvc
```

Результат — `target\x86_64-pc-windows-msvc\release\drover.exe`.

Тесты и проверка кода:

```powershell
cargo test --workspace
cargo test -p drover-dll --target i686-pc-windows-msvc
cargo clippy --workspace --all-targets -- -D warnings
```

`cargo test --workspace` работает и на macOS, но без тестов, которым нужен Winsock. Сквозной тест устанавливает собранный `drover.exe` в имитацию Discord во временной папке, прогоняет её через SOCKS5-сервер и удаляет. Перед запуском закройте Discord:

```powershell
$bin = "target\x86_64-pc-windows-msvc\release"
& "$bin\drover-testhost.exe" "$bin\drover.exe" "$bin\drover-testhost.exe"
```

[Сборка на GitHub](.github/workflows/release.yml) выполняет всё это при каждом push в `main` и в каждом pull request. Изменения перечислены в [CHANGELOG.md](CHANGELOG.md).

[Как участвовать](https://github.com/oviron/.github/blob/main/CONTRIBUTING.md) · [Безопасность](https://github.com/oviron/.github/blob/main/SECURITY.md)

## Соседние проекты

- [oviron/discord-drover](https://github.com/oviron/discord-drover): поддерживаемый форк исходной версии на Pascal, см. [Какой выбрать](#какой-выбрать).
- [hdrover/discord-drover](https://github.com/hdrover/discord-drover): оригинал.

## Благодарности

Этого проекта не было бы без оригинала [hdrover/discord-drover](https://github.com/hdrover/discord-drover) от [@hdrover](https://github.com/hdrover): оттуда взяты прокси и обход блокировки UDP на уровне процесса, устройство загрузчика и передачи UDP через SOCKS5 из версий 0.10 и 0.11, `drover-packet.bin` и значок приложения.

Pull request'ы к оригиналу, на которые опирается эта версия:

- [@DarkSavci](https://github.com/DarkSavci): прокси для программы обновления Discord 1.0.9273+ через `Internet Settings` ([#84](https://github.com/hdrover/discord-drover/pull/84))
- [@Ko1dun](https://github.com/Ko1dun): выбор сборки x64 или x86 для свежих установок и удаление `--proxy-server` у дочерних процессов ([#86](https://github.com/hdrover/discord-drover/pull/86))
- [@MohannedElfatih](https://github.com/MohannedElfatih): поддержка Discord Phoenix ([#87](https://github.com/hdrover/discord-drover/pull/87))
- [@Chara-Freedom](https://github.com/Chara-Freedom): найденная гонка в менеджере памяти исходной DLL ([#89](https://github.com/hdrover/discord-drover/pull/89))

Перехват функций сделан на [MinHook](https://github.com/TsudaKageyu/minhook) от Tsuda Kageyu.

## Лицензия

[MIT](LICENSE)

Проект не связан с Discord Inc.
