<p align="center">
  <img src="assets/branding/icon.png" width="86" alt="">
</p>

<h1 align="center">Playwake</h1>

<p align="center">
  Stream from your Xbox, Xbox Cloud Gaming and your own PC on SteamOS, Linux, Mac and iPhone.
</p>

<p align="center">
  <a href="https://github.com/bshk-app/playwake/releases/latest/download/Playwake-Installer.desktop">Download the SteamOS installer</a>
  · <a href="https://github.com/bshk-app/playwake/releases">All downloads</a>
  · <a href="#controls">Controls</a>
  · <a href="docs/development.md">Build from source</a>
</p>

![Playwake on a Steam Deck, an iPhone and a Mac](assets/screenshots/showcase-alternate.png)

## Install on SteamOS

In **Desktop Mode**, choose one of these downloads from [GitHub Releases](https://github.com/bshk-app/playwake/releases).

### Desktop installer (recommended)

One file, like the Decky Loader installer. It downloads the latest release, checks its SHA-256, installs Playwake without `sudo` and adds it to Steam with full artwork.


1. Download `Playwake-Installer.desktop`. If the browser adds `.download`, remove that suffix.
2. Double-click the file in Dolphin and choose **Execute** if prompted. If it opens as text, use **Properties → Permissions → Is executable**, then double-click again.
3. Keep the Steam shortcut selected to add Playwake with artwork. Select LSFG if you want help setting up frame generation.
4. After the installer finishes, return to **Game Mode → Library → Non-Steam** and open **Playwake**. Run the same installer again to update.

### Archive

1. Download and extract `playwake-<version>-steamos-x86_64.tar.gz`.
2. Open a terminal in the extracted folder and run `bash packaging/install.sh`. Allow it to close Steam briefly to add the shortcut and artwork.
3. Return to **Game Mode → Library → Non-Steam** and open **Playwake**.

### Flatpak

1. Download `Playwake-steamos-x86_64.flatpak` and open it with **Discover** to install it.
2. In desktop Steam, choose **Games → Add a Non-Steam Game to My Library**, select **Playwake**, and add it.
3. Return to **Game Mode → Library → Non-Steam** and open **Playwake**.

Sign in with Microsoft by scanning the QR code or opening the sign-in page in your browser. Playwake follows the Steam interface language, then the system language; **Settings** can set it.

To uninstall an installer or archive install, run `packaging/uninstall.sh` from the release archive.

## Install on Mac

Playwake runs on Apple silicon with macOS 14 Sonoma or later.

```sh
brew install --cask bshk-app/tap/playwake
```

Or download the [Playwake DMG](https://github.com/bshk-app/playwake/releases/download/v0.3.4/Playwake-0.3.4.dmg), open it and drag `Playwake.app` to **Applications**.

## Install on iPhone or iPad

**TestFlight.** Open your invitation on the device and install Playwake from TestFlight.

**AltStore Classic or SideStore.** Add the [Playwake source](https://raw.githubusercontent.com/bshk-app/playwake/altstore/altstore-source.json) to your store. The store signs the app with your Apple Account.

[Open the AltStore and SideStore buttons](https://bshk-app.github.io/playwake/) · [Download the IPA](https://github.com/bshk-app/playwake/releases/download/v0.3.4/Playwake-0.3.4.ipa)

To add it manually, copy the JSON URL above into the store’s **Sources** screen.

## Play your way

- **Remote Play.** Wake and stream from your Xbox. Enable auto-connect to start streaming when exactly one console is available.
- **Xbox Cloud Gaming.** Browse the cloud catalog and launch a title from its own tab.
- **PC games.** The **PC** tab finds PCs that run [Sunshine](https://github.com/LizardByte/Sunshine) or Vibeshine on your network. Choose a PC to pair it: Playwake shows a PIN that you enter in the Sunshine web UI, once. After that the tab lists the PC's apps, and a stream plays in Playwake's own player with the same overlay, stats and controller handling as an Xbox stream. Playwake asks the PC for this device's resolution and refresh rate. The bitrate is Auto by default: Moonlight's default for the stream's size and rate, at most 100 Mbps; **Settings → Video → Bitrate from a PC** sets one from 5 to 150 Mbps instead. Video is HEVC where the device decodes it in hardware and the PC encodes it, H.264 otherwise. On an HDR screen, such as the Steam Deck OLED under Gamescope, an iPhone 15 Pro or a MacBook Pro, a PC that encodes 10-bit HEVC streams in HDR; **HDR from a PC** in the settings turns that off. `ALLY_PC_CODEC=h264` or `hevc` forces an SDR codec on SteamOS for debugging. A game that already runs on the PC appears once, under **Running on PC**, with **Resume** and **Quit**; the rest are under **All games**. Before a start would end another app that the PC still runs, Playwake asks. A dropped PC stream reconnects by itself up to three times.
- **Fullscreen video.** Hardware decoding on AMD and Intel (VA-API) and NVIDIA (NVDEC), with software decoding as the fallback. Playwake ships a patched GStreamer codec library so that hardware H.264 decoding hands each frame on at once instead of one frame late. Configurable bitrate and resolution, Fit or Lanczos scaling that keeps the picture's shape, and optional Vulkan frame generation via [lsfg-vk](https://lsfg-vk.dev/); the desktop installer can set up its layer.
- **Live diagnostics.** Compact or detailed statistics: codec and HDR, stream resolution and rate, requested and actual bitrate, decoded and presented FPS, RTT where known, video delay, and separate network and client frame-drop counters.

## Controls

| Input | Action |
| --- | --- |
| **LB / RB** | Switch tabs |
| **D-pad / left stick** | Move focus. Press **Up** from the first row to reach the tabs |
| **A / B** | Select or go back |
| **View + Menu tapped together** | Open the Playwake stream overlay, with Xbox Guide, statistics, reconnect and end stream |
| **View + Menu + LB + RB** | End the stream |
| **View + LB + RB + X** | Switch statistics: off, compact, detailed |
| **⌘K (Apple) / Ctrl+K (SteamOS)** | Open or close the stream menu |
| **⌘ + period (Apple) / Ctrl + period (SteamOS)** | End the stream |

Tap both buttons at the same time; there is no need to hold them. The stream shows the overlay shortcut when it starts. On desktop, you can also right-click the video to open the overlay. See the [Linux setup guide](docs/development.md#lsfg-on-linux) for optional Lossless Scaling configuration.

Customize the stream's keyboard controls in Settings. On Mac, **⌘Q** also ends the active stream. [Keyboard shortcuts](docs/development.md#stream-keyboard-shortcuts)

## Project status

The SteamOS and Linux builds are tested with live streams on the Steam Deck OLED and the ROG Ally. The Mac, iPhone and iPad apps use the same Rust core. Windows support is in development.

Playwake uses Rust, GPUI Kit and GStreamer. The media worker includes code developed alongside Greenlight. See the [MIT license and attribution](LICENSE).
