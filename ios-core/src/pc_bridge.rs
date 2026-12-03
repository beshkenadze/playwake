//! The PC half of the C ABI: the PCs with Sunshine and their apps, pairing,
//! and a stream whose frames and sound go to the player's callbacks. The
//! core does the work; Swift decodes and shows.

use crate::bridge::{Emit, emit_event, lock, read_string};
use crate::input_route::PwPad;
use playwake_core::{covers, gamestream, library, nal, pc, retry, route::Routed};
use serde_json::{Value, json};
use std::os::raw::c_char;
use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{Duration, Instant};

/// One encoded frame: `data` holds length-prefixed NAL units; a key frame
/// also brings its parameter sets (`count` of them). Valid for the call only.
pub type VideoSink = extern "C" fn(data: *const u8, length: usize, sets: *const *const u8, set_lengths: *const usize,
    count: usize, hevc: bool, key: bool);

static CATALOG: Mutex<Option<pc::Catalog>> = Mutex::new(None);
static CATALOG_REVISION: AtomicU64 = AtomicU64::new(0);
static SLOT: Mutex<Slot> = Mutex::new(Slot { session: 0, active: false, stopping: false, stream: None });
/// How long `pw_pc_stop` waits for the stream's thread to finish.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The one PC stream. It is taken before the PC is asked to launch, so a
/// stop during the launch still ends it and a second start is refused; each
/// stream publishes and clears only its own session.
struct Slot {
    session: u64,
    active: bool,
    stopping: bool,
    stream: Option<Arc<gamestream::Stream>>,
}

impl Slot {
    /// A new session, unless a stream is still running or stopping.
    fn begin(&mut self) -> Option<u64> {
        if self.active { return None }
        self.session += 1;
        *self = Slot { session: self.session, active: true, stopping: false, stream: None };
        Some(self.session)
    }

    /// Hands the connected stream to the slot; false when the session was
    /// stopped meanwhile, and the caller ends the stream itself.
    fn publish(&mut self, session: u64, stream: &Arc<gamestream::Stream>) -> bool {
        let live = self.session == session && self.active && !self.stopping;
        if live { self.stream = Some(stream.clone()); }
        live
    }

    fn finish(&mut self, session: u64) {
        if self.session == session { *self = Slot { session, active: false, stopping: false, stream: None }; }
    }

    /// Marks the session stopping; the stream to end, if it is connected.
    fn stop(&mut self) -> Option<Arc<gamestream::Stream>> {
        if self.active { self.stopping = true; }
        self.stream.clone()
    }
}

/// A PC failure: shown, but it does not end a stream the way `error` does.
fn emit_error(callback: Emit, message: impl AsRef<str>) {
    emit_event(callback, json!({ "event": "pcError", "message": message.as_ref() }));
}

fn computer_json(computer: &pc::Computer) -> Value {
    match computer {
        pc::Computer::Paired(pc) => json!({ "id": pc.id(), "name": pc.name, "address": pc.address(), "state": "paired" }),
        pc::Computer::Offline(pc) => json!({ "id": pc.id(), "name": pc.name, "address": pc.address(), "state": "offline" }),
        pc::Computer::Unpaired(found) => json!({ "id": found.address, "name": found.name, "address": found.address,
            "state": "unpaired" }),
    }
}

fn games_json(games: &[pc::Game]) -> Value {
    let mut games: Vec<&pc::Game> = games.iter().collect();
    // By name: the app's letter jumps take the letters in one run each. Its
    // shelf says where the core files it (`Catalog::shelves`).
    games.sort_by_cached_key(|game| library::library_order(&game.name));
    Value::Array(games.into_iter().map(|game| json!({
        "id": game.cover(),
        "name": game.name,
        "pc": game.pc_id(),
        "running": game.running,
        "shelf": match game.shelf() { pc::Shelf::Running => "running", pc::Shelf::All => "all" },
        "cover": covers::file(&pc::COVERS, &game.cover()).map(|path| path.to_string_lossy().into_owned()),
        "letter": library::initial(&game.name).to_string(),
        "monogram": library::monogram(&game.name),
        "hue": library::hue(&game.name),
    })).collect())
}

fn catalog_json(catalog: &pc::Catalog) -> Value {
    json!({ "event": "pcs", "pcs": catalog.pcs.iter().map(computer_json).collect::<Vec<_>>(),
        "games": games_json(&catalog.games) })
}

