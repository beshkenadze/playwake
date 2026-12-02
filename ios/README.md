# Playwake for iOS

A low-latency Xbox Remote Play / Xbox Cloud Gaming client. The Linux
GStreamer worker is replaced by Google libwebrtc (via the `stasel/WebRTC`
Swift package) plus VideoToolbox, while all the Xbox protocol work is reused
from the desktop engine as a static Rust library.

## Layout

```
ios/
  Project.swift                Tuist manifest (source of truth)
  scripts/build-rust-core.sh   builds ios-core and lipos libplaywake_ffi.a into Rust/
  PlaywakeIOS/
    App/                       SwiftUI entry point
    Core/playwake_core.h       C ABI of the Rust core
    Core/PlaywakeCore.swift    Swift wrapper (JSON events, SDP/ICE, packets)
    Session/XboxRTC.swift      libwebrtc peer connection, handshake, input
    Session/SessionController.swift  app state per Rust event
    Session/Gamepad.swift      GCController -> Xbox wire masks
    Media/                     low-latency renderer + loopback lab
    UI/                        SessionView (real client) and LabView
ios-core/                      Rust staticlib `playwake_ffi`: the C ABI over core/
core/                          `playwake-core`, shared with the SteamOS app
```

There is one core for every device: `core/` (`playwake-core`) holds the Xbox
and GameStream protocols, catalogs, pairing, library, covers and sessions;
the SteamOS app, its media worker and this client all depend on it. Only the
UI and the platform's own media decode and present differ. On Apple targets
the core's `reqwest` uses `native-tls` (Security.framework), elsewhere rustls.
`ios-core` stays a separate Cargo workspace with its own lock file.

## What the core gives the iOS client

| Desktop | iOS |
| --- | --- |
| `core/src/{xbox,cloud,session_store,journal,library}.rs` | linked as `playwake-core`, exposed by `ios-core` |
| OAuth device code, XSTS, xHome/xCloud signaling, provisioning, keepalive | Rust core, async events over a C callback |
| SDP offer munging (`b=AS`), candidate exchange, Teredo synthesis | Rust core (`pw_munge_offer`, `pw_sdp`, `pw_ice`) |
| 38-byte input packet, 15-byte connect packet | Rust core (`pw_input_packet`, `pw_connect_packet`) |
| Handshake JSON on `control`/`message` | Rust core (`pw_handshake`, `pw_is_handshake_ack`) |
| GStreamer `webrtcbin` pipeline | libwebrtc `RTCPeerConnection` in Swift |
| VA-API/Vulkan/X11/evdev | VideoToolbox + `AVSampleBufferDisplayLayer`, GameController |

The iOS offer mirrors the worker: audio OPUS and video H264 recvonly
transceivers, `max-bundle`, four ordered data channels (`input`/`1.0`,
`control`/`controlV1`, `message`/`messageV1`, `chat`/`chatV1`), message-channel
`Handshake` open, and the full control handshake plus input loop only after
`HandshakeAck`.

## Build and run

**Settings → All streams → Frame interpolation (experimental)** enables Apple
VideoToolbox interpolation on compatible iOS 26+ and macOS 26+ hardware. It
starts the next PC stream at 1280×720 SDR and 30 FPS. With a 120 Hz display it
also requests 720p at 60 FPS for Xbox Remote Play and Xbox Cloud Gaming.
The renderer adds intermediate frames when they are ready for a display slot.
Fit and Lanczos are separate choices and work with interpolation. The mode is
off by default and can add delay. If interpolation is unavailable or fails, the
stream continues with decoded frames.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
cd ios
tuist generate
xcodebuild -workspace PlaywakeIOS.xcworkspace -scheme PlaywakeIOS \
  -destination 'platform=iOS Simulator,name=iPhone 18 Pro' build
```

Signing is automatic with team `Q8H6GWJ658` (Apple Development) for every
platform; set it in `Project.swift`, not in Xcode, because `tuist generate`
rewrites the project. A device build needs `-allowProvisioningUpdates` the
first time, so that Xcode can create the team profile:

```sh
xcodebuild -workspace PlaywakeIOS.xcworkspace -scheme PlaywakeIOS \
  -destination 'platform=iOS,name=<device>' -allowProvisioningUpdates build
