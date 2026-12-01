# Developing Playwake

The interface, Xbox sign-in and discovery, and session signaling run in Rust
and GPUI Kit. The `playwake-media` worker (Rust, gstreamer-rs) handles WebRTC,
hardware decode, audio, input and presentation through GStreamer. It receives
SDP and ICE over a subprocess pipe. The browser opens for Microsoft sign-in.

## Run from source

Install GStreamer with the WebRTC, ICE and SCTP plugins, H.264/Opus plugins and
X11 video output. An AMD VA-API H.264 decoder is preferred. Run:

```sh
cargo build --locked --workspace && cargo run --locked
```

The media worker can be placed beside the executable or selected with
`ALLY_MEDIA_WORKER`; without it the app does not stream. Set
`ALLY_GST_RUNTIME` for a private GStreamer library directory. On Gamescope,
`ALLY_GAMESCOPE_FOCUS=1` brings the X11 app window to the front. No SteamOS
system package changes are needed if these dependencies are installed in a
private runtime. The client defaults to a 1080p request at a 20 Mbit/s limit.
The resolution picker also offers 720p, 1440p, and experimental 800p and
900p requests. Xbox controls the transmitted size. The app and the journal
report the actual decoder dimensions separately from the requested size.

## Build a Flatpak

On x86-64 SteamOS or Fedora 44, install Flatpak, the Freedesktop 26.08 SDK from
Flathub, FFmpeg, binutils, libXRes and xprop, plus the Rust build dependencies
listed in the [Linux setup action](../.github/actions/setup-linux-rust/action.yml).

```sh
cargo test --release --locked
cargo build --release --locked --workspace
packaging/flatpak/build-bundle.sh target/release/playwake Playwake-steamos-x86_64.flatpak
```

## Publish a release

Pull requests run the Rust tests. Pushing a version tag runs the tests, then
builds and smoke-tests the Flatpak in a separate job. The publish job takes
the bundle and SHA-256 checksum from the build job.

To publish, update the package version in `Cargo.toml` and `Cargo.lock` and add
the matching AppStream release entry in `packaging/flatpak/`. On `main`, tag
the version commit as `vMAJOR.MINOR.PATCH` and push the tag. The workflow
verifies the version and publishes a GitHub Release after the Flatpak passes
its checks. GitHub generates the release notes. The release attaches
`Playwake-steamos-x86_64.flatpak` and `SHA256SUMS`.

## Platform ports

- Linux uses X11/XWayland embedding, VA-API and evdev.
- Windows has decoder selection for D3D11/D3D12, generic GStreamer video/audio
  sinks, and a Rust gilrs gamepad adapter. It needs a matching MSVC GPUI build
  and GStreamer runtime. `playwake-media` builds only for Linux, so these
  builds do not stream.
- macOS has decoder selection for VideoToolbox, generic GStreamer video/audio
  sinks, and the same gilrs adapter. It needs a matching GPUI build and the
  GStreamer runtime; like Windows, it does not stream.

Windows and macOS are portability paths, not validated builds. The prototype
opens a separate GStreamer video window on non-X11 platforms. Validation must
cover dependency packaging, graphics sink behavior, permissions, gamepad
mapping, and playback before either port is distributed.

## Sign-in and session storage

`XBOX_CLIENT_ID` can override the public OAuth app ID when deploying an
appropriately registered app. The default is the public Xbox client ID used
by the interoperable device flow. The app does not bundle a client secret,
copy any other application's credentials, or persist short-lived access
tokens. It saves the Microsoft refresh token locally and rotates it when
Microsoft returns a replacement. On Unix the session file is accessible only
to the current user (mode 0600). The file is not encrypted at rest. The
optional `ALLY_SESSION_FILE` environment variable overrides its location.
**Sign out** removes the stored session from this device. When Microsoft
expires or revokes the saved token, confirm sign-in again.

## LSFG on Linux