/// Asks the network and the saved PCs; emits `pcs`, then `pcs` again as
/// covers arrive.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_catalog(callback: Emit) {
    let revision = next_catalog_revision();
    std::thread::spawn(move || refresh(callback, revision));
}

/// Whether a PC is paired, from the saved pairings: no network, so it can
/// choose the first screen.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_has_paired() -> bool {
    pc::has_paired()
}

/// Remembers a PC the network search does not find, once Sunshine answers
/// at `address`; then emits `pcs` as `pw_pc_catalog` does.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_add(callback: Emit, address: *const c_char) {
    let address = unsafe { read_string(address) }.unwrap_or_default();
    std::thread::spawn(move || match pc::add(address.trim()) {
        Ok(()) => refresh(callback, next_catalog_revision()),
        Err(error) => emit_error(callback, error),
    });
}

/// Edits a saved PC without contacting it. Null means success; free any error with pw_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_edit(id: *const c_char, name: *const c_char, address: *const c_char) -> *mut c_char {
    let (id, name, address) = unsafe { (read_string(id), read_string(name), read_string(address)) };
    pc_save_result(pc::edit(id.as_deref().unwrap_or_default(), name.as_deref(), address.as_deref()))
}

/// Removes a saved pairing locally. Null means success; free any error with pw_free_string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_forget(id: *const c_char) -> *mut c_char {
    let id = unsafe { read_string(id) }.unwrap_or_default();
    pc_save_result(pc::forget(&id))
}

fn pc_save_result(result: pc::Result<()>) -> *mut c_char {
    match result {
        Ok(()) => {
            next_catalog_revision();
            std::ptr::null_mut()
        }
        Err(error) => std::ffi::CString::new(error).unwrap_or_default().into_raw(),
    }
}

fn next_catalog_revision() -> u64 {
    CATALOG_REVISION.fetch_add(1, Ordering::SeqCst) + 1
}

fn refresh(callback: Emit, revision: u64) {
    match pc::catalog() {
        Ok(catalog) => {
            // Installed before it is announced, so a start from the event finds its game.
            let games = catalog.games.clone();
            let announced = catalog_json(&catalog);
            {
                let mut current = lock(&CATALOG);
                if CATALOG_REVISION.load(Ordering::SeqCst) != revision { return; }
                *current = Some(catalog);
            }
            emit_event(callback, announced);
            pc::fetch_covers(&games, || {
                if CATALOG_REVISION.load(Ordering::SeqCst) != revision { return; }
                let announced = lock(&CATALOG).as_ref().map(catalog_json);
                if let Some(announced) = announced { emit_event(callback, announced); }
            });
        }
        Err(error) if CATALOG_REVISION.load(Ordering::SeqCst) == revision => emit_error(callback, error),
        Err(_) => {}
    }
}

/// Pairs with the unpaired PC at `address`: emits `pcPin` with the PIN to
/// enter in Sunshine, then `pcPaired` or `error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_pair(callback: Emit, address: *const c_char) {
    let address = unsafe { read_string(address) }.unwrap_or_default();
    let found = lock(&CATALOG).as_ref().and_then(|catalog| catalog.pcs.iter().find_map(|computer| match computer {
        pc::Computer::Unpaired(found) if found.address == address => Some(found.clone()),
        _ => None,
    }));
    let Some(found) = found else { return emit_error(callback, "No unpaired PC at that address") };
    let pin = gamestream::pin();
    emit_event(callback, json!({ "event": "pcPin", "pin": pin, "name": found.name }));
    std::thread::spawn(move || match pc::pair(&found, &pin) {
        Ok(()) => emit_event(callback, json!({ "event": "pcPaired", "name": found.name })),
        Err(error) => emit_error(callback, error),
    });
}

/// The game with the user's consent to end the app `end_other` on its PC;
/// none for 0.
fn agreed(game: pc::Game, end_other: u32, catalog: &pc::Catalog) -> pc::Game {
    if end_other == 0 { game } else { let other = catalog.running_app(&game, end_other); game.ending(&other) }
}

/// `pcEnded` with why the stream ended. `other` names the app the PC runs
/// when it refused to end it without the user's consent.
fn ended_event(session: u64, ended: Result<(), gamestream::LaunchError>, game: &pc::Game,
    catalog: Option<&pc::Catalog>) -> Value
{
    let other = match &ended {
        Err(gamestream::LaunchError::OtherApp(app)) => {
            let running = catalog.map(|catalog| catalog.running_app(game, *app)).map(|running| running.name);
            json!({ "app": app, "name": running.unwrap_or_default() })
        }
        _ => Value::Null,
    };
    json!({ "event": "pcEnded", "session": session, "error": ended.err().map(String::from), "other": other })
}