```

The pre-build phase runs `scripts/build-rust-core.sh`, which builds the core
for the platform Xcode targets and writes `ios/Rust/libplaywake_ffi.a`.

## LSFG on Mac, iPhone and iPad

LSFG runs on Apple silicon Macs and on iPhones or iPads with an Apple7 or newer
GPU. Its shader package is prepared on a Mac from your Steam copy of
Lossless Scaling. Install Xcode with the Metal Toolchain, `spirv-cross` and
`spirv-tools`. With Homebrew, use `brew install spirv-cross spirv-tools`.
From the repository root, run:

```bash
python3 ios/scripts/prepare-lsfg.py /path/to/Lossless.dll ~/Desktop/Playwake-LSFG.playwake-lsfg
```

In **Settings → All streams**, choose **Import LSFG package**. The same file
works on both platforms. To import it on iPhone or iPad, transfer it to Files
using AirDrop or iCloud Drive. The picker offers LSFG Performance, LSFG Quality,
and VideoToolbox where supported. LSFG Flow Scale is selectable at 75% or 100%.
Lanczos remains an independent setting.
Bring the package only to your own devices. The app and its release builds ship
the MIT-licensed LSFGCore pass graph, while the package stays on your devices.

Reconnect after changing the interpolation mode. Both Apple interpolators
use a 720p SDR stream. PC streams use 30 FPS for 2× output on a 60 Hz display.
Xbox Remote Play and Cloud use 60 FPS and require a 120 Hz display for 2×
output. Other modes use ordinary presentation. See the [LSFGCore license](PlaywakeIOS/Resources/LSFG-LICENSE.txt).

Launch arguments:

* `-autosignin` starts the Microsoft device-code flow automatically.
* `-autolab` runs the in-process libwebrtc loopback lab instead of the client.
* `-lab30` runs that lab at 720p and 30 FPS. Use `-autolab -lab30 -cametal` for
  a baseline and add `-frameInterpolation` for experimental 2× VideoToolbox
  interpolation on supported macOS 26+ and iOS 26+ hardware. A display needs
  approximately 60 Hz. On Mac Catalyst the display clock follows the physical
  screen, so a ProMotion panel can offer 120 refresh opportunities per second.
  Add `-vsyncOff` on Mac to test immediate presentation, which can cause tearing.
  In debug builds, `frame presentation` in `lab.log`
  reports displayed real and generated FPS and real frame decode-to-display
  latency.
* `-autolab -lab30 -lsfg` runs the debug lab with LSFG Performance. Pass
  `-labLSFGPackage <absolute path>` to use a private fixture package for the lab.
* `-autostream` starts the first console as soon as the console list arrives.
* `-inputMs <n>` sets the input send cadence in milliseconds, clamped to 1–16
  (default 8, i.e. 125 Hz). `lab.log` records the achieved packets/s and the
  first non-idle controller snapshot, so a live run shows the wire rate and
  that physical input reached the console protocol.
* `-streamHeight <720|1080|1440>` picks the initial stream resolution
  (default 720); the in-app picker still overrides it afterwards.

For quick live testing there is `scripts/live.sh`: it builds the Catalyst
target, launches it with `-autostream`, activates the window (GameController
needs focus on macOS) and tails `~/Documents/lab.log`. Example:
`./scripts/live.sh --height 1080 --input-ms 4`.

On Mac Catalyst the GameController framework only exposes controllers to the
focused app, so a pad that was connected before launch is adopted as soon as
the Playwake window is focused (the app polls for it once per second).

## Release

For GitHub Actions and its signing setup, see [Apple CI](../docs/apple-ci.md).

The version is the newest `v*` tag reachable from HEAD (`v0.2.0` gives
`0.2.0`); the build number is `git rev-list --count HEAD`. Both scripts refuse
uncommitted changes and shallow clones. Commit before each run: TestFlight and
Zamok each accept a build number only once. Release from `main` only: another
branch can reach the same commit count at a different commit.
`bash ios/scripts/tests/release-common-test.sh` checks these rules.

Secrets come from 1Password through AgentVault (`agentvault.yaml`, profile
`apple-release`): the App Store Connect API key id and issuer from
`Developer/App Store Connect Notary Key`, the Zamok key from
`Private/Zamok`. The API key's private part is the file
`~/.appstoreconnect/private_keys/AuthKey_<key id>.p8`. The Developer ID
Application certificate must be in the login keychain.

**iOS → TestFlight.** Once, by hand, create the App Store Connect record
(Apple ID with 2FA; Apple's API cannot create apps):
`scripts/create-app-record.sh <apple-id>`. Then:

```sh
av run --profile apple-release -- ios/scripts/release-testflight.sh             # archive + upload
av run --profile apple-release -- ios/scripts/release-testflight.sh --no-upload # archive + signed .ipa only
```

The build is marked for internal testing only; external groups and App Store
review stay manual decisions. With only an API key Xcode would sign with a
cloud-managed certificate, which this key may not use, so `fastlane sigh`
makes (or reuses) the profile `Playwake App Store` for an Apple Distribution
certificate in the login keychain, and the export signs with that certificate.
Needs `fastlane` and `jq`.

**Mac → Zamok + Sparkle.** The Mac app is the Catalyst build, arm64 only,
outside the Mac App Store (an app that updates itself is not allowed there).

```sh
av run --profile apple-release -- ios/scripts/release-mac.sh             # build, sign, notarize, DMG, Zamok draft
av run --profile apple-release -- ios/scripts/release-mac.sh --no-upload # build and sign only
```

The script builds without signing, signs nested code first with Developer ID
and the hardened runtime (`scripts/sign-mac-app.py`), then `zamokctl`
notarizes, staples, packs a DMG and uploads a **draft**. It never publishes.
After approval, publish exactly that draft:
`zamokctl promote --config ios/zamok.config.json --short-version <v> --version <build>`.
The feed `https://dl.bshk.app/products/playwake/appcast/stable.xml` exists
after the first publication.
Zamok drafts do not record the app's `LSMinimumSystemVersion` (14.0). That
matters only once a release raises it: then set the draft's
`minimumSystemVersion` before promotion, as Undersong's
`Scripts/set-release-minimum.py` does.

