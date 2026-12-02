mod deck;
mod input;
mod lsfg;
mod media;

use playwake_core::{cloud, covers, device, gamestream::{self, LaunchError}, journal, library, pc, retry, session_store, shortcuts, stream_menu, xbox};

use deck::{Action, Key, Menu, Tab};
use session_store::{Language, Preferences};
use gpui_kit::*;
use qrcode::{Color, QrCode};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread, time::{Duration, Instant}};

enum Event {
    Device(DevicePrompt),
    Account { xbox: Arc<xbox::Xbox> },
    SignInEnded(xbox::Result<()>),
    Stream(media::StreamEvent),
    StreamEnded(Result<(), LaunchError>),
    Preview(media::PreviewEvent),
    PreviewEnded(xbox::Result<()>),
    Menu(Key),
    Consoles(Arc<xbox::Xbox>, xbox::Result<Vec<xbox::Console>>, bool),
    CachedCloudCatalog(Arc<xbox::Xbox>, Vec<cloud::Game>),
    CloudCatalog(Arc<xbox::Xbox>, xbox::Result<Vec<cloud::Game>>),
    /// More covers are on disk.
    Covers,
    /// A fetch of covers has ended.
    CoversDone,
    PcCatalog(pc::Result<pc::Catalog>),
    PcPaired(pc::Unpaired, pc::Result<()>),
    /// A PC was added by its address, or the app it ran was quit.
    PcChanged(pc::Result<()>),
    /// Time to try again a PC stream that broke off.
    RetryStream(Instant),
}


/// A catalog in the order of its names, for the library and its letters.
fn by_name<T>(mut items: Vec<T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    items.sort_by_cached_key(|item| deck::library_order(name(item)));
    items
}

/// The game and the app to ask about ending when the PC refused to end the
/// app `other` for the stream's game. Trying again instead could confirm
/// the end on a Vibeshine PC without the user.
fn replace_asked(other: Option<u32>, cancelled: bool, target: Option<&media::Target>, catalog: &pc::Catalog)
    -> Option<(pc::Game, pc::Game)>
{
    let (Some(app), false, Some(media::Target::Pc(game))) = (other, cancelled, target) else { return None };
    Some((game.clone().asking_again(), catalog.running_app(game, app)))
}

/// A PC tab dialog in front of the menu.
enum PcDialog {
    /// Asks before quitting the app, which can lose unsaved progress. It
    /// opens with X or a tap, so A answers it at once.
    Quit(pc::Game),
    /// Asks before closing Playwake. It opens with B, so A answers it at once.
    Exit,
    /// The address typed for a PC that the search does not find.
    Address(String),
    Edit { id: String, name: String, address: String, address_focus: bool },
    Forget { id: String, name: String },
}

struct DevicePrompt {
    url: String,
    code: String,
    prefilled: bool,
    qr: Option<Arc<QrCode>>,
}

fn login_qr(qr: Arc<QrCode>, module: Pixels) -> impl IntoElement {
    let quiet_zone = 4;
    let side = module * (qr.width() + quiet_zone * 2) as f32;
    canvas(|_, _, _| (), move |bounds, (), window, _| {
        window.paint_quad(fill(bounds, rgb(0xffffff)));
        for y in 0..qr.width() {
            for x in 0..qr.width() {
                if qr[(x, y)] == Color::Dark {
                    let origin = bounds.origin
                        + point(module * (x + quiet_zone) as f32, module * (y + quiet_zone) as f32);
                    window.paint_quad(fill(Bounds { origin, size: size(module, module) }, rgb(0x000000)));
                }
            }
        }
    }).w(side).h(side).flex_none()
}

struct RemotePlay {
    tx: mpsc::Sender<Event>,
    account: Option<Arc<xbox::Xbox>>,
    consoles: Vec<xbox::Console>,
    sign_in: Option<Arc<AtomicBool>>,
    stream: Option<Arc<AtomicBool>>,
    stream_commands: Option<mpsc::Sender<media::StreamCommand>>,
    overlay_open: bool,
    overlay_index: usize,
    restore_windowed: bool,
    prefs: Preferences,
    shortcut_edit: Option<shortcuts::Action>,
    /// What LSFG lacks on this device; it stays off until that is installed.
    lsfg_missing: Option<lsfg::Missing>,
    menu: Menu,
    menu_player: Option<media::Player>,
    keyboard_focus: FocusHandle,
    /// The library grid's scroll, and the row it was last scrolled to.
    library_scroll: ScrollHandle,
    /// The library, selected position and shelf the grid last scrolled to.
    library_scrolled: std::cell::Cell<Option<(&'static str, usize, usize)>>,
    /// Fetches of covers under way; their tiles pulse until the covers come.
    covers_loading: u32,
    active_target: Option<media::Target>,
    preview: Option<Preview>,
    cloud_catalog: Option<Vec<cloud::Game>>,
    cloud_refreshed_at: Option<Instant>,
    cloud_loading: bool,
    cloud_error: Option<String>,
    pc_catalog: pc::Catalog,
    pc_loading: bool,
    pc_refresh_again: bool,
    pc_error: Option<String>,
    /// The PC being paired and the PIN to enter on it.
    pc_pairing: Option<(pc::Unpaired, String)>,
    /// The game the user chose and the app its start would end on the PC.
    pc_replace: Option<(pc::Game, pc::Game, deck::Confirm)>,
    pc_dialog: Option<PcDialog>,
    reconnect: bool,
    /// A PC stream that broke off, waiting to be started again.
    retry: Option<(Instant, pc::Game)>,
    /// Tries made since a stream last played for STREAM_STABLE.
    retries: u32,
    video_ready: bool,
    /// When the current stream first showed video.
    video_at: Option<Instant>,
    refreshing: bool,
    device: Option<DevicePrompt>,
    status: String,
}

struct Preview {
    cancel: Arc<AtomicBool>,
    prefs: Preferences,
    ready: bool,
    compare: bool,
}

impl Drop for RemotePlay {
    fn drop(&mut self) {
        if let Some(cancel) = &self.sign_in { cancel.store(true, Ordering::Relaxed); }
        if let Some(cancel) = &self.stream { cancel.store(true, Ordering::Relaxed); }
        if let Some(preview) = &self.preview { preview.cancel.store(true, Ordering::Relaxed); }
    }
}

fn x11_window(window: &Window) -> Option<media::VideoWindow> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let xid = match handle.as_raw() {
        RawWindowHandle::Xcb(handle) => u64::from(handle.window.get()),
        RawWindowHandle::Xlib(handle) => handle.window,
        _ => return None,
    };
    Some(media::VideoWindow { xid })
}

