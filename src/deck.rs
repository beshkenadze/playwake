use super::{DevicePrompt, PcDialog, RemotePlay, Window, assets, login_qr};
use crate::session_store::{Language as Locale, Preferences};
use playwake_core::{input::chord_label, route, shortcuts};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::borrow::Cow;

pub struct Branding;

impl AssetSource for Branding {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let data: &[u8] = match path {
            "branding/icon.png" => include_bytes!("../assets/branding/icon.png"),
            "branding/hero.png" => include_bytes!("../assets/branding/steam-hero.png"),
            _ => return assets::Assets.load(path),
        };
        Ok(Some(Cow::Borrowed(data)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        assets::Assets.list(path)
    }
}

/// Tells a new confirming press from the one that opened a dialog. A held
/// key repeats under X11 as fresh presses, so a press counts only after a
/// second without one.
pub struct Confirm(std::time::Instant);

impl Confirm {
    pub fn opened(now: std::time::Instant) -> Self {
        Self(now)
    }

    pub fn press(&mut self, now: std::time::Instant) -> bool {
        let deliberate = now.duration_since(self.0) >= std::time::Duration::from_secs(1);
        self.0 = now;
        deliberate
    }
}

pub use playwake_core::menu::Key;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Settings,
    Home,
    Cloud,
    Play(usize),
    CloudGame(usize),
    Pc,
    /// A tile of the PC list.
    PcHost(usize),
    PcEdit(usize),
    PcAdd,
    /// Back from a PC's apps to the PC list.
    PcList,
    /// An app of the open PC.
    PcGame(usize),
    /// Quit the app the PC runs, after asking.
    PcQuit(usize),
    /// Asks before closing Playwake.
    AskExit,
    /// Switches the video settings between Xbox and PC.
    VideoTarget,
    /// The first name filed under a letter of the library's rail.
    Letter(char),
    /// Starts searching the library.
    Search,
    SignIn,
    Browser,
    Cancel,
    Section(usize),
    RecordShortcut(shortcuts::Action),
    AutoConnect,
    Refresh,
    SignOut,
    ConfirmSignOut,
    Resolution,
    Bitrate,
    Jitter,
    Upscale,
    PcBitrate,
    PcStreamHeight,
    PcHdr,
    Lsfg,
    LsfgPerformance,
    LsfgFlowScale,
    LsfgPreview,
    Compact,
    Language,
    Palette,
    Volume,
    Mute,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Xbox,
    Cloud,
    Pc,
    Settings,
}

impl Tab {
    fn action(self) -> Action {
        match self {
            Self::Xbox => Action::Home,
            Self::Cloud => Action::Cloud,
            Self::Pc => Action::Pc,
            Self::Settings => Action::Settings,
        }
    }

    /// The PC tab is skipped where Moonlight cannot be run.
    fn step(self, offset: isize, pc: bool) -> Self {
        let tabs = [Self::Xbox, Self::Cloud, Self::Pc, Self::Settings];
        let tabs: Vec<Self> = tabs.into_iter().filter(|tab| pc || *tab != Self::Pc).collect();
        let current = tabs.iter().position(|tab| *tab == self).unwrap_or(0) as isize;
        tabs[(current + offset).rem_euclid(tabs.len() as isize) as usize]
    }
}

pub use crate::library::{hue, initial, letter_jump, letter_position, library_order, library_view, monogram};

/// A cover tile, 2:3 like a game's box, inside its frame, and the space
/// around it. With the frame it takes 150 points, seven across a Steam Deck.
const TILE_W: f32 = 142.;
const TILE_H: f32 = 213.;
const TILE_GAP: f32 = 16.;
const LIBRARY_PAD: f32 = 38.;
/// The letter rail beside the grid, and the space between them.
const RAIL_W: f32 = 34.;
const RAIL_GAP: f32 = 12.;

/// How many tiles fit across a library `width` points wide.
pub fn library_columns(width: f32) -> usize {
    let framed = TILE_W + 2. * look(Part::Cover, false, 0).border;
    (((width - 2. * LIBRARY_PAD - RAIL_W - RAIL_GAP + TILE_GAP) / (framed + TILE_GAP)).floor() as usize).max(1)
}

/// A part of the screen that shows whether it is marked: focused, selected,
/// chosen or, for a settings row, warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The frame of a button, a tab or a settings row that the focus takes.
    Frame,
    /// A cover's frame, heavier, to be seen from across the room.
    Cover,
    /// A settings card, framed in the warning colour when it warns.
    Card,
    /// A top tab, filled when it is the tab on show.
    Tab,
    /// The name under a cover.
    Name,
    /// A letter of the rail beside a library, filled for the selected game's.
    Letter,
    /// One of the Xbox and PC choices of a settings row, filled when chosen.
    Choice,
}

/// How a part looks: its border and its text's weight, which take room, and
/// the colour that marks it (the border's, the fill's or the text's).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    border: f32,
    weight: FontWeight,
    color: u32,
}

/// How `part` looks, `marked` or not. Only the colour follows the mark: the
/// border and the weight stay, so a move of the focus resizes or moves
/// nothing; an unmarked frame takes the colour behind it.
fn look(part: Part, marked: bool, accent: u32) -> Look {
    let color = |on: u32, off: u32| if marked { on } else { off };
    let (border, color) = match part {
        Part::Frame => (2., color(accent, LINE)),
        Part::Cover => (4., color(accent, CANVAS)),
        Part::Card => (2., color(WARNING, CARD)),
        Part::Tab => (0., color(accent, PANEL)),
        Part::Name => (0., color(TEXT, MUTED)),
        Part::Letter => (0., color(accent, CANVAS)),
        Part::Choice => (0., color(accent, CANVAS)),
    };
    Look { border, weight: FontWeight::NORMAL, color }
}

#[derive(Default)]
pub struct Menu {
    pub tab: Tab,
    pub focused_tab: Option<Tab>,
    pub section: usize,
    pub row: Option<usize>,
    pub editing_value: bool,
    pub console: usize,
    pub cloud_game: usize,
    /// The selected tile of the PC list; the last one adds a PC.
    pub pc: usize,
    /// The ID of the PC whose apps are shown instead of the PC list.
    pub pc_open: Option<String>,
    pub pc_game: usize,
    pub pc_available: bool,
    pub browser_cancel: bool,
    pub confirming_sign_out: bool,
    /// The video settings shown: a PC's instead of an Xbox's.
    pub video_pc: bool,
    /// Tiles across the library grid, as many as fit the window.
    pub columns: usize,
    /// Tiles on the shelf above the grid: the app a PC runs.
    pub lead: usize,
    /// What the library is filtered by, and whether typing goes there.
    pub search: String,
    pub searching: bool,
}

impl Menu {
    /// Shows the other device's video settings. The rows below the switch
    /// change, so the selection goes back to the switch.
    pub fn switch_video_target(&mut self) {
        self.video_pc = !self.video_pc;
        self.editing_value = false;
        if self.row.is_some() { self.row = Some(0); }
    }

    /// The selected position in the library on show, if one is.
    pub fn library_position(&mut self) -> Option<&mut usize> {
        match self.tab {
            Tab::Cloud => Some(&mut self.cloud_game),
            Tab::Pc if self.pc_open.is_some() => Some(&mut self.pc_game),
            _ => None,
        }
    }

    /// Ends the search; the library shows every name again.
    pub fn end_search(&mut self) {
        self.search.clear();
        self.searching = false;
    }

    pub fn select_tab(&mut self, tab: Tab) {
        if tab != self.tab { self.end_search(); }
        self.tab = tab;
        self.focused_tab = None;
        self.row = None;
        self.editing_value = false;
    }

    pub fn select_section(&mut self, index: usize) {
        self.section = index;
        self.focused_tab = None;
        self.row = None;
        self.editing_value = false;
    }

    pub fn open_pc(&mut self, id: &str) {
        self.pc_open = Some(id.to_owned());
        self.pc_game = 0;
        self.end_search();
    }

    /// Keeps the PC tab's selections inside a new catalog. A PC that is gone
    /// or no longer paired closes, and the PC list shows again.
    pub fn follow_pcs(&mut self, catalog: &crate::pc::Catalog) {
        self.pc_open.take_if(|id| catalog.paired(id).is_none());
        self.pc = self.pc.min(catalog.pcs.len());
        let apps = self.pc_open.as_deref().map_or(0, |id| catalog.apps(id).len());
        self.pc_game = self.pc_game.min(apps.saturating_sub(1));
    }

    pub fn navigate(
        &mut self,
        key: Key,
        actions: &[Action],
        consoles: &[Action],
    ) -> Option<(Action, isize)> {
        use Key::*;
        let run = |action| Some((action, 1));
        let other_tab = if self.tab == Tab::Xbox {
            Tab::Settings
        } else {
            Tab::Xbox
        };
        match key {
            PreviousTab => return run(self.tab.step(-1, self.pc_available).action()),
            NextTab => return run(self.tab.step(1, self.pc_available).action()),
            Settings => return run(other_tab.action()),
            Refresh => return run(Action::Refresh),
            _ => {}
        }

        if let Some(tab) = self.focused_tab {
            match key {
                Left => self.focused_tab = Some(tab.step(-1, self.pc_available)),
                Right => self.focused_tab = Some(tab.step(1, self.pc_available)),
                Accept => return run(tab.action()),
                Down | Back => self.focused_tab = None,
                _ => {}
            }
            return None;
        }

        let back = if self.tab == Tab::Pc && self.pc_open.is_some() { Action::PcList } else { Action::Home };
        let library = match self.tab {
            Tab::Cloud => Some(&mut self.cloud_game),
            Tab::Pc if self.pc_open.is_some() => Some(&mut self.pc_game),
            Tab::Pc => Some(&mut self.pc),
            _ => None,
        };
        let columns = if self.columns == 0 { 3 } else { self.columns };
        if let Some(game) = library {
            let last = consoles.len().saturating_sub(1);
            match key {
                Up | Down => match grid_step(*game, self.lead, columns, last, key == Down) {
                    Some(to) => *game = to,
                    None => self.focused_tab = Some(self.tab),
                },
                Left => *game = game.saturating_sub(1),
                Right => *game = (*game + 1).min(last),
                Accept => return consoles.get((*game).min(last)).copied().and_then(run),
                Quit if self.tab == Tab::Pc && self.pc_open.is_none() => return match consoles.get(*game) {
                    Some(&Action::PcHost(index)) => run(Action::PcEdit(index)),
                    _ => None,
                },
                // The tile's own app, which a search may have moved.
                Quit if self.tab == Tab::Pc && self.pc_open.is_some() => return match consoles.get(*game) {
                    Some(&Action::PcGame(index)) => run(Action::PcQuit(index)),
                    _ => None,
                },
                Back => return run(back),
                _ => {}
            }
            return None;
        }

        if self.tab == Tab::Xbox {
            let last = consoles.len().saturating_sub(1);
            match key {
                Up => self.focused_tab = Some(self.tab),
                Left => self.console = self.console.saturating_sub(1),
                Right => self.console = self.console.saturating_add(1).min(last),
                Accept => return consoles.get(self.console.min(last)).copied().and_then(run),
                Back => return run(Action::AskExit),
                _ => {}
            }
            return None;
        }

        if let Some(row) = self.row.filter(|row| *row < actions.len()) {
            let action = actions[row];
            if self.editing_value {
                match key {
                    Left => return Some((action, -1)),
                    Right => return run(action),
                    Accept | Back => {
                        self.editing_value = false;
                        return None;
                    }
                    Up | Down => self.editing_value = false,
                    _ => {}
                }
            }
            match key {
                Left | Back => self.row = None,
                Up if row == 0 => self.focused_tab = Some(self.tab),
                Up => self.row = Some(row - 1),
                Down if row + 1 < actions.len() => self.row = Some(row + 1),
                Accept if action.adjustable() => self.editing_value = true,
                Accept => return run(action),
                _ => {}
            }
        } else {
            match key {
                Back => return run(Action::Home),
                Up if self.section == 0 => self.focused_tab = Some(self.tab),
                Up => self.section -= 1,
                Down if self.section + 1 < section_labels(&Text(false)).len() => self.section += 1,
                Right | Accept if !actions.is_empty() => self.row = Some(0),
                _ => {}
            }
        }
        None
    }
}

