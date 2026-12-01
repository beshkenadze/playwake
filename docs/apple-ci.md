# CI и релизы Playwake для Apple

`Apple CI` на каждом PR в `main` и пуше в `main` собирает Rust-ядро и приложение для iOS, симулятора и Mac Catalyst. В GitHub Actions тесты идут на `iPhone 18 Pro` с iOS 27.2. Для UI-тестов выберите **Actions → Apple CI → Run workflow**. Локально передайте UDID существующего `iPhone 17 Pro` через `PLAYWAKE_SIMULATOR_UDID`. Линт идёт на Linux. Сборка использует раннер `xcode-27` (arm64), Xcode 27.2 (`27B52`), Tuist 4.206.0 и Rust 1.93.1. CI кэширует Cargo и DerivedData.

## Секреты

В **Settings → Environments** создайте `apple-release`. В **Deployment branches and tags** выберите **Selected branches and tags**, добавьте правило типа **Tag** с шаблоном `v*`.

| GitHub Actions secret | Откуда взять | Ссылка в 1Password |
| --- | --- | --- |
| `ASC_KEY_P8` | Файл `AuthKey_<key id>.p8` действующего командного ключа App Store Connect. Для текущего ручного релиза он хранится в `~/.appstoreconnect/private_keys/`. | `op://Developer/App Store Connect Notary Key/AuthKey.p8` |
| `ASC_KEY_ID` | Key ID того же ключа в App Store Connect → Users and Access → Integrations. | `op://Developer/App Store Connect Notary Key/key-id` |
| `ASC_ISSUER_ID` | Issuer ID команды на той же странице. | `op://Developer/App Store Connect Notary Key/issuer-id` |
| `APPLE_DISTRIBUTION_P12_BASE64` | Экспорт действующего **Apple Distribution** команды `Q8H6GWJ658` вместе с закрытым ключом из Keychain Access. Выберите сертификат, включённый в профиль ниже. | `op://Developer/Playwake Apple Distribution/certificate.p12` |
| `APPLE_DISTRIBUTION_P12_PASSWORD` | Пароль, заданный при экспорте этого `.p12`. | `op://Developer/Playwake Apple Distribution/password` |
| `APPLE_APP_STORE_PROFILE_BASE64` | Готовый **App Store Connect** профиль `Playwake App Store` для `app.bshk.playwake` и того же Apple Distribution. Скачайте из Apple Developer → Certificates, Identifiers & Profiles либо возьмите профиль из успешного ручного экспорта (`ios/build/release/ios/AppStore.mobileprovision`). | `op://Developer/Playwake Apple Distribution/AppStore.mobileprovision` |
| `APPLE_DEVELOPER_ID_P12_BASE64` | Экспорт **Developer ID Application** команды `Q8H6GWJ658` вместе с закрытым ключом из Keychain Access. | `op://Developer/Playwake Developer ID Application/certificate.p12` |
| `APPLE_DEVELOPER_ID_P12_PASSWORD` | Пароль, заданный при экспорте этого `.p12`. | `op://Developer/Playwake Developer ID Application/password` |
| `ZAMOK_API_KEY` | Действующий ключ Zamok для загрузки черновиков продукта `playwake`. | `op://Private/Zamok/api-key` |

Для командного ключа ASC подходит роль App Manager или Admin. Ключ используется для чтения сборок и загрузок, загрузки в TestFlight, добавления сборки в `Internal` и нотаризации. Для CI используется готовый iOS-профиль. Если профиль истечёт или сменится сертификат, обновите профиль и соответствующий `.p12`. Ручной скрипт по-прежнему умеет получить iOS-профиль через `fastlane sigh`. Mac использует подпись Developer ID без provisioning profile. [Права TestFlight](https://developer.apple.com/help/app-store-connect/test-a-beta-version/add-testers-to-builds) · [Ключ для нотаризации](https://developer.apple.com/documentation/technotes/tn3147-migrating-to-the-latest-notarization-tool)

Имена новых вложений и записей в таблице задаёт скрипт. Сохраните файлы как вложения с указанными именами. При иных именах поправьте ссылки `op://` в скрипте. С открытым 1Password Desktop и включённой CLI-интеграцией загрузите секреты вручную:

```sh
scripts/set-apple-secrets.sh beshkenadze/playwake
```

Скрипт читает все значения перед первой записью, кодирует файлы `.p12` и `.mobileprovision` в Base64 и передаёт секреты `gh secret set` через stdin. На macOS-раннере каждый релизный job создаёт временный keychain со случайным паролем, импортирует свой сертификат и удаляет keychain по завершении. Пароль keychain хранить в GitHub не требуется.

Zamok берёт `playwake`, канал `STABLE` и адрес сервера из `ios/zamok.config.json`. Закрытый ключ Sparkle находится на стороне Zamok. Замена ключа требует согласовать публичный `SUPublicEDKey` в `ios/PlaywakeIOS/Info.plist` с ключом, которым Zamok подписывает обновления.

## Релиз

Тег `vMAJOR.MINOR.PATCH` должен указывать на коммит из `main` и совпадать с версией в `Cargo.toml`. Linux-job читает все страницы сборок и загрузок приложения `6840872328` в ASC и выбирает единый номер для iOS и Mac выше уже использованных. Через GitHub одновременно проходит один релиз.

- iOS. CI вручную подписывает архив и экспортирует его прямо в App Store Connect с флагом internal-only. Linux-job ждёт до 35 минут обработки и добавляет точную сборку в `Internal`, если Apple ещё не присвоил ей эту группу.
- Mac. CI подписывает Catalyst-приложение и вложенные компоненты, затем `zamokctl` нотаризует, собирает DMG и создаёт черновик. Для выпуска обновления в Sparkle по-прежнему нужно подтвердить и продвинуть черновик через Zamok. Команда и номер сборки есть в логе `mac`.
- GitHub. Один Linux-job публикует SteamOS, Flatpak и контрольные суммы. Сборка для Mac доступна в Zamok после продвижения черновика.

Если Apple ещё обрабатывает уже загруженную сборку, перезапустите только неудачные задания. Если упал сам шаг загрузки iOS, проверьте его лог и ASC. Для новой попытки загрузки перезапустите весь workflow, чтобы заново получить номер. Не запускайте ручную загрузку в ASC одновременно с релизом через GitHub.