impl RemotePlay {
    fn start_login(&mut self) {
        if self.sign_in.is_some() || self.stream.is_some() { return; }
        let cancel = Arc::new(AtomicBool::new(false));
        self.sign_in = Some(cancel.clone());
        self.device = None;
        self.status = "Requesting Microsoft sign-in…".into();
        journal::record("sign_in_started", json!({}));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = (|| {
                let client = xbox::client()?;
                let client_id = xbox::public_client_id();
                let device = xbox::begin_sign_in(&client, &client_id)?;
                let (url, prefilled) = device.verification_link();
                journal::record("sign_in_waiting_for_confirmation", json!({"prefilled": prefilled}));
                let _ = tx.send(Event::Device(DevicePrompt {
                    qr: QrCode::new(url.as_str()).ok().map(Arc::new),
                    url: url.to_string(),
                    code: device.user_code.clone(),
                    prefilled,
                }));
                let xbox = Arc::new(xbox::finish_sign_in(client, client_id, device, &cancel)?);
                let _ = tx.send(Event::Account { xbox });
                Ok(())
            })();
            let _ = tx.send(Event::SignInEnded(result));
        });
    }

    fn start_stream(&mut self, target: media::Target, window: &mut Window) {
        if self.stream.is_some() || self.preview.is_some() || self.sign_in.is_some() || self.retry.is_some() { return; }
        let recovering = self.retries > 0;
        let account = self.account.clone();
        if account.is_none() && !matches!(&target, media::Target::Pc(_)) { return; }
        let native_window = x11_window(window);
        let streaming_tab = match &target {
            media::Target::Home(_) => Tab::Xbox,
            media::Target::Cloud(_) => Tab::Cloud,
            media::Target::Pc(_) => Tab::Pc,
        };
        self.active_target = Some(target.clone());
        self.video_ready = false;
        self.video_at = None;
        self.menu.select_tab(streaming_tab);
        self.restore_windowed = native_window.is_some() && !window.is_fullscreen();
        if self.restore_windowed { window.toggle_fullscreen(); }
        let cancel = Arc::new(AtomicBool::new(false));
        self.stream = Some(cancel.clone());
        if !recovering {
            let t = deck::Text(self.prefs.russian());
            self.status = if streaming_tab == Tab::Pc { t.t("Подключение к ПК…", "Connecting to PC…") }
                else { t.t("Подключение к Xbox…", "Connecting to Xbox…") }.into();
        }
        let tx = self.tx.clone();
        let resolution = self.resolution();
        let mut prefs = self.prefs;
        if native_window.is_none() { prefs.lsfg_enabled = false; }
        let run = media::Run::Interactive(prefs);
        let (controls, rx) = mpsc::channel();
        self.stream_commands = Some(controls);
        thread::spawn(move || {
            let notify = |event| { let _ = tx.send(Event::Stream(event)); };
            let result = match (target, account) {
                (media::Target::Pc(game), _) => media::play_pc(game, native_window, cancel, prefs, recovering, rx, notify),
                (target, Some(account)) => media::play(account, target, resolution, native_window, cancel, run, Some(rx), notify)
                    .map_err(LaunchError::from),
                (_, None) => Ok(()),
            };
            let _ = tx.send(Event::StreamEnded(result));
        });
    }

    fn start_preview(&mut self, prefs: Preferences, window: &Window) {
        if self.stream.is_some() || self.preview.is_some() || self.sign_in.is_some() { return; }
        let Some(window) = x11_window(window) else {
            self.status = deck::Text(self.prefs.russian()).t(
                "Для превью LSFG нужен X11 или XWayland", "LSFG preview needs X11 or XWayland").into();
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.preview = Some(Preview { cancel: cancel.clone(), prefs, ready: false, compare: false });
        self.status.clear();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = media::preview(window, prefs, cancel,
                |event| { let _ = tx.send(Event::Preview(event)); });
            let _ = tx.send(Event::PreviewEnded(result));
        });
    }

    /// Sends what the user typed to the PC being streamed: Steam's on-screen
    /// keyboard or a real one. Returns whether the stream took the keystroke.
    fn type_into_stream(&self, keystroke: &Keystroke) -> bool {
        if self.stream.is_none() || !self.video_ready || self.overlay_open || self.menu.tab != Tab::Pc { return false; }
        let held = keystroke.modifiers;
        if let Some(code) = media::named_key(&keystroke.key) {
            self.control_stream(media::StreamCommand::Key(code));
        } else if !(held.control || held.alt || held.platform) {
            for character in keystroke.key_char.iter().flat_map(|typed| typed.chars()) {
                self.control_stream(media::StreamCommand::Type(character));
            }
        }
        true
    }

    /// Handles settings capture and stream shortcuts when the app window has focus.
    fn shortcut_key(&mut self, event: &KeyDownEvent) -> bool {
        let stroke = &event.keystroke;
        let mods = stroke.modifiers;
        let chord = if mods.control && !mods.alt && !mods.platform && !mods.function {
            match stroke.key.as_str() {
                "period" => shortcuts::Chord::new('.', mods.shift),
                key if key.len() == 1 => shortcuts::Chord::new(key.as_bytes()[0] as char, mods.shift),
                _ => None,
            }
        } else { None };
        if let Some(action) = self.shortcut_edit {
            if !event.is_held {
                if stroke.key == "escape" {
                    self.shortcut_edit = None;
                } else if stroke.key == "delete" || stroke.key == "backspace" {
                    self.save_shortcut(action, None);
                } else if let Some(chord) = chord {
                    self.save_shortcut(action, Some(chord));
                }
            }
            return true;
        }
        if self.stream.is_none() { return false; }
        if let Some(action) = chord.and_then(|chord| self.prefs.stream_shortcuts.action(chord)) {
            if !event.is_held { self.use_shortcut(action); }
            return true;
        }
        if self.overlay_open && stroke.key == "escape" {
            self.use_overlay_item(stream_menu::Item::Resume);
            return true;
        }
        false
    }

    fn save_shortcut(&mut self, action: shortcuts::Action, chord: Option<shortcuts::Chord>) {
        let mut prefs = self.prefs;
        prefs.stream_shortcuts.assign(action, chord);
        if session_store::save_preferences(prefs).is_ok() {
            self.prefs = prefs;
            self.shortcut_edit = None;
        } else {
            self.status = deck::Text(self.prefs.russian()).t("Не удалось сохранить сочетание", "Could not save shortcut").into();
        }
    }

    fn use_shortcut(&mut self, action: shortcuts::Action) {
        use shortcuts::Action;
        use stream_menu::Item;
        if !action.available(self.video_ready)
            || self.stream.as_ref().is_none_or(|cancel| cancel.load(Ordering::Relaxed))
        {
            return;
        }
        match action {
            Action::Menu if self.overlay_open => self.use_overlay_item(Item::Resume),
            Action::Menu => self.control_stream(media::StreamCommand::OpenOverlay),
            Action::End => self.use_overlay_item(Item::End),
            Action::Reconnect => self.use_overlay_item(Item::Reconnect),
            Action::Statistics => self.use_overlay_item(Item::Statistics),
            Action::Guide => self.use_overlay_item(Item::Guide),
        }
    }

    fn control_stream(&self, command: media::StreamCommand) {
        if let Some(controls) = &self.stream_commands { let _ = controls.send(command); }
    }

    fn cancel_pending_retry(&mut self, window: &mut Window) {
        if self.retry.take().is_some() {
            self.retries = 0;
            self.status.clear();
            if std::mem::take(&mut self.restore_windowed) && window.is_fullscreen() { window.toggle_fullscreen(); }
        }
    }

    fn stop_stream(&mut self) {
        if let Some(cancel) = &self.stream { cancel.store(true, Ordering::Relaxed); }
        self.status = "Stopping stream…".into();
    }

    /// The stream menu's items: the worker's own (`native`) or the app's.
    fn overlay_items(&self, native: bool) -> Vec<stream_menu::Item> {
        stream_menu::items(stream_menu::Offers::steam_deck(native, matches!(self.active_target, Some(media::Target::Pc(_)))))
    }

    fn use_overlay_item(&mut self, item: stream_menu::Item) {
        use stream_menu::Item;
        match item {
            Item::Resume => self.control_stream(media::StreamCommand::CloseOverlay),
            Item::Guide => self.control_stream(media::StreamCommand::XboxGuide),
            Item::Statistics => self.control_stream(media::StreamCommand::ToggleDiagnostics),
            Item::Reconnect => { self.reconnect = true; self.stop_stream(); }
            Item::End => self.stop_stream(),
            Item::Mouse => self.control_stream(media::StreamCommand::ToggleMouseMode),
            Item::Touch | Item::Keyboard | Item::Controls => {}
        }
    }

    fn show_account(&mut self, xbox: Arc<xbox::Xbox>) {
        self.status = String::new();
        self.account = Some(xbox);
        self.refresh_consoles(true);
        if self.menu.tab == Tab::Cloud { self.refresh_cloud(); }
    }

    fn refresh_cloud(&mut self) {
        if self.cloud_loading { return; }
        let Some(account) = self.account.clone() else { return; };
        self.cloud_loading = true;
        self.cloud_error = None;
        let read_cache = self.cloud_catalog.is_none();
        let tx = self.tx.clone();
        self.covers_loading += 1;
        thread::spawn(move || {
            let cached = read_cache.then(|| cloud::cached_catalog(&account)).flatten();
            if let Some(games) = &cached {
                let _ = tx.send(Event::CachedCloudCatalog(account.clone(), games.clone()));
            }
            let result = cloud::catalog(&account);
            let games = result.as_ref().ok().cloned().or(cached);
            let _ = tx.send(Event::CloudCatalog(account, result));
            let urls: Vec<&str> = games.iter().flatten().filter_map(|game| game.cover.as_deref()).collect();
            cloud::fetch_covers(&urls, || { let _ = tx.send(Event::Covers); });
            let _ = tx.send(Event::CoversDone);
        });
    }

    fn refresh_pc(&mut self) {
        if self.pc_loading { self.pc_refresh_again = true; return; }
        self.pc_loading = true;
        self.pc_error = None;
        let tx = self.tx.clone();
        self.covers_loading += 1;
        thread::spawn(move || {
            let result = pc::catalog();
            let games = result.as_ref().map(|catalog| catalog.games.clone()).unwrap_or_default();
            let _ = tx.send(Event::PcCatalog(result));
            if !games.is_empty() { pc::fetch_covers(&games, || { let _ = tx.send(Event::Covers); }); }
            let _ = tx.send(Event::CoversDone);
        });
    }

    /// Shows a PIN and waits, off the UI thread, for the user to enter it on the PC.
    fn start_pc_pairing(&mut self, unpaired: pc::Unpaired) {
        if self.pc_pairing.is_some() { return; }
        let pin = gamestream::pin();
        self.pc_pairing = Some((unpaired.clone(), pin.clone()));
        self.pc_error = None;
        journal::record("pc_pairing_started", json!({}));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = pc::pair(&unpaired, &pin);
            let _ = tx.send(Event::PcPaired(unpaired, result));
        });
    }

    /// Runs a change to the PCs off the UI thread, then lists them again.
    fn change_pcs(&mut self, status: &str, change: impl FnOnce() -> pc::Result<()> + Send + 'static) {
        self.pc_error = None;
        self.status = status.into();
        let tx = self.tx.clone();
        thread::spawn(move || { let _ = tx.send(Event::PcChanged(change())); });
    }

    /// Edits the address being typed. Returns whether the keystroke was text.
    /// The position in the library on show of the name at `index` of the
    /// catalog: the same without a search, its place among the matches with one.
    fn view_position(&self, index: usize) -> usize {
        deck::library_names(self).map(|names| deck::library_view(&names, &self.menu.search))
            .and_then(|view| view.iter().position(|&at| at == index)).unwrap_or(index)
    }

    /// Typing goes to the library's search; Steam's keyboard comes up for it.
    fn start_search(&mut self) {
        if !deck::library_names(self).is_some_and(|names| !names.is_empty()) { return; }
        self.menu.searching = true;
        self.menu.focused_tab = None;
        if std::env::var_os("SteamAppId").is_some() {
            let _ = std::process::Command::new("steam").arg("steam://open/keyboard")
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        }
    }

    /// Ends the search, or clears it first; the selection stays on the game
    /// that was selected among the matches.
    fn leave_search(&mut self) {
        let position = self.menu.library_position().map(|position| *position);
        let selected = deck::library_names(self).zip(position)
            .and_then(|(names, position)| deck::library_view(&names, &self.menu.search).get(position).copied());
        if self.menu.search.is_empty() { self.menu.searching = false; } else { self.menu.search.clear(); }
        if let (Some(selected), Some(position)) = (selected, self.menu.library_position()) { *position = selected; }
    }

    /// Ends the search at once, keeping the selected game selected.
    fn close_search(&mut self) {
        if !self.menu.search.is_empty() { self.leave_search(); }
        self.menu.end_search();
    }

    /// The catalog index of the selected game in the library on show.
    fn selected_index(&mut self) -> Option<usize> {
        let position = *self.menu.library_position()?;
        deck::library_names(self).and_then(|names| deck::library_view(&names, &self.menu.search).get(position).copied())
    }

    /// Takes what is typed into the library's search: any letter starts one.
    fn type_into_search(&mut self, keystroke: &Keystroke) -> bool {
        if self.stream.is_some() || self.pc_dialog.is_some() || !deck::library_names(self).is_some_and(|names| !names.is_empty()) {
            return false;
        }
        let held = keystroke.modifiers;
        if held.control || held.alt || held.platform { return false; }
        if keystroke.key == "backspace" {
            if !self.menu.searching { return false; }
            self.menu.search.pop();
        } else {
            let Some(text) = keystroke.key_char.as_deref().filter(|text| !text.chars().any(char::is_control)) else { return false };
            if !self.menu.searching && !text.chars().all(char::is_alphanumeric) { return false; }
            self.menu.searching = true;
            self.menu.search.push_str(text);
        }
        if let Some(position) = self.menu.library_position() { *position = 0; }
        true
    }

    fn type_into_address(&mut self, keystroke: &Keystroke) -> bool {
        match &mut self.pc_dialog {
            Some(PcDialog::Address(address)) =>
                deck::edit_address(address, &keystroke.key, keystroke.key_char.as_deref()),
            Some(PcDialog::Edit { name, address, address_focus, .. }) => {
                if keystroke.key == "tab" { *address_focus = !*address_focus; return true; }
                let text = keystroke.key_char.as_deref();
                if *address_focus { return deck::edit_address(address, &keystroke.key, text); }
                if keystroke.key == "backspace" { name.pop(); return true; }
                if let Some(text) = text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control)) {
                    name.push_str(text);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn edit_pc(&mut self, pc: pc::Pc) {
        self.pc_dialog = Some(PcDialog::Edit {
            id: pc.id().into(),
            address: pc.address().into(),
            name: pc.name,
            address_focus: false,
        });
    }

    /// Takes a step of the open PC dialog; every step closes or replaces it.
    fn pc_step(&mut self, step: deck::PcStep) {
        let t = deck::Text(self.prefs.russian());
        match (step, self.pc_dialog.take()) {
            (deck::PcStep::QuitApp, Some(PcDialog::Quit(game))) =>
                self.change_pcs(t.t("Завершение приложения…", "Quitting the app…"), move || pc::quit(&game)),
            (deck::PcStep::Add, Some(PcDialog::Address(address))) =>
                self.change_pcs(t.t("Проверка адреса…", "Checking the address…"), move || pc::add(&address)),
            (deck::PcStep::Save, Some(PcDialog::Edit { id, name, address, .. })) =>
                self.change_pcs(t.t("Сохранение ПК…", "Saving PC…"), move || pc::edit(&id, Some(&name), Some(&address))),
            (deck::PcStep::ConfirmForget, Some(PcDialog::Edit { id, name, .. })) =>
                self.pc_dialog = Some(PcDialog::Forget { id, name }),
            (deck::PcStep::Forget, Some(PcDialog::Forget { id, .. })) =>
                self.change_pcs(t.t("Удаление ПК…", "Removing PC…"), move || pc::forget(&id)),
            _ => {}
        }
    }

    fn start_menu_input(&mut self) {
        if cfg!(target_os = "linux") {
            let input_events = self.tx.clone();
            self.menu_player = media::menu_input(move |key| { let _ = input_events.send(Event::Menu(key)); }).ok();
        }
    }

    fn resolution(&self) -> xbox::Resolution {
        xbox::Resolution::CHOICES.into_iter().map(|(choice, _)| choice)
            .find(|choice| choice.dimensions().1 == self.prefs.height).unwrap_or_default()
    }

    fn save(&mut self) {
        if session_store::save_preferences(self.prefs).is_err() {
            self.status = deck::Text(self.prefs.russian()).t("Не удалось сохранить настройки", "Could not save settings").into();
        }
    }

    fn refresh_consoles(&mut self, auto_connect: bool) {
        if self.refreshing { return; }
        let Some(account) = self.account.clone() else { return; };
        self.refreshing = true;
        self.status = deck::Text(self.prefs.russian()).t("Обновление консолей…", "Refreshing consoles…").into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let consoles = account.consoles();
            let _ = tx.send(Event::Consoles(account, consoles, auto_connect));
        });
    }

    fn auto_connect(&mut self, window: &mut Window) {
        if self.prefs.auto_connect && self.consoles.len() == 1 {
            let console = self.consoles[0].clone();
            if ["on", "standby", "connectedstandby"].iter().any(|power| console.power.eq_ignore_ascii_case(power)) {
                self.start_stream(media::Target::Home(console), window);
            }
        }
    }

    /// Looks again for what LSFG needs, as the user may have installed it
    /// since, and turns LSFG off while something is missing.
    fn check_lsfg(&mut self) {
        self.lsfg_missing = lsfg::missing();
        if self.lsfg_missing.is_some() { self.prefs.lsfg_enabled = false; }
    }

    fn activate(&mut self, action: Action, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.shortcut_edit.take();
        journal::record("deck_action", json!({"action": format!("{action:?}")}));
        if matches!(action, Action::Settings | Action::Section(_)) { self.check_lsfg(); }
        self.cancel_pending_retry(window);
        let t = deck::Text(self.prefs.russian());
        let save = match action {
            Action::Settings | Action::Home => {
                self.close_search();
                self.menu.select_tab(if action == Action::Settings { Tab::Settings } else { Tab::Xbox });
                false
            }
            Action::Cloud => {
                if self.menu.tab != Tab::Cloud { self.close_search(); }
                self.menu.select_tab(Tab::Cloud);
                if self.cloud_refreshed_at.is_none_or(|time| time.elapsed() >= Duration::from_secs(300)) {
                    self.refresh_cloud();
                }
                false
            }
            Action::Play(index) => {
                if let Some(console) = self.consoles.get(index).cloned() {
                    self.menu.console = index;
                    self.start_stream(media::Target::Home(console), window);
                }
                false
            }
            Action::Pc => {
                if self.menu.tab != Tab::Pc { self.close_search(); }
                self.menu.select_tab(Tab::Pc);
                // The PC's apps change: a host can add games or change their IDs.
                self.refresh_pc();
                false
            }
            Action::PcHost(index) => {
                self.menu.pc = index;
                match self.pc_catalog.pcs.get(index).cloned() {
                    Some(pc::Computer::Paired(pc)) => { self.menu.open_pc(pc.id()); self.refresh_pc(); }
                    Some(pc::Computer::Unpaired(pc)) => self.start_pc_pairing(pc),
                    Some(pc::Computer::Offline(pc)) => self.edit_pc(pc),
                    None => {}
                }
                false
            }
            Action::PcEdit(index) => {
                if let Some(pc::Computer::Paired(pc) | pc::Computer::Offline(pc)) = self.pc_catalog.pcs.get(index).cloned() {
                    self.edit_pc(pc);
                }
                false
            }
            Action::PcAdd => {
                self.menu.pc = self.pc_catalog.pcs.len();
                self.pc_dialog = Some(PcDialog::Address(String::new()));
                false
            }
            Action::PcList => { self.menu.pc_open = None; false }
            Action::PcGame(index) => {
                self.menu.pc_game = self.view_position(index);
                match self.menu.pc_open.as_deref().and_then(|id| self.pc_catalog.choose(id, index)) {
                    Some(pc::Choice::Running(game)) => self.start_stream(media::Target::Pc(game), window),
                    // Ending an app on the PC can cost a running game: ask first.
                    Some(pc::Choice::Replace(game, running)) =>
                        self.pc_replace = Some((game, running, deck::Confirm::opened(Instant::now()))),
                    Some(pc::Choice::Start(game)) => self.start_stream(media::Target::Pc(game), window),
                    None => {}
                }
                false
            }
            Action::PcQuit(index) => {
                self.menu.pc_game = self.view_position(index);
                if let Some(pc::Choice::Running(game)) = self.menu.pc_open.as_deref().and_then(|id| self.pc_catalog.choose(id, index)) {
                    self.pc_dialog = Some(PcDialog::Quit(game));
                }
                false
            }
            Action::VideoTarget => { self.menu.switch_video_target(); false }
            Action::Search => { self.start_search(); false }
            Action::Letter(letter) => {
                let lead = deck::library_lead(self);
                if let Some(names) = deck::library_names(self) {
                    let view = deck::library_view(&names, &self.menu.search);
                    // The letters file All, below the running app's shelf.
                    let found = deck::letter_position(&names, &view[lead.min(view.len())..], letter).map(|at| at + lead);
                    if let (Some(found), Some(position)) = (found, self.menu.library_position()) { *position = found; }
                }
                false
            }
            Action::AskExit => { self.pc_dialog = Some(PcDialog::Exit); false }
            Action::CloudGame(index) => {
                if let Some(game) = self.cloud_catalog.as_ref().and_then(|catalog| catalog.get(index)) {
                    self.menu.cloud_game = self.view_position(index);
                    self.start_stream(media::Target::Cloud(game.clone()), window);
                }
                false
            }
            Action::SignIn => { self.start_login(); false }
            Action::Browser => {
                if let Some(device) = &self.device { cx.open_url(&device.url); }
                false
            }
            Action::Cancel => {
                if self.menu.confirming_sign_out { self.menu.confirming_sign_out = false; }
                else if let Some(cancel) = &self.sign_in { cancel.store(true, Ordering::Relaxed); }
                else if self.stream.is_some() { self.stop_stream(); }
                false
            }
            Action::Section(index) => {
                self.menu.select_section(index);
                false
            }
            Action::RecordShortcut(action) => {
                if editing != Some(action) { self.shortcut_edit = Some(action); }
                false
            }
            Action::Refresh => {
                match self.menu.tab {
                    Tab::Cloud => self.refresh_cloud(),
                    Tab::Pc => self.refresh_pc(),
                    _ => self.refresh_consoles(false),
                }
                false
            }
            Action::SignOut => {
                self.menu.confirming_sign_out = true;
                self.menu.browser_cancel = false;
                false
            }
            Action::ConfirmSignOut => {
                if session_store::clear().is_ok() {
                    self.account = None;
                    self.consoles.clear();
                    self.refreshing = false;
                    self.cloud_catalog = None;
                    self.cloud_refreshed_at = None;
                    self.cloud_loading = false;
                    self.cloud_error = None;
                    self.menu = Menu { pc_available: self.menu.pc_available, ..Menu::default() };
                    self.status.clear();
                    journal::record("signed_out", json!({}));
                } else { self.status = t.t("Не удалось выйти", "Could not sign out").into(); }
                false
            }
            Action::Resolution => {
                let choices = xbox::Resolution::CHOICES;
                let current = choices.iter().position(|(r, _)| *r == self.resolution()).unwrap_or(0);
                self.prefs.height = choices[(current as isize + direction).rem_euclid(choices.len() as isize) as usize].0.dimensions().1;
                journal::record("resolution_selected", json!({"height": self.prefs.height}));
                true
            }
            Action::Bitrate => { self.prefs.bitrate_mbps = session_store::next_xbox_bitrate(self.prefs.bitrate_mbps, direction); true }
            Action::Jitter => { self.prefs.jitter_ms = session_store::next_jitter(self.prefs.jitter_ms, direction); true }
            Action::Upscale => { self.prefs.lanczos_upscale = !self.prefs.lanczos_upscale; true }
            Action::PcBitrate => { self.prefs.pc_bitrate_mbps = session_store::next_pc_bitrate(self.prefs.pc_bitrate_mbps, direction); true }
            Action::PcStreamHeight => {
                let screen = pc::Panel::of(device::current()).height;
                self.prefs.pc_stream_height = session_store::next_pc_stream_height(self.prefs.pc_stream_height, direction, screen);
                true
            }
            Action::PcHdr => { self.prefs.pc_hdr = !self.prefs.pc_hdr; true }
            Action::Lsfg => {
                if !self.prefs.lsfg_enabled {
                    if let Err(error) = lsfg::Runtime::discover() {
                        self.status = error;
                        return;
                    }
                }
                self.prefs.lsfg_enabled = !self.prefs.lsfg_enabled;
                self.status.clear();
                true
            }
            Action::LsfgPerformance => { self.prefs.lsfg_performance = !self.prefs.lsfg_performance; true }
            Action::LsfgFlowScale => {
                self.prefs.lsfg_flow_percent = if self.prefs.lsfg_flow_percent == 75 { 100 } else { 75 };
                true
            }
            Action::LsfgPreview => { self.start_preview(self.prefs, window); false }
            Action::Volume => { self.prefs.volume = (self.prefs.volume as isize + 10 * direction).clamp(0,100) as u32; true }
            Action::Mute => { self.prefs.mute = !self.prefs.mute; true }
            Action::Compact => {
                self.prefs.stats = if self.prefs.stats == session_store::StatsMode::Off {
                    session_store::StatsMode::Compact
                } else {
                    session_store::StatsMode::Off
                };
                true
            }
            Action::AutoConnect => { self.prefs.auto_connect = !self.prefs.auto_connect; true }
            Action::Palette => { self.prefs.xbox_palette = !self.prefs.xbox_palette; true }
            Action::Language => {
                let choices = [Language::System, Language::English, Language::Russian];
                self.prefs.language = choices[(self.prefs.language as isize + direction).rem_euclid(3) as usize];
                true
            }
        };
        if save { self.save(); }
    }

    fn menu_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_edit.is_some() {
            if key == Key::Back { self.shortcut_edit = None; }
            return;
        }
        if self.pc_replace.is_some() {
            match key {
                Key::Accept => {
                    let deliberate = self.pc_replace.as_mut().is_some_and(|(_, _, confirm)| confirm.press(Instant::now()));
                    if let Some((game, running, _)) = self.pc_replace.take_if(|_| deliberate) {
                        self.start_stream(media::Target::Pc(game.ending(&running)), window);
                    }
                }
                Key::Back => self.pc_replace = None,
                _ => {}
            }
            return;
        }
        if let Some(dialog) = &mut self.pc_dialog {
            match deck::pc_dialog_step(dialog, key) {
                Some(deck::PcStep::Exit) => cx.quit(),
                Some(step) => self.pc_step(step),
                None => {}
            }
            return;
        }
        if self.pc_pairing.is_some() {
            // The PC keeps waiting for the PIN; a late success still pairs.
            if key == Key::Back { self.pc_pairing = None; }
            return;
        }
        if let Some(preview) = &mut self.preview {
            match key {
                Key::Accept if preview.ready && !preview.cancel.load(Ordering::Relaxed) => {
                    preview.compare = true;
                    preview.cancel.store(true, Ordering::Relaxed);
                }
                Key::Back => {
                    preview.compare = false;
                    preview.cancel.store(true, Ordering::Relaxed);
                }
                _ => {}
            }
            return;
        }
        if self.stream.is_some() {
            if !self.video_ready && key == Key::Back { self.stop_stream(); }
            return;
        }
        if self.retry.is_some() {
            if key == Key::Back {
                self.cancel_pending_retry(window);
                cx.notify();
            }
            return;
        }
        if self.menu.confirming_sign_out || self.device.is_some() || self.sign_in.is_some() {
            match key {
                Key::Back => self.activate(Action::Cancel, 1, window, cx),
                Key::Accept => {
                    let order = deck::order(self);
                    self.activate(order[usize::from(self.menu.browser_cancel).min(order.len() - 1)], 1, window, cx);
                }
                Key::Up | Key::Down | Key::Left | Key::Right => self.menu.browser_cancel = !self.menu.browser_cancel,
                _ => {}
            }
            return;
        }
        if let Some(names) = deck::library_names(self).map(|names| names.into_iter().map(str::to_owned).collect::<Vec<_>>()) {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            match key {
                Key::Search => { self.start_search(); return; }
                Key::Back if self.menu.searching || !self.menu.search.is_empty() => { self.leave_search(); return; }
                Key::PreviousLetter | Key::NextLetter if self.menu.search.is_empty() => {
                    let view = deck::library_view(&names, "");
                    let direction = if key == Key::NextLetter { 1 } else { -1 };
                    let lead = deck::library_lead(self).min(view.len());
                    if let Some(position) = self.menu.library_position() {
                        // From the running app's shelf, the next letter is All's first.
                        *position = match position.checked_sub(lead) {
                            Some(at) => lead + deck::letter_jump(&names, &view[lead..], at, direction),
                            None if direction > 0 => lead.min(view.len().saturating_sub(1)),
                            None => *position,
                        };
                    }
                    return;
                }
                _ => {}
            }
        }
        let actions = deck::setting_actions(self);
        let order = deck::order(self);
        self.menu.lead = deck::library_lead(self);
        if let Some((action, direction)) = self.menu.navigate(key, &actions, &order) {
            self.activate(action, direction, window, cx);
        }
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        // X11 video and its controls are drawn by the media worker. Presenting
        // another GPUI backing frame during playback can flash black in Gamescope.
        let native_video = (self.stream.is_some() && self.video_ready
            || self.preview.as_ref().is_some_and(|preview| preview.ready)) && x11_window(window).is_some();
        let redraw = !native_video || matches!(&event, Event::StreamEnded(_) | Event::PreviewEnded(_));
        match event {
            Event::Menu(key) => {
                let managed = std::env::var_os("ALLY_GAMESCOPE_CONTROL_DISPLAY").is_some();
                if managed || window.is_window_active() { self.menu_key(key, window, cx); }
            }
            Event::Consoles(account, result, auto_connect) => {
                if self.account.as_ref().is_some_and(|current| Arc::ptr_eq(current, &account)) {
                    self.refreshing = false;
                    match result {
                        Ok(consoles) => {
                            self.consoles = consoles;
                            self.menu.console = self.menu.console.min(self.consoles.len().saturating_sub(1));
                            if self.menu.tab == Tab::Xbox && self.stream.is_none() { self.status.clear(); }
                            journal::record("xbox_discovery_completed", json!({"console_count": self.consoles.len()}));
                            if auto_connect && self.menu.tab == Tab::Xbox { self.auto_connect(window); }
                        }
                        Err(error) if self.menu.tab == Tab::Xbox && self.stream.is_none() => self.status = error,
                        Err(_) => {},
                    }
                }
            }
            Event::CachedCloudCatalog(account, games) => {
                if self.account.as_ref().is_some_and(|current| Arc::ptr_eq(current, &account)) {
                    let games = by_name(games, |game| &game.name);
                    self.menu.cloud_game = self.menu.cloud_game.min(games.len().saturating_sub(1));
                    self.cloud_catalog = Some(games);
                }
            }
            Event::CloudCatalog(account, result) => {
                if self.account.as_ref().is_some_and(|current| Arc::ptr_eq(current, &account)) {
                    self.cloud_loading = false;
                    match result {
                        Ok(games) => {
                            let games = by_name(games, |game| &game.name);
                            let previous = (self.menu.tab == Tab::Cloud).then(|| self.selected_index()).flatten()
                                .or(Some(self.menu.cloud_game))
                                .and_then(|index| self.cloud_catalog.as_ref()?.get(index)).map(|game| game.id.clone());
                            let found = previous.and_then(|id| games.iter().position(|item| item.id == id));
                            self.cloud_catalog = Some(games);
                            let count = deck::library_names(self).map_or(0, |names| deck::library_view(&names, &self.menu.search).len());
                            self.menu.cloud_game = found.map(|index| self.view_position(index))
                                .unwrap_or(self.menu.cloud_game).min(count.saturating_sub(1));
                            self.cloud_refreshed_at = Some(Instant::now());
                        }
                        Err(error) => {
                            journal::record("cloud_catalog_failed", json!({}));
                            self.cloud_error = Some(error);
                        }
                    }
                }
            }
            Event::Covers => {}
            Event::CoversDone => self.covers_loading = self.covers_loading.saturating_sub(1),
            Event::PcCatalog(result) => {
                self.pc_loading = false;
                match result {
                    Ok(catalog) => {
                        let open = self.menu.tab == Tab::Pc && self.menu.pc_open.is_some();
                        let previous = open.then(|| self.selected_index()).flatten()
                            .and_then(|index| self.menu.pc_open.as_deref().and_then(|id| self.pc_catalog.apps(id).get(index).map(|game| game.app_id())));
                        self.menu.follow_pcs(&catalog);
                        self.pc_catalog = catalog;
                        let found = previous.and_then(|app| self.menu.pc_open.as_deref()
                            .and_then(|id| self.pc_catalog.apps(id).iter().position(|game| game.app_id() == app)));
                        let count = deck::library_names(self).map_or(0, |names| deck::library_view(&names, &self.menu.search).len());
                        if let Some(found) = found { self.menu.pc_game = self.view_position(found); }
                        self.menu.pc_game = self.menu.pc_game.min(count.saturating_sub(1));
                    }
                    Err(error) => self.pc_error = Some(error),
                }
                if std::mem::take(&mut self.pc_refresh_again) { self.refresh_pc(); }
            }
            Event::PcPaired(pc, result) => {
                journal::record("pc_pairing_ended", json!({"success": result.is_ok()}));
                // An attempt the user left can end while another PC's PIN is shown.
                if self.pc_pairing.as_ref().is_some_and(|(shown, _)| *shown == pc) {
                    self.pc_pairing = None;
                    self.pc_error = result.as_ref().err().cloned();
                }
                if result.is_ok() { self.refresh_pc(); }
            }
            Event::PcChanged(result) => {
                self.status.clear();
                match result {
                    Ok(()) => self.refresh_pc(),
                    Err(error) => self.pc_error = Some(error),
                }
            }
            Event::Device(prompt) => {
                self.menu.browser_cancel = false;
                self.status = "Waiting for Microsoft confirmation".into();
                self.device = Some(prompt);
            }
            Event::Account { xbox } => self.show_account(xbox),
            Event::SignInEnded(result) => {
                journal::record("sign_in_ended", json!({"success": result.is_ok()}));
                self.sign_in = None;
                self.device = None;
                if let Err(error) = result { self.status = error; }
            }
            Event::Stream(media::StreamEvent::VideoReady) => {
                self.video_ready = true;
                self.video_at.get_or_insert_with(Instant::now);
                if self.retries > 0 { self.status.clear(); }
            }
            Event::RetryStream(due) => {
                if let Some((_, game)) = self.retry.take_if(|(scheduled, _)| *scheduled == due) {
                    let was_windowed = self.restore_windowed;
                    self.start_stream(media::Target::Pc(game), window);
                    self.restore_windowed |= was_windowed;
                }
            }
            Event::Preview(media::PreviewEvent::Ready) => {
                if let Some(preview) = &mut self.preview { preview.ready = true; }
            }
            Event::Preview(media::PreviewEvent::Toggle) => self.menu_key(Key::Accept, window, cx),
            Event::Preview(media::PreviewEvent::Back) => self.menu_key(Key::Back, window, cx),
            Event::PreviewEnded(result) => {
                if let Some(preview) = self.preview.take() {
                    if preview.compare && result.is_ok() {
                        let mut prefs = preview.prefs;
                        prefs.lsfg_enabled = !prefs.lsfg_enabled;
                        self.start_preview(prefs, window);
                    }
                    if let Err(error) = result { self.status = error; }
                }
            }
            Event::Stream(media::StreamEvent::Status(status)) => self.status = status,
            Event::Stream(media::StreamEvent::Overlay(open)) => {
                self.overlay_open = open;
                self.overlay_index = 0;
            }
            Event::Stream(media::StreamEvent::OverlayKey(key)) if self.overlay_open => {
                let items = self.overlay_items(x11_window(window).is_some());
                let count = items.len();
                match key {
                    media::OverlayKey::Left => self.overlay_index = (self.overlay_index + count - 1) % count,
                    media::OverlayKey::Right => self.overlay_index = (self.overlay_index + 1) % count,
                    media::OverlayKey::Activate => if let Some(item) = items.get(self.overlay_index) {
                        self.use_overlay_item(*item);
                    },
                    media::OverlayKey::Back => self.control_stream(media::StreamCommand::CloseOverlay),
                    media::OverlayKey::Select(index) => if let Some(item) =
                        worker_choice(index, matches!(self.active_target, Some(media::Target::Pc(_))))
                    {
                        self.use_overlay_item(item);
                    },
                }
                if matches!(key, media::OverlayKey::Left | media::OverlayKey::Right) {
                    journal::record("stream_overlay_focus", json!({"index":self.overlay_index}));
                    self.control_stream(media::StreamCommand::OverlaySelection(self.overlay_index));
                }
            }
            Event::Stream(media::StreamEvent::OverlayKey(_)) => {}
            Event::Stream(media::StreamEvent::Shortcut(action)) => self.use_shortcut(action),
            Event::Stream(media::StreamEvent::Quit) => self.stop_stream(),
            Event::Stream(media::StreamEvent::ToggleStats) => self.control_stream(media::StreamCommand::ToggleDiagnostics),
            Event::StreamEnded(result) => {
                journal::record("stream_ended", json!({"success": result.is_ok()}));
                let had_video = self.video_ready;
                if self.video_at.take().is_some_and(|at| at.elapsed() >= Duration::from_millis(retry::STABLE_MS)) {
                    self.retries = 0;
                }
                // A stream the user stopped is not tried again, whatever error came with it.
                let cancelled = self.stream.take().is_some_and(|cancel| cancel.load(Ordering::Relaxed));
                self.stream_commands = None;
                self.overlay_open = false;
                self.video_ready = false;
                let other = match &result { Err(LaunchError::OtherApp(app)) => Some(*app), _ => None };
                if std::mem::take(&mut self.reconnect) {
                    if let Some(target) = self.active_target.take() {
                        // The PC may run something else by now; a reconnect must not end it.
                        let target = match target {
                            media::Target::Pc(game) => media::Target::Pc(game.asking_again()),
                            other => other,
                        };
                        self.retries = 0;
                        let was_windowed = self.restore_windowed;
                        self.start_stream(target, window);
                        self.restore_windowed |= was_windowed;
                        cx.notify();
                        return;
                    }
                }
                let asked = replace_asked(other, cancelled, self.active_target.as_ref(), &self.pc_catalog);
                if let (Err(LaunchError::Interrupted(error)), Some(media::Target::Pc(game))) = (&result, &self.active_target)
                    && let Some(delay) = retry::delay(cancelled, had_video, self.retries)
                {
                    self.retries += 1;
                    journal::record("stream_retry", json!({"attempt": self.retries, "error": error}));
                    let due = Instant::now() + delay;
                    self.retry = Some((due, game.clone().asking_again()));
                    self.active_target = None;
                    let t = deck::Text(self.prefs.russian());
                    self.status = format!("{} {}/{}…", t.t("Попытка", "Attempt"), self.retries, retry::RETRIES);
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        thread::sleep(due.saturating_duration_since(Instant::now()));
                        let _ = tx.send(Event::RetryStream(due));
                    });
                    cx.notify();
                    return;
                }
                self.retries = 0;
                self.active_target = None;
                if std::mem::take(&mut self.restore_windowed) && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                self.status = result.err().map(String::from).unwrap_or_else(|| "Stream stopped".into());
                if let Some((game, running)) = asked {
                    self.status.clear();
                    self.pc_replace = Some((game, running, deck::Confirm::opened(Instant::now())));
                }
                // Which app the PC runs has changed.
                if self.menu.tab == Tab::Pc { self.refresh_pc(); }
            }
        }
        if redraw {
            cx.notify();
        }
    }
}