impl Action {
    fn adjustable(self) -> bool {
        matches!(
            self,
            Self::Resolution | Self::Bitrate | Self::PcBitrate | Self::PcStreamHeight | Self::Jitter | Self::Volume | Self::Language | Self::Palette
        )
    }
}

pub struct Text(pub bool);

impl Text {
    pub fn t<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        if self.0 { ru } else { en }
    }
}

const CANVAS: u32 = 0x161818;
const PANEL: u32 = 0x1f1f21;
const CARD: u32 = 0x2c2c2e;
const LINE: u32 = 0x393b3b;
const TEXT: u32 = 0xececec;
const MUTED: u32 = 0xa1a1a6;
const WARNING: u32 = 0xf5b041;
const WARNING_CARD: u32 = 0x3a2c14;

fn colors(prefs: Preferences) -> (u32, u32) {
    if prefs.xbox_palette {
        (0x6cc04a, 0x107c10)
    } else {
        (0x8ddcb3, 0x2a7a58)
    }
}

pub fn section_labels(t: &Text) -> [&'static str; 8] {
    [
        "Xbox",
        t.t("Видео", "Video"),
        t.t("Плавность", "Smoothness"),
        t.t("Звук", "Sound"),
        t.t("Управление", "Controls"),
        t.t("Диагностика", "Diagnostics"),
        t.t("Интерфейс", "Tweaks"),
        t.t("Клавиатура", "Keyboard"),
    ]
}

struct Row {
    label: &'static str,
    hint: &'static str,
    value: String,
    action: Option<Action>,
    /// Something the user has to fix, drawn in the warning colour.
    warning: bool,
}

impl Row {
    fn new(
        label: &'static str,
        hint: &'static str,
        value: impl Into<String>,
        action: Option<Action>,
    ) -> Self {
        Self {
            label,
            hint,
            value: value.into(),
            action,
            warning: false,
        }
    }

    fn warning(label: &'static str, hint: &'static str) -> Self {
        Self { warning: true, ..Self::new(label, hint, "", None) }
    }
}

fn rows(p: Preferences, t: &Text, signed_in: bool, count: usize, section: usize,
    lsfg_missing: Option<crate::lsfg::Missing>, video_pc: bool) -> Vec<Row> {
    use crate::lsfg::Missing;
    // Without its parts LSFG cannot be turned on; a warning says what to install.
    let lsfg_fix = match lsfg_missing {
        None => "",
        Some(Missing::Platform) => t.t("Только на Linux с Vulkan", "Linux with Vulkan only"),
        Some(Missing::Parts { dll: true, layer: true }) => t.t(
            "Установите слой Vulkan lsfg-vk 2.x (lsfg-vk.dev) и ветку lsfg-vk у Lossless Scaling: Steam → Свойства → Бета-версии",
            "Install the lsfg-vk 2.x Vulkan layer (lsfg-vk.dev) and Lossless Scaling's lsfg-vk branch: Steam → Properties → Betas"),
        Some(Missing::Parts { dll: true, .. }) => t.t(
            "Переключите Lossless Scaling на ветку lsfg-vk: Steam → Свойства → Бета-версии",
            "Switch Lossless Scaling to its lsfg-vk branch: Steam → Properties → Betas"),
        Some(Missing::Parts { .. }) => t.t(
            "Установите слой Vulkan lsfg-vk 2.x (lsfg-vk.dev)",
            "Install the lsfg-vk 2.x Vulkan layer (lsfg-vk.dev)"),
    };
    let lsfg_ready = lsfg_missing.is_none();
    let when_ready = |action: Action| lsfg_ready.then_some(action);
    use self::Action::*;
    let on = |value| {
        if value {
            t.t("Вкл.", "On")
        } else {
            t.t("Выкл.", "Off")
        }
    };
    match section {
        0 => vec![
            Row::new(
                t.t("Аккаунт Microsoft", "Microsoft account"),
                "",
                if signed_in {
                    t.t("Выйти", "Sign out")
                } else {
                    t.t("Войти", "Sign in")
                },
                Some(if signed_in { SignOut } else { SignIn }),
            ),
            Row::new(
                t.t("Автозапуск", "Auto-connect"),
                t.t(
                    "Автоматически подключаться, если доступна одна Xbox",
                    "Connect automatically when one Xbox is available",
                ),
                on(p.auto_connect),
                Some(AutoConnect),
            ),
            Row::new(
                t.t("Консоли в аккаунте", "Consoles on account"),
                "",
                count.to_string(),
                signed_in.then_some(Refresh),
            ),
        ],
        // The video settings of an Xbox or of a PC, as the switch on top
        // shows, then the ones both share.
        1 => [Row::new(t.t("Настройки для", "Settings for"), "", "", Some(VideoTarget))].into_iter()
            .chain(if !video_pc { vec![
            Row::new(
                t.t("Разрешение", "Resolution"),
                t.t(
                    "Xbox принимает только 720p, 1080p и 1440p, итоговый размер выбирает сама Xbox",
                    "Xbox takes only 720p, 1080p and 1440p and picks the final size itself",
                ),
                format!("‹  {}p  ›", p.height),
                Some(Resolution),
            ),
            Row::new(
                t.t("Лимит битрейта", "Bitrate limit"),
                "",
                format!("‹  {} {}  ›", p.bitrate_mbps, t.t("Мбит/с", "Mbps")),
                Some(Bitrate),
            ),
            // A PC's sound and picture play as they arrive, without this buffer.
            Row::new(
                t.t("Буфер джиттера", "Jitter buffer"),
                t.t("Меньше — ниже задержка, больше — плавнее на Wi-Fi · со следующего подключения",
                    "Lower cuts latency, higher smooths Wi-Fi · applies on reconnect"),
                format!("‹  {}  ›", playwake_core::session_store::jitter_label(p.jitter_ms, t.0)),
                Some(Jitter),
            ),
            ] } else { vec![
            Row::new(
                t.t("Разрешение", "Resolution"),
                if p.lanczos_upscale {
                    t.t("Playwake увеличивает видео меньше экрана фильтром Lanczos и уменьшает видео больше экрана · со следующего подключения",
                        "Playwake enlarges smaller video with Lanczos and scales larger video down · applies on reconnect")
                } else {
                    t.t("ПК подстраивает свой дисплей под выбранное разрешение. Меньше экрана — увеличивает SteamOS своим фильтром (FSR, NIS…), больше — уменьшает Playwake · со следующего подключения",
                        "The PC matches the chosen resolution. SteamOS enlarges smaller video with its filter (FSR, NIS…). Playwake scales larger video down · applies on reconnect")
                },
                if p.pc_stream_height == 0 {
                    format!("‹  {} · {}p  ›", t.t("Экран", "Screen"), crate::pc::Panel::of(crate::device::current()).height)
                } else { format!("‹  {}p  ›", p.pc_stream_height) },
                Some(PcStreamHeight),
            ),
            Row::new(
                t.t("Битрейт", "Bitrate"),
                t.t("Авто — по размеру и частоте потока, как в Moonlight. Выше — чётче картинка, но нужен быстрый Wi-Fi · со следующего подключения",
                    "Auto follows the stream's size and rate, as Moonlight does. Higher is sharper but needs fast Wi-Fi · applies on reconnect"),
                if p.pc_bitrate_mbps == 0 {
                    let auto = crate::pc::bitrate_kbps(crate::media::pc_panel(&p, p.lsfg_enabled), 0) / 1000;
                    format!("‹  {} · {} {}  ›", t.t("Авто", "Auto"), auto, t.t("Мбит/с", "Mbps"))
                } else { format!("‹  {} {}  ›", p.pc_bitrate_mbps, t.t("Мбит/с", "Mbps")) },
                Some(PcBitrate),
            ),
            Row::new(
                "HDR",
                t.t("На HDR-экране, если ПК кодирует HDR · со следующего подключения",
                    "On an HDR screen when the PC encodes HDR · applies on reconnect"),
                on(p.pc_hdr),
                Some(PcHdr),
            ),
            ] })
            .chain([
            Row::new(
                t.t("Апскейлинг", "Upscaling"),
                t.t("Для видео меньше экрана · со следующего подключения",
                    "For video smaller than the screen · applies on reconnect"),
                if p.lanczos_upscale { "Lanczos" } else { t.t("Вписать", "Fit") },
                Some(Upscale),
            ),
        ]).collect(),
        2 => lsfg_missing.map(|_| Row::warning(
            t.t("LSFG не установлен", "LSFG is not installed"), lsfg_fix)).into_iter().chain([
            Row {
                warning: !lsfg_ready,
                ..Row::new(
                    "LSFG 2×",
                    if lsfg_ready { t.t("Применяется при следующем подключении", "Applies on the next connection") } else { "" },
                    if lsfg_ready { on(p.lsfg_enabled) } else { t.t("Не установлено", "Not installed") },
                    when_ready(Lsfg),
                )
            },
            Row::new(
                t.t("Режим LSFG", "LSFG mode"),
                "",
                if p.lsfg_performance { t.t("Производительность", "Performance") }
                else { t.t("Качество", "Quality") },
                when_ready(LsfgPerformance),
            ),
            Row::new("Flow Scale", "", p.lsfg_flow_scale(), when_ready(LsfgFlowScale)),
            Row::new(
                t.t("Предпросмотр LSFG", "LSFG preview"),
                t.t("Сравнить движение и FPS вывода", "Compare motion and presentation FPS"),
                t.t("Открыть", "Open"),
                when_ready(LsfgPreview),
            ),
        ]).collect(),
        3 => vec![
            Row::new(
                t.t("Громкость стрима", "Stream volume"),
                t.t(
                    "Применяется при следующем подключении",
                    "Applies on the next connection",
                ),
                format!("‹  {}%  ›", p.volume),
                Some(Volume),
            ),
            Row::new(t.t("Без звука", "Mute"), "", on(p.mute), Some(Mute)),
            Row::new(
                t.t("Устройство вывода", "Output device"),
                "",
                t.t("Как в системе", "System default"),
                None,
            ),
        ],
        4 => vec![
            Row::new(
                t.t("Открыть оверлей", "Open stream overlay"),
                t.t(
                    "Коротко нажмите обе кнопки одновременно",
                    "Tap both buttons together",
                ),
                chord_label(route::VIEW_MENU),
                None,
            ),
            Row::new(
                t.t("Завершить стрим", "End stream"),
                t.t("Вместе нажмите View и Menu и, удерживая их, нажмите LB и RB",
                    "Press View and Menu together, hold them, and press LB and RB"),
                chord_label(route::QUIT_CHORD),
                None,
            ),
            Row::new(
                t.t("Статистика стрима", "Stream statistics"),
                t.t("Зажмите LB, RB и X, затем нажмите View", "Hold LB, RB and X, then press View"),
                chord_label(route::STATS_CHORD),
                None,
            ),
            Row::new(
                t.t("Схема кнопок", "Button layout"),
                "",
                if crate::device::current().id == "gamepad" {
                    t.t("Геймпад", "Gamepad")
                } else {
                    crate::device::current().name
                },
                None,
            ),
            Row::new(
                "Xbox Guide",
                "",
                t.t("В оверлее стрима", "In stream overlay"),
                None,
            ),
        ],
        5 => vec![
            Row::new(
                t.t(
                    "Компактная статистика в стриме",
                    "Compact stream statistics",
                ),
                "",
                on(p.stats != playwake_core::session_store::StatsMode::Off),
                Some(Compact),
            ),
            Row::new(
                t.t("Показатели", "Metrics"),
                "",
                t.t(
                    "FPS · битрейт · RTT · пропуски",
                    "FPS · bitrate · RTT · drops",
                ),
                None,
            ),
        ],
        7 => shortcuts::Action::ALL.into_iter().map(|action| {
            Row::new(
                action.title(t.0),
                "",
                p.stream_shortcuts.get(action).map(|chord| chord.label(false))
                    .unwrap_or_else(|| t.t("Выкл.", "Off").into()),
                Some(RecordShortcut(action)),
            )
        }).collect(),
        _ => vec![
            Row::new(
                t.t("Язык интерфейса", "Interface language"),
                "",
                match p.language {
                    Locale::System => t.t("Как в системе", "System"),
                    Locale::English => "English",
                    Locale::Russian => "Русский",
                },
                Some(Language),
            ),
            Row::new(
                t.t("Палитра", "Palette"),
                "",
                if p.xbox_palette { "Xbox" } else { "Playwake" },
                Some(Palette),
            ),
        ],
    }
}

