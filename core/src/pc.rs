//! PC game streaming from Sunshine hosts with Playwake's own client: finding
//! and pairing PCs, and listing what they can stream.

use crate::{device::Device, session_store};
use gamestream::{Codec, Config, Event, Host, Identity, Launch, LaunchError, Stream};
use serde::{Deserialize, Serialize};
use std::{sync::{Mutex, MutexGuard, mpsc}, thread, time::Duration};

pub type Result<T> = gamestream::Result<T>;

const DISCOVERY: Duration = Duration::from_millis(1500);
/// The directory of the covers in the cover cache.
pub static COVERS: crate::covers::Set = crate::covers::Set::new("pc");

/// What Playwake keeps between runs: its identity and the PCs it paired with.
/// The file holds the private key and is readable by the owner only.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    key: String,
    certificate: String,
    #[serde(default)]
    hosts: Vec<Pc>,
    /// Addresses of PCs that the search does not reach, such as a PC on
    /// another network.
    #[serde(default)]
    addresses: Vec<String>,
}

impl Saved {
    /// Every address to ask, once: the paired PCs, the given addresses, then
    /// what the search `found`.
    fn asked(&self, found: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut asked = Vec::new();
        for address in self.hosts.iter().map(|pc| pc.address.clone()).chain(self.addresses.iter().cloned()).chain(found) {
            if !asked.contains(&address) { asked.push(address); }
        }
        asked
    }

    fn add_address(&mut self, address: &str) {
        if !self.addresses.iter().any(|known| known == address) { self.addresses.push(address.to_owned()); }
    }

    fn edit_host(&mut self, id: &str, name: Option<&str>, address: Option<&str>) -> Result<()> {
        let pc = self.hosts.iter_mut().find(|pc| pc.id == id).ok_or("PC is no longer saved")?;
        let name = name.map(str::trim);
        let address = address.map(str::trim).map(|address| {
            address.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(address)
        }).filter(|address| *address != pc.address);
        if name.is_some_and(str::is_empty) { return Err("Enter a name for the PC".into()); }
        if address.is_some_and(|address| address.parse::<std::net::IpAddr>().is_err() && url::Host::parse(address).is_err()) {
            return Err("Enter a valid IP address or hostname".into());
        }
        if let Some(name) = name.filter(|name| *name != pc.name) {
            pc.name = name.to_owned();
            pc.custom_name = true;
        }
        if let Some(address) = address {
            self.addresses.retain(|known| known != &pc.address);
            pc.address = address.to_owned();
            pc.custom_address = true;
        }
        Ok(())
    }

    fn forget_host(&mut self, id: &str) -> Result<()> {
        let index = self.hosts.iter().position(|pc| pc.id == id).ok_or("PC is no longer saved")?;
        let pc = self.hosts.remove(index);
        self.addresses.retain(|address| address != &pc.address);
        Ok(())
    }
}

/// A paired PC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pc {
    /// The PC's own ID. It stays the same when the address changes.
    id: String,
    pub name: String,
    address: String,
    /// PEM of the certificate the PC showed while pairing.
    certificate: String,
    #[serde(default)]
    custom_name: bool,
    #[serde(default)]
    custom_address: bool,
}

/// A PC on the network that Playwake is not paired with.
#[derive(Clone, Debug, PartialEq)]
pub struct Unpaired {
    id: String,
    pub name: String,
    pub address: String,
}

/// A PC as the PC tab lists it.
#[derive(Clone, Debug, PartialEq)]
pub enum Computer {
    Paired(Pc),
    Unpaired(Unpaired),
    /// A paired PC that did not answer: it is off or on another network.
    Offline(Pc),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub name: String,
    pc: Pc,
    app: u32,
    /// The PC runs this app now.
    pub running: bool,
    /// The PC can encode HDR.
    hdr: bool,
    /// The PC can encode HEVC.
    hevc: bool,
    /// The other app the user agreed to end if its PC still runs it.
    end_other: Option<u32>,
    /// The host's resume-only copy of this running game, which continues
    /// it when the host reports no current app.
    resume: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// The apps of the paired PCs that answered.
    pub games: Vec<Game>,
    pub pcs: Vec<Computer>,
}

/// What choosing an app does, as in Moonlight's app grid.
#[derive(Debug, PartialEq)]
pub enum Choice {
    /// The PC runs it: offer to resume or quit it.
    Running(Game),
    /// Starting it ends the other app the PC runs: ask first.
    Replace(Game, Game),
    Start(Game),
}

/// What the stream is sized for. The PC sets its display from these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Panel {
    pub fn of(device: &Device) -> Self {
        let (width, height, fps) = match device.name {
            "Steam Deck OLED" => (1280, 800, 90),
            "Steam Deck LCD" => (1280, 800, 60),
            "ROG Ally" | "ROG Ally X" => (1920, 1080, 120),
            "Legion Go" => (2560, 1600, 144),
            "Legion Go S" => (1920, 1200, 120),
            _ => (1920, 1080, 60),
        };
        Self { width, height, fps }
    }

    /// The stream `height` pixels high in this screen's shape, or the screen
    /// itself for 0. The width is a multiple of 8, which video encoders want.
    pub fn scaled_to(self, height: u32) -> Self {
        if height == 0 || height == self.height { return self; }
        Self { width: self.width_at(height), height, ..self }
    }

    fn width_at(self, height: u32) -> u32 {
        ((height as f64 * self.width as f64 / self.height as f64 / 8.0).round() as u32) * 8
    }

    /// A screen `width`×`height` pixels in either orientation that shows up
    /// to `fps` frames a second; the stream is landscape.
    pub fn screen(width: u32, height: u32, fps: u32) -> Self {
        Self { width: width.max(height), height: width.min(height), fps }
    }

    /// The stream the user set for this screen: `height` pixels high (720,
    /// 1080 or 1440) in its shape, else the screen's own height (Auto); at
    /// `fps` (60 or 120), else the screen's rate, never faster than the
    /// screen shows. The width is a multiple of 8 and at most what encoders
    /// of `codec` take: 4096 for H.264, 8192 for HEVC. The height is even,
    /// as video encoders want. A screen of unknown size counts as 1080p at 60.
    pub fn chosen(self, height: u32, fps: u32, codec: Codec) -> Self {
        let screen = Self {
            fps: if self.fps == 0 { 60 } else { self.fps },
            ..if self.height == 0 { Self { width: 1920, height: 1080, fps: 60 } } else { self }
        };
        let height = if [720, 1080, 1440].contains(&height) { height } else { screen.height };
        let widest = if codec == Codec::H264 { 4096 } else { 8192 };
        let widest = (widest * screen.height as u64 / screen.width as u64) as u32;
        let height = height.min(widest) & !1;
        let fps = if [60, 120].contains(&fps) { fps.min(screen.fps) } else { screen.fps };
        Self { width: screen.width_at(height), height, fps }
    }

    /// LSFG shows two frames for each one sent, so the PC sends half the
    /// screen's rate; more would be thrown away before they are shown.
    pub fn for_lsfg(self, lsfg: bool) -> Self {
        if lsfg { Self { fps: self.fps / 2, ..self } } else { self }
    }
}

impl Pc {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Game {
    /// The part of the app grid this app is on.
    pub fn shelf(&self) -> Shelf {
        if self.running { Shelf::Running } else { Shelf::All }
    }

    /// The app's ID on its PC, which a refresh keeps.
    pub fn app_id(&self) -> u32 {
        self.app
    }

    pub fn pc(&self) -> &str {
        &self.pc.name
    }

    /// The ID of the game's PC.
    pub fn pc_id(&self) -> &str {
        &self.pc.id
    }

    /// The key of the game's cover in the cover cache.
    pub fn cover(&self) -> String {
        format!("gamestream://{}/{}", self.pc.id, self.app)
    }

    /// The same game, started even if that ends `other` on its PC.
    pub fn ending(self, other: &Game) -> Self {
        Self { end_other: Some(other.app), ..self }
    }

    /// The same game without that consent: it covers one start only.
    pub fn asking_again(self) -> Self {
        Self { end_other: None, ..self }
    }

    /// The stream for `options` from the game's PC, see `mode`.
    pub fn mode(&self, options: &Options) -> Mode {
        mode(options, self.hevc, self.hdr)
    }