impl Render for RemotePlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        deck::render(self, window, cx)
    }
}

fn main() {
    journal::record("app_started", json!({"version": env!("CARGO_PKG_VERSION")}));
    let device = device::current();
    journal::record("control_layout_detected", json!({"layout":device.id,"device":device.name}));
    match std::env::args().nth(1).as_deref() {
        Some("--probe-resolutions") => return run_probe(media::Run::Timed(Duration::from_secs(16))),
        Some("--probe-latency") => return run_probe(media::Run::Latency),
        Some("--probe-transport") => return run_probe(media::Run::Transport),
        Some("--probe-vulkan") => return run_probe(media::Run::Vulkan),
        _ => {}
    }
    let (tx, rx) = mpsc::channel();
    let saved_account = xbox::restore_sign_in().map(|account| account.map(Arc::new));
    application().with_assets(deck::Branding).run(move |cx| {
        init(cx);
        let bounds = Bounds::centered(None, size(px(1120.), px(690.)), cx);
        open_window(WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("Playwake".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        }, cx, |window, cx| {
            if let Some(window) = x11_window(window) { media::focus_gamescope(window.xid); }
            cx.new(|cx| {
                cx.observe_window_activation(window, |view: &mut RemotePlay, window, _| {
                    view.control_stream(media::StreamCommand::InputFocus(window.is_window_active()));
                }).detach();
                cx.spawn_in(window, async move |view, cx| loop {
                    cx.background_executor().timer(Duration::from_millis(40)).await;
                    while let Ok(event) = rx.try_recv() {
                        if view.update_in(cx, |view: &mut RemotePlay, window, cx| view.receive(event, window, cx)).is_err() { return; }
                    }
                }).detach();
                let mut view = RemotePlay { tx, account: None, consoles: Vec::new(), sign_in: None,
                    stream: None, stream_commands: None, overlay_open: false, overlay_index: 0, restore_windowed: false,
                    prefs: session_store::load_preferences(), shortcut_edit: None, lsfg_missing: None, device: None,
                    menu: Menu { pc_available: cfg!(target_os = "linux"), ..Menu::default() },
                    menu_player: None, keyboard_focus: cx.focus_handle(), library_scroll: ScrollHandle::new(),
                    library_scrolled: Default::default(), covers_loading: 0, active_target: None, preview: None,
                    cloud_catalog: None, cloud_refreshed_at: None, cloud_loading: false, cloud_error: None,
                    pc_catalog: pc::Catalog::default(), pc_loading: false, pc_refresh_again: false, pc_error: None, pc_pairing: None, pc_replace: None,
                    pc_dialog: None, reconnect: false, retry: None, retries: 0, video_ready: false, video_at: None, refreshing: false,
                    status: if media::runtime_available() { String::new() } else { "GStreamer worker missing".into() } };
                window.focus(&view.keyboard_focus, cx);
                view.check_lsfg();
                view.start_menu_input();
                match saved_account {
                    Ok(Some(xbox)) => view.show_account(xbox),
                    Ok(None) => {}
                    Err(error) => {
                        journal::record("session_restore_failed", json!({}));
                        view.status = error;
                    }
                }
                view
            })
        }).expect("Could not open the GPUI window");
    });
}