pub fn setting_actions(v: &RemotePlay) -> Vec<Action> {
    rows(
        v.prefs,
        &Text(v.prefs.russian()),
        v.account.is_some(),
        v.consoles.len(),
        v.menu.section,
        v.lsfg_missing,
        v.menu.video_pc,
    )
    .into_iter()
    .filter_map(|row| row.action)
    .collect()
}

/// The names of the library on show, in catalog order, when it is one that
/// can be searched: Xbox Cloud games or a PC's apps.
/// Where Up (`down` false) or Down moves the selection in a library grid
/// `columns` across, below a shelf of `lead` tiles; None for the tabs above.
fn grid_step(position: usize, lead: usize, columns: usize, last: usize, down: bool) -> Option<usize> {
    if position < lead {
        return down.then_some(lead.min(last));
    }
    let from_top = position - lead;
    match down {
        true => Some((position + columns).min(last)),
        false if from_top >= columns => Some(position - columns),
        false if lead > 0 => Some((from_top % columns).min(lead - 1)),
        false => None,
    }
}

/// The tiles on the shelf above the library grid: the app the open PC runs,
/// unless a search shows one list.
pub fn library_lead(v: &RemotePlay) -> usize {
    match (v.menu.tab, v.menu.pc_open.as_deref()) {
        (Tab::Pc, Some(id)) if v.menu.search.is_empty() => v.pc_catalog.shelves(id).iter()
            .filter(|(shelf, _)| *shelf == crate::pc::Shelf::Running).map(|(_, count)| count).sum(),
        _ => 0,
    }
}

pub fn library_names(v: &RemotePlay) -> Option<Vec<&str>> {
    match v.menu.tab {
        Tab::Cloud => Some(v.cloud_catalog.iter().flatten().map(|game| game.name.as_str()).collect()),
        Tab::Pc => v.menu.pc_open.as_deref().map(|id| v.pc_catalog.apps(id).into_iter().map(|game| game.name.as_str()).collect()),
        _ => None,
    }
}

pub fn order(v: &RemotePlay) -> Vec<Action> {
    if v.menu.confirming_sign_out {
        return vec![Action::Cancel, Action::ConfirmSignOut];
    }
    if v.device.is_some() {
        return vec![Action::Browser, Action::Cancel];
    }
    if v.sign_in.is_some() {
        return vec![Action::Cancel];
    }
    if v.menu.tab == Tab::Pc {
        return match (&v.menu.pc_open, library_names(v)) {
            (Some(_), Some(names)) if names.is_empty() => vec![Action::Refresh],
            (Some(_), Some(names)) => library_view(&names, &v.menu.search).into_iter().map(Action::PcGame).collect(),
            _ => (0..v.pc_catalog.pcs.len()).map(Action::PcHost).chain([Action::PcAdd]).collect(),
        };
    }
    if v.account.is_none() {
        return vec![Action::SignIn];
    }
    if v.menu.tab == Tab::Cloud {
        return match library_names(v) {
            Some(names) if !names.is_empty() => library_view(&names, &v.menu.search).into_iter().map(Action::CloudGame).collect(),
            _ => vec![Action::Refresh],
        };
    }
    if v.consoles.is_empty() {
        return vec![Action::Refresh];
    }
    (0..v.consoles.len()).map(Action::Play).collect()
}