Sparkle has no Mac Catalyst build. The macOS bundle `PlaywakeMacUpdater`
links it and carries `Sparkle.framework` inside; the Catalyst app embeds the
bundle in `Contents/PlugIns` and loads it at launch (`App/MacUpdater.swift`),
which adds **Check for Updates…** to the app menu and daily checks. Debug
builds and iOS do not load it. `SUPublicEDKey` in `Info.plist` is the public
half of the Zamok product's `SPARKLE_UPDATE` key; Zamok keeps the private half.

## Upscaling

In **Settings → All streams → Upscaling**, choose **Fit** or **Lanczos**.
The shared preference applies on the next Xbox or PC stream. Lanczos uses
Metal Performance Shaders to enlarge video that is smaller than the display
area, retaining its aspect ratio and 10-bit HDR metadata. Fit is used for
frames that already fill the area, unsupported pixel formats, or devices
without a compatible Metal GPU.
With statistics enabled, `Lanczos → W×H` shows the size of the enlarged
frame handed to the display layer.

## Latency lab

`-autolab` sends synthetic 720p60 frames through H.264 encode, transport,
VideoToolbox decode and `AVSampleBufferDisplayLayer`. A binary barcode inside
the frame encodes the capture time, so the reported `e2e` latency is real
capture-to-render time and does not depend on clock sync. Measured on the iOS
Simulator after forcing zero playout delay: 60 fps decode/render/encode,
jitter buffer ~0.5 ms, decode ~2 ms, RTT ~0.5 ms, **~6 ms
capture-to-renderer callback**. A `CADisplayLink` also measures the
enqueue-to-next-vsync wait (`pres`): ~5.5 ms on the simulator, so
capture-to-refresh is ~11.5 ms. On Mac Catalyst the same lab measures ~11 ms
to the callback, but ~9 ms of that is the harness H.264 encoder; the client
receive path stays ~2 ms.

## Live stream

With a saved session (the app keeps `playwake-session*.json` in
`Library/Application Support/<bundle id>`, see "App state" below),
`-autostream` connects to the first console and starts streaming. The
`XboxRTC` stats timer appends one `LabStats` summary per second to `lab.log`,
in the same format as the lab, so live jitter buffer, decode, submit, vsync
wait and RTT can be read from the device or simulator log. Measured on the
iOS Simulator at 720p60: jitter buffer ~2.3 ms, decode ~4.1 ms, submit
~0.08 ms, vsync wait ~6.4 ms, RTT ~4 ms, no dropped frames. The barcode-based
`e2e` stays 0 live because console frames carry no timestamp.