/// What the device shows and what the user set for PC streams; 0 is Auto.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PwPcOptions {
    /// The screen in pixels, either orientation, and the most frames a second it shows.
    pub screen_width: u32,
    pub screen_height: u32,
    pub screen_fps: u32,
    /// The device decodes HEVC, 10-bit too, in hardware.
    pub hevc: bool,
    /// The screen shows HDR.
    pub hdr_screen: bool,
    pub height: u32,
    pub fps: u32,
    pub bitrate_mbps: u32,
    /// The user turned HDR off.
    pub hdr_off: bool,
    pub frame_interpolation: bool,
    pub interpolation_native_size: bool,
}

impl PwPcOptions {
    fn core(&self) -> pc::Options {
        let options = pc::Options { screen: pc::Panel::screen(self.screen_width, self.screen_height, self.screen_fps),
            hevc: self.hevc, hdr_screen: self.hdr_screen, height: self.height, fps: self.fps,
            bitrate_mbps: self.bitrate_mbps, hdr_off: self.hdr_off };
        if self.frame_interpolation { options.for_frame_interpolation(self.interpolation_native_size) } else { options }
    }
}

/// A PC stream: its size, rate, bitrate, codec and HDR.
#[repr(C)]
#[derive(Debug, PartialEq)]
pub struct PwPanel {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub hevc: bool,
    pub hdr: bool,
}

impl From<pc::Mode> for PwPanel {
    fn from(mode: pc::Mode) -> Self {
        let pc::Panel { width, height, fps } = mode.panel;
        Self { width, height, fps, bitrate_kbps: mode.bitrate_kbps, hevc: mode.codec == gamestream::Codec::Hevc,
            hdr: mode.hdr }
    }
}

/// The options read from `options`; all Auto with an unknown screen for null.
unsafe fn read_options(options: *const PwPcOptions) -> pc::Options {
    unsafe { options.as_ref() }.copied().unwrap_or_default().core()
}

/// Whether a PC stream that ended with an error starts again (see
/// `retry::tries_again`): `had_video` it played, `retries` tries already made,
/// `asks` the PC asked to end another app.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_tries_again(had_video: bool, retries: u32, asks: bool) -> bool {
    retry::tries_again(false, had_video, retries, asks)
}

/// The pause before a try, and how long a stream plays before it gets its
/// tries anew, in milliseconds.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_retry_pause_ms() -> u64 {
    retry::PAUSE_MS
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_retry_stable_ms() -> u64 {
    retry::STABLE_MS
}

/// What the app shows while try `attempt` (from 1) waits; free with `pw_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_retry_status(attempt: u32) -> *mut c_char {
    std::ffi::CString::new(retry::status(attempt, false)).unwrap_or_default().into_raw()
}

/// The stream `options` get from a PC that encodes HEVC and HDR. See `pc::mode`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_panel(options: *const PwPcOptions) -> PwPanel {
    pc::mode(&unsafe { read_options(options) }, true, true).into()
}

/// The game of the library whose ID is `id`.
unsafe fn listed_game(catalog: &pc::Catalog, id: *const c_char) -> Option<pc::Game> {
    let id = unsafe { read_string(id) }.unwrap_or_default();
    catalog.games.iter().find(|game| game.cover() == id).cloned()
}

/// Ends the game `game` on its PC as the core decides (`pc::quit`), then
/// emits `pcs` again; `pcError` if it cannot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_quit(callback: Emit, game: *const c_char) {
    let Some(game) = lock(&CATALOG).as_ref().and_then(|catalog| unsafe { listed_game(catalog, game) }) else {
        emit_error(callback, "Game not found");
        return;
    };
    std::thread::spawn(move || match pc::quit(&game) {
        Ok(()) => refresh(callback, next_catalog_revision()),
        Err(error) => emit_error(callback, error),
    });
}