fn action(
    id: (&'static str, usize),
    child: impl IntoElement,
    command: Action,
    active: bool,
    accent: u32,
    unit: f32,
    cx: &mut Context<RemotePlay>,
) -> Stateful<Div> {
    let look = look(Part::Frame, active, accent);
    div()
        .id(id)
        .border(px(look.border * unit))
        .border_color(rgb(look.color))
        .cursor_pointer()
        .rounded(px(12. * unit))
        .child(child)
        // No hover frame: on a Deck the pointer stays where the last touch was,
        // and its frame beside the focus's showed two selections.
        .on_click(cx.listener(move |view, _, win, cx| {
            view.activate(command, 1, win, cx);
            cx.notify();
        }))
}

/// A dialog's choice: the gamepad hint, which a tap or click takes too.
fn dialog_choice(id: &'static str, label: &'static str, key: Key, unit: f32, cx: &mut Context<RemotePlay>) -> Stateful<Div> {
    div().id(id).px(px(18. * unit)).py(px(10. * unit)).cursor_pointer().child(label)
        .on_click(cx.listener(move |view, _, window, cx| { view.menu_key(key, window, cx); cx.notify(); }))
}

pub fn render(v: &mut RemotePlay, window: &mut Window, cx: &mut Context<RemotePlay>) -> AnyElement {
    let viewport = window.viewport_size();
    let unit = (f32::from(viewport.width) / 1280.)
        .min(f32::from(viewport.height) / 700.)
        .max(0.2);
    v.menu.columns = library_columns(f32::from(viewport.width) / unit);
    let s = |p| px(p * unit);
    let t = Text(v.prefs.russian());
    let (accent, primary) = colors(v.prefs);
    if let Some(preview) = &v.preview {
        return div().id("lsfg-preview").size_full().bg(rgb(0)).text_color(rgb(TEXT))
            .flex().items_center().justify_center().track_focus(&v.keyboard_focus)
            .when(!preview.ready, |el| el.child(t.t("Открывается превью… · B Назад", "Starting preview… · B Back")))
            .into_any_element();
    }
    if let Some((game, running, _)) = &v.pc_replace {
        return div().id("pc-replace").size_full().bg(rgb(CANVAS)).text_color(rgb(TEXT)).track_focus(&v.keyboard_focus)
            .flex().flex_col().items_center().justify_center().gap(s(18.))
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
                if let Some(key) = Key::parse(ev.keystroke.key.as_str()) { view.menu_key(key, window, cx); cx.notify(); }
            }))
            .child(div().text_size(s(30.)).child(if running.name.is_empty() {
                t.t("На ПК запущено другое приложение", "The PC is running another app").to_string()
            } else {
                format!("{} {}", t.t("На ПК запущено:", "The PC is running:"), running.name)
            }))
            .child(div().max_w(s(820.)).text_center().text_color(rgb(MUTED)).child(format!("{} {} {}",
                t.t("Запуск", "Starting"), game.name,
                t.t("завершит его. Несохранённый прогресс в игре может пропасть.",
                    "will end it. Unsaved progress in a game can be lost."))))
            .child(div().flex().gap(s(24.)).text_color(rgb(accent))
                .child(dialog_choice("pc-replace-accept", t.t("A Завершить и запустить", "A End it and start"), Key::Accept, unit, cx))
                .child(dialog_choice("pc-replace-cancel", t.t("B Отмена", "B Cancel"), Key::Back, unit, cx)))
            .into_any_element();
    }
    if let Some((pc, pin)) = &v.pc_pairing {
        return div().id("pc-pairing").size_full().bg(rgb(CANVAS)).text_color(rgb(TEXT)).track_focus(&v.keyboard_focus)
            .flex().flex_col().items_center().justify_center().gap(s(18.))
            .child(div().text_size(s(30.)).child(format!("{} {}", t.t("Сопряжение с", "Pairing with"), pc.name)))
            .child(div().text_size(s(96.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(accent)).child(pin.clone()))
            .child(div().max_w(s(760.)).text_center().text_color(rgb(MUTED)).child(format!("{} https://{}:47990/pin",
                t.t("Введите этот PIN в веб-интерфейсе Sunshine:", "Enter this PIN in the Sunshine web UI:"), pc.address)))
            .child(div().text_color(rgb(MUTED)).child(dialog_choice("pc-pairing-cancel", t.t("B Отмена", "B Cancel"), Key::Back, unit, cx)))
            .into_any_element();
    }
    if let Some(dialog) = &v.pc_dialog {
        return pc_dialog(v, dialog, &t, accent, unit, cx);
    }
    let streaming = v.stream.is_some() || v.retry.is_some();
    let native_stream = streaming && super::x11_window(window).is_some();
    if native_stream && v.video_ready {
        // The video window covers this one; it still takes what is typed.
        return div().id("stream").size_full().bg(rgb(0)).track_focus(&v.keyboard_focus)
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, _, _| {
                if !view.shortcut_key(ev) { view.type_into_stream(&ev.keystroke); }
            }))
            .into_any_element();
    }
    let tabs_available = !streaming
        && v.sign_in.is_none()
        && v.device.is_none()
        && !v.menu.confirming_sign_out;
    let mut tab = |label: &'static str, target: Tab, index: usize| {
        let selected = v.menu.tab == target;
        let focused = v.menu.focused_tab == Some(target);
        let face = div()
            .flex()
            .items_center()
            .px(s(16.))
            .h(s(38.))
            .rounded(s(9.))
            .bg(rgb(look(Part::Tab, selected, accent).color))
            .text_color(rgb(if selected { CANVAS } else { TEXT }))
            .font_weight(look(Part::Tab, selected, accent).weight)
            .child(label);
        action(
            ("nav", index),
            face,
            target.action(),
            focused,
            if selected { TEXT } else { accent },
            unit,
            cx,
        )
    };
    let home = tab("Remote Play", Tab::Xbox, 0);
    let cloud = tab("Xbox Cloud", Tab::Cloud, 1);
    let pc = tab(t.t("ПК", "PC"), Tab::Pc, 3);
    let settings = tab(t.t("Настройки", "Settings"), Tab::Settings, 2);
    let top = div()
        .h(s(72.))
        .flex_none()
        .px(s(32.))
        .flex()
        .items_center()
        .gap(s(16.))
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(LINE))
        .child(img("branding/icon.png").w(s(38.)).h(s(38.)).rounded(s(8.)))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(s(23.))
                .mr(s(16.))
                .child("Playwake"),
        )
        .when(tabs_available, |bar| {
            bar.child(home).child(cloud).when(v.menu.pc_available, |bar| bar.child(pc)).child(settings)
        })
        .child(div().flex_1())
        .when(v.account.is_none(), |bar| {
            bar.child(
                div()
                    .text_color(rgb(MUTED))
                    .child(t.t("Вход не выполнен", "Not signed in")),
            )
        });
    let mut hints = vec![
        ("◀▶", t.t("Выбор", "Move")),
        ("A", t.t("Выбрать", "Select")),
        // On the home screen B closes Playwake, after asking.
        ("B", if v.menu.tab == Tab::Xbox { t.t("Выход", "Exit") } else { t.t("Назад", "Back") }),
    ];
    if (v.retries > 0 || native_stream) && !v.video_ready {
        hints = vec![("B", t.t("Отмена", "Cancel"))];
    } else if v.menu.editing_value {
        hints = vec![
            ("◀▶", t.t("Изменить значение", "Adjust value")),
            ("A", t.t("Готово", "Done")),
            ("LB/RB", t.t("Вкладки", "Tabs")),
        ];
    } else if v.menu.focused_tab.is_some() {
        hints = vec![
            ("◀▶", t.t("Выбор вкладки", "Choose tab")),
            ("A", t.t("Открыть", "Open")),
            ("↓", t.t("К содержимому", "Back to content")),
            ("LB/RB", t.t("Вкладки", "Tabs")),
        ];
    } else if v.menu.tab != Tab::Settings && (v.account.is_some() || v.menu.tab == Tab::Pc) && v.stream.is_none() {
        let pc_list = v.menu.tab == Tab::Pc && v.menu.pc_open.is_none();
        hints = vec![
            (if v.menu.tab == Tab::Xbox { "◀▶" } else { "↔↕" }, t.t("Выбор", "Move")),
            ("A", if pc_list { t.t("Открыть", "Open") } else { t.t("Играть", "Play") }),
            ("Y", t.t("Обновить", "Refresh")),
            ("LB/RB", t.t("Вкладки", "Tabs")),
        ];
        if v.menu.tab == Tab::Pc && !pc_list {
            let running = v.menu.pc_open.as_deref()
                .and_then(|id| v.pc_catalog.apps(id).get(v.menu.pc_game).map(|game| game.running)).unwrap_or(false);
            if running {
                hints[1].1 = t.t("Продолжить", "Resume");
                hints.insert(2, ("X", t.t("Завершить", "Quit")));
            }
            hints.push(("B", t.t("К списку ПК", "PC list")));
        }
        if library_names(v).is_some_and(|names| !names.is_empty()) {
            if v.menu.searching || !v.menu.search.is_empty() {
                hints = vec![
                    ("⌨", t.t("Печатайте название", "Type a name")),
                    ("A", t.t("Играть", "Play")),
                    ("B", if v.menu.search.is_empty() { t.t("Закрыть поиск", "Close search") } else { t.t("Очистить", "Clear") }),
                ];
            } else {
                hints.insert(2, ("View", t.t("Поиск", "Search")));
                hints.insert(3, ("LT/RT", t.t("Буквы", "Letters")));
            }
        }
    } else if v.menu.tab == Tab::Settings {
        hints.push(("LB/RB", t.t("Вкладки", "Tabs")));
    }
    let footer = div()
        .flex_none()
        .h(s(55.))
        .px(s(32.))
        .flex()
        .items_center()
        .justify_end()
        .gap(s(20.))
        .bg(rgb(PANEL))
        .border_t_1()
        .border_color(rgb(LINE))
        .children(hints.into_iter().map(|(key, label)| {
            div()
                .flex()
                .items_center()
                .gap(s(8.))
                .text_size(s(15.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w(s(25.))
                        .h(s(25.))
                        .px(s(5.))
                        .rounded(s(14.))
                        .bg(rgb(TEXT))
                        .text_color(rgb(CANVAS))
                        .font_weight(FontWeight::BOLD)
                        .text_size(s(13.))
                        .child(key),
                )
                .child(label)
        }));
    let mut body = div().min_h_0().flex_1().relative().overflow_hidden();
    if v.stream.is_some() && v.video_ready {
        let pc = matches!(v.active_target, Some(crate::media::Target::Pc(_)));
        let choices = v.overlay_items(false);
        body = body.child(
            div()
                .p(s(36.))
                .flex()
                .flex_col()
                .gap(s(12.))
                .child(v.status.clone())
                .when(v.overlay_open, |d| {
                    d.children(choices.into_iter().enumerate().map(|(i, item)| {
                        div()
                            .id(("fallback-overlay", item as usize))
                            .bg(rgb(if v.overlay_index == i { primary } else { CARD }))
                            .px(s(18.))
                            .py(s(12.))
                            .child(playwake_core::stream_menu::title(item, pc, t.0))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.use_overlay_item(item);
                                cx.notify();
                            }))
                    }))
                })
                .when(!v.overlay_open, |d| {
                    d.child(
                        div()
                            .id("stream-menu")
                            .cursor_pointer()
                            .child(t.t("Меню стрима", "Stream menu"))
                            .on_click(cx.listener(|v, _, _, _| {
                                v.control_stream(crate::media::StreamCommand::OpenOverlay)
                            })),
                    )
                }),
        );
    } else if native_stream || v.retries > 0 {
        body = hero(body, unit).child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .pl(s(88.))
                .gap(s(18.))
                .child(
                    div()
                        .text_size(s(38.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if v.retries > 0 { t.t("Переподключение к ПК", "Reconnecting to PC") }
                            else if v.menu.tab == Tab::Pc { t.t("Подключение к ПК", "Connecting to PC") }
                            else { t.t("Подключение к Xbox", "Connecting to Xbox") }),
                )
                .child(div().text_color(rgb(MUTED)).child(v.status.clone()))
                .child(
                    action(
                        ("connecting", 0),
                        div().px(s(24.)).py(s(14.)).child(t.t("Отмена", "Cancel")),
                        Action::Cancel,
                        true,
                        accent,
                        unit,
                        cx,
                    )
                    .w(s(220.)),
                ),
        );
    } else if v.menu.confirming_sign_out {
        body = body.child(
            div()
                .p(s(50.))
                .flex()
                .flex_col()
                .gap(s(20.))
                .child(
                    div()
                        .text_size(s(32.))
                        .child(t.t("Выйти из Microsoft?", "Sign out of Microsoft?")),
                )
                .children(
                    [
                        (Action::Cancel, t.t("Отмена", "Cancel")),
                        (Action::ConfirmSignOut, t.t("Выйти", "Sign out")),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (command, label))| {
                        action(
                            ("signout", index),
                            div().p(s(14.)).child(label),
                            command,
                            v.menu.browser_cancel == (index == 0),
                            accent,
                            unit,
                            cx,
                        )
                        .w(s(270.))
                    }),
                ),
        );
    } else if let Some(DevicePrompt {
        code,
        prefilled,
        qr,
        ..
    }) = &v.device
    {
        let info = div()
            .max_w(s(485.))
            .flex()
            .flex_col()
            .gap(s(18.))
            .child(
                div()
                    .text_size(s(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.t("Войдите с телефона", "Sign in on your phone")),
            )
            .child(t.t(
                "Отсканируйте QR-код. При необходимости введите код вручную.",
                "Scan the QR code. Enter the code manually if prompted.",
            ))
            .child(div().text_size(s(28.)).child(code.clone()))
            .child(div().text_color(rgb(MUTED)).child(if *prefilled {
                t.t("Код уже подставлен в ссылку", "The link includes the code")
            } else {
                "microsoft.com/link"
            }))
            .child(action(
                ("qr", 0),
                div()
                    .p(s(12.))
                    .child(t.t("Открыть в браузере", "Open in browser")),
                Action::Browser,
                !v.menu.browser_cancel,
                accent,
                unit,
                cx,
            ))
            .child(action(
                ("qr", 1),
                div().p(s(12.)).child(t.t("Отмена", "Cancel")),
                Action::Cancel,
                v.menu.browser_cancel,
                accent,
                unit,
                cx,
            ));
        body = body.child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(s(64.))
                .children(qr.iter().map(|qr| login_qr(qr.clone(), s(5.5))))
                .child(info),
        );
    } else if v.menu.tab == Tab::Settings {
        let current_rows = rows(
            v.prefs,
            &t,
            v.account.is_some(),
            v.consoles.len(),
            v.menu.section,
            v.lsfg_missing,
            v.menu.video_pc,
        );
        let side = div()
            .w(s(295.))
            .flex_none()
            .border_r_1()
            .border_color(rgb(LINE))
            .p(s(20.))
            .flex()
            .flex_col()
            .gap(s(5.))
            .children(section_labels(&t).into_iter().enumerate().map(|(i, name)| {
                action(
                    ("section", i),
                    div()
                        .w_full()
                        .h(s(49.))
                        .px(s(16.))
                        .flex()
                        .items_center()
                        .bg(rgb(if v.menu.section == i { CARD } else { CANVAS }))
                        .child(name),
                    Action::Section(i),
                    v.menu.section == i && v.menu.row.is_none() && v.menu.focused_tab.is_none(),
                    accent,
                    unit,
                    cx,
                )
                .border_color(rgb(
                    if v.menu.section == i && v.menu.row.is_none() && v.menu.focused_tab.is_none() {
                        accent
                    } else {
                        CANVAS
                    },
                ))
            }));
        let mut active_index = 0;
        let content = div()
            .flex_1()
            .min_w_0()
            .p(s(32.))
            .flex()
            .flex_col()
            .gap(s(10.))
            .child(
                div()
                    .text_size(s(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb(s(8.))
                    .child(section_labels(&t)[v.menu.section]),
            )
            .children(current_rows.into_iter().enumerate().map(|(i, mut row)| {
                if v.shortcut_edit.is_some_and(|action| row.action == Some(Action::RecordShortcut(action))) {
                    row.value = t.t("Нажмите сочетание…", "Press a shortcut…").into();
                    row.hint = t.t("Ctrl + буква, цифра или точка · Del отключает · Esc отменяет",
                        "Ctrl + letter, number or period · Delete turns off · Esc cancels");
                }
                let warns = row.warning && row.value.is_empty();
                let card = look(Part::Card, warns, accent);
                let inner = div()
                    .bg(rgb(if warns { WARNING_CARD } else { CARD }))
                    .border(s(card.border))
                    .border_color(rgb(card.color))
                    .rounded(s(10.))
                    .min_h(s(62.))
                    .px(s(18.))
                    .py(s(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(s(16.))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(s(4.))
                        .child(div().when(warns, |d| d.text_color(rgb(WARNING))).child(row.label))
                        .when(!row.hint.is_empty(), |d| {
                            d.child(if row.warning {
                                div().text_size(s(17.)).text_color(rgb(TEXT))
                            } else {
                                div().text_size(s(14.)).text_color(rgb(MUTED))
                            }.child(row.hint))
                        }))
                    .child(if row.action == Some(Action::VideoTarget) {
                        // Both choices, the active one filled.
                        div().flex_none().flex().gap(s(6.)).children([("Xbox", false), (t.t("ПК", "PC"), true)].map(|(label, pc)| {
                            let active = v.menu.video_pc == pc;
                            let choice = look(Part::Choice, active, accent);
                            div().px(s(18.)).py(s(6.)).rounded(s(8.))
                                .bg(rgb(choice.color))
                                .text_color(rgb(if active { CANVAS } else { MUTED }))
                                .font_weight(choice.weight)
                                .child(label)
                        }))
                    } else {
                        div()
                            .flex_none()
                            .text_color(rgb(if row.warning { WARNING } else if row.action.is_some() { TEXT } else { MUTED }))
                            .child(row.value)
                    });
                if let Some(command) = row.action {
                    let selected = v.menu.row == Some(active_index) && v.menu.focused_tab.is_none();
                    active_index += 1;
                    action(
                        ("setting", i),
                        inner,
                        command,
                        selected,
                        if selected && v.menu.editing_value {
                            TEXT
                        } else {
                            accent
                        },
                        unit,
                        cx,
                    )
                    .into_any_element()
                } else {
                    inner.into_any_element()
                }
            }))
            .when(!v.status.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(s(17.))
                        .text_color(rgb(WARNING))
                        .child(v.status.clone()),
                )
            });
        body = body.child(div().size_full().flex().child(side).child(content));
    } else if v.menu.tab == Tab::Pc {
        use crate::pc::Computer;
        let open = v.menu.pc_open.as_deref().and_then(|id| v.pc_catalog.paired(id));
        let labels: Vec<String> = match open {
            Some(pc) => v.pc_catalog.apps(pc.id()).iter().map(|game| game.name.clone()).collect(),
            None => v.pc_catalog.pcs.iter().map(|computer| match computer {
                Computer::Paired(pc) => pc.name.clone(),
                Computer::Unpaired(pc) => format!("{}: {}", t.t("Сопрячь", "Pair"), pc.name),
                Computer::Offline(pc) => format!("{} · {}", pc.name, t.t("не в сети", "offline")),
            }).chain([t.t("Добавить ПК по адресу", "Add a PC by address").to_owned()]).collect(),
        };
        // Only a PC's apps have covers; the PC list has none.
        let keys: Vec<String> = open.map(|pc| v.pc_catalog.apps(pc.id()).iter().map(|game| game.cover()).collect())
            .unwrap_or_default();
        let covers = labels.iter().enumerate().map(|(index, _)| keys.get(index).map(String::as_str)).collect();
        let loading = v.pc_loading.then(|| t.t("Поиск ПК…", "Looking for PCs…"));
        let none_found = open.is_none() && v.pc_catalog.pcs.is_empty() && loading.is_none();
        body = body.child(library(v, Library {
            id: if open.is_some() { "pc-game" } else { "pc" },
            title: open.map_or(t.t("ПК", "PCs"), |pc| pc.name.as_str()),
            names: labels.iter().map(String::as_str).collect(), covers, cover_set: &crate::pc::COVERS,
            selected: if open.is_some() { v.menu.pc_game } else { v.menu.pc },
            loading,
            error: v.pc_error.as_deref().or(none_found.then(||
                t.t("ПК с Sunshine в сети не найдены.", "No PC with Sunshine found on the network."))),
            empty: t.t("На этом ПК нет приложений.", "This PC has no apps."),
            refresh: t.t("Обновить список", "Refresh list"),
            running: open.and_then(|pc| v.pc_catalog.apps(pc.id()).iter().position(|game| game.running)),
            lead: library_lead(v),
            searchable: open.is_some(),
        }, accent, unit, cx));
    } else if v.account.is_none() {
        let waiting = v.sign_in.is_some();
        body = hero(body, unit).child(
            div()
                .relative()
                .pl(s(86.))
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .gap(s(18.))
                .child(img("branding/icon.png").w(s(88.)).h(s(88.)).rounded(s(20.)))
                .child(
                    div()
                        .text_size(s(43.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if v.menu.tab == Tab::Cloud { "Xbox Cloud Gaming" }
                               else { t.t("Стриминг с вашей Xbox", "Stream from your Xbox") }),
                )
                .child(div().max_w(s(530.)).text_color(rgb(0xc9d3d0)).child(if v.menu.tab == Tab::Cloud {
                    t.t("Войдите в аккаунт Microsoft для доступа к облачным играм.", "Sign in to Microsoft to access cloud games.")
                } else {
                    t.t("Войдите в аккаунт Microsoft, к которому привязана консоль.", "Sign in to the Microsoft account your console uses.")
                }))
                .child(
                    action(
                        ("welcome", 0),
                        div().p(s(14.)).bg(rgb(primary)).child(if waiting {
                            t.t("Отмена", "Cancel")
                        } else {
                            t.t("Войти через Microsoft", "Sign in with Microsoft")
                        }),
                        if waiting {
                            Action::Cancel
                        } else {
                            Action::SignIn
                        },
                        true,
                        accent,
                        unit,
                        cx,
                    )
                    .w(s(290.)),
                )
                .child(
                    div()
                        .text_size(s(15.))
                        .text_color(rgb(MUTED))
                        .child(v.status.clone()),
                ),
        );
    } else if v.menu.tab == Tab::Cloud {
        let names = v.cloud_catalog.iter().flatten().map(|game| game.name.as_str()).collect();
        let covers = v.cloud_catalog.iter().flatten().map(|game| game.cover.as_deref()).collect();
        body = body.child(library(v, Library {
            id: "cloud-game", title: "Xbox Cloud Gaming", names, covers, cover_set: &crate::cloud::COVERS,
            selected: v.menu.cloud_game,
            loading: v.cloud_loading.then(|| if v.cloud_catalog.is_some() {
                t.t("Обновление каталога…", "Refreshing cloud library…")
            } else {
                t.t("Загрузка каталога…", "Loading cloud library…")
            }),
            error: v.cloud_error.as_deref(),
            empty: t.t("Для этого аккаунта нет доступных облачных игр.", "No cloud games are available for this account."),
            refresh: t.t("Обновить каталог", "Refresh library"),
            running: None,
            lead: 0,
            searchable: true,
        }, accent, unit, cx));
    } else {
        let heading = div()
            .flex()
            .items_end()
            .gap(s(18.))
            .child(
                div()
                    .text_size(s(34.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t.t("Консоли", "Consoles")),
            )
            .child(
                div()
                    .text_size(s(15.))
                    .text_color(rgb(MUTED))
                    .child(format!(
                        "{} {}",
                        v.consoles.len(),
                        t.t("в аккаунте", "on this account")
                    )),
            );
        let start = (v.menu.console / 3) * 3;
        let cards = div().flex().gap(s(22.)).children(
            v.consoles
                .iter()
                .enumerate()
                .skip(start)
                .take(3)
                .map(|(i, item)| {
                    let name = if item.name.is_empty() {
                        if item.model.is_empty() {
                            "Xbox"
                        } else {
                            &item.model
                        }
                    } else {
                        &item.name
                    };
                    let state = item.power.to_lowercase();
                    let power = match state.as_str() {
                        "on" => t.t("Включена", "On"),
                        "standby" | "connectedstandby" => t.t("Режим ожидания", "Standby"),
                        _ => t.t("Не в сети", "Offline"),
                    };
                    let card = div()
                        .w(s(345.))
                        .bg(rgb(CARD))
                        .rounded(s(12.))
                        .overflow_hidden()
                        .child(
                            div()
                                .w_full()
                                .h(s(178.))
                                .relative()
                                .overflow_hidden()
                                .child(
                                    img("branding/hero.png")
                                        .absolute()
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .child(div().absolute().size_full().bg(linear_gradient(
                                    180.,
                                    linear_color_stop(rgba(0x142b2420), 0.),
                                    linear_color_stop(rgba(0x0f211eee), 1.),
                                ))),
                        )
                        .child(
                            div()
                                .p(s(16.))
                                .flex()
                                .flex_col()
                                .gap(s(10.))
                                .child(
                                    div()
                                        .text_size(s(24.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(name.to_string()),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(MUTED))
                                        .text_size(s(15.))
                                        .child(format!("{}  ·  {}", item.model, power)),
                                )
                                .child(
                                    div()
                                        .mt(s(3.))
                                        .p(s(12.))
                                        .text_center()
                                        .bg(rgb(primary))
                                        .rounded(s(9.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(if state == "on" {
                                            t.t("Играть", "Play")
                                        } else {
                                            t.t("Включить и играть", "Wake and play")
                                        }),
                                ),
                        );
                    action(
                        ("console-card", i),
                        card,
                        Action::Play(i),
                        v.menu.console == i && v.menu.focused_tab.is_none(),
                        accent,
                        unit,
                        cx,
                    )
                }),
        );
        body = body.child(
            div()
                .p(s(38.))
                .size_full()
                .flex()
                .flex_col()
                .gap(s(20.))
                .child(heading)
                .child(cards)
                .when(v.consoles.is_empty(), |el| {
                    el.child(
                        action(
                            ("refresh", 0),
                            div()
                                .p(s(12.))
                                .child(t.t("Обновить список", "Refresh consoles")),
                            Action::Refresh,
                            v.menu.focused_tab.is_none(),
                            accent,
                            unit,
                            cx,
                        )
                        .w(s(240.)),
                    )
                })
                .child(
                    div()
                        .text_size(s(16.))
                        .text_color(rgb(MUTED))
                        .child(format!(
                            "{}p · {} · LSFG {} · {} {}",
                            v.prefs.height,
                            t.t("Вписать", "Fit"),
                            if v.prefs.lsfg_enabled {
                                t.t("вкл.", "on")
                            } else {
                                t.t("выкл.", "off")
                            },
                            v.prefs.bitrate_mbps,
                            t.t("Мбит/с", "Mbps")
                        )),
                )
                .when(!v.status.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(s(15.))
                            .text_color(rgb(MUTED))
                            .child(v.status.clone()),
                    )
                }),
        );
    }
    div()
        .id("deck")
        .size_full()
        .bg(rgb(CANVAS))
        .text_color(rgb(TEXT))
        .text_size(s(18.))
        .flex()
        .flex_col()
        .track_focus(&v.keyboard_focus)
        .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
            if view.shortcut_key(ev) { cx.notify(); return; }
            if view.type_into_stream(&ev.keystroke) { return; }
            if view.type_into_search(&ev.keystroke) { cx.notify(); return; }
            let mapped = Key::parse(ev.keystroke.key.as_str());
            if let Some(key) = mapped {
                view.menu_key(key, window, cx);
                cx.notify();
            }
        }))
        .child(top)
        .child(body)
        .child(footer)
        .into_any_element()
}

/// What a key asks of a PC dialog.
#[derive(Debug, PartialEq)]
pub enum PcStep {
    Close,
    QuitApp,
    Add,
    Save,
    ConfirmForget,
    Forget,
    Exit,
}

/// The step a key asks of a PC dialog, or `None` to keep it, maybe changed.
pub fn pc_dialog_step(dialog: &mut PcDialog, key: Key) -> Option<PcStep> {
    match (dialog, key) {
        (_, Key::Back) => Some(PcStep::Close),
        (PcDialog::Quit(_), Key::Accept) => Some(PcStep::QuitApp),
        (PcDialog::Exit, Key::Accept) => Some(PcStep::Exit),
        (PcDialog::Address(address), Key::Accept) if !address.is_empty() => Some(PcStep::Add),
        (PcDialog::Edit { address_focus, .. }, Key::Up | Key::Down) => {
            *address_focus = key == Key::Down;
            None
        }
        (PcDialog::Edit { name, address, .. }, Key::Accept)
            if !name.trim().is_empty() && !address.trim().is_empty() => Some(PcStep::Save),
        (PcDialog::Edit { .. }, Key::Quit) => Some(PcStep::ConfirmForget),
        (PcDialog::Forget { .. }, Key::Accept) => Some(PcStep::Forget),
        _ => None,
    }
}

/// Adds a typed character of a host name or an IP address, or removes one on
/// backspace. Returns whether the keystroke edited the address.
pub fn edit_address(address: &mut String, key: &str, typed: Option<&str>) -> bool {
    if key == "backspace" {
        address.pop();
        return true;
    }
    match typed {
        Some(text) if !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || ".:-".contains(c)) => {
            address.push_str(text);
            true
        }
        _ => false,
    }
}