`lab.log` is a Debug-only diagnostic: `LabLog.write` compiles to nothing in
Release, so the shipping build never touches the disk. The file is rotated at
2 MiB in Documents (`lab.log` moves to `lab.log.1`, replacing the previous
one, for at most ~4 MiB total). Production telemetry uses
`SessionEvents.shared.publisher` instead: `SessionController` publishes each
sample there and the bus throttles it to one `stats` event every 5 seconds,
so an analytics or telemetry sink can attach without touching the streaming
code.

The video view's `CADisplayLink` asks for 120 Hz, and `Info.plist` sets
`CADisableMinimumFrameDurationOnPhone`, so ProMotion iPhones present each
decoded frame on the next vsync instead of waiting up to a 60 Hz interval.

## App state

The sign-in (`playwake-session.json`, with the refresh token), the
preferences, the paired PCs with the client's GameStream key
(`playwake-session.pc.json`), the cloud catalogue and the covers are kept in
`Library/Application Support/<bundle id>`: on a Mac, outside the sandbox,
`~/Library/Application Support/app.bshk.playwake`. The
directory is `0700`, the files `0600`, and the directory is excluded from
backups. `StateDirectory` picks it and the
core keeps every file beside the session file.

Older builds kept the state in Documents, which on a Mac syncs to iCloud.
The first launch moves the session files from there once (copy, read back,
then delete the old one). A file iCloud has taken off the disk (`dataless`)
is not read: it stays in Documents, the log says so, and that sign-in has to
be repeated. A file that cannot be written (a full disk) stays as well, and
the next launch tries again. Documents is not read again once a launch has
written everything it could read. The covers are a cache
and are fetched again; the old `covers` directory is left alone.

The bundle id was `io.github.beshkenadze.playwake.ios` before
`app.bshk.playwake`. On a Mac a build under the new id takes the state from
`~/Library/Application Support/io.github.beshkenadze.playwake.ios` instead of
Documents when a build under the old id left it there, the same way, once.
It also copies the old id's settings (UserDefaults) that the new id does not
have yet. An iPhone or iPad keeps each id's data apart: there the new id
starts empty.

The Debug-only diagnostics stay in Documents: `lab.log`, `ui-snapshot.png`
(`-uiSnapshot`) and `remote/` (`-remote`). `-stateDir <path>` (Debug, relative
to the temporary directory) uses another directory and moves nothing.

## Notes

* The simulator shares the Mac network stack, so the lab ignores the WiFi and
  Ethernet adapters; the live client leaves them enabled to reach a console on
  the LAN.
* Audio goes through `PlayoutAudioDevice`, a playout-only `RTCAudioDevice` on
  RemoteIO with a 5 ms IO buffer. The default libwebrtc ADM opens
  VoiceProcessingIO, which enables the microphone: iOS terminates the app
  without `NSMicrophoneUsageDescription`, and voice processing adds latency.
* The audio jitter buffer (NetEq) targets the 0.6 quantile of packet arrival
  delay instead of WebRTC's 0.95: on Wi-Fi that held ~70-90 ms of audio
  instead of ~115 ms with under 0.05% concealed samples (`-netEqQuantile <q>`
  overrides it).
* `WebRTC-Network-UseNWPathMonitor` is enabled. Without it this libwebrtc
  build types interfaces by name, so on a Mac every `en*` is Wi-Fi and real
  Wi-Fi (`en0`) outranks a wired adapter (`en7`): the stream ran over Wi-Fi
  with Ethernet plugged in. With the monitor the wired interface wins. The
  5 s `net` line in `lab.log` shows the selected path and its addresses.
* Smoothing (forced playout delay) defaults to 10 ms: it costs ~0.3 ms over
  Off and cuts render stalls by a third, while 50 ms added ~33 ms and still
  froze (`-playoutMs <n>` overrides it).
* `scripts/device-trials.sh` measures a live stream on a physical iPhone:
  input-to-camera-turn trials plus the client pipeline (jitter buffer,
  decode, renderer, display, input wait). It needs a game with a
  right-stick camera on the console.
* `NSLocalNetworkUsageDescription` is required and already set; libwebrtc
  prompts on the first UDP socket.
* `NSCameraUsageDescription` is set although the app never uses the camera:
  libwebrtc references the camera APIs, and App Store processing rejects a
  build without it (ITMS-90683).