    /// What a player needs to start this stream; with HDR if the user wants
    /// it and the PC can encode it.
    pub fn start(&self, panel: Panel, hdr: bool) -> StreamRequest {
        let saved = load();
        StreamRequest {
            address: self.pc.address.clone(), certificate: self.pc.certificate.clone(),
            client_key: saved.key, client_certificate: saved.certificate,
            app: self.app, resume: self.resume.filter(|_| self.running), fps: panel.fps, end_other: self.end_other,
            hdr: hdr && self.hdr, hevc: self.hevc, resume_only: false,
            scaled: panel.height < Panel::of(crate::device::current()).height,
        }
    }
}

/// A paired Sunshine host and the app to stream from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamRequest {
    pub address: String,
    /// PEM of the certificate the host showed while pairing.
    pub certificate: String,
    /// PEM of this client's key and certificate.
    pub client_key: String,
    pub client_certificate: String,
    pub app: u32,
    /// The host's resume-only copy of the running app, if it lists one.
    #[serde(default)]
    pub resume: Option<u32>,
    #[serde(default)]
    resume_only: bool,
    pub fps: u32,
    /// The other app the user agreed to end if the PC still runs it.
    #[serde(default)]
    pub end_other: Option<u32>,
    /// The user wants HDR and the PC can encode it.
    #[serde(default)]
    pub hdr: bool,
    /// The PC can encode HEVC.
    #[serde(default)]
    pub hevc: bool,
    /// The stream is smaller than the screen and can be enlarged by the compositor.
    #[serde(default)]
    pub scaled: bool,
}

/// The codec of a PC stream and whether it asks for HDR. HEVC where the
/// player decodes it in hardware and the PC encodes it (`hevc`), H.264
/// otherwise; HDR needs 10-bit HEVC. `forced` names the codec of an SDR
/// stream instead. `hdr`: the request wants HDR and the player can show it.
pub fn video_format(forced: Option<&str>, hevc: bool, hdr: bool) -> (Codec, bool) {
    match forced {
        Some("hevc") => (Codec::Hevc, false),
        Some("h264") => (Codec::H264, false),
        _ if hevc => (Codec::Hevc, hdr),
        _ => (Codec::H264, false),
    }
}

impl StreamRequest {
    /// An automatic retry can only rejoin the same app while it still runs.
    pub fn for_recovery(mut self) -> Self {
        self.resume_only = true;
        self.end_other = None;
        self
    }

    /// The codec and HDR mode for a player that decodes HEVC in hardware if
    /// `hevc` and shows HDR if `hdr`; see `video_format`.
    pub fn video_format(&self, forced: Option<&str>, hevc: bool, hdr: bool) -> (Codec, bool) {
        video_format(forced, hevc && self.hevc, hdr && self.hdr)
    }
}

/// What a player shows and what its user set for PC streams.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// The screen, see `Panel::screen`.
    pub screen: Panel,
    /// The player decodes HEVC, 10-bit too, in hardware.
    pub hevc: bool,
    /// The screen shows HDR.
    pub hdr_screen: bool,
    /// The height and rate, see `Panel::chosen`, and the bitrate in Mbit/s,
    /// see `bitrate_kbps`; 0 is Auto.
    pub height: u32,
    pub fps: u32,
    pub bitrate_mbps: u32,
    /// The user turned HDR off.
    pub hdr_off: bool,
}

impl Options {
    /// The Apple interpolators accept SDR. VideoToolbox uses its fixed
    /// profile, while LSFG works at the requested stream dimensions.
    pub fn for_frame_interpolation(self, native_size: bool) -> Self {
        let fps = crate::pacing::INTERPOLATION_SOURCE_FPS;
        let (screen, height) = if native_size {
            (Panel { fps, ..self.screen }, self.height)
        } else {
            (Panel { width: 1280, height: 720, fps }, 720)
        };
        Self { screen, height, fps: 0, hdr_off: true, ..self }
    }
}

/// The stream to ask a PC for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub panel: Panel,
    pub bitrate_kbps: u32,
    pub codec: Codec,
    pub hdr: bool,
}

/// The stream for `options` from a PC that encodes HEVC if `pc_hevc` and
/// HDR if `pc_hdr`: the codec first, as it limits the size, then the size,
/// then the bitrate for that size.
pub fn mode(options: &Options, pc_hevc: bool, pc_hdr: bool) -> Mode {
    let hdr = options.hdr_screen && !options.hdr_off && pc_hdr;
    let (codec, hdr) = video_format(None, options.hevc && pc_hevc, hdr);
    let panel = options.screen.chosen(options.height, options.fps, codec);
    Mode { panel, bitrate_kbps: bitrate_kbps(panel, options.bitrate_mbps), codec, hdr }
}

/// The bitrate the user set, in Mbit/s, within 5 to 150; Auto for 0.
pub fn bitrate_kbps(panel: Panel, mbps: u32) -> u32 {
    if mbps == 0 { auto_bitrate_kbps(panel) } else { session_store::next_pc_bitrate(mbps, 0) * 1000 }
}

/// The most Auto asks for. One low-latency stream with its error correction
/// keeps to about this on 5 GHz Wi-Fi 5 or 6 without late frames; a faster
/// network takes a set bitrate.
const AUTO_MOST_KBPS: u32 = 100_000;

/// How long a PC stream's sound waits for late packets, in milliseconds. Its
/// own, not the Xbox Smoothing setting: a PC on the local network needs
/// little, and its picture waits for nothing.
pub const AUDIO_JITTER_MS: u32 = 20;

/// Moonlight's default bitrate for a stream (moonlight-qt,
/// `StreamingPreferences::getDefaultBitrate`): by the pixels, interpolated
/// between 360p at 1 and 2160p at 40 Mbit/s for 30 fps; by the rate, linear
/// up to 60 fps and by its square root beyond. At most `AUTO_MOST_KBPS`.
pub fn auto_bitrate_kbps(panel: Panel) -> u32 {
    const SIZES: [(f64, f64); 6] = [(640.0 * 360.0, 1.0), (854.0 * 480.0, 2.0), (1280.0 * 720.0, 5.0),
        (1920.0 * 1080.0, 10.0), (2560.0 * 1440.0, 20.0), (3840.0 * 2160.0, 40.0)];
    let pixels = panel.width as f64 * panel.height as f64;
    let size = match SIZES.iter().position(|&(at, _)| pixels <= at) {
        Some(0) => SIZES[0].1,
        Some(next) => {
            let ((below, low), (above, high)) = (SIZES[next - 1], SIZES[next]);
            low + (pixels - below) / (above - below) * (high - low)
        }
        None => SIZES[SIZES.len() - 1].1,
    };
    let fps = panel.fps as f64;
    let rate = if fps <= 60.0 { fps } else { (fps / 60.0).sqrt() * 60.0 } / 30.0;
    ((size * rate).round() as u32 * 1000).min(AUTO_MOST_KBPS)
}

/// The host's HDR display as Apple's decoders take it: the mastering display
/// (24 bytes: green, blue, red, white, each x then y; brightest and darkest
/// in 1/10000 nit) and the content light (4 bytes: brightest pixel, then
/// frame average, in nits), all big-endian. None for a part the host left
/// empty. As moonlight-qt's `VTBaseRenderer::setHdrMode`.
pub fn hdr_metadata(display: &gamestream::HdrDisplay) -> (Option<[u8; 24]>, Option<[u8; 4]>) {
    let mastering = (display.primaries[0][0] != 0 && display.max_luminance != 0).then(|| {
        let [red, green, blue] = display.primaries;
        let mut bytes = [0u8; 24];
        let values = [green, blue, red, display.white].concat();
        for (at, value) in values.iter().enumerate() { bytes[at * 2..at * 2 + 2].copy_from_slice(&value.to_be_bytes()); }
        bytes[16..20].copy_from_slice(&(display.max_luminance as u32 * 10_000).to_be_bytes());
        bytes[20..24].copy_from_slice(&(display.min_luminance as u32).to_be_bytes());
        bytes
    });
    let light = (display.max_content_light != 0 && display.max_frame_average_light != 0).then(|| {
        let [high, low] = display.max_content_light.to_be_bytes();
        let [average_high, average_low] = display.max_frame_average_light.to_be_bytes();
        [high, low, average_high, average_low]
    });
    (mastering, light)
}

