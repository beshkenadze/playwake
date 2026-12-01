//! C ABI consumed by the iOS app. All strings are UTF-8 and NUL terminated.
//! Event callbacks receive a pointer that is only valid for the duration of
//! the call; the Swift layer copies it immediately.

use crate::{cloud, handshake, library, sdp, session_store, wire, xbox};
use playwake_core::covers;
use playwake_core::pacing;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

pub type Emit = extern "C" fn(*const c_char);

struct Active {
    streaming: xbox::Streaming,
    path: String,
    cancel: Arc<AtomicBool>,
    /// Tells this session's ICE calls from a replaced peer's late ones.
    session: u64,
    ice: xbox::IceGate,
}

static NEXT_SESSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

static ACCOUNT: OnceLock<Mutex<Option<Arc<xbox::Xbox>>>> = OnceLock::new();
static ACTIVE: OnceLock<Mutex<Option<Active>>> = OnceLock::new();
static SIGN_IN: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
static STREAM_CANCEL: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();

fn account_slot() -> &'static Mutex<Option<Arc<xbox::Xbox>>> {
    ACCOUNT.get_or_init(|| Mutex::new(None))
}

fn active_slot() -> &'static Mutex<Option<Active>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

fn sign_in_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    SIGN_IN.get_or_init(|| Mutex::new(None))
}

fn stream_cancel_slot() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    STREAM_CANCEL.get_or_init(|| Mutex::new(None))
}

pub(crate) fn lock<T>(slot: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn emit_event(callback: Emit, value: Value) {
    if let Ok(text) = CString::new(value.to_string()) {
        callback(text.as_ptr());
    }
}

pub(crate) fn emit_error(callback: Emit, message: impl AsRef<str>) {
    emit_event(callback, json!({ "event": "error", "message": message.as_ref() }));
}

pub(crate) fn json_pointer(value: Value) -> *mut c_char {
    CString::new(value.to_string()).unwrap_or_default().into_raw()
}

pub(crate) unsafe fn read_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(pointer) }.to_str().ok().map(str::to_owned)
}

fn resolution(height: u32) -> xbox::Resolution {
    xbox::Resolution::CHOICES
        .iter()
        .map(|(choice, _)| *choice)
        .find(|choice| choice.dimensions().1 == height)
        .unwrap_or_default()
}

fn current_account() -> Option<Arc<xbox::Xbox>> {
    lock(account_slot()).clone()
}

fn active_stream() -> Option<(xbox::Streaming, String)> {
    lock(active_slot()).as_ref().map(|active| (active.streaming.clone(), active.path.clone()))
}

fn console_json(console: &xbox::Console) -> Value {
    json!({ "id": console.id, "name": console.name, "model": console.model, "power": console.power })
}

/// The catalog in letter order, with what a tile shows while its cover is
/// missing.
/// The latest cloud catalog request: only it sends the list again as covers
/// arrive, so an older one cannot bring back its list.
static CLOUD_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new request number: every earlier request stops being the latest.
fn retire_cloud_requests(requests: &std::sync::atomic::AtomicU64) -> u64 {
    requests.fetch_add(1, Ordering::Relaxed) + 1
}

fn is_latest(requests: &std::sync::atomic::AtomicU64, request: u64) -> bool {
    requests.load(Ordering::Relaxed) == request
}

/// Pixels: an iPhone shows a cloud cover up to about 120 points wide at 3x.
const COVER_WIDTH: u64 = 360;

/// The cover URL the iOS library loads, sized by the core.
fn cover_url(game: &cloud::Game) -> Option<String> {
    let url = game.cover.as_deref()?;
    Some(cloud::cover_at(url, COVER_WIDTH).unwrap_or_else(|| url.to_owned()))
}

fn games_json(games: &[cloud::Game]) -> Value {
    let mut games: Vec<&cloud::Game> = games.iter().collect();
    games.sort_by_cached_key(|game| library::library_order(&game.name));
    Value::Array(games.into_iter().map(|game| json!({
        "id": game.id,
        "name": game.name,
        "cover": cover_url(game),
        "coverFile": cover_url(game).and_then(|url| covers::file(&cloud::COVERS, &url))
            .map(|path| path.to_string_lossy().into_owned()),
        "letter": library::initial(&game.name).to_string(),
        "monogram": library::monogram(&game.name),
        "hue": library::hue(&game.name),
    })).collect())
}