fn pc_dialog(v: &RemotePlay, dialog: &PcDialog, t: &Text, accent: u32, unit: f32, cx: &mut Context<RemotePlay>) -> AnyElement {
    let s = |p| px(p * unit);
    let screen = div().id("pc-dialog").size_full().bg(rgb(CANVAS)).text_color(rgb(TEXT)).track_focus(&v.keyboard_focus)
        .flex().flex_col().items_center().justify_center().gap(s(18.))
        .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
            if !view.type_into_address(&ev.keystroke) && let Some(key) = Key::parse(ev.keystroke.key.as_str()) {
                view.menu_key(key, window, cx);
            }
            cx.notify();
        }));
    let choices = |accept: &'static str, back: &'static str, cx: &mut Context<RemotePlay>| div().flex().gap(s(24.))
        .text_color(rgb(accent))
        .child(dialog_choice("pc-dialog-accept", accept, Key::Accept, unit, cx))
        .child(dialog_choice("pc-dialog-back", back, Key::Back, unit, cx));
    match dialog {
        PcDialog::Exit => screen
            .child(div().text_size(s(30.)).child(t.t("Выйти из Playwake?", "Exit Playwake?")))
            .child(choices(t.t("A Выйти", "A Exit"), t.t("B Отмена", "B Cancel"), cx)),
        PcDialog::Quit(game) => screen
            .child(div().text_size(s(30.)).child(format!("{} {}?", t.t("Завершить", "Quit"), game.name)))
            .child(div().max_w(s(820.)).text_center().text_color(rgb(MUTED)).child(t.t(
                "Несохранённый прогресс в игре будет потерян.", "Unsaved progress in a game will be lost.")))
            .child(choices(t.t("A Завершить", "A Quit"), t.t("B Отмена", "B Cancel"), cx)),
        PcDialog::Edit { name, address, address_focus, .. } => {
            let field = |key, label: &'static str, text: &str, focused: bool, cx: &mut Context<RemotePlay>|
                div().flex().flex_col().gap(s(4.)).child(label.to_owned())
                    .child(div().id(if key == Key::Up { "pc-edit-name" } else { "pc-edit-address" })
                        .min_w(s(420.)).px(s(18.)).py(s(12.)).rounded(s(10.)).bg(rgb(CARD)).cursor_pointer()
                        .border(s(2.)).border_color(rgb(if focused { accent } else { LINE }))
                        .child(format!("{text}{}", if focused { "▏" } else { "" }))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.menu_key(key, window, cx);
                            cx.notify();
                        })));
            screen
                .child(div().text_size(s(30.)).child(t.t("Редактировать ПК", "Edit PC")))
                .child(field(Key::Up, t.t("Имя", "Name"), name, !address_focus, cx))
                .child(field(Key::Down, t.t("IP-адрес или имя хоста", "IP address or hostname"), address, *address_focus, cx))
                .child(div().text_color(rgb(MUTED)).child(t.t(
                    "↑↓ Выбор поля · Steam + X Клавиатура", "↑↓ Select field · Steam + X Keyboard")))
                .child(choices(t.t("A Сохранить", "A Save"), t.t("B Отмена", "B Cancel"), cx)
                    .child(dialog_choice("pc-edit-forget", t.t("X Удалить ПК…", "X Remove PC…"), Key::Quit, unit, cx)))
        }
        PcDialog::Forget { name, .. } => screen
            .child(div().text_size(s(30.)).child(format!("{} «{name}»?", t.t("Удалить", "Remove"))))
            .child(div().text_color(rgb(MUTED)).child(t.t(
                "Для стрима потребуется снова сопрячь ПК.", "Pair with this PC again to stream from it.")))
            .child(choices(t.t("A Удалить ПК", "A Remove PC"), t.t("B Отмена", "B Cancel"), cx)),
        PcDialog::Address(address) => screen
            .child(div().text_size(s(30.)).child(t.t("Добавить ПК по адресу", "Add a PC by address")))
            .child(div().text_color(rgb(MUTED)).child(t.t(
                "Введите IP-адрес или имя ПК с Sunshine.", "Enter the IP address or name of the PC with Sunshine.")))
            .child(div().min_w(s(420.)).px(s(18.)).py(s(12.)).bg(rgb(CARD)).rounded(s(10.)).text_size(s(26.))
                .child(format!("{address}▏")))
            .child(div().text_color(rgb(MUTED)).child(t.t("Клавиатура Steam: Steam + X", "Steam keyboard: Steam + X")))
            .child(choices(t.t("A Добавить", "A Add"), t.t("B Отмена", "B Cancel"), cx)),
    }
    .into_any_element()
}