/// Starts the request's app on its PC and the stream from it, in the codec
/// and HDR mode `video_format` chose. `full_range` where the player converts
/// the picture itself. The player decodes and shows what the events carry.
/// `LaunchError::OtherApp`: the PC runs another app the request may not end.
pub fn connect(request: &StreamRequest, width: u32, height: u32, bitrate_kbps: u32, codec: Codec, hdr: bool,
    full_range: bool) -> std::result::Result<(Stream, mpsc::Receiver<Event>), LaunchError>
{
    let identity = Identity::from_pem(&request.client_key, &request.client_certificate)?;
    let mut host = Host::new(&request.address);
    host.certificate = Some(request.certificate.clone());
    let mut launch = Launch { app: request.app, width, height, fps: request.fps, hdr, host_audio: false,
        end_other: request.end_other };
    let session = if request.resume_only {
        host.resume(&identity, &launch)?
    } else {
        let info = host.info(&identity)?;
        if !info.paired { return Err("This PC is no longer paired with Playwake".into()); }
        if hdr && !info.encodes_hdr() { return Err("This PC cannot encode HDR".into()); }
        launch.app = launch_app(info.current_app, request.app, request.resume,
            |copy| lists(&host, &identity, copy).unwrap_or(false));
        host.launch(&identity, &info, &launch)?
    };
    let config = Config { width, height, fps: request.fps, bitrate_kbps, codec, hdr, full_range };
    Stream::start(&host, &session, &config).map_err(LaunchError::Interrupted)
}

/// A routed pad state in the PC protocol's buttons, ranges and stick signs.
pub fn gamepad(state: &crate::route::Routed) -> gamestream::Gamepad {
    use gamestream::*;
    use crate::input::Button;
    let pc = |button: Button| match button {
        Button::Guide => BUTTON_GUIDE,
        Button::Menu => BUTTON_START,
        Button::View => BUTTON_BACK,
        Button::A => BUTTON_A,
        Button::B => BUTTON_B,
        Button::X => BUTTON_X,
        Button::Y => BUTTON_Y,
        Button::DpadUp => BUTTON_UP,
        Button::DpadDown => BUTTON_DOWN,
        Button::DpadLeft => BUTTON_LEFT,
        Button::DpadRight => BUTTON_RIGHT,
        Button::LeftBumper => BUTTON_LEFT_BUMPER,
        Button::RightBumper => BUTTON_RIGHT_BUMPER,
        Button::LeftThumb => BUTTON_LEFT_STICK,
        Button::RightThumb => BUTTON_RIGHT_STICK,
    };
    let [left_x, left_y, right_x, right_y] = state.axes;
    Gamepad {
        buttons: Button::ALL.into_iter().filter(|button| state.buttons & button.bit() != 0).map(pc).sum(),
        left_trigger: (state.lt >> 8) as u8,
        right_trigger: (state.rt >> 8) as u8,
        // Routed sticks point down for positive Y, as evdev's do; the host expects up.
        left_stick: (left_x, left_y.saturating_neg()),
        right_stick: (right_x, right_y.saturating_neg()),
    }
}

impl Catalog {
    /// Another app that runs on the PC of `game`. Starting `game` would end it.
    fn running_instead_of(&self, game: &Game) -> Option<&Game> {
        self.games.iter().find(|other| other.running && other.pc.id == game.pc.id && other.app != game.app)
    }

    /// The paired PC with this ID, if it answered.
    pub fn paired(&self, id: &str) -> Option<&Pc> {
        self.pcs.iter().find_map(|computer| match computer {
            Computer::Paired(pc) if pc.id == id => Some(pc),
            _ => None,
        })
    }

    /// The apps of the PC with this ID: the one it runs first, then the
    /// others by name, as `shelves` splits them.
    pub fn apps(&self, id: &str) -> Vec<&Game> {
        let mut apps: Vec<&Game> = self.games.iter().filter(|game| game.pc.id == id).collect();
        // Stable: the others keep their order by name.
        apps.sort_by_key(|game| game.shelf());
        apps
    }

    /// The parts of the app grid of the PC with this ID, in order, and how
    /// many of `apps` each takes: Running when the PC runs one, then All.
    pub fn shelves(&self, id: &str) -> Vec<(Shelf, usize)> {
        let apps = self.apps(id);
        let running = apps.iter().filter(|game| game.shelf() == Shelf::Running).count();
        [(Shelf::Running, running), (Shelf::All, apps.len() - running)].into_iter()
            .filter(|&(shelf, count)| shelf == Shelf::All || count > 0).collect()
    }

    /// The app `app` that the PC of `game` refused to end without consent
    /// (`LaunchError::OtherApp`); without a name when the PC does not list it.
    pub fn running_app(&self, game: &Game, app: u32) -> Game {
        let listed = self.games.iter().find(|other| other.pc.id == game.pc.id && other.app == app).cloned();
        Game { running: true, end_other: None,
            ..listed.unwrap_or_else(|| Game { name: String::new(), app, ..game.clone() }) }
    }

    pub fn choose(&self, id: &str, index: usize) -> Option<Choice> {
        let game = (*self.apps(id).get(index)?).clone();
        Some(if game.running {
            Choice::Running(game)
        } else if let Some(running) = self.running_instead_of(&game) {
            Choice::Replace(game, running.clone())
        } else {
            Choice::Start(game)
        })
    }
}

impl Catalog {
    /// One paired PC that answered with these apps; its ID is its name. For
    /// the frontends' tests.
    #[doc(hidden)]
    pub fn one_pc(name: &str, apps: &[&str]) -> Self {
        let pc = Pc { id: name.into(), name: name.into(), address: String::new(), certificate: String::new(), custom_name: false, custom_address: false };
        let games = apps.iter().zip(1..).map(|(title, app)| Game { name: (*title).into(), pc: pc.clone(), app,
            running: false, hdr: false, hevc: false, end_other: None, resume: None }).collect();
        Self { games, pcs: vec![Computer::Paired(pc)] }
    }
}

fn saved_path() -> Option<std::path::PathBuf> {
    Some(session_store::path().ok()?.with_extension(session_store::PCS))
}

fn load() -> Saved {
    parse(saved_path().and_then(|path| std::fs::read(path).ok()))
}

