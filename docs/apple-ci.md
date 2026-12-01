# CI и релизы Playwake для Apple

`Apple CI` на каждом PR в `main` и пуше в `main` собирает Rust-ядро и приложение для iOS, симулятора и Mac Catalyst. В GitHub Actions тесты идут на `iPhone 18 Pro` с iOS 27.2. Для UI-тестов выберите **Actions → Apple CI → Run workflow**. Локально передайте UDID существующего `iPhone 17 Pro` через `PLAYWAKE_SIMULATOR_UDID`. Линт идёт на Linux. Сборка использует раннер `xcode-27` (arm64), Xcode 27.2 (`27B52`), Tuist 4.206.0 и Rust 1.99.1. CI кэширует Cargo и DerivedData.

## Секреты

В **Settings → Environments** создайте `apple-release`. В **Deployment branches and tags** выберите **Selected branches and tags**, добавьте правило типа **Tag** с шаблоном `v*`.

Организация `bshk-app` уже предоставляет общие секреты для `bshk-app/playwake`:

| Секрет | Источник и формат |
| --- | --- |
| `NOTARY_KEY_P8`, `NOTARY_KEY_ID`, `NOTARY_ISSUER` | Командный ключ App Store Connect. `.p8` хранится в Base64. ID ключа и issuer хранятся как текст. |
| `DEVELOPER_ID_P12`, `DEVELOPER_ID_P12_PASSWORD` | Developer ID Application команды `Q8H6GWJ658`, `.p12` в Base64 и пароль экспорта. |
| `ZAMOK_API_KEY` | Секрет репозитория `bshk-app/playwake` для загрузки черновиков продукта `playwake`. |

В окружение `apple-release` добавьте два секрета:

| Секрет | Откуда взять | Ссылка в 1Password |
| --- | --- | --- |
| `APPLE_DISTRIBUTION_P12_BASE64` | Экспорт действующего **Apple Distribution** команды `Q8H6GWJ658` вместе с закрытым ключом из Keychain Access. | `op://Developer/Playwake Apple Distribution/certificate.p12` |
| `APPLE_DISTRIBUTION_P12_PASSWORD` | Пароль, заданный при экспорте `.p12`. | `op://Developer/Playwake Apple Distribution/password` |

С открытым 1Password Desktop и включённой CLI-интеграцией запустите:

```sh
scripts/set-apple-secrets.sh
```

Скрипт загружает только эти два значения в `bshk-app/playwake`, читает оба перед первой записью и передаёт их `gh secret set` через stdin. На macOS-раннере каждый релизный job создаёт временный keychain со случайным паролем, импортирует сертификат и удаляет keychain по завершении.

До запуска macOS-раннеров CI проверяет через App Store Connect, что ключ `NOTARY_*` видит `app.bshk.playwake` (приложение `6840872328`). Затем подбирает действующий профиль для сертификата из `.p12` или создаёт профиль `IOS_APP_STORE` через API. Для этого ключу нужен доступ к Certificates, Identifiers & Profiles, включая создание профилей. Для iOS также нужны права на TestFlight и группу `Internal`. При ошибке прав проверьте роль командного ключа в App Store Connect. Ручной скрипт по-прежнему умеет получить iOS-профиль через `fastlane sigh`. Mac использует подпись Developer ID без provisioning profile. [Права TestFlight](https://developer.apple.com/help/app-store-connect/test-a-beta-version/add-testers-to-builds) · [Профили App Store Connect](https://developer.apple.com/documentation/appstoreconnectapi/profiles)

Zamok берёт `playwake`, канал `STABLE` и адрес сервера из `ios/zamok.config.json` и сам подписывает обновления Sparkle. `SPARKLE_ED_PRIVATE_KEY` этому workflow не нужен. При замене ключа в Zamok согласуйте его публичную часть с `SUPublicEDKey` в `ios/PlaywakeIOS/Info.plist`.

## Релиз

Тег `vMAJOR.MINOR.PATCH` должен указывать на коммит из `main` и совпадать с версией в `Cargo.toml`. Linux-job читает все страницы сборок и загрузок приложения `6840872328` в ASC и выбирает единый номер для iOS и Mac выше уже использованных. Через GitHub одновременно проходит один релиз.

- iOS. CI вручную подписывает архив и экспортирует его прямо в App Store Connect с флагом internal-only. Linux-job ждёт до 35 минут обработки и добавляет точную сборку в `Internal`, если Apple ещё не присвоил ей эту группу.
- Mac. CI подписывает Catalyst-приложение и вложенные компоненты, затем `zamokctl` нотаризует, собирает DMG и создаёт черновик. Для выпуска обновления в Sparkle по-прежнему нужно подтвердить и продвинуть черновик через Zamok. Команда и номер сборки есть в логе `mac`.
- GitHub. Один Linux-job публикует SteamOS, Flatpak, нотарифицированный `Playwake-<version>.dmg`, IPA для личной подписи и `SHA256SUMS`. После публикации отдельный job обновляет `Casks/playwake.rb` в `bshk-app/homebrew-tap` через общий секрет `TAP_GITHUB_TOKEN`. Без токена cask пропускается, GitHub-релиз остаётся доступен.
- AltStore Classic и SideStore. CI берёт приложение из iOS-архива до экспорта в TestFlight, удаляет подписи и профили и отказывается паковать расширения, App Groups и другие специальные разрешения. После публикации GitHub-релиза отдельный job добавляет выпущенный IPA в `altstore-source.json` в ветке `altstore`. Хеш и размер берутся из опубликованного артефакта. [URL источника](https://raw.githubusercontent.com/bshk-app/playwake/altstore/altstore-source.json)

Если Apple ещё обрабатывает уже загруженную сборку, перезапустите только неудачные задания. Если упал сам шаг загрузки iOS, проверьте его лог и ASC. Для новой попытки загрузки перезапустите весь workflow, чтобы заново получить номер. Не запускайте ручную загрузку в ASC одновременно с релизом через GitHub.