/// The positions in `names_json` (a JSON array of names) that match
/// `query`, best first; every position for an empty query. Release the
/// result with `pw_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_library_search(names_json: *const c_char, query: *const c_char) -> *mut c_char {
    let names: Vec<String> = unsafe { read_string(names_json) }
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let query = unsafe { read_string(query) }.unwrap_or_default();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    json_pointer(json!(library::library_view(&names, &query)))
}

/// The position in `names_json` (a JSON array of names in letter order) of
/// the first name of the next (`direction` 1) or previous (-1) letter after
/// `position`; `position` when there is none.
///
/// # Safety
/// `names_json` must be a valid C string, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_library_letter_jump(names_json: *const c_char, position: usize, direction: i32) -> usize {
    let names: Vec<String> = unsafe { read_string(names_json) }
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let view: Vec<usize> = (0..names.len()).collect();
    library::letter_jump(&names, &view, position, direction as isize)
}

// MARK: - Lifecycle

#[unsafe(no_mangle)]
pub extern "C" fn pw_core_version() -> *const c_char {
    c"0.1.0".as_ptr()
}

/// Points the shared session and cache code at the app's state directory:
/// the session file, with the other state files and caches kept beside it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_init(session_path: *const c_char) -> i32 {
    let Some(path) = (unsafe { read_string(session_path) }) else { return -1 };
    unsafe { std::env::set_var("ALLY_SESSION_FILE", path) };
    0
}

/// Moves the state an older build kept in `old_dir` next to the session file
/// given to `pw_init`, once. Returns how many files could not be read and
/// stayed in `old_dir`, or -1 when nothing could be moved.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_migrate_state(old_dir: *const c_char) -> i32 {
    let Some(old_dir) = (unsafe { read_string(old_dir) }) else { return -1 };
    match session_store::migrate_from(std::path::Path::new(&old_dir)) {
        Ok(migration) => i32::try_from(migration.kept.len()).unwrap_or(i32::MAX),
        Err(_) => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_free_string(pointer: *mut c_char) {
    if !pointer.is_null() {
        drop(unsafe { CString::from_raw(pointer) });
    }
}

// MARK: - Account

/// Restores a saved refresh token and emits `account` or `signedOut`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_restore(callback: Emit) {
    thread::spawn(move || match xbox::restore_sign_in() {
        Ok(Some(account)) => {
            *lock(account_slot()) = Some(Arc::new(account));
            emit_event(callback, json!({ "event": "account" }));
        }
        Ok(None) => emit_event(callback, json!({ "event": "signedOut" })),
        Err(message) => emit_error(callback, message),
    });
}