/// The saved PCs from the file's bytes; none from a missing or unreadable file.
fn parse(bytes: Option<Vec<u8>>) -> Saved {
    bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Whether a PC is paired, from the saved pairings alone: no network.
pub fn has_paired() -> bool {
    !load().hosts.is_empty()
}

fn store(saved: &Saved) -> Result<()> {
    let path = saved_path().ok_or("No place to save the paired PCs")?;
    session_store::write_json(path, saved).map_err(|error| format!("Could not save the paired PCs: {error}"))
}

/// The client identity, made and saved on first use.
fn identity(saved: &mut Saved) -> Result<Identity> {
    if let Ok(identity) = Identity::from_pem(&saved.key, &saved.certificate) { return Ok(identity); }
    let identity = Identity::generate()?;
    saved.key = identity.key_pem()?;
    saved.certificate = identity.certificate_pem()?;
    saved.hosts.clear();
    store(saved)?;
    Ok(identity)
}

/// What one address answers: the paired PC there and its games, or the name
/// of a PC that is not paired. The PC is recognised by its ID, so a paired PC
/// is found again at a new address.
fn ask(address: &str, paired: &[Pc], identity: &Identity) -> Option<std::result::Result<(Pc, Vec<Game>), Unpaired>> {
    let mut host = Host::new(address);
    let info = host.info(identity).ok()?;
    let unpaired = Unpaired { id: info.unique_id.clone(), name: info.name.clone(), address: address.to_owned() };
    let Some(known) = paired.iter().find(|pc| pc.id == info.unique_id) else { return Some(Err(unpaired)) };
    if known.custom_address && known.address != address { return None; }
    host.certificate = Some(known.certificate.clone());
    // Only the paired answer says which app runs.
    let state = host.info(identity).ok()?;
    if !state.paired { return Some(Err(unpaired)); }
    let name = if known.custom_name { known.name.clone() } else { info.name };
    let pc = Pc { name, address: address.to_owned(), ..known.clone() };
    let apps = host.apps(identity).ok()?.into_iter().map(|app| (app.id, app.title)).collect();
    let games = listed(apps, state.current_app).into_iter()
        .map(|(app, name, running, resume)| Game { name, pc: pc.clone(), running, app,
            hdr: state.encodes_hdr(), hevc: state.encodes_hevc(), end_other: None, resume })
        .collect();
    Some(Ok((pc, games)))
}

/// A PC's apps as the library lists them: `(id, name, running, resume)`,
/// with the names free of the leading spaces a host ranks apps with, and a
/// running game once. A Vibeshine host lists a running game twice: a
/// resume-only copy ranked first ("     BALL x PIT", an ID of its own) and
/// the configured app. The configured app stays, as the PC's current app
/// is its ID, which quitting checks; the copy goes, marks it running even
/// when the PC reports no current app, and is kept as its `resume`.
fn listed(apps: Vec<(u32, String)>, current: u32) -> Vec<(u32, String, bool, Option<u32>)> {
    let ranked = |title: &str| title != title.trim_start();
    // Only the first ranked entry names a game: the controls ("  Resume") have no twin.
    // A copy only of the app the PC runs, or when it reports none.
    let copy_of = |app: u32, title: &str| apps.iter().find(|(_, other)| ranked(other) && other.trim() == title.trim())
        .map(|&(copy, _)| copy).filter(|_| !ranked(title) && (current == 0 || current == app));
    let copies: Vec<u32> = apps.iter().filter_map(|(app, title)| copy_of(*app, title)).collect();
    apps.iter().filter(|(app, _)| !copies.contains(app))
        .map(|(app, title)| {
            let resume = copy_of(*app, title);
            (*app, title.trim().to_owned(), *app == current || resume.is_some(), resume)
        })
        .collect()
}

/// Whether the PC still lists the app `app`.
fn lists(host: &Host, identity: &Identity, app: u32) -> Result<bool> {
    Ok(host.apps(identity)?.iter().any(|listed| listed.id == app))
}

/// The app to launch for `app`: its resume-only copy while the host reports
/// no current app and still lists the copy (`listed`), as the configured
/// app would start the game again; once the game has ended, the app.
fn launch_app(current: u32, app: u32, resume: Option<u32>, listed: impl FnOnce(u32) -> bool) -> u32 {
    match resume {
        Some(copy) if current == 0 && listed(copy) => copy,
        _ => app,
    }
}

/// A part of a PC's app grid, in the grid's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shelf {
    /// The app the PC runs, to continue or end.
    Running,
    /// All the other apps.
    All,
}

/// Takes the answers of all addresses into a catalog. A PC that answers at
/// several addresses counts once, as paired if one answer says so; a saved PC
/// that does not answer is offline.
fn collect(answers: Vec<std::result::Result<(Pc, Vec<Game>), Unpaired>>, saved: &[Pc]) -> Catalog {
    let mut catalog = Catalog::default();
    let mut seen = Vec::new();
    let (paired, unpaired): (Vec<_>, Vec<_>) = answers.into_iter().partition(std::result::Result::is_ok);
    for (pc, games) in paired.into_iter().flatten() {
        if seen.contains(&pc.id) { continue; }
        seen.push(pc.id.clone());
        catalog.games.extend(games);
        catalog.pcs.push(Computer::Paired(pc));
        // Apps in the order of their names, for the library and its letters.
        catalog.games.sort_by_cached_key(|game| crate::library::library_order(&game.name));
    }
    for pc in unpaired.into_iter().filter_map(std::result::Result::err) {
        if seen.contains(&pc.id) { continue; }
        seen.push(pc.id.clone());
        catalog.pcs.push(Computer::Unpaired(pc));
    }
    catalog.pcs.extend(saved.iter().filter(|pc| !seen.contains(&pc.id)).cloned().map(Computer::Offline));
    catalog
}

/// Brings the saved PCs to the name and address they answered from, and
/// keeps the rest, such as a pairing renewed meanwhile. Returns whether one
/// changed.
fn follow(saved: &mut [Pc], pcs: &[Computer]) -> bool {
    let mut changed = false;
    for pc in pcs {
        let Computer::Paired(pc) = pc else { continue };
        if let Some(known) = saved.iter_mut().find(|known| known.id == pc.id) {
            if !known.custom_name && known.name != pc.name {
                known.name = pc.name.clone();
                changed = true;
            }
            if !known.custom_address && known.address != pc.address {
                known.address = pc.address.clone();
                changed = true;
            }
        }
    }
    changed
}

/// The paired PCs and their games, the unpaired PCs found on the network, and
/// the paired PCs that did not answer.
pub fn catalog() -> Result<Catalog> {
    let mut saved = load();
    let identity = identity(&mut saved)?;
    let addresses = saved.asked(gamestream::discover(DISCOVERY).into_iter().map(|found| found.to_string()));
    // A PC that is off answers only after a timeout, so ask all at once.
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = addresses.iter()
            .map(|address| { let (paired, identity) = (&saved.hosts, &identity); scope.spawn(move || ask(address, paired, identity)) })
            .collect();
        asked.into_iter().filter_map(|answer| answer.join().ok().flatten()).collect()
    });
    // Edits, deletions and renewed pairings may have landed during discovery.
    let _saving = saving();
    let mut current = load();
    let catalog = collect(current_answers(answers, &current.hosts), &current.hosts);
    if follow(&mut current.hosts, &catalog.pcs) { store(&current)?; }
    Ok(catalog)
}

fn current_answers(answers: Vec<std::result::Result<(Pc, Vec<Game>), Unpaired>>, hosts: &[Pc])
    -> Vec<std::result::Result<(Pc, Vec<Game>), Unpaired>>
{
    answers.into_iter().filter_map(|answer| {
        let Ok((mut pc, mut games)) = answer else { return Some(answer) };
        let saved = hosts.iter().find(|host| host.id == pc.id && host.certificate == pc.certificate)?;
        if saved.custom_address && saved.address != pc.address { return None; }
        if saved.custom_name { pc.name.clone_from(&saved.name); }
        for game in &mut games { game.pc.clone_from(&pc); }
        Some(Ok((pc, games)))
    }).collect()
}

/// Changes a paired PC locally, even while the PC is offline.
pub fn edit(id: &str, name: Option<&str>, address: Option<&str>) -> Result<()> {
    let _saving = saving();
    let mut saved = load();
    saved.edit_host(id, name, address)?;
    store(&saved)
}

/// Removes the local pairing and manual address for the saved PC.
pub fn forget(id: &str) -> Result<()> {
    let _saving = saving();
    let mut saved = load();
    saved.forget_host(id)?;
    store(&saved)
}

/// Fetches the covers that the PCs keep for `games`.
pub fn fetch_covers(games: &[Game], progress: impl Fn()) {
    let saved = load();
    let Ok(identity) = Identity::from_pem(&saved.key, &saved.certificate) else { return };
    let keys: Vec<String> = games.iter().map(Game::cover).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    // Each PC is asked for its HTTPS port once; a PC that does not answer is skipped from then on.
    let mut hosts: Vec<(&str, Option<Host>)> = Vec::new();
    crate::covers::fetch(&COVERS, &keys, |key| {
        let game = games.iter().find(|game| game.cover() == key)?;
        let index = hosts.iter().position(|(id, _)| *id == game.pc.id).unwrap_or_else(|| {
            let mut host = Host::new(&game.pc.address);
            host.certificate = Some(game.pc.certificate.clone());
            let answered = host.info(&identity).is_ok_and(|info| info.paired);
            hosts.push((&game.pc.id, answered.then_some(host)));
            hosts.len() - 1
        });
        let asset = hosts[index].1.as_ref()?.asset(&identity, game.app);
        // A PC that stops answering would make every later cover wait out a timeout.
        if asset.is_err() { hosts[index].1 = None; }
        asset.ok()
    }, progress);
}