/// A paged grid of names: the cloud catalog, the PCs, or the apps of a PC.
/// Each tile does what `order` gives for it.
struct Library<'a> {
    id: &'static str,
    title: &'a str,
    /// Every name, in catalog order.
    names: Vec<&'a str>,
    /// The cover URL of each name, and where the cover cache keeps them.
    covers: Vec<Option<&'a str>>,
    cover_set: &'static crate::covers::Set,
    /// The selected position in the view.
    selected: usize,
    loading: Option<&'static str>,
    error: Option<&'a str>,
    empty: &'static str,
    refresh: &'static str,
    /// The app the PC runs, which offers resume and quit on its tile.
    running: Option<usize>,
    /// Tiles on a shelf of their own above the grid (the running app).
    lead: usize,
    /// Games, which a search filters and the letter rail files.
    searchable: bool,
}

/// A tile for a game whose cover is missing or still on its way: a colour
/// of its own from the name, and `mark`, its first letters, large.
fn placeholder(name: &str, mark: String, unit: f32) -> Div {
    let s = |p| px(p * unit);
    let hue = f32::from(hue(name)) / 360.;
    div().size_full().relative().flex().flex_col().items_center().justify_center()
        .bg(linear_gradient(160., linear_color_stop(hsla(hue, 0.45, 0.36, 1.), 0.),
            linear_color_stop(hsla((hue + 0.1) % 1., 0.5, 0.16, 1.), 1.)))
        .child(div().text_size(s(52.)).font_weight(FontWeight::BOLD).text_color(rgba(0xffffffd9)).child(mark))
}