Playwake uses the Steam copy of Lossless Scaling through lsfg-vk for frame
generation. The Windows application also provides spatial scalers such as
LS1. Select **Lanczos** under **Upscaling** for spatial scaling on SteamOS.
[Lossless Scaling on Steam](https://store.steampowered.com/app/993090/Lossless_Scaling/) · [lsfg-vk](https://lsfg-vk.dev/)

Enable **LSFG 2× Performance · Flow Scale 1.0** before starting a stream.
The setting is saved locally and applied when each stream starts. LSFG uses
the optimized VA-API NV12-to-Vulkan video path and your configured bitrate limit.
To change the setting, stop the current stream first.

Install the lsfg-vk 2.x Vulkan layer and select the `lsfg-vk` beta branch
of Lossless Scaling in Steam. The app looks for the Vulkan layer in the
usual implicit-layer directories and for `lsfg-vk.dll` in Steam's default
library. On other installations set `ALLY_LSFG_LAYER_DIR` to the directory
containing the layer manifest and `ALLY_LSFG_DLL` to the DLL's path.
Vulkan output for the switch requires X11 or XWayland with libXRes and the
GStreamer VA-API and Vulkan plugins.

## Upscaling on Linux

The **Upscaling** setting applies on the next Xbox or PC connection. With
**Lanczos**, Playwake enlarges decoded frames that are smaller than the fitted
picture in its X11 window. It keeps the stream's aspect ratio and uses the
same CPU scaler for Vulkan output and 10-bit PC HDR. Hardware decoding is
still used where available. On SteamOS, a low-resolution
PC stream uses an app-sized video window with Lanczos. **Fit** keeps the
stream-sized surface so Gamescope can scale it using SteamOS's scaling filter.
If SteamOS scales the whole app to a different display resolution, that
final step uses Gamescope's filter.
The statistics overlay shows `Lanczos → W×H` when the filter actually
enlarges the frame.

## Diagnostics

The app writes one JSON event per line to standard error. To save a local
journal, run the binary with `2>>playwake.log`, then follow it with
`tail -f playwake.log`. The journal contains sign-in and stream stages,
HTTP failure statuses, console counts, and negotiated video dimensions and
decoder. It omits codes, tokens, console IDs, and SDP/ICE payloads.
Run the binary with `--probe-resolutions` after signing in once to test 720p,
1080p and 1440p in sequence against a single available Xbox. The probe records
decoded frame sizes and five-second video counters and stops each stream
after 16 seconds of video.

Run the binary with `--probe-latency` for a 720p and 1080p comparison at an
SDP limit of 20,000 kbit/s. It requires an active gameplay scene
with a stationary camera. It injects a repeatable right-stick motion at the
input loop and uses decoded frame motion to detect the response. It records
input-loop-to-data-channel time, first RTP packet to video-sink entry time
(before the jitter buffer when the sample is tagged `pre_jitter`), and
input-loop-to-first-detected-turn time. These measurements stop at the sink
and exclude display scanout. Put the console in the same scene for both modes.

`--probe-transport` runs the 1080p test and requests the RTP absolute
capture-time extension. It records capture metadata, the selected ICE
candidate type, and the remote video RTCP Sender Report clock gap. The
`*_wall_ms` fields compare different clocks. To estimate the capture time
on the local clock, add `sender_report_wall_gap_ms - RTT / 2` to the remote
timestamp. This requires a separately measured RTT when the WebRTC statistics
omit it, and assumes similar transit time in both directions.

Set `ALLY_VIDEO_RENDERER=vulkan` to use GStreamer's Vulkan output with the
existing hardware decoder. On the Linux VA-API path the app uploads NV12
and converts it in Vulkan when the converter is available. Set
`ALLY_VULKAN_CONVERSION=cpu` for the CPU BGRA path. The decoded-frame queue
holds at most two buffers and drops old queued frames under load.

Run `--probe-vulkan` for a 1080p, 20,000 kbit/s run with camera motion and
queue counters. On Linux/VA-API it analyzes downsized luma frames in a
separate, single-buffer branch. Set `ALLY_VULKAN_MOTION_PROBE=inline` to
reproduce the old inline benchmark. The stage profile reports queue wait,
CPU-side frame preparation, upload-to-sink time and inline analysis time,
followed by a flag indicating whether motion analysis was active. The
parallel analyzer is timed separately. The probe can run with an external
lsfg-vk layer. The base sink counts source buffers only. Count generated
frames after lsfg-vk in the Vulkan layer chain. Vulkan submission and
physical display scanout are different measurement points.

## Native media worker

The workspace also builds `playwake-media`, the native Rust worker on
gstreamer-rs. It speaks a JSON-lines stdio protocol with the app (including
`--menu-input` and `--selftest`). The app runs the sibling `playwake-media`
binary, or the one `ALLY_MEDIA_WORKER` names; a missing worker is an error.

Build and test it with:

```sh
cargo build --release --locked --workspace
cargo test --locked --workspace
```

It needs the GStreamer and cairo development packages (see
`packaging/build-deps.txt` and the CI setup action) and is Linux-only.
`packaging/ab-compare.py` compares native and Python journals per resolution
and gates latency parity (one-sided tolerance: the native worker may be
faster, not slower).

### Low-latency decode tuning

The decoder follows one rule in the core (`core/src/decoder.rs`) for every
client: the hardware decoder when it hands each frame on as soon as it is
decoded, the software one otherwise. The media worker's hardware decoders
are VA-API (AMD, Intel; with vapostproc) and NVDEC (NVIDIA), in
`media-worker/src/pipeline.rs`. It finds out what the one it has does by
decoding a two-frame clip from a live source
(`media-worker/src/probe.rs`) and records it as `hardware_decoder` in the
`video_active` journal event. libav decodes on one thread (`max-threads=1`),
which keeps its decode synchronous.

GStreamer's H.264 decoder base class up to 1.28.5 holds each frame of a
stream with a one-frame DPB until the next one arrives (~17 ms at 60 fps).
The SteamOS bundle carries `libgstcodecs` with the fix from
`packaging/gst-codecs/`, built by `packaging/gst-codecs/build.sh` on a Docker
host; where that library is missing, the probe sees the held frame and the
worker decodes in software.

`ALLY_DECODER` forces a decoder and `ALLY_DECODER_OPTS` passes element
properties to it, filtered to properties the decoder actually has, for
debugging:

```sh
ALLY_DECODER=avdec_h264 ALLY_DECODER_OPTS=max-threads=1
```

The Vulkan Video decoder (`ALLY_DECODER=vulkanh264dec` with
`ALLY_VIDEO_RENDERER=vulkan`) decodes straight into VulkanImage memory with
no upload/download round-trip, but libgstvulkan in GStreamer 1.28.5
segfaults on RADV Phoenix, so it is not a usable default yet.
`ALLY_JITTER_MS` sets the jitter-buffer target (default 20); in-order LAN
streams pass through in under 1 ms regardless.

On Xwayland the video window is an override-redirect root child placed at
the GPUI window geometry: creating a depth-24 child inside the ARGB32 GPUI
parent fails with BadMatch. In Game Mode, Gamescope owns the pointer.
Use View+Menu or a keyboard shortcut to open the stream menu.

## Stream keyboard shortcuts

A keyboard connected to the client can operate Playwake while a controller
is paired directly to the Xbox. Assign shortcuts in Settings → Keyboard on
SteamOS or Settings → Keyboard shortcuts on Apple devices. On SteamOS,
select an action and press its shortcut, Delete to turn it off, or Escape
to cancel. On Apple devices, choose a shortcut or Off from the action's
menu.

The defaults are Command on Apple or Ctrl on SteamOS, plus K for the menu,
period for End stream, R for Reconnect, Shift+S for Statistics, and G for
Xbox Guide. Escape closes the open stream menu. Choose a letter, digit or
period with the primary modifier and optional Shift. System combinations
are reserved. Choosing a shortcut already in use exchanges the two
assignments. These are local shortcuts and require Playwake keyboard focus.
macOS also uses Command+Q to end an active stream on the Catalyst client
and to quit Playwake outside the stream. Apple identifies forwarded PC keys
by their physical positions. A hardware layout that moves the assigned
character to a different position can affect whether that key is forwarded.