/// Starts the Microsoft device-code flow. Emits `device`, then `account` and
/// `done`, or `error` and `done`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_sign_in(callback: Emit) {
    let mut slot = lock(sign_in_slot());
    if slot.is_some() {
        drop(slot);
        emit_error(callback, "Sign-in already in progress");
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    *slot = Some(cancel.clone());
    drop(slot);

    thread::spawn(move || {
        let result = (|| {
            let client = xbox::client()?;
            let client_id = xbox::public_client_id();
            let device = xbox::begin_sign_in(&client, &client_id)?;
            let (url, prefilled) = device.verification_link();
            let code = device.user_code.clone();
            emit_event(callback, json!({
                "event": "device", "url": url.to_string(), "code": code, "prefilled": prefilled,
            }));
            let account = xbox::finish_sign_in(client, client_id, device, &cancel)?;
            *lock(account_slot()) = Some(Arc::new(account));
            Ok::<(), String>(())
        })();
        *lock(sign_in_slot()) = None;
        match result {
            Ok(()) => {
                emit_event(callback, json!({ "event": "account" }));
                emit_event(callback, json!({ "event": "done" }));
            }
            Err(message) => {
                emit_error(callback, message);
                emit_event(callback, json!({ "event": "done" }));
            }
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_cancel_sign_in() {
    if let Some(cancel) = lock(sign_in_slot()).as_ref() {
        cancel.store(true, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_sign_out(callback: Emit) {
    if let Some(cancel) = lock(sign_in_slot()).as_ref() {
        cancel.store(true, Ordering::Relaxed);
    }
    if let Some(cancel) = lock(stream_cancel_slot()).as_ref() {
        cancel.store(true, Ordering::Relaxed);
    }
    pw_stop();
    // A catalog still fetching covers must not bring the old account's games back.
    retire_cloud_requests(&CLOUD_REQUEST);
    *lock(account_slot()) = None;
    match session_store::clear() {
        Ok(()) => emit_event(callback, json!({ "event": "signedOut" })),
        Err(error) => emit_error(callback, format!("Could not sign out: {error}")),
    }
}

// MARK: - Catalogs

#[unsafe(no_mangle)]
pub extern "C" fn pw_consoles(callback: Emit) {
    let Some(account) = current_account() else {
        emit_error(callback, "Not signed in");
        return;
    };
    thread::spawn(move || match account.consoles() {
        Ok(consoles) => {
            let list: Vec<_> = consoles.iter().map(console_json).collect();
            emit_event(callback, json!({ "event": "consoles", "consoles": list }));
            emit_event(callback, json!({ "event": "done" }));
        }
        Err(message) => {
            emit_error(callback, message);
            emit_event(callback, json!({ "event": "done" }));
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_cloud_catalog(callback: Emit) {
    let Some(account) = current_account() else {
        emit_error(callback, "Not signed in");
        return;
    };
    let request = retire_cloud_requests(&CLOUD_REQUEST);
    thread::spawn(move || {
        let cached = cloud::cached_catalog(&account);
        if let Some(games) = &cached {
            emit_event(callback, json!({ "event": "cloud", "cached": true, "games": games_json(games) }));
        }
        let fresh = match cloud::catalog(&account) {
            Ok(games) => {
                emit_event(callback, json!({ "event": "cloud", "cached": false, "games": games_json(&games) }));
                Some(games)
            }
            Err(message) => { emit_error(callback, message); None }
        };
        emit_event(callback, json!({ "event": "done" }));
        // Covers land on disk, and the list goes out again as they come.
        let is_cached = fresh.is_none();
        let games = fresh.or(cached).unwrap_or_default();
        let urls: Vec<String> = games.iter().filter_map(cover_url).collect();
        let urls: Vec<&str> = urls.iter().map(String::as_str).collect();
        let resend = || if is_latest(&CLOUD_REQUEST, request) {
            emit_event(callback, json!({ "event": "cloud", "cached": is_cached, "games": games_json(&games) }));
        };
        cloud::fetch_covers(&urls, resend);
        // Covers an older request fetched meanwhile are on disk too.
        resend();
    });
}

// MARK: - Streaming

/// `bitrate_kbps`: what the session's offer asks for, 0 for nothing (a cloud stream).
fn ready_event(config: &xbox::SessionConfig, session: u64, bitrate_kbps: u32) -> Value {
    json!({
        "event": "ready",
        "session": session,
        "iceServers": config.ice_servers(),
        "heartbeatMs": config.heartbeat.as_millis() as u64,
        "bitrateKbps": bitrate_kbps,
    })
}

/// `cloud`: the stream is from the cloud, which asks for no bitrate.
fn start_stream(callback: Emit, cloud: bool, mut prepare: impl FnMut(Emit, Arc<AtomicBool>) -> Result<(xbox::Streaming, String, xbox::SessionConfig), String> + Send + 'static) {
    if lock(active_slot()).is_some() {
        emit_error(callback, "A stream is already active");
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    *lock(stream_cancel_slot()) = Some(cancel.clone());
    thread::spawn(move || {
        let result = prepare(callback, cancel.clone());
        match result {
            Ok((streaming, path, config)) => {
                // Installed before `ready`, so the SDP and ICE calls it starts find the session.
                let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
                *lock(active_slot()) = Some(Active {
                    streaming: streaming.clone(), path: path.clone(), cancel: cancel.clone(),
                    session, ice: xbox::IceGate::default(),
                });
                let bitrate = session_store::load_preferences().xbox_bitrate_kbps(cloud).unwrap_or(0);
                emit_event(callback, ready_event(&config, session, bitrate));
                let mut heartbeat = xbox::Heartbeat::new(config.heartbeat);
                thread::spawn(move || {
                    while !cancel.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(250));
                        if cancel.load(Ordering::Relaxed) { break; }
                        if heartbeat.due(Instant::now()) && streaming.keepalive(&path).is_err() { break; }
                    }
                });
                emit_event(callback, json!({ "event": "done" }));
            }
            Err(message) => {
                *lock(stream_cancel_slot()) = None;
                emit_error(callback, message);
                emit_event(callback, json!({ "event": "done" }));
            }
        }
    });
}

/// Reserve and provision by index into the console list.
#[unsafe(no_mangle)]
pub extern "C" fn pw_stream_home(callback: Emit, console_index: usize, height: u32) {
    let Some(account) = current_account() else {
        emit_error(callback, "Not signed in");
        return;
    };
    start_stream(callback, false, move |emit, cancel| {
        let stream = account.home()?;
        let consoles = stream.consoles()?;
        let console = consoles.get(console_index).ok_or("Console not found")?;
        emit_event(emit, json!({ "event": "status", "message": "Starting Remote Play…" }));
        let path = stream.reserve(console, resolution(height))?;
        emit_event(emit, json!({ "event": "status", "message": "Waiting for the console…" }));
        let mut stream = stream;
        let config = stream.provision(&path, &cancel, |message| {
            emit_event(emit, json!({ "event": "status", "message": message }));
        })?;
        Ok((stream, path, config))
    });
}

/// Reserve and provision the cloud game with this ID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stream_cloud(callback: Emit, game_id: *const c_char, height: u32) {
    let Some(account) = current_account() else {
        emit_error(callback, "Not signed in");
        return;
    };
    let Some(game_id) = (unsafe { read_string(game_id) }) else {
        emit_error(callback, "Game not found");
        return;
    };
    start_stream(callback, true, move |emit, cancel| {
        emit_event(emit, json!({ "event": "status", "message": "Loading Xbox Cloud catalog…" }));
        let games = cloud::catalog(&account)?;
        let game = games.iter().find(|game| game.id == game_id).ok_or("Game not found")?;
        let (stream, _market) = cloud::connect(&account)?;
        emit_event(emit, json!({ "event": "status", "message": "Starting the game…" }));
        let path = cloud::reserve(&stream, game, resolution(height))?;
        let mut stream = stream;
        let config = stream.provision(&path, &cancel, |message| {
            emit_event(emit, json!({ "event": "status", "message": message }));
        })?;
        Ok((stream, path, config))
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_stop() {
    if let Some(cancel) = lock(stream_cancel_slot()).take() {
        cancel.store(true, Ordering::Relaxed);
    }
    if let Some(active) = lock(active_slot()).take() {
        active.cancel.store(true, Ordering::Relaxed);
        active.streaming.stop(&active.path);
    }
}

// MARK: - SDP / ICE

fn result_string(result: Result<Value, String>) -> *mut c_char {
    json_pointer(match result {
        Ok(value) => json!({ "ok": true, "value": value }),
        Err(message) => json!({ "ok": false, "error": message }),
    })
}

/// Exchange the local offer for the console's answer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_sdp(offer: *const c_char) -> *mut c_char {
    let Some(offer) = (unsafe { read_string(offer) }) else {
        return result_string(Err("Invalid SDP".into()));
    };
    let Some((stream, path)) = active_stream() else {
        return result_string(Err("No active stream".into()));
    };
    match stream.sdp(&path, &offer) {
        Ok(answer) => json_pointer(answer_json(&answer, session_store::load_preferences())),
        Err(message) => result_string(Err(message)),
    }
}

/// The answer to apply, and for the journal the streams the console sent.
fn answer_json(answer: &str, prefs: session_store::Preferences) -> Value {
    json!({ "ok": true, "sdp": prefs.xbox_answer(answer), "consoleStreams": sdp::media_streams(answer) })
}

/// 1 when Xbox audio waits for its video (the shared preference).
#[unsafe(no_mangle)]
pub extern "C" fn pw_audio_video_sync() -> i32 {
    session_store::load_preferences().audio_video_sync as i32
}

/// Saves the preference; 0 on success.
#[unsafe(no_mangle)]
pub extern "C" fn pw_set_audio_video_sync(on: i32) -> i32 {
    let mut prefs = session_store::load_preferences();
    prefs.audio_video_sync = on != 0;
    session_store::save_preferences(prefs).map_or(-1, |()| 0)
}

/// Steps the session's ICE gate; when it opens, sends the local candidates
/// and returns the console's: `{"ok":true,"candidates":[…]}`. `{"ok":true}`
/// alone means it is not time yet.
fn ice_step(session: u64, step: impl FnOnce(&mut xbox::IceGate) -> Option<Value>) -> *mut c_char {
    // The gate and the session it belongs to, under one lock.
    let (ready, stream, path) = match lock(active_slot()).as_mut() {
        Some(active) => (step_gate(&mut active.ice, active.session, session, step),
            active.streaming.clone(), active.path.clone()),
        None => return result_string(Err("No active stream".into())),
    };
    let Some(local) = ready else { return json_pointer(json!({ "ok": true })) };
    match stream.ice(&path, local) {
        Ok(reply) => json_pointer(json!({ "ok": true, "candidates": reply })),
        Err(message) => result_string(Err(message)),
    }
}

/// Steps the gate of the `current` session; a call from another session
/// changes nothing.
fn step_gate(gate: &mut xbox::IceGate, current: u64, session: u64,
             step: impl FnOnce(&mut xbox::IceGate) -> Option<Value>) -> Option<Value> {
    if current == session { step(gate) } else { None }
}

/// The console's answer is set.
#[unsafe(no_mangle)]
pub extern "C" fn pw_ice_answer_set(session: u64) -> *mut c_char {
    ice_step(session, xbox::IceGate::answer_set)
}

/// Local gathering is complete (`[{candidate,sdpMid,sdpMLineIndex}]`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_ice_gathered(session: u64, candidates: *const c_char) -> *mut c_char {
    let Some(text) = (unsafe { read_string(candidates) }) else {
        return result_string(Err("Invalid ICE payload".into()));
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return result_string(Err("Invalid ICE JSON".into()));
    };
    ice_step(session, |gate| gate.gathered(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_keepalive() {
    if let Some((stream, path)) = active_stream() {
        let _ = stream.keepalive(&path);
    }
}

// MARK: - Frame pacing

/// The frame rate an Xbox streams at.
#[unsafe(no_mangle)]
pub extern "C" fn pw_xbox_fps() -> u32 {
    pacing::XBOX_FPS
}

/// Decoded frames that may wait for the screen.
#[unsafe(no_mangle)]
pub extern "C" fn pw_pacing_queue_limit() -> u32 {
    pacing::QUEUE_LIMIT as u32
}

/// 1 when the shared preference is Smoothest, 0 for the lowest latency.
#[unsafe(no_mangle)]
pub extern "C" fn pw_frame_pacing() -> i32 {
    (session_store::load_preferences().frame_pacing == pacing::FramePacing::Smoothest) as i32
}

/// Saves the preference; 0 on success.
#[unsafe(no_mangle)]
pub extern "C" fn pw_set_frame_pacing(smoothest: i32) -> i32 {
    let frame_pacing = if smoothest != 0 { pacing::FramePacing::Smoothest } else { pacing::FramePacing::LowestLatency };
    let mut prefs = session_store::load_preferences();
    prefs.frame_pacing = frame_pacing;
    session_store::save_preferences(prefs).map_or(-1, |()| 0)
}

/// A refresh with `queued` frames waiting, the oldest for `waited_ms`: writes how many old ones to drop
/// and returns 1 when the next one is shown.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_pacing_tick(queued: u32, smoothest: i32, stream_fps: f64, display_hz: f64,
                                        waited_ms: f64, drop: *mut u32) -> i32 {
    let pacing = if smoothest != 0 { pacing::FramePacing::Smoothest } else { pacing::FramePacing::LowestLatency };
    let tick = pacing::tick(queued as usize, pacing, stream_fps, display_hz, waited_ms);
    if !drop.is_null() { unsafe { *drop = tick.drop as u32 }; }
    tick.show as i32
}

/// 1 when `gap_ms` without a new frame is a stall at `stream_fps`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_is_stall(gap_ms: f64, stream_fps: f64) -> i32 {
    pacing::is_stall(gap_ms, stream_fps) as i32
}

#[repr(C)]
pub struct pw_interpolation_timing {
    pub real: f64,
    pub midpoint: f64,
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_interpolation_source_fps() -> u32 {
    pacing::INTERPOLATION_SOURCE_FPS
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_interpolation_refresh_supported(source_fps: u32, display_hz: f64) -> bool {
    pacing::interpolation_refresh_supported(source_fps, display_hz)
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_interpolation_times(received: f64, previous_received: f64, previous_display: f64,
                                         source_fps: u32, fast_refresh: i32) -> pw_interpolation_timing {
    let (real, midpoint) = pacing::interpolation_times(received, previous_received, previous_display, source_fps, fast_refresh != 0);
    pw_interpolation_timing { real, midpoint }
}

// MARK: - Wire helpers

/// The data channels (`[{label, protocol}]`) of an Xbox stream.
#[unsafe(no_mangle)]
pub extern "C" fn pw_xbox_channels() -> *mut c_char {
    json_pointer(json!(xbox::DATA_CHANNELS.iter()
        .map(|(label, protocol)| json!({ "label": label, "protocol": protocol })).collect::<Vec<_>>()))
}

/// 1 when an H.264 profile-level-id is the Baseline profile the console sends.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_is_h264_baseline(profile_level_id: *const c_char) -> i32 {
    unsafe { read_string(profile_level_id) }.is_some_and(|id| xbox::is_h264_baseline(&id)) as i32
}

/// `b=AS`/abs-capture-time munging. Returns `{"sdp": "...", "captureExtension": n}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_munge_offer(text: *const c_char, bitrate: u32, capture: bool) -> *mut c_char {
    let Some(text) = (unsafe { read_string(text) }) else { return std::ptr::null_mut() };
    // 0 asks for no bitrate, as a cloud stream does.
    let (sdp, extension) = sdp::munge_offer(&text, (bitrate > 0).then_some(bitrate), capture);
    json_pointer(json!({ "sdp": sdp, "captureExtension": extension }))
}

/// Handshake messages as `[{"label": "control", "json": "..."}]`.
#[unsafe(no_mangle)]
pub extern "C" fn pw_handshake(width: u32, height: u32) -> *mut c_char {
    let messages: Vec<_> = handshake::messages(width, height)
        .into_iter()
        .map(|(label, value)| json!({ "label": label, "json": value.to_string() }))
        .collect();
    json_pointer(json!({
        "open": handshake::open_message().to_string(),
        "messages": messages,
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_is_handshake_ack(text: *const c_char) -> i32 {
    match unsafe { read_string(text) } {
        Some(text) if handshake::is_ack(&text) => 1,
        _ => 0,
    }
}

/// How often an Xbox stream sends the pad state, in ms: `requested` (a lab
/// run's) from 1 to 16, else the core's interval.
#[unsafe(no_mangle)]
pub extern "C" fn pw_input_interval_ms(requested: u32) -> u32 {
    wire::input_interval_ms(requested)
}

/// The least gap between two input packets, in ms.
#[unsafe(no_mangle)]
pub extern "C" fn pw_input_min_gap_ms() -> f64 {
    wire::INPUT_MIN_GAP_MS
}

/// Write the 38-byte input packet into `out`. Returns the required length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_input_packet(
    sequence: u32, time: f64, buttons: u16,
    lx: i16, ly: i16, rx: i16, ry: i16, lt: u16, rt: u16,
    out: *mut u8, capacity: usize,
) -> usize {
    let packet = wire::input_packet(sequence, time, buttons, [lx, ly, rx, ry], lt, rt);
    if out.is_null() || capacity < packet.len() {
        return packet.len();
    }
    unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), out, packet.len()) };
    packet.len()
}

/// Write the 15-byte channel-open packet into `out`. Returns the required length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_connect_packet(start_time: f64, out: *mut u8, capacity: usize) -> usize {
    let packet = wire::connect_packet(start_time);
    if out.is_null() || capacity < packet.len() {
        return packet.len();
    }
    unsafe { std::ptr::copy_nonoverlapping(packet.as_ptr(), out, packet.len()) };
    packet.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_goes_out_with_the_audio_on_its_own() {
        let answer = "m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=msid:s a\r\nm=video 9 UDP/TLS/RTP/SAVPF 102\r\na=msid:s v";
        let reply = answer_json(answer, session_store::Preferences::default());
        assert_eq!(reply["consoleStreams"], "audio:s video:s");
        assert_eq!(sdp::media_streams(reply["sdp"].as_str().unwrap()), "audio:playwake-audio video:s");
    }

    #[test]
    fn ready_lists_the_ice_servers() {
        let config = xbox::SessionConfig { heartbeat: Duration::from_secs(20), stun: Some("stun://stun.example.org:3478".into()) };
        assert_eq!(ready_event(&config, 7, 0),
            json!({"event":"ready","session":7,"iceServers":["stun:stun.example.org:3478"],"heartbeatMs":20000,
                   "bitrateKbps":0}));
    }

    #[test]
    fn a_replaced_sessions_ice_calls_leave_the_gate_alone() {
        let mut gate = xbox::IceGate::default();
        assert_eq!(step_gate(&mut gate, 2, 1, |gate| gate.gathered(json!(["old"]))), None);
        assert_eq!(step_gate(&mut gate, 2, 1, xbox::IceGate::answer_set), None);
        assert_eq!(step_gate(&mut gate, 2, 2, |gate| gate.gathered(json!(["new"]))), None);
        assert_eq!(step_gate(&mut gate, 2, 2, xbox::IceGate::answer_set), Some(json!(["new"])));
    }

    fn game(name: &str) -> cloud::Game {
        cloud::Game { id: format!("id-{name}"), name: name.into(), cover: None }
    }

    #[test]
    fn the_catalog_goes_out_in_letter_order_with_its_placeholder() {
        let mut zork = game("Zork");
        zork.cover = Some("https://store-images.s-microsoft.com/zork".into());
        // A quoted title sorts last by its characters, but is filed under its letter.
        let games = games_json(&[zork, game("“Quake”"), game("7 Days to Die"), game("apex"), game("No Man's Sky")]);
        let names: Vec<&str> = games.as_array().unwrap().iter().map(|game| game["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["7 Days to Die", "apex", "No Man's Sky", "“Quake”", "Zork"]);
        assert_eq!(games[4]["id"], "id-Zork");
        assert_eq!(games[4]["cover"], "https://store-images.s-microsoft.com/zork");
        assert!(games[3]["cover"].is_null());
        assert_eq!(games[0]["letter"], "#");
        assert_eq!(games[2]["letter"], "N");
        assert_eq!(games[2]["monogram"], "NM");
        assert_eq!(games[2]["hue"], library::hue("No Man's Sky"));
    }

    #[test]
    fn only_the_latest_catalog_request_is_latest() {
        let requests = std::sync::atomic::AtomicU64::new(0);
        let older = retire_cloud_requests(&requests);
        let newer = retire_cloud_requests(&requests);
        assert!(!is_latest(&requests, older));
        assert!(is_latest(&requests, newer));
        retire_cloud_requests(&requests);
        assert!(!is_latest(&requests, newer), "a sign-out retires the newest request too");
    }

    #[test]
    fn a_cloud_cover_is_sized_for_the_phone_in_its_own_proportions() {
        let mut square = game("Square");
        square.cover = Some("https://store-images.s-microsoft.com/image/apps.1?w=144&h=144".into());
        let games = games_json(&[square]);
        assert_eq!(games[0]["cover"], "https://store-images.s-microsoft.com/image/apps.1?w=360&h=360");
    }

    #[test]
    fn the_search_answers_positions_best_first() {
        let names = c"[\"Balatro\",\"No Man's Sky\",\"Diablo IV\",\"HxAxLxO\",\"Halo\"]";
        let search = |query: &std::ffi::CStr| {
            let answer = unsafe { pw_library_search(names.as_ptr(), query.as_ptr()) };
            let text = unsafe { CStr::from_ptr(answer) }.to_str().unwrap().to_owned();
            pw_free_string(answer);
            text
        };
        assert_eq!(search(c"nms"), "[1]");
        // Both match; the closer match comes first, whatever the input order.
        assert_eq!(search(c"halo"), "[4,3]");
        assert_eq!(search(c""), "[0,1,2,3,4]");
        assert_eq!(search(c"zzz"), "[]");
    }

    #[test]
    fn a_letter_jump_lands_on_the_first_name_of_the_next_or_previous_letter() {
        let names = c"[\"Avowed\",\"Alan Wake\",\"Balatro\",\"Bayonetta\",\"Celeste\"]";
        let jump = |position, direction| unsafe { pw_library_letter_jump(names.as_ptr(), position, direction) };
        assert_eq!(jump(1, 1), 2);
        assert_eq!(jump(3, 1), 4);
        assert_eq!(jump(4, 1), 4, "no letter after the last");
        assert_eq!(jump(3, -1), 0);
        assert_eq!(jump(4, -1), 2);
        assert_eq!(jump(9, 1), 9, "a position past the names stays");
    }
}