/// Streams the game with this ID (`id` from `pcs`) in the mode `options`
/// get from its PC (see `pw_pc_panel`). `end_other`: the app the user
/// agreed to end, from `pcEnded`'s `other`, or 0. Returns the stream's
/// session, or 0 when it cannot start (then `pcError` says why). Emits
/// `status`, `pcStreaming`, `pcHdr` and `pcEnded`, each with its `session`;
/// frames go to `video` from the stream's own thread, and the speaker takes
/// the sound with `pw_pc_sound`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_stream(callback: Emit, game: *const c_char, options: *const PwPcOptions,
    end_other: u32, video: VideoSink) -> u64
{
    let options = unsafe { read_options(options) };
    let game = lock(&CATALOG).as_ref().and_then(|catalog| unsafe { listed_game(catalog, game) }
        .map(|game| agreed(game, end_other, catalog)));
    let Some(game) = game else { emit_error(callback, "Game not found"); return 0 };
    let Some(session) = lock(&SLOT).begin() else {
        emit_error(callback, "The last stream is still stopping");
        return 0;
    };
    std::thread::spawn(move || {
        emit_event(callback, json!({ "event": "status", "message": format!("Starting {}…", game.name) }));
        let pc::Mode { panel, bitrate_kbps, codec, hdr } = game.mode(&options);
        let request = game.start(panel, hdr);
        let ended = match pc::connect(&request, panel.width, panel.height, bitrate_kbps, codec, hdr, false) {
            Err(error) => Err(error),
            Ok((stream, events)) => {
                let stream = Arc::new(stream);
                if lock(&SLOT).publish(session, &stream) {
                    emit_event(callback, json!({ "event": "pcStreaming", "session": session,
                        "hevc": codec == gamestream::Codec::Hevc, "hdr": hdr, "width": panel.width,
                        "height": panel.height, "fps": panel.fps, "bitrateKbps": bitrate_kbps }));
                    play(callback, session, codec, events, video).map_err(Into::into)
                } else {
                    // Stopped while the PC was launching the app.
                    stream.stop();
                    Ok(())
                }
            }
        };
        lock(&SLOT).finish(session);
        let event = ended_event(session, ended, &game, lock(&CATALOG).as_ref());
        emit_event(callback, event);
    });
    session
}

/// `pcHdr`: whether the host sends HDR now, with its display's metadata in
/// the bytes Apple's decoders take (see `pc::hdr_metadata`), or null.
fn hdr_event(session: u64, display: Option<gamestream::HdrDisplay>) -> Value {
    let (mastering, light) = display.as_ref().map(pc::hdr_metadata).unwrap_or_default();
    json!({ "event": "pcHdr", "session": session, "hdr": display.is_some(), "mastering": mastering.map(Vec::from),
        "light": light })
}

/// Hands the stream's frames to the player until it ends.
fn play(callback: Emit, session: u64, codec: gamestream::Codec, events: std::sync::mpsc::Receiver<gamestream::Event>,
    video: VideoSink) -> pc::Result<()>
{
    for event in events {
        match event {
            gamestream::Event::Video(frame) => {
                let unit = nal::access_unit(&frame.data, codec);
                let sets: Vec<*const u8> = unit.parameter_sets.iter().map(|set| set.as_ptr()).collect();
                let lengths: Vec<usize> = unit.parameter_sets.iter().map(Vec::len).collect();
                video(unit.data.as_ptr(), unit.data.len(), sets.as_ptr(), lengths.as_ptr(), sets.len(),
                    codec == gamestream::Codec::Hevc, frame.key);
            }
            // The speaker pulls the sound in order through `pw_pc_sound`.
            gamestream::Event::Audio(_) => {}
            gamestream::Event::Hdr(display) => emit_event(callback, hdr_event(session, display)),
            gamestream::Event::Rumble(..) => {}
            gamestream::Event::Ended(result) => return result,
            gamestream::Event::Interrupted(message) => return Err(message),
        }
    }
    Ok(())
}

/// The connected PC stream, if any, with its session.
pub(crate) fn stream() -> Option<(u64, Arc<gamestream::Stream>)> {
    let slot = lock(&SLOT);
    slot.stream.clone().map(|stream| (slot.session, stream))
}

/// Sends a routed pad state (see `pw_route_input`) to the PC stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_gamepad(pad: *const PwPad) {
    let Some(pad) = (unsafe { pad.as_ref() }) else { return };
    let routed = Routed { axes: pad.axes, buttons: pad.buttons, lt: pad.lt, rt: pad.rt };
    if let Some((_, stream)) = stream() { stream.gamepad(&pc::gamepad(&routed)); }
}

/// Writes the next 5 ms of the PC stream's sound for the speaker into
/// `buffer`: returns the length of an Opus packet to decode and play, 0 when
/// the decoder conceals a lost packet (decode no data), or -1 for 5 ms of
/// silence (also without a stream). Call it each time the speaker has room
/// for 5 ms more, from one thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_sound(buffer: *mut u8, capacity: usize) -> i32 {
    let Some((_, stream)) = stream() else { return -1 };
    if buffer.is_null() { return -1; }
    write_sound(stream.sound(), unsafe { std::slice::from_raw_parts_mut(buffer, capacity) })
}