/// Pairs with a PC. Blocks until the user has entered `pin` in Sunshine.
pub fn pair(pc: &Unpaired, pin: &str) -> Result<()> {
    let identity = identity(&mut load())?;
    let mut host = Host::new(&pc.address);
    gamestream::pair(&mut host, &identity, pin)?;
    // The ID names the pairing it replaces, so it is read over the connection
    // that the new certificate protects, not from a plain answer.
    let confirmed = host.info(&identity)?;
    if !confirmed.paired { return Err("The PC did not confirm the pairing".into()); }
    let id = confirmed.unique_id;
    let certificate = host.certificate.ok_or("The PC sent no certificate")?;
    // Pairing takes as long as the user needs for the PIN, and two PCs can be
    // paired at once: read the saved PCs only now, and one writer at a time.
    let _saving = saving();
    let mut saved = load();
    remember(&mut saved.hosts, Pc { id, name: pc.name.clone(), address: pc.address.clone(), certificate,
        custom_name: false, custom_address: false });
    store(&saved)
}

fn saving() -> MutexGuard<'static, ()> {
    static SAVING: Mutex<()> = Mutex::new(());
    SAVING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Remembers the address of a PC that the search does not find, once a PC
/// with Sunshine answers there.
pub fn add(address: &str) -> Result<()> {
    let identity = identity(&mut load())?;
    Host::new(address).info(&identity).map_err(|error| format!("No PC with Sunshine answered at {address}: {error}"))?;
    let _saving = saving();
    let mut saved = load();
    saved.add_address(address);
    store(&saved)
}

/// Ends `game` on its PC, and nothing else the PC may run by now.
pub fn quit(game: &Game) -> Result<()> {
    let identity = identity(&mut load())?;
    let mut host = Host::new(&game.pc.address);
    host.certificate = Some(game.pc.certificate.clone());
    let info = host.info(&identity)?;
    if !info.paired { return Err("This PC is not paired".into()); }
    if ends(info.current_app, game.app, game.resume, |copy| lists(&host, &identity, copy))? { host.cancel(&identity)?; }
    Ok(())
}

/// Whether quitting `app` ends what the PC runs: also when the PC reports no
/// current app but still lists the app's resume-only copy (`listed`), as
/// Vibeshine does while the game runs; nothing to end once the copy is gone,
/// and an error when the PC does not say; another app is not the one the
/// user agreed to quit.
fn ends(running: u32, app: u32, resume: Option<u32>, listed: impl FnOnce(u32) -> Result<bool>) -> Result<bool> {
    match running {
        0 => match resume {
            Some(copy) => listed(copy),
            None => Ok(false),
        },
        running if running == app => Ok(true),
        _ => Err("The PC runs another app now".into()),
    }
}