fn library(v: &RemotePlay, list: Library, accent: u32, unit: f32, cx: &mut Context<RemotePlay>) -> Div {
    let s = |p| px(p * unit);
    let t = Text(v.prefs.russian());
    let games = &list.names;
    let actions = order(v);
    let view = if list.searchable { library_view(games, &v.menu.search) } else { (0..games.len()).collect() };
    let columns = if v.menu.columns == 0 { 3 } else { v.menu.columns };
    let mut header = div().flex().items_center().gap(s(16.))
        .child(div().text_size(s(34.)).font_weight(FontWeight::SEMIBOLD).child(list.title.to_owned()));
    // With names on show, a refresh is a note in the header, so the grid
    // does not jump.
    if let (Some(loading), false) = (list.loading, games.is_empty()) {
        header = header.child(div().text_size(s(15.)).text_color(rgb(MUTED)).child(loading));
    }
    if list.searchable && !games.is_empty() {
        header = header.child(div().text_color(rgb(MUTED)).child(if view.len() == games.len() {
            games.len().to_string() } else { format!("{} / {}", view.len(), games.len()) }));
        let typing = v.menu.searching;
        let field = if v.menu.search.is_empty() && !typing {
            div().text_color(rgb(MUTED)).child(t.t("Поиск · View", "Search · View"))
        } else {
            div().child(format!("{}{}", v.menu.search, if typing { "▏" } else { "" }))
        };
        header = header.child(div().flex_1()).child(div().id((list.id, usize::MAX - 1)).w(s(320.)).h(s(40.)).px(s(14.))
            .flex().items_center().rounded(s(10.)).bg(rgb(CARD)).border(s(2.))
            .border_color(rgb(if typing { accent } else { LINE })).cursor_pointer().child(field)
            .on_click(cx.listener(|view, _, window, cx| { view.activate(Action::Search, 1, window, cx); cx.notify(); })));
    }
    let mut page = div().p(s(LIBRARY_PAD)).pb(s(12.)).size_full().flex().flex_col().gap(s(16.)).child(header);
    if let (Some(loading), true) = (list.loading, games.is_empty()) {
        page = page.child(div().text_color(rgb(MUTED)).child(loading));
    }
    if let Some(error) = list.error {
        page = page.child(div().text_color(rgb(MUTED)).child(error.to_owned()));
    }
    if games.is_empty() && list.loading.is_none() {
        if list.error.is_none() {
            page = page.child(list.empty);
        }
        return page.child(action((list.id, usize::MAX), div().p(s(12.))
            .child(list.refresh), Action::Refresh,
            v.menu.focused_tab.is_none(), accent, unit, cx).w(s(240.)));
    }
    if view.is_empty() {
        return page.child(div().text_color(rgb(MUTED)).child(format!("{} «{}»",
            t.t("Ничего не найдено по", "Nothing matches"), v.menu.search)));
    }
    // The selected row scrolls into sight once, when it changes, so the grid
    // still scrolls by touch.
    // The shelf above the grid (the running app) and its heading take the
    // grid's first two items.
    let lead = list.lead.min(view.len());
    let selected = list.selected.min(view.len() - 1);
    // A shelf that comes or goes moves the selected row too.
    if v.library_scrolled.get() != Some((list.id, selected, lead)) {
        let item = if selected < lead { 0 } else { (if lead > 0 { 2 } else { 0 }) + (selected - lead) / columns };
        v.library_scroll.scroll_to_item(item);
        v.library_scrolled.set(Some((list.id, selected, lead)));
    }
    let focused = v.menu.focused_tab.is_none();
    let chip = |label: String| div().px(s(8.)).py(s(3.)).rounded(s(7.)).bg(rgba(0x000000b3)).text_size(s(13.)).child(label);
    // A cover and its name; on the shelf, the shelf says it runs.
    let cell = |position: usize, index: usize, shelf: bool, cx: &mut Context<RemotePlay>| {
        let selected = list.selected == position && focused;
        let name = games[index];
        let key = list.covers.get(index).copied().flatten();
        let cover = key.and_then(|key| crate::covers::file(list.cover_set, key));
        let command = actions.get(position).copied().unwrap_or(Action::Refresh);
        let mark = if command == Action::PcAdd { "+".to_owned() } else { monogram(name) };
        let art = match cover {
            Some(path) => img(path).size_full().object_fit(ObjectFit::Cover).into_any_element(),
            None if key.is_some() && v.covers_loading > 0 => placeholder(name, mark, unit)
                .with_animation(("cover-loading", index), Animation::new(std::time::Duration::from_millis(1400))
                    .repeat().with_easing(pulsating_between(0.55, 1.)), |tile, delta| tile.opacity(delta))
                .into_any_element(),
            None => placeholder(name, mark, unit).into_any_element(),
        };
        let mut tile = div().w(s(TILE_W)).h(s(TILE_H)).rounded(s(10.)).overflow_hidden().relative().bg(rgb(CARD)).child(art);
        if let Action::PcHost(host) = command
            && let Some(crate::pc::Computer::Paired(pc) | crate::pc::Computer::Offline(pc)) = v.pc_catalog.pcs.get(host)
        {
            tile = tile.child(div().absolute().bottom(s(8.)).right(s(8.))
                .child(chip(t.t("X Изменить", "X Edit").into()).id(SharedString::from(format!("pc-edit:{}", pc.id())))
                    .cursor_pointer().on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.activate(Action::PcEdit(host), 1, window, cx);
                        cx.notify();
                    }))));
        }
        if list.running == Some(index) && !shelf {
            tile = tile.child(div().absolute().top(s(8.)).left(s(8.)).child(chip(t.t("● Запущено", "● Running").into())))
                .child(div().absolute().bottom(s(8.)).left(s(8.)).right(s(8.)).flex().justify_between()
                    .child(chip("▶ A".into()))
                    .child(chip("■ X".into()).id(("pc-quit", index)).cursor_pointer()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            view.activate(Action::PcQuit(index), 1, window, cx);
                            cx.notify();
                        }))));
        }
        let frame = look(Part::Cover, selected, accent);
        let label = look(Part::Name, selected, accent);
        let cover = div().flex().flex_col().gap(s(6.))
            .child(action((list.id, index), tile, command, selected, accent, unit, cx)
                .border(s(frame.border)).border_color(rgb(frame.color)).rounded(s(14.)))
            .child(div().w(s(TILE_W + 2. * frame.border)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_size(s(14.)).text_color(rgb(label.color)).font_weight(label.weight).child(name.to_owned()));
        if !shelf { return cover; }
        // Beside the running app: what it is and what A and X do.
        let button = |id: &'static str, label: &str, command: Action, cx: &mut Context<RemotePlay>| {
            div().id((id, index)).px(s(14.)).py(s(8.)).rounded(s(9.)).bg(rgb(CARD)).cursor_pointer().child(label.to_owned())
                .on_click(cx.listener(move |view, _, window, cx| { view.activate(command, 1, window, cx); cx.notify(); }))
        };
        div().flex().gap(s(20.)).child(cover).child(div().flex().flex_col().gap(s(10.)).pt(s(4.))
            .child(div().text_size(s(24.)).child(name.to_owned()))
            .child(div().text_color(rgb(accent)).child(t.t("● Запущено", "● Running")))
            .child(div().flex().gap(s(10.))
                .child(button("pc-continue", t.t("A Продолжить", "A Continue"), command, cx))
                .child(button("pc-end", t.t("X Завершить", "X End"), Action::PcQuit(index), cx))))
    };
    let heading = |label: &'static str| div().text_size(s(18.)).text_color(rgb(MUTED)).child(label);
    let mut items: Vec<Div> = Vec::new();
    if lead > 0 {
        items.push(div().flex().flex_col().gap(s(10.)).child(heading(t.t("Запущено на ПК", "Running on the PC")))
            .child(div().flex().gap(s(TILE_GAP)).children(view[..lead].iter().enumerate()
                .map(|(position, &index)| cell(position, index, true, cx)).collect::<Vec<_>>())));
        items.push(heading(t.t("Все игры", "All games")));
    }
    for (row, chunk) in view[lead..].chunks(columns).enumerate() {
        let tiles: Vec<Div> = chunk.iter().enumerate()
            .map(|(column, &index)| cell(lead + row * columns + column, index, false, cx)).collect();
        items.push(div().flex().gap(s(TILE_GAP)).children(tiles));
    }
    let grid = div().id((list.id, usize::MAX - 2)).flex_1().min_h(px(0.)).overflow_y_scroll().track_scroll(&v.library_scroll)
        .flex().flex_col().gap(s(14.)).children(items);
    // Letters to jump to, while the names are in their own order; the shelf has none.
    let mut letters: Vec<char> = Vec::new();
    if list.searchable && v.menu.search.is_empty() {
        for &index in &view[lead..] {
            let letter = initial(games[index]);
            if letters.last() != Some(&letter) { letters.push(letter); }
        }
    }
    let current = (list.selected >= lead).then(|| view.get(list.selected).map(|&index| initial(games[index]))).flatten();
    let rail = (letters.len() > 1).then(|| div().w(s(RAIL_W)).flex().flex_col().items_center().gap(s(1.))
        .children(letters.into_iter().enumerate().map(|(at, letter)| {
            let on = current == Some(letter);
            let mark = look(Part::Letter, on, accent);
            div().id(("letter", at)).w_full().text_center().rounded(s(6.)).text_size(s(13.)).cursor_pointer()
                .text_color(rgb(if on { CANVAS } else { MUTED })).bg(rgb(mark.color)).font_weight(mark.weight)
                .child(letter.to_string())
                .on_click(cx.listener(move |view, _, window, cx| { view.activate(Action::Letter(letter), 1, window, cx); cx.notify(); }))
        })));
    page = page.child(div().flex_1().min_h(px(0.)).flex().gap(s(RAIL_GAP)).child(grid).children(rail));
    if !v.status.is_empty() { page = page.child(div().text_color(rgb(MUTED)).child(v.status.clone())); }
    page
}

fn hero(body: Div, unit: f32) -> Div {
    body.child(
        img("branding/hero.png")
            .absolute()
            .size_full()
            .object_fit(ObjectFit::Cover),
    )
    .child(div().absolute().size_full().bg(linear_gradient(
        90.,
        linear_color_stop(rgba(0x0d1b19ff), 0.45),
        linear_color_stop(rgba(0x0d1b191c), 1.0),
    )))
    .min_h(px(200. * unit))
}

#[cfg(test)]
mod navigation_tests {
    use super::{Action, Confirm, Key, Menu, Tab};

    #[test]
    fn a_held_key_does_not_confirm_the_dialog_it_opened() {
        let ms = std::time::Duration::from_millis;
        let opened = std::time::Instant::now();
        let mut confirm = Confirm::opened(opened);
        // The key repeats after half a second and then every 40 ms.
        assert!((0..50).all(|repeat| !confirm.press(opened + ms(500 + repeat * 40))));
        assert!(confirm.press(opened + ms(500 + 49 * 40 + 1000)));
    }

    #[test]
    fn focus_and_active_tab_are_independent() {
        let mut menu = Menu::default();
        let consoles = [Action::Play(0)];
        assert_eq!(menu.navigate(Key::Up, &[], &consoles), None);
        assert_eq!(menu.focused_tab, Some(Tab::Xbox));
        assert_eq!(menu.navigate(Key::Right, &[], &consoles), None);
        assert_eq!(menu.focused_tab, Some(Tab::Cloud));
        assert_eq!(menu.tab, Tab::Xbox);
        assert_eq!(
            menu.navigate(Key::Accept, &[], &consoles),
            Some((Action::Cloud, 1))
        );
    }