fn run_probe(run: media::Run) {
    if let Err(error) = probe(run) {
        journal::record("probe_unavailable", json!({"reason": error}));
        std::process::exit(1);
    }
}

fn probe(run: media::Run) -> xbox::Result<()> {
    use xbox::Resolution::{P720, P1080, P1440};

    let xbox = Arc::new(xbox::restore_sign_in()?.ok_or("Sign in through the app first")?);
    let consoles = xbox.consoles()?;
    let [console] = consoles.as_slice() else {
        return Err("Resolution probe requires exactly one available Xbox".into());
    };
    let resolutions: &[_] = match run {
        media::Run::Latency => &[P720, P1080],
        media::Run::Transport | media::Run::Vulkan => &[P1080],
        _ => &[P720, P1080, P1440],
    };
    for resolution in resolutions {
        let result = media::play(xbox.clone(), media::Target::Home(console.clone()), *resolution, None,
            Arc::new(AtomicBool::new(false)), run, None, |_| {});
        journal::record("probe_stream_ended", json!({
            "requested_height": resolution.dimensions().1,
            "success": result.is_ok(),
        }));
    }
    Ok(())
}

/// The item chosen at `index` of the worker's own menu, whatever window the
/// app has: the worker draws its menu on X11 even under XWayland.
fn worker_choice(index: usize, pc: bool) -> Option<stream_menu::Item> {
    stream_menu::items(stream_menu::Offers::steam_deck(true, pc)).get(index).copied()
}