/// Adds a newly paired PC, in place of an earlier pairing with the same PC.
fn remember(hosts: &mut Vec<Pc>, mut pc: Pc) {
    if let Some(previous) = hosts.iter().find(|known| known.id == pc.id) {
        if previous.custom_name { pc.name.clone_from(&previous.name); }
        pc.custom_name = previous.custom_name;
        pc.custom_address = previous.custom_address && previous.address == pc.address;
    }
    hosts.retain(|known| known.id != pc.id);
    hosts.push(pc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hdr_is_asked_for_only_with_ten_bit_hevc() {
        // SteamOS asks for HEVC only for HDR.
        assert_eq!(video_format(None, false, false), (Codec::H264, false));
        assert_eq!(video_format(None, true, true), (Codec::Hevc, true));
        // A forced codec means an SDR stream, also where HDR is possible.
        assert_eq!(video_format(Some("hevc"), true, true), (Codec::Hevc, false));
        assert_eq!(video_format(Some("h264"), true, true), (Codec::H264, false));
        assert_eq!(video_format(Some("hevc"), false, false), (Codec::Hevc, false));
    }

    #[test]
    fn hevc_where_the_player_and_the_pc_take_it_and_hdr_only_with_it() {
        assert_eq!(video_format(None, true, false), (Codec::Hevc, false));
        // HDR needs HEVC: without it the stream is SDR H.264.
        assert_eq!(video_format(None, false, true), (Codec::H264, false));
    }

    /// iPhone 15 Pro: 1179×2556 in portrait, 120 Hz, HEVC in hardware, HDR screen; all set to Auto.
    fn iphone() -> Options {
        Options { screen: Panel::screen(1179, 2556, 120), hevc: true, hdr_screen: true, height: 0, fps: 0,
            bitrate_mbps: 0, hdr_off: false }
    }

    #[test]
    fn auto_asks_a_capable_pc_for_the_screen_in_hdr_hevc() {
        assert_eq!(mode(&iphone(), true, true), Mode { panel: Panel { width: 2552, height: 1178, fps: 120 },
            bitrate_kbps: 45_000, codec: Codec::Hevc, hdr: true });
        // A MacBook Pro's window screen.
        let mac = Options { screen: Panel::screen(3024, 1964, 120), ..iphone() };
        assert_eq!(mode(&mac, true, true), Mode { panel: Panel { width: 3024, height: 1964, fps: 120 },
            bitrate_kbps: 84_000, codec: Codec::Hevc, hdr: true });
    }

    #[test]
    fn hdr_only_when_on_the_screen_shows_it_and_the_pc_encodes_it() {
        let sdr = |options: Options, pc_hevc, pc_hdr| { let mode = mode(&options, pc_hevc, pc_hdr); (mode.codec, mode.hdr) };
        assert_eq!(sdr(Options { hdr_off: true, ..iphone() }, true, true), (Codec::Hevc, false));
        assert_eq!(sdr(Options { hdr_screen: false, ..iphone() }, true, true), (Codec::Hevc, false));
        assert_eq!(sdr(iphone(), true, false), (Codec::Hevc, false));
        // H.264 where the player or the PC has no HEVC; then no HDR either.
        assert_eq!(sdr(Options { hevc: false, ..iphone() }, true, true), (Codec::H264, false));
        assert_eq!(sdr(iphone(), false, false), (Codec::H264, false));
    }

    #[test]
    fn a_game_streams_in_what_its_pc_encodes() {
        let codec = |game: Game| { let mode = game.mode(&iphone()); (mode.codec, mode.hdr) };
        assert_eq!(codec(Game { hevc: true, hdr: true, ..game("Desktop", "den") }), (Codec::Hevc, true));
        assert_eq!(codec(Game { hevc: true, ..game("Desktop", "den") }), (Codec::Hevc, false));
        assert_eq!(codec(game("Desktop", "den")), (Codec::H264, false));
    }

    #[test]
    fn a_request_takes_hevc_and_hdr_where_the_player_and_the_pc_both_do() {
        let panel = Panel { width: 1280, height: 800, fps: 90 };
        let capable = Game { hevc: true, hdr: true, ..game("Desktop", "den") }.start(panel, true);
        assert_eq!(capable.video_format(None, true, true), (Codec::Hevc, true));
        assert_eq!(capable.video_format(None, true, false), (Codec::Hevc, false));
        assert_eq!(capable.video_format(None, false, true), (Codec::H264, false));
        // The user turned HDR off, or the PC encodes neither.
        let off = Game { hevc: true, hdr: true, ..game("Desktop", "den") }.start(panel, false);
        assert_eq!(off.video_format(None, true, true), (Codec::Hevc, false));
        assert_eq!(game("Desktop", "den").start(panel, true).video_format(None, true, true), (Codec::H264, false));
        // ALLY_PC_CODEC still forces an SDR codec.
        assert_eq!(capable.video_format(Some("h264"), true, true), (Codec::H264, false));
        // A request saved before HEVC was asked for stays H.264.
        let old: StreamRequest = serde_json::from_value(json!({"address": "", "certificate": "", "client_key": "",
            "client_certificate": "", "app": 1, "fps": 60, "hdr": true})).unwrap();
        assert_eq!(old.video_format(None, true, true), (Codec::H264, false));
    }

    #[test]
    fn a_5k_screen_streams_whole_in_hevc_and_at_most_4096_wide_in_h264() {
        let studio = Options { screen: Panel::screen(5120, 2880, 60), ..iphone() };
        let hevc = mode(&studio, true, true);
        assert_eq!((hevc.panel, hevc.bitrate_kbps), (Panel { width: 5120, height: 2880, fps: 60 }, 80_000));
        // The bitrate follows the smaller H.264 stream.
        let h264 = mode(&studio, false, false);
        assert_eq!((h264.panel, h264.bitrate_kbps), (Panel { width: 4096, height: 2304, fps: 60 }, 80_000));
        let small = mode(&Options { height: 1440, ..studio }, false, false);
        assert_eq!((small.panel, small.bitrate_kbps), (Panel { width: 2560, height: 1440, fps: 60 }, 40_000));
    }

    #[test]
    fn a_set_bitrate_replaces_auto_within_5_to_150_mbps() {
        assert_eq!(mode(&Options { bitrate_mbps: 30, ..iphone() }, true, true).bitrate_kbps, 30_000);
        assert_eq!(mode(&Options { bitrate_mbps: 4000, ..iphone() }, true, true).bitrate_kbps, 150_000);
        assert_eq!(mode(&Options { bitrate_mbps: 1, ..iphone() }, true, true).bitrate_kbps, 5_000);
    }

    #[test]
    fn auto_bitrate_follows_moonlight_by_size_and_rate() {
        let at = |width, height, fps| auto_bitrate_kbps(Panel { width, height, fps });
        assert_eq!(at(1280, 720, 60), 10_000);
        assert_eq!(at(1920, 1080, 60), 20_000);
        assert_eq!(at(2560, 1440, 60), 40_000);
        assert_eq!(at(3840, 2160, 60), 80_000);
        // Past 60 fps the rate counts by its square root.
        assert_eq!(at(2560, 1440, 120), 57_000);
        assert_eq!(at(1280, 800, 90), 13_000);
        // Below the table's smallest size it counts as the smallest.
        assert_eq!(at(640, 360, 30), 1_000);
        assert_eq!(at(320, 240, 30), 1_000);
    }

    #[test]
    fn auto_bitrate_stops_at_what_wifi_carries() {
        assert_eq!(auto_bitrate_kbps(Panel { width: 3840, height: 2160, fps: 120 }), 100_000);
        assert_eq!(auto_bitrate_kbps(Panel { width: 7680, height: 4320, fps: 60 }), 80_000);
    }

    #[test]
    fn hdr_metadata_comes_in_the_byte_order_and_units_apple_takes() {
        // Rec. 2020 primaries, D65 white, 1000 nit display with 0.005 nit black, 1000/400 nit content.
        let display = gamestream::HdrDisplay { primaries: [[35400, 14600], [8500, 39850], [6550, 2300]],
            white: [15635, 16450], max_luminance: 1000, min_luminance: 50, max_content_light: 1000,
            max_frame_average_light: 400 };
        let (mastering, light) = hdr_metadata(&display);
        // Green, blue, red, white, each x then y; luminances in 1/10000 nit; all big-endian.
        let mut expected = Vec::new();
        for value in [8500u16, 39850, 6550, 2300, 35400, 14600, 15635, 16450] { expected.extend(value.to_be_bytes()); }
        expected.extend(10_000_000u32.to_be_bytes());
        expected.extend(50u32.to_be_bytes());
        assert_eq!(mastering.map(Vec::from), Some(expected));
        assert_eq!(light, Some([0x03, 0xE8, 0x01, 0x90]));
        // A host that sends no display or no content light sends nothing to apply.
        let empty = hdr_metadata(&gamestream::HdrDisplay::default());
        assert_eq!(empty, (None, None));
        assert_eq!(hdr_metadata(&gamestream::HdrDisplay { max_frame_average_light: 0, ..display }).1, None);
        assert_eq!(hdr_metadata(&gamestream::HdrDisplay { max_luminance: 0, ..display }).0, None);
    }

    #[test]
    fn maps_the_xbox_state_to_the_gamepad() {
        let state = crate::route::Routed { axes: [100, -200, i16::MIN, i16::MAX], buttons: 16 | 8 | 256 | 2 | 32768, lt: 65534, rt: 300 };
        let pad = gamepad(&state);
        assert_eq!(pad.buttons, gamestream::BUTTON_A | gamestream::BUTTON_BACK | gamestream::BUTTON_UP
            | gamestream::BUTTON_GUIDE | gamestream::BUTTON_RIGHT_STICK);
        assert_eq!((pad.left_trigger, pad.right_trigger), (255, 1));
        assert_eq!(pad.left_stick, (100, 200));
        assert_eq!(pad.right_stick, (i16::MIN, -i16::MAX));
        // Pushing a stick fully down must not wrap around to up.
        let down = crate::route::Routed { axes: [0, i16::MIN, 0, 0], ..crate::route::Routed { axes: [0; 4], buttons: 0, lt: 0, rt: 0 } };
        assert_eq!(gamepad(&down).left_stick, (0, i16::MAX));
    }


    fn game(name: &str, pc: &str) -> Game {
        Game { name: name.into(), pc: paired(pc, "10.0.0.1"), app: 1, running: false, hdr: false, hevc: false,
            end_other: None, resume: None }
    }

    #[test]
    fn a_pc_counts_as_paired_only_from_a_readable_saved_pairing() {
        let saved = json!({"key": "", "certificate": "",
            "hosts": [{"id": "den", "name": "den", "address": "10.0.0.1", "certificate": ""}]});
        assert!(!parse(Some(serde_json::to_vec(&saved).unwrap())).hosts.is_empty());
        assert!(parse(Some(br#"{"key": "", "certificate": ""}"#.to_vec())).hosts.is_empty());
        assert!(parse(Some(b"{".to_vec())).hosts.is_empty());
        assert!(parse(None).hosts.is_empty());
    }

    #[test]
    fn a_given_address_is_asked_like_a_found_one_and_only_once() {
        let saved: Saved = serde_json::from_value(json!({"key": "", "certificate": "",
            "hosts": [{"id": "den", "name": "den", "address": "10.0.0.1", "certificate": ""}],
            "addresses": ["192.0.2.10", "10.0.0.1"]})).unwrap();
        assert_eq!(saved.asked(["192.0.2.10".to_owned(), "10.0.0.7".to_owned()]),
            ["10.0.0.1", "192.0.2.10", "10.0.0.7"]);
        // A file written before the addresses existed still loads.
        let mut old: Saved = serde_json::from_value(json!({"key": "", "certificate": ""})).unwrap();
        assert!(old.asked([]).is_empty());
        // An added address is kept once and asked from then on.
        old.add_address("192.0.2.10");
        old.add_address("192.0.2.10");
        assert_eq!(old.addresses, ["192.0.2.10"]);
        assert_eq!(old.asked([]), ["192.0.2.10"]);
    }

    #[test]
    fn starting_a_game_would_end_only_another_app_on_the_same_pc() {
        let app = |name: &str, pc: &str, app: u32, running: bool| Game { app, running, ..game(name, pc) };
        let catalog = Catalog { pcs: Vec::new(), games: vec![
            app("Desktop", "den", 1, false), app("Big Picture", "den", 2, true), app("Desktop", "attic", 1, false)] };
        let (den, attic) = (&catalog.games[0], &catalog.games[2]);
        // The running app comes first, and offers resume and quit; a PC that runs nothing just starts.
        assert_eq!(catalog.choose("id-den", 0), Some(Choice::Running(catalog.games[1].clone())));
        assert_eq!(catalog.choose("id-den", 1), Some(Choice::Replace(den.clone(), catalog.games[1].clone())));
        assert_eq!(catalog.choose("id-attic", 0), Some(Choice::Start(attic.clone())));
        assert_eq!(catalog.choose("id-attic", 1), None);
        let panel = Panel { width: 1, height: 1, fps: 60 };
        // The consent names the app it was given for, and a reconnect drops it.
        let agreed = catalog.games[0].clone().ending(&catalog.games[1]);
        assert_eq!(agreed.start(panel, false).end_other, Some(2));
        assert_eq!(catalog.games[0].start(panel, false).end_other, None);
        assert_eq!(agreed.asking_again().start(panel, false).end_other, None);
        // HDR is asked for only when the user wants it and the PC can encode it.
        let capable = Game { hdr: true, ..game("Desktop", "den") };
        assert!(capable.start(panel, true).hdr);
        assert!(!capable.start(panel, false).hdr);
        assert!(!catalog.games[0].start(panel, true).hdr);
    }

    #[test]
    fn an_app_the_pc_refused_for_is_found_on_the_same_pc_or_left_unnamed() {
        let app = |name: &str, pc: &str, app: u32| Game { app, ..game(name, pc) };
        // Vibeshine hides from `serverinfo` an app another client started.
        let catalog = Catalog { pcs: Vec::new(), games: vec![
            app("Desktop", "den", 1), app("Steam", "den", 2), app("Steam", "attic", 2)] };
        let running = catalog.running_app(&catalog.games[1], 1);
        assert_eq!((running.name.as_str(), running.pc_id(), running.app_id(), running.running),
            ("Desktop", "id-den", 1, true));
        // An app the PC does not list, or one of another PC, has no name but is still the one agreed to.
        let unlisted = catalog.running_app(&catalog.games[1], 5);
        assert_eq!((unlisted.name.as_str(), unlisted.pc_id(), unlisted.app_id()), ("", "id-den", 5));
        assert_eq!(catalog.running_app(&catalog.games[2], 1).name, "");
        let panel = Panel { width: 1, height: 1, fps: 60 };
        assert_eq!(catalog.games[1].clone().ending(&running).start(panel, false).end_other, Some(1));
    }

    fn paired(name: &str, address: &str) -> Pc {
        Pc { id: format!("id-{name}"), name: name.into(), address: address.into(), certificate: String::new(), custom_name: false, custom_address: false }
    }

    #[test]
    fn pairing_again_replaces_the_pairing_and_keeps_the_other_pcs() {
        let mut hosts = vec![paired("den", "10.0.0.1"), paired("attic", "10.0.0.2")];
        remember(&mut hosts, paired("den", "10.0.0.7"));
        remember(&mut hosts, paired("shed", "10.0.0.3"));
        assert_eq!(hosts, [paired("attic", "10.0.0.2"), paired("den", "10.0.0.7"), paired("shed", "10.0.0.3")]);
    }

    #[test]
    fn a_paired_pc_is_followed_to_its_new_address_and_counted_once() {
        let saved = vec![paired("den", "10.0.0.1"), paired("attic", "10.0.0.2")];
        let moved = paired("den", "10.0.0.9");
        let games = |pc: &Pc| vec![Game { pc: pc.clone(), ..game("Desktop", "den") }];
        let new = || Unpaired { id: "id-new".into(), name: "new".into(), address: "10.0.0.3".into() };
        // The den and new PCs answer on two network interfaces, den without its
        // pairing on one of them; the attic PC is off.
        let answers = vec![
            Err(Unpaired { id: "id-den".into(), ..new() }),
            Ok((moved.clone(), games(&moved))),
            Ok((paired("den", "10.0.0.10"), games(&paired("den", "10.0.0.10")))),
            Err(new()),
            Err(Unpaired { address: "10.0.0.11".into(), ..new() }),
        ];
        let catalog = collect(answers, &saved);
        assert_eq!(catalog.games, games(&moved));
        assert_eq!(catalog.pcs, [Computer::Paired(moved.clone()), Computer::Unpaired(new()),
            Computer::Offline(paired("attic", "10.0.0.2"))]);
        // A paired PC that answers without its pairing is not offline too.
        let revoked = Unpaired { id: "id-attic".into(), ..new() };
        assert_eq!(collect(vec![Err(revoked.clone())], &saved).pcs,
            [Computer::Unpaired(revoked), Computer::Offline(paired("den", "10.0.0.1"))]);
        // The saved PC follows its new address; a pairing renewed during the
        // search keeps its new certificate.
        let mut current = saved.clone();
        current[0].certificate = "renewed".into();
        assert!(follow(&mut current, &catalog.pcs));
        assert_eq!(current, [Pc { certificate: "renewed".into(), ..moved.clone() }, paired("attic", "10.0.0.2")]);
        // Nothing to save when the PC answers where it was.
        assert!(!follow(&mut current, &catalog.pcs));
    }

    #[test]
    fn quitting_ends_only_the_app_the_user_chose() {
        assert_eq!(ends(7, 7, None, |_| Ok(true)), Ok(true));
        assert_eq!(ends(0, 7, None, |_| Ok(true)), Ok(false));
        assert!(ends(9, 7, Some(8), |_| Ok(true)).is_err());
    }

    #[test]
    fn quitting_ends_a_game_the_pc_runs_without_reporting_it() {
        // Vibeshine reports no current app while its copy of the game runs.
        assert_eq!(ends(0, 506283281, Some(1580025105), |copy| Ok(copy == 1580025105)), Ok(true));
        // The copy is gone: the game has ended already.
        assert_eq!(ends(0, 506283281, Some(1580025105), |_| Ok(false)), Ok(false));
        // The PC did not say: the game may still run, so quitting fails rather than ends nothing.
        assert!(ends(0, 506283281, Some(1580025105), |_| Err("timed out".into())).is_err());
    }

    #[test]
    fn lsfg_halves_the_rate_the_pc_sends() {
        let panel = Panel { width: 1280, height: 800, fps: 90 };
        assert_eq!(panel.for_lsfg(true).fps, 45);
        assert_eq!(panel.for_lsfg(false).fps, 90);
    }

    #[test]
    fn an_app_grid_shows_one_pc_and_marks_the_running_app() {
        let mut catalog = Catalog { games: vec![game("Desktop", "den"), Game { running: true, ..game("Hades", "den") },
            game("Desktop", "attic")], pcs: vec![Computer::Paired(paired("den", "10.0.0.1")), Computer::Offline(paired("attic", "10.0.0.2"))] };
        let apps: Vec<(&str, bool)> = catalog.apps("id-den").iter().map(|game| (game.name.as_str(), game.running)).collect();
        assert_eq!(apps, [("Hades", true), ("Desktop", false)]);
        assert_eq!(catalog.shelves("id-den"), [(Shelf::Running, 1), (Shelf::All, 1)]);
        assert_eq!(catalog.shelves("id-attic"), [(Shelf::All, 1)]);
        // Only a PC that answered with its pairing can be opened.
        assert!(catalog.paired("id-den").is_some());
        assert!(catalog.paired("id-attic").is_none());
        catalog.pcs.clear();
        assert!(catalog.paired("id-den").is_none());
    }

    /// What gaming-pc-4090's Vibeshine listed on 2026-11-29 with BALL x PIT
    /// running and no current app: a ranked resume-only copy of the game,
    /// ranked controls, and the configured apps.
    fn vibeshine() -> Vec<(u32, String)> {
        [(1580025105, "     BALL x PIT"), (2147483511, "  Resume"), (2147483514, " Terminate"),
         (506283281, "BALL x PIT"), (1748257908, "Balatro"), (1496653982, "Desktop"),
         (2147483516, "   Remote Input")]
            .map(|(app, title)| (app, title.to_owned())).to_vec()
    }

    #[test]
    fn a_running_game_is_listed_once_without_the_hosts_ranking_spaces() {
        let names = |current| listed(vibeshine(), current).into_iter()
            .map(|(app, name, running, resume)| format!("{app} {name}{}{}", if running { " *" } else { "" },
                resume.map(|copy| format!(" resumes {copy}")).unwrap_or_default())).collect::<Vec<_>>();
        // The copy goes; the configured app, whose ID the PC reports, runs, and the copy resumes it.
        let expected = ["2147483511 Resume", "2147483514 Terminate", "506283281 BALL x PIT * resumes 1580025105",
            "1748257908 Balatro", "1496653982 Desktop", "2147483516 Remote Input"];
        assert_eq!(names(0), expected);
        assert_eq!(names(506283281), expected);
        // The host's title may end in a space too.
        let spaced = listed(vec![(9, "  Hades".into()), (2, "Hades ".into())], 0);
        assert_eq!(spaced, [(2, "Hades".into(), true, Some(9))]);
        // A host without copies: the current app runs.
        let plain = listed(vec![(1, "Desktop".into()), (2, "Hades".into())], 2);
        assert_eq!(plain, [(1, "Desktop".into(), false, None), (2, "Hades".into(), true, None)]);
        // An app named with a leading space is no copy while the PC runs a third app.
        let third = listed(vec![(1, " Desktop".into()), (2, "Desktop".into()), (3, "Hades".into())], 3);
        assert_eq!(third, [(1, "Desktop".into(), false, None), (2, "Desktop".into(), false, None),
            (3, "Hades".into(), true, None)]);
    }

    #[test]
    fn a_running_game_continues_by_its_copy_only_when_the_pc_reports_no_current_app() {
        // The configured app would start the game again; the copy continues it.
        assert_eq!(launch_app(0, 506283281, Some(1580025105), |_| true), 1580025105);
        // Once the game has ended, its copy is gone and the configured app starts it.
        assert_eq!(launch_app(0, 506283281, Some(1580025105), |_| false), 506283281);
        // With a current app, the host resumes the configured one; the copy would be another app to it.
        assert_eq!(launch_app(506283281, 506283281, Some(1580025105), |_| true), 506283281);
        assert_eq!(launch_app(0, 7, None, |_| true), 7);
    }

    #[test]
    fn the_running_game_has_a_shelf_of_its_own_above_all_the_others() {
        let den = paired("den", "10.0.0.1");
        let mut games: Vec<Game> = listed(vibeshine(), 0).into_iter().map(|(app, name, running, _)|
            Game { name, pc: den.clone(), app, running, hdr: false, hevc: false, end_other: None, resume: None }).collect();
        games.sort_by_cached_key(|game| crate::library::library_order(&game.name));
        let catalog = Catalog { games, pcs: vec![Computer::Paired(den)] };
        let names: Vec<&str> = catalog.apps("id-den").iter().map(|game| game.name.as_str()).collect();
        assert_eq!(names, ["BALL x PIT", "Balatro", "Desktop", "Remote Input", "Resume", "Terminate"]);
        assert_eq!(catalog.shelves("id-den"), [(Shelf::Running, 1), (Shelf::All, 5)]);
        // The running game is not in All a second time.
        assert_eq!(names.iter().filter(|name| **name == "BALL x PIT").count(), 1);
    }

    #[test]
    fn sizes_the_stream_for_the_device() {
        let panel = |name| Panel::of(&Device { id: "", name });
        assert_eq!(panel("ROG Ally"), Panel { width: 1920, height: 1080, fps: 120 });
        assert_eq!(panel("Steam Deck OLED"), Panel { width: 1280, height: 800, fps: 90 });
        assert_eq!(panel("Gamepad"), Panel { width: 1920, height: 1080, fps: 60 });
    }

    #[test]
    fn a_smaller_stream_keeps_the_screens_shape() {
        let deck = Panel { width: 1280, height: 800, fps: 90 };
        assert_eq!(deck.scaled_to(720), Panel { width: 1152, height: 720, fps: 90 });
        assert_eq!(deck.scaled_to(0), deck);
        assert_eq!(deck.scaled_to(800), deck);
        assert_eq!(deck.scaled_to(1080), Panel { width: 1728, height: 1080, fps: 90 });
        let ally = Panel { width: 1920, height: 1080, fps: 120 };
        assert_eq!(ally.scaled_to(800), Panel { width: 1424, height: 800, fps: 120 });
    }

    #[test]
    fn auto_streams_at_the_screens_own_size_and_rate() {
        // iPhone 15 Pro: 1179×2556 pixels in portrait, 120 Hz.
        let iphone = Panel::screen(1179, 2556, 120);
        assert_eq!(iphone.chosen(0, 0, Codec::Hevc), Panel { width: 2552, height: 1178, fps: 120 });
        // A Mac's window screen comes in landscape.
        assert_eq!(Panel::screen(3024, 1964, 120).chosen(0, 0, Codec::Hevc), Panel { width: 3024, height: 1964, fps: 120 });
        assert_eq!(Panel::screen(3960, 2640, 60).chosen(0, 0, Codec::Hevc), Panel { width: 3960, height: 2640, fps: 60 });
    }

    #[test]
    fn a_set_height_and_rate_keep_the_screens_shape_and_limit() {
        let iphone = Panel::screen(1179, 2556, 120);
        assert_eq!(iphone.chosen(720, 60, Codec::Hevc), Panel { width: 1560, height: 720, fps: 60 });
        assert_eq!(iphone.chosen(1080, 120, Codec::Hevc), Panel { width: 2344, height: 1080, fps: 120 });
        assert_eq!(iphone.chosen(1440, 0, Codec::Hevc), Panel { width: 3120, height: 1440, fps: 120 });
        // A 60 Hz screen cannot show 120.
        assert_eq!(Panel::screen(2360, 1640, 60).chosen(1080, 120, Codec::Hevc), Panel { width: 1552, height: 1080, fps: 60 });
    }

    #[test]
    fn a_height_or_rate_not_offered_counts_as_auto() {
        let iphone = Panel::screen(1179, 2556, 120);
        assert_eq!(iphone.chosen(1, 7, Codec::Hevc), iphone.chosen(0, 0, Codec::Hevc));
        assert_eq!(iphone.chosen(u32::MAX, u32::MAX, Codec::Hevc), iphone.chosen(0, 0, Codec::Hevc));
    }

    #[test]
    fn the_stream_is_at_most_4096_wide_for_h264_and_8192_for_hevc() {
        // A 5K display.
        let studio = Panel::screen(5120, 2880, 60);
        assert_eq!(studio.chosen(0, 0, Codec::H264), Panel { width: 4096, height: 2304, fps: 60 });
        assert_eq!(studio.chosen(1440, 0, Codec::H264), Panel { width: 2560, height: 1440, fps: 60 });
        assert_eq!(studio.chosen(0, 0, Codec::Hevc), Panel { width: 5120, height: 2880, fps: 60 });
        assert_eq!(Panel::screen(10240, 4320, 60).chosen(0, 0, Codec::Hevc), Panel { width: 8192, height: 3456, fps: 60 });
    }

    #[test]
    fn an_unknown_screen_streams_1080p_at_60() {
        assert_eq!(Panel::screen(0, 0, 0).chosen(0, 0, Codec::Hevc), Panel { width: 1920, height: 1080, fps: 60 });
        assert_eq!(Panel::screen(0, 0, 0).chosen(720, 120, Codec::Hevc), Panel { width: 1280, height: 720, fps: 60 });
    }

    #[test]
    fn saved_pc_edits_survive_discovery_and_forgetting_discards_stale_answers() {
        let original = paired("den", "10.0.0.1");
        let mut saved = Saved { hosts: vec![original.clone(), paired("attic", "10.0.0.2")],
            addresses: vec!["10.0.0.1".into()], ..Saved::default() };
        assert!(saved.edit_host(original.id(), Some(" "), Some("new.local")).is_err());
        assert_eq!(saved.hosts[0], original);
        saved.edit_host(original.id(), Some(" Office "), Some(" new.local ")).unwrap();
        let reloaded = parse(Some(serde_json::to_vec(&saved).unwrap()));
        assert_eq!(reloaded.hosts[0].name, "Office");
        assert_eq!(reloaded.hosts[0].address(), "new.local");
        assert_eq!(reloaded.hosts[0].certificate, original.certificate);
        assert!(reloaded.addresses.is_empty());
        assert!(current_answers(vec![Ok((original.clone(), vec![]))], &reloaded.hosts).is_empty());
        let current = Pc { address: "new.local".into(), ..original.clone() };
        let answers = current_answers(vec![Ok((current.clone(), vec![]))], &saved.hosts);
        assert_eq!(answers[0].as_ref().unwrap().0.name, "Office");
        saved.forget_host(original.id()).unwrap();
        assert_eq!(saved.hosts, [paired("attic", "10.0.0.2")]);
        assert!(current_answers(vec![Ok((current, vec![]))], &saved.hosts).is_empty());
    }

    #[test]
    fn the_saved_file_keeps_identity_and_pcs() {
        let saved = Saved { key: "k".into(), certificate: "c".into(),
            hosts: vec![Pc { id: "i".into(), name: "den".into(), address: "192.168.1.9".into(), certificate: "h".into(), custom_name: false, custom_address: false }],
            addresses: Vec::new() };
        let text = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!((back.key.as_str(), back.certificate.as_str()), ("k", "c"));
        assert_eq!(back.hosts, saved.hosts);
        // A file from before any pairing has no host list.
        assert!(serde_json::from_str::<Saved>(r#"{"key":"k","certificate":"c"}"#).unwrap().hosts.is_empty());
    }
}