fn write_sound(sound: gamestream::Sound, out: &mut [u8]) -> i32 {
    match sound {
        gamestream::Sound::Play(packet) if packet.len() <= out.len() => {
            out[..packet.len()].copy_from_slice(&packet);
            packet.len() as i32
        }
        gamestream::Sound::Play(_) | gamestream::Sound::Conceal => 0,
        gamestream::Sound::Silence => -1,
    }
}

/// Fills `out` with the PC stream's numbers now; `decoded` and `shown` are
/// the frames the player decoded and showed so far. False without a stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pc_stats(decoded: u64, shown: u64, out: *mut gamestream::StreamStats) -> bool {
    let (Some((_, stream)), Some(out)) = (stream(), unsafe { out.as_mut() }) else { return false };
    *out = stream.stats(decoded, shown);
    true
}

/// Ends the PC stream, also one still launching, and waits up to 3 s for its
/// thread to finish: after it returns, no frame or sound of it arrives.
/// `pcEnded` follows.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pc_stop() {
    let stream = lock(&SLOT).stop();
    if let Some(stream) = stream { stream.stop(); }
    let started = Instant::now();
    while lock(&SLOT).active && started.elapsed() < STOP_WAIT {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::{PwPanel, PwPcOptions, Slot, agreed, ended_event, hdr_event, pw_pc_panel, write_sound};

    fn slot() -> Slot { Slot { session: 0, active: false, stopping: false, stream: None } }

    /// iPhone 15 Pro, all set to Auto.
    fn iphone() -> PwPcOptions {
        PwPcOptions { screen_width: 1179, screen_height: 2556, screen_fps: 120, hevc: true, hdr_screen: true,
            height: 0, fps: 0, bitrate_mbps: 0, hdr_off: false, frame_interpolation: false, interpolation_native_size: false }
    }

    #[test]
    fn client_interpolation_asks_the_pc_for_the_measured_sdr_profile() {
        let interpolated = PwPcOptions { frame_interpolation: true, bitrate_mbps: 30, ..iphone() };
        assert_eq!(unsafe { pw_pc_panel(&interpolated) },
            PwPanel { width: 1280, height: 720, fps: 30, bitrate_kbps: 30_000, hevc: true, hdr: false });
    }

    #[test]
    fn lsfg_keeps_the_automatic_or_requested_resolution() {
        let native = PwPcOptions { frame_interpolation: true, interpolation_native_size: true,
            bitrate_mbps: 30, ..iphone() };
        assert_eq!(unsafe { pw_pc_panel(&native) },
            PwPanel { width: 2552, height: 1178, fps: 30, bitrate_kbps: 30_000, hevc: true, hdr: false });
        let requested = PwPcOptions { height: 1080, ..native };
        assert_eq!(unsafe { pw_pc_panel(&requested) },
            PwPanel { width: 2344, height: 1080, fps: 30, bitrate_kbps: 30_000, hevc: true, hdr: false });
    }

    #[test]
    fn hands_the_speaker_a_packet_a_concealment_or_silence() {
        use playwake_core::gamestream::Sound;
        let mut out = [0u8; 4];
        assert_eq!(write_sound(Sound::Play(vec![7, 8, 9]), &mut out), 3);
        assert_eq!(out[..3], [7, 8, 9]);
        assert_eq!(write_sound(Sound::Conceal, &mut out), 0);
        assert_eq!(write_sound(Sound::Silence, &mut out), -1);
        // A packet that does not fit is concealed rather than cut.
        assert_eq!(write_sound(Sound::Play(vec![1; 5]), &mut out), 0);
    }

    #[test]
    fn the_panel_comes_from_the_screen_and_the_setting() {
        assert_eq!(unsafe { pw_pc_panel(&iphone()) },
            PwPanel { width: 2552, height: 1178, fps: 120, bitrate_kbps: 45_000, hevc: true, hdr: true });
        let set = PwPcOptions { height: 720, fps: 60, bitrate_mbps: 30, hdr_off: true, ..iphone() };
        assert_eq!(unsafe { pw_pc_panel(&set) },
            PwPanel { width: 1560, height: 720, fps: 60, bitrate_kbps: 30_000, hevc: true, hdr: false });
        let h264 = PwPcOptions { screen_width: 5120, screen_height: 2880, screen_fps: 60, hevc: false, ..iphone() };
        assert_eq!(unsafe { pw_pc_panel(&h264) },
            PwPanel { width: 4096, height: 2304, fps: 60, bitrate_kbps: 80_000, hevc: false, hdr: false });
        assert_eq!(unsafe { pw_pc_panel(std::ptr::null()) }.width, 1920);
    }

    #[test]
    fn the_hdr_event_carries_the_hosts_metadata_for_the_decoder() {
        use playwake_core::gamestream::HdrDisplay;
        use serde_json::json;
        assert_eq!(hdr_event(3, None), json!({ "event": "pcHdr", "session": 3, "hdr": false,
            "mastering": null, "light": null }));
        let display = HdrDisplay { primaries: [[1, 2], [3, 4], [5, 6]], white: [7, 8], max_luminance: 1,
            min_luminance: 9, max_content_light: 258, max_frame_average_light: 3 };
        let event = hdr_event(3, Some(display));
        assert_eq!(event["hdr"], json!(true));
        assert_eq!(event["mastering"], json!([0, 3, 0, 4, 0, 5, 0, 6, 0, 1, 0, 2, 0, 7, 0, 8, 0, 0, 39, 16, 0, 0, 0, 9]));
        assert_eq!(event["light"], json!([1, 2, 0, 3]));
    }

    #[test]
    fn one_stream_at_a_time_until_it_finishes() {
        let mut slot = slot();
        let first = slot.begin().unwrap();
        assert_eq!(slot.begin(), None);
        slot.finish(first);
        assert_eq!(slot.begin(), Some(first + 1));
    }

    #[test]
    fn a_stop_during_the_launch_refuses_the_stream_that_connects_later() {
        let mut slot = slot();
        let session = slot.begin().unwrap();
        assert!(slot.stop().is_none());
        // The slot stays taken until the launching thread finishes.
        assert_eq!(slot.begin(), None);
        assert!(slot.active && slot.stopping);
        slot.finish(session);
        assert!(!slot.active);
    }

    #[test]
    fn an_old_session_cannot_finish_or_publish_into_a_new_one() {
        let mut slot = slot();
        let old = slot.begin().unwrap();
        slot.finish(old);
        let new = slot.begin().unwrap();
        slot.finish(old);
        assert!(slot.active, "the old session ended the new one");
        assert_eq!(slot.session, new);
    }

    #[test]
    fn a_start_the_pc_refused_names_the_app_to_agree_to_end() {
        use playwake_core::{gamestream::LaunchError, pc};
        use serde_json::json;
        let catalog = pc::Catalog::one_pc("den", &["Desktop", "Steam"]);
        let steam = &catalog.games[1];
        assert_eq!(ended_event(4, Err(LaunchError::OtherApp(1)), steam, Some(&catalog)), json!({ "event": "pcEnded",
            "session": 4, "error": "The PC is running another app", "other": { "app": 1, "name": "Desktop" } }));
        assert_eq!(ended_event(4, Err(LaunchError::OtherApp(9)), steam, None)["other"], json!({ "app": 9, "name": "" }));
        assert_eq!(ended_event(4, Err("Lost the PC".into()), steam, Some(&catalog)), json!({ "event": "pcEnded",
            "session": 4, "error": "Lost the PC", "other": null }));
        assert_eq!(ended_event(4, Ok(()), steam, Some(&catalog))["error"], json!(null));
    }

    static HEARD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

    extern "C" fn hear(event: *const std::ffi::c_char) {
        HEARD.lock().unwrap().push(unsafe { std::ffi::CStr::from_ptr(event) }.to_string_lossy().into_owned());
    }

    #[test]
    fn quitting_a_game_the_library_lacks_says_so_at_once() {
        let id = std::ffi::CString::new("no-such-game").unwrap();
        unsafe { super::pw_pc_quit(hear, id.as_ptr()) };
        let heard = HEARD.lock().unwrap().clone();
        assert_eq!(heard, [r#"{"event":"pcError","message":"Game not found"}"#]);
    }

    #[test]
    fn consent_names_the_app_it_was_given_for() {
        use playwake_core::pc;
        let catalog = pc::Catalog::one_pc("den", &["Desktop", "Steam"]);
        let panel = pc::Panel { width: 1, height: 1, fps: 60 };
        assert_eq!(agreed(catalog.games[1].clone(), 1, &catalog).start(panel, false).end_other, Some(1));
        assert_eq!(agreed(catalog.games[1].clone(), 0, &catalog).start(panel, false).end_other, None);
    }
}