#[cfg(test)]
mod overlay_tests {
    use super::{stream_menu::Item, worker_choice};

    #[test]
    fn a_choice_in_the_workers_menu_is_its_item() {
        assert_eq!(worker_choice(2, false), Some(Item::Statistics));
        assert_eq!(worker_choice(3, true), Some(Item::Mouse));
        assert_eq!(worker_choice(5, true), Some(Item::End));
        assert_eq!(worker_choice(5, false), None);
    }
}

#[cfg(test)]
mod retry_tests {
    #[test]
    fn a_pc_that_runs_another_app_asks_instead_of_trying_again() {
        use super::{media::Target, pc, replace_asked};
        let catalog = pc::Catalog::one_pc("den", &["Desktop", "Steam"]);
        let panel = pc::Panel { width: 1, height: 1, fps: 60 };
        let target = Target::Pc(catalog.games[1].clone().ending(&catalog.games[0]));
        let (game, running) = replace_asked(Some(1), false, Some(&target), &catalog).unwrap();
        assert_eq!((game.name.as_str(), running.name.as_str()), ("Steam", "Desktop"));
        // The dialog asks again: an earlier consent does not carry over.
        assert_eq!(game.start(panel, false).end_other, None);
        assert_eq!(replace_asked(None, false, Some(&target), &catalog), None);
        assert_eq!(replace_asked(Some(1), true, Some(&target), &catalog), None);
    }
}