    #[test]
    fn leaves_a_settings_row_without_back_and_switches_tabs_with_bumpers() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Settings);
        menu.select_section(1);
        let rows = [Action::Resolution, Action::Bitrate];
        menu.navigate(Key::Right, &rows, &[]);
        assert_eq!(menu.row, Some(0));
        menu.navigate(Key::Left, &rows, &[]);
        assert_eq!(menu.row, None);
        menu.navigate(Key::Right, &rows, &[]);
        menu.navigate(Key::Up, &rows, &[]);
        assert_eq!(menu.focused_tab, Some(Tab::Settings));
        assert_eq!(
            menu.navigate(Key::PreviousTab, &rows, &[]),
            Some((Action::Cloud, 1))
        );
        menu.select_tab(Tab::Xbox);
        assert_eq!(
            menu.navigate(Key::NextTab, &[], &[]),
            Some((Action::Cloud, 1))
        );
    }

    #[test]
    fn edits_only_when_the_value_is_activated() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Settings);
        let rows = [Action::Resolution];
        menu.navigate(Key::Right, &rows, &[]);
        assert_eq!(menu.navigate(Key::Accept, &rows, &[]), None);
        assert!(menu.editing_value);
        assert_eq!(
            menu.navigate(Key::Left, &rows, &[]),
            Some((Action::Resolution, -1))
        );
        menu.navigate(Key::Up, &rows, &[]);
        assert!(!menu.editing_value);
        assert_eq!(menu.focused_tab, Some(Tab::Settings));
    }

    #[test]
    fn the_pc_tab_is_reachable_only_where_it_is_available() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Cloud);
        assert_eq!(menu.navigate(Key::NextTab, &[], &[]), Some((Action::Settings, 1)));
        menu.pc_available = true;
        assert_eq!(menu.navigate(Key::NextTab, &[], &[]), Some((Action::Pc, 1)));
        menu.select_tab(Tab::Settings);
        assert_eq!(menu.navigate(Key::PreviousTab, &[], &[]), Some((Action::Pc, 1)));
    }

    #[test]
    fn the_pc_grid_moves_by_columns_and_starts_the_selected_game() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Pc);
        menu.open_pc("den");
        let games: Vec<Action> = (0..5).map(Action::PcGame).collect();
        menu.navigate(Key::Down, &[], &games);
        menu.navigate(Key::Right, &[], &games);
        assert_eq!(menu.pc_game, 4);
        assert_eq!(menu.cloud_game, 0);
        assert_eq!(menu.navigate(Key::Accept, &[], &games), Some((Action::PcGame(4), 1)));
    }

    #[test]
    fn x_quits_the_app_of_the_selected_tile_even_in_a_search() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Pc);
        menu.open_pc("den");
        // A search left one match: the catalog's fifth app.
        assert_eq!(menu.navigate(Key::Quit, &[], &[Action::PcGame(5)]), Some((Action::PcQuit(5), 1)));
        assert_eq!(menu.navigate(Key::Quit, &[], &[]), None);
    }

    #[test]
    fn down_moves_a_whole_row_of_the_grid() {
        let mut menu = Menu { columns: 4, ..Menu::default() };
        menu.select_tab(Tab::Cloud);
        let games: Vec<Action> = (0..12).map(Action::CloudGame).collect();
        menu.navigate(Key::Down, &[], &games);
        assert_eq!(menu.cloud_game, 4);
        menu.navigate(Key::Right, &[], &games);
        assert_eq!(menu.cloud_game, 5);
    }

    /// The running app's shelf sits above the grid: Down from it goes to
    /// the grid's first row, Up from that row back to it, and Up from the
    /// shelf to the tabs.
    #[test]
    fn the_running_apps_shelf_sits_between_the_tabs_and_the_grid() {
        use super::grid_step;
        let (lead, columns, last) = (1, 7, 21);
        assert_eq!(grid_step(0, lead, columns, last, true), Some(1));
        assert_eq!(grid_step(0, lead, columns, last, false), None);
        assert_eq!(grid_step(4, lead, columns, last, false), Some(0));
        assert_eq!(grid_step(4, lead, columns, last, true), Some(11));
        assert_eq!(grid_step(11, lead, columns, last, false), Some(4));
        // Without a shelf, the first row leads to the tabs, as before.
        assert_eq!(grid_step(3, 0, columns, last, false), None);
        assert_eq!(grid_step(3, 0, columns, last, true), Some(10));
        assert_eq!(grid_step(20, 0, columns, last, true), Some(21));
    }

    /// The focus marks a part with a colour only: its border and its text's
    /// weight, which take room, stay, so nothing grows, shrinks or moves.
    #[test]
    fn a_move_of_the_focus_changes_no_size() {
        use super::{look, Part};
        for part in [Part::Frame, Part::Cover, Part::Card, Part::Tab, Part::Name, Part::Letter, Part::Choice] {
            let (on, off) = (look(part, true, 0x123456), look(part, false, 0x123456));
            assert_eq!((on.border, on.weight), (off.border, off.weight), "{part:?}");
            assert_ne!(on.color, off.color, "{part:?}: the mark should still show");
        }
    }

    #[test]
    fn the_grid_fits_as_many_tiles_as_the_width_takes() {
        // Seven framed covers across a Steam Deck.
        assert_eq!(super::library_columns(1280.), 7);
        assert_eq!(super::library_columns(400.), 1);
    }

    #[test]
    fn the_jitter_buffer_is_offered_for_an_xbox_only() {
        let actions = |pc| super::rows(crate::session_store::Preferences::default(), &super::Text(false), false, 0, 1, None, pc)
            .into_iter().filter_map(|row| row.action).collect::<Vec<_>>();
        assert!(actions(false).contains(&Action::Jitter));
        assert!(!actions(true).contains(&Action::Jitter));
        assert!(actions(true).contains(&Action::PcHdr));
    }

    #[test]
    fn auto_pc_bitrate_shows_what_the_stream_asks_for_also_with_lsfg() {
        let shown = |lsfg_enabled| {
            let mut prefs = crate::session_store::Preferences::default();
            prefs.lsfg_enabled = lsfg_enabled;
            super::rows(prefs, &super::Text(false), false, 0, 1, None, true).into_iter()
                .find(|row| row.action == Some(Action::PcBitrate)).unwrap().value
        };
        let asked = |lsfg| crate::pc::bitrate_kbps(crate::media::pc_panel(&Default::default(), lsfg), 0) / 1000;
        assert_eq!(shown(true), format!("‹  Auto · {} Mbps  ›", asked(true)));
        assert_eq!(shown(false), format!("‹  Auto · {} Mbps  ›", asked(false)));
        assert_ne!(asked(true), asked(false));
    }

    #[test]
    fn switching_the_video_settings_leaves_no_row_being_edited() {
        let mut menu = Menu { row: Some(3), editing_value: true, ..Menu::default() };
        menu.switch_video_target();
        assert!(menu.video_pc);
        assert_eq!((menu.row, menu.editing_value), (Some(0), false));
    }

    #[test]
    fn back_leaves_a_pcs_apps_for_the_pc_list_and_keeps_its_selection() {
        let mut menu = Menu::default();
        menu.select_tab(Tab::Pc);
        let pcs = [Action::PcHost(0), Action::PcHost(1), Action::PcAdd];
        menu.navigate(Key::Right, &[], &pcs);
        assert_eq!(menu.navigate(Key::Accept, &[], &pcs), Some((Action::PcHost(1), 1)));
        menu.open_pc("den");
        let apps = [Action::PcGame(0), Action::PcGame(1)];
        menu.navigate(Key::Right, &[], &apps);
        assert_eq!((menu.pc, menu.pc_game), (1, 1));
        assert_eq!(menu.navigate(Key::Back, &[], &apps), Some((Action::PcList, 1)));
        menu.pc_open = None;
        assert_eq!(menu.navigate(Key::Back, &[], &pcs), Some((Action::Home, 1)));
        // Back on the home screen asks before closing Playwake.
        menu.select_tab(Tab::Xbox);
        assert_eq!(menu.navigate(Key::Back, &[], &[]), Some((Action::AskExit, 1)));
        // X on an app of a PC asks to quit it.
        menu.select_tab(Tab::Pc);
        menu.open_pc("den");
        assert_eq!(menu.navigate(Key::Quit, &[], &apps), Some((Action::PcQuit(menu.pc_game), 1)));
        // A stream started from the grid returns to it.
        menu.open_pc("den");
        menu.select_tab(Tab::Pc);
        assert_eq!(menu.pc_open.as_deref(), Some("den"));
    }

    #[test]
    fn a_new_catalog_closes_a_pc_that_is_gone_and_keeps_the_selections_inside() {
        let mut menu = Menu { pc: 5, pc_game: 7, ..Menu::default() };
        menu.pc_open = Some("den".into());
        let den = crate::pc::Catalog::one_pc("den", &["Desktop", "Hades"]);
        menu.follow_pcs(&den);
        assert_eq!((menu.pc_open.as_deref(), menu.pc, menu.pc_game), (Some("den"), 1, 1));
        menu.follow_pcs(&crate::pc::Catalog::default());
        assert_eq!((menu.pc_open, menu.pc, menu.pc_game), (None, 0, 0));
    }

    #[test]
    fn saved_pc_management_is_reachable_and_requires_removal_confirmation() {
        use super::{PcDialog, PcStep, pc_dialog_step};
        let mut menu = Menu { tab: Tab::Pc, ..Menu::default() };
        assert_eq!(menu.navigate(Key::Quit, &[], &[Action::PcHost(0)]), Some((Action::PcEdit(0), 1)));

        let mut edit = PcDialog::Edit {
            id: "host".into(), name: "PC".into(), address: "pc.local".into(), address_focus: false,
        };
        assert_eq!(pc_dialog_step(&mut edit, Key::Down), None);
        assert!(matches!(edit, PcDialog::Edit { address_focus: true, .. }));
        assert_eq!(pc_dialog_step(&mut edit, Key::Accept), Some(PcStep::Save));
        assert_eq!(pc_dialog_step(&mut edit, Key::Quit), Some(PcStep::ConfirmForget));
        let mut confirm = PcDialog::Forget { id: "host".into(), name: "PC".into() };
        assert_eq!(pc_dialog_step(&mut confirm, Key::Back), Some(PcStep::Close));
        assert_eq!(pc_dialog_step(&mut confirm, Key::Accept), Some(PcStep::Forget));
    }

    #[test]
    fn quitting_the_app_or_playwake_asks_first() {
        use super::{PcDialog, PcStep, pc_dialog_step};
        let game = crate::pc::Catalog::one_pc("den", &["Hades"]).games[0].clone();
        // Both open with another button than A, so A answers at once.
        let mut exit = PcDialog::Exit;
        assert_eq!(pc_dialog_step(&mut exit, Key::Accept), Some(PcStep::Exit));
        assert_eq!(pc_dialog_step(&mut exit, Key::Back), Some(PcStep::Close));
        let mut quit = PcDialog::Quit(game);
        assert_eq!(pc_dialog_step(&mut quit, Key::Accept), Some(PcStep::QuitApp));
        let mut address = PcDialog::Address(String::new());
        assert_eq!(pc_dialog_step(&mut address, Key::Accept), None);
        address = PcDialog::Address("192.0.2.10".into());
        assert_eq!(pc_dialog_step(&mut address, Key::Accept), Some(PcStep::Add));
    }

    #[test]
    fn typing_an_address_takes_host_characters_and_backspace() {
        let mut address = String::new();
        for typed in ["1", "9", "2", ".", "a"] { assert!(super::edit_address(&mut address, typed, Some(typed))); }
        assert!(!super::edit_address(&mut address, "space", Some(" ")));
        assert!(!super::edit_address(&mut address, "enter", None));
        assert!(super::edit_address(&mut address, "backspace", None));
        assert_eq!(address, "192.");
    }
}
