//! Menus driven by a controller, the same on every frontend: the menu keys a
//! pad's state gives, and where the selection goes between groups of items.

use crate::route::Routed;

/// A menu command, from a pad or from the SteamOS worker's text keys. The
/// values are the codes of the C ABI.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
    /// X: quits the app the PC runs.
    Quit,
    /// View: searches the library.
    Search,
    /// The triggers: the first name of the previous or next letter.
    PreviousLetter,
    NextLetter,
    Settings,
    Refresh,
    PreviousTab,
    NextTab,
}

impl Key {
    pub const ALL: [Self; 14] = [
        Self::Up, Self::Down, Self::Left, Self::Right, Self::Accept, Self::Back, Self::Quit, Self::Search,
        Self::PreviousLetter, Self::NextLetter, Self::Settings, Self::Refresh, Self::PreviousTab, Self::NextTab,
    ];

    pub fn parse(key: &str) -> Option<Self> {
        Some(match key {
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            "accept" | "enter" | "return" => Self::Accept,
            "back" | "escape" => Self::Back,
            "quit" | "delete" => Self::Quit,
            "search" => Self::Search,
            "previous-letter" => Self::PreviousLetter,
            "next-letter" => Self::NextLetter,
            "settings" => Self::Settings,
            "refresh" => Self::Refresh,
            "previous-tab" => Self::PreviousTab,
            "next-tab" => Self::NextTab,
            _ => return None,
        })
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }
}

/// Where the selection is: item `index` of group `group`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Focus {
    pub group: usize,
    pub index: usize,
}

/// Items in rows of `columns`, in reading order: a list has one column, a
/// row of buttons as many as it has buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Group {
    pub count: usize,
    pub columns: usize,
    /// Up or Down into it selects the first item of the row it reaches,
    /// whatever the column: a row whose other items end something is left
    /// to a step aside (Resume, then Quit).
    pub row_start: bool,
}

/// Where a direction key moves the selection over `groups`, shown top to
/// bottom. Other keys leave it.
pub fn step(groups: &[Group], focus: Focus, key: Key) -> Focus {
    let filled = |group: usize| groups.get(group).is_some_and(|g| g.count > 0);
    let Some(group) = Some(focus.group).filter(|&g| filled(g)).or_else(|| (0..groups.len()).find(|&g| filled(g))) else {
        return focus;
    };
    if group != focus.group { return Focus { group, index: 0 }; }
    let Group { count, columns, .. } = groups[group];
    let columns = columns.max(1);
    let index = focus.index.min(count - 1);
    let column = index % columns;
    let last_row = (count - 1) / columns;
    let enter = |group: usize, from_below: bool| {
        let Group { count, columns, row_start: at_start } = groups[group];
        let columns = columns.max(1);
        let row_start = if from_below { (count - 1) / columns * columns } else { 0 };
        let column = if at_start { 0 } else { column.min(columns - 1) };
        Focus { group, index: (row_start + column).min(count - 1) }
    };
    let index = match key {
        Key::Left => index.saturating_sub(1),
        Key::Right => (index + 1).min(count - 1),
        Key::Up if index >= columns => index - columns,
        Key::Up => return (0..group).rev().find(|&g| filled(g)).map_or(Focus { group, index }, |g| enter(g, true)),
        Key::Down if index / columns < last_row => (index + columns).min(count - 1),
        Key::Down => return (group + 1..groups.len()).find(|&g| filled(g)).map_or(Focus { group, index }, |g| enter(g, false)),
        _ => index,
    };
    Focus { group, index }
}

/// How long a direction is held before it repeats, and how often then.
pub const REPEAT_DELAY_MS: f64 = 400.0;
pub const REPEAT_EVERY_MS: f64 = 110.0;

/// Turns a pad's state into menu keys: a key on each press, and a held
/// direction again and again.
#[derive(Default)]
pub struct PadKeys {
    /// The keys held, one bit each by code.
    held: u16,
    /// Of those, the ones the stick and the triggers hold, which let go at a
    /// lower threshold than they press at.
    analog: u16,
    primed: bool,
    /// The direction that repeats and when it does next.
    repeat: Option<(Key, f64)>,
}

/// The SteamOS menu's stick threshold; a stick lets go of its key only well
/// inside it, so one near it does not chatter.
const STICK_PRESS: i32 = 18_000;
const STICK_RELEASE: i32 = 12_000;
/// A trigger presses past a quarter of its travel and lets go below an eighth.
const TRIGGER_PRESS: u16 = u16::MAX / 4;
const TRIGGER_RELEASE: u16 = u16::MAX / 8;

/// The wire masks of the buttons (media-worker/src/input.rs).
const BUTTONS: [(u16, Key); 12] = [
    (16, Key::Accept), (32, Key::Back), (64, Key::Quit), (128, Key::Refresh),
    (4096, Key::PreviousTab), (8192, Key::NextTab), (8, Key::Search), (4, Key::Settings),
    (256, Key::Up), (512, Key::Down), (1024, Key::Left), (2048, Key::Right),
];

impl Key {
    fn bit(self) -> u16 {
        1 << self as u8
    }

    fn is_direction(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }
}

impl PadKeys {
    /// Forgets what is held; the next state only primes, so a button still
    /// down from a closed stream or dialog does nothing.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The keys `pad` gives at `now_ms`; call it at every input tick.
    pub fn feed(&mut self, pad: &Routed, now_ms: f64) -> Vec<Key> {
        let (held, analog) = self.held_keys(pad);
        let pressed = held & !self.held;
        self.held = held;
        self.analog = analog;
        if !std::mem::replace(&mut self.primed, true) {
            return Vec::new();
        }
        let mut keys: Vec<Key> = Key::ALL.into_iter().filter(|key| pressed & key.bit() != 0).collect();
        if let Some(&direction) = keys.iter().rev().find(|key| key.is_direction()) {
            self.repeat = Some((direction, now_ms + REPEAT_DELAY_MS));
        } else if let Some((key, at)) = self.repeat {
            if held & key.bit() == 0 {
                self.repeat = None;
            } else if now_ms >= at {
                keys.push(key);
                self.repeat = Some((key, now_ms + REPEAT_EVERY_MS));
            }
        }
        keys
    }

    /// The keys held, and those the stick and the triggers hold.
    fn held_keys(&self, pad: &Routed) -> (u16, u16) {
        let was = |key: Key| self.analog & key.bit() != 0;
        let stick = |value: i16, key: Key| {
            let value = i32::from(value);
            value > STICK_PRESS || was(key) && value > STICK_RELEASE
        };
        let trigger = |value: u16, key: Key| value > TRIGGER_PRESS || was(key) && value > TRIGGER_RELEASE;
        let [x, y, ..] = pad.axes;
        let buttons = BUTTONS.iter().filter(|(mask, _)| pad.buttons & mask != 0).fold(0, |held, (_, key)| held | key.bit());
        let mut analog = 0;
        for (on, key) in [
            (stick(x.saturating_neg(), Key::Left), Key::Left),
            (stick(x, Key::Right), Key::Right),
            (stick(y.saturating_neg(), Key::Up), Key::Up),
            (stick(y, Key::Down), Key::Down),
            (trigger(pad.lt, Key::PreviousLetter), Key::PreviousLetter),
            (trigger(pad.rt, Key::NextLetter), Key::NextLetter),
        ] {
            if on { analog |= key.bit(); }
        }
        (buttons | analog, analog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOUTH: u16 = 16;
    const EAST: u16 = 32;
    const WEST: u16 = 64;
    const NORTH: u16 = 128;
    const VIEW: u16 = 8;
    const MENU: u16 = 4;
    const LB: u16 = 4096;
    const RB: u16 = 8192;
    const DPAD_UP: u16 = 256;
    const DPAD_DOWN: u16 = 512;
    const DPAD_LEFT: u16 = 1024;
    const DPAD_RIGHT: u16 = 2048;

    fn pad(buttons: u16) -> Routed {
        Routed { axes: [0; 4], buttons, lt: 0, rt: 0 }
    }

    fn stick(x: i16, y: i16) -> Routed {
        Routed { axes: [x, y, 0, 0], buttons: 0, lt: 0, rt: 0 }
    }

    fn primed() -> PadKeys {
        let mut keys = PadKeys::default();
        assert!(keys.feed(&pad(0), 0.0).is_empty());
        keys
    }

    #[test]
    fn buttons_give_the_steamos_keys() {
        let cases = [
            (SOUTH, Key::Accept), (EAST, Key::Back), (WEST, Key::Quit), (NORTH, Key::Refresh),
            (LB, Key::PreviousTab), (RB, Key::NextTab), (VIEW, Key::Search), (MENU, Key::Settings),
            (DPAD_UP, Key::Up), (DPAD_DOWN, Key::Down), (DPAD_LEFT, Key::Left), (DPAD_RIGHT, Key::Right),
        ];
        for (button, key) in cases {
            let mut keys = primed();
            assert_eq!(keys.feed(&pad(button), 10.0), vec![key], "button {button}");
        }
    }

    #[test]
    fn a_held_button_gives_its_key_once() {
        let mut keys = primed();
        assert_eq!(keys.feed(&pad(SOUTH), 10.0), vec![Key::Accept]);
        assert!(keys.feed(&pad(SOUTH), 2_000.0).is_empty());
        assert!(keys.feed(&pad(0), 2_010.0).is_empty());
        assert_eq!(keys.feed(&pad(SOUTH), 2_020.0), vec![Key::Accept]);
    }

    #[test]
    fn the_first_state_only_primes() {
        let mut keys = PadKeys::default();
        assert!(keys.feed(&pad(EAST | DPAD_DOWN), 0.0).is_empty());
        assert!(keys.feed(&pad(EAST | DPAD_DOWN), 1_000.0).is_empty(), "a primed hold does not repeat");
        assert_eq!(keys.feed(&pad(0), 1_010.0), vec![]);
        assert_eq!(keys.feed(&pad(EAST), 1_020.0), vec![Key::Back]);
    }

    #[test]
    fn reset_primes_again() {
        let mut keys = primed();
        keys.reset();
        assert!(keys.feed(&pad(EAST), 10.0).is_empty(), "the B that closed a stream does not go back");
        assert!(keys.feed(&pad(0), 20.0).is_empty());
        assert_eq!(keys.feed(&pad(EAST), 30.0), vec![Key::Back]);
    }

    #[test]
    fn the_left_stick_moves_past_the_steamos_threshold() {
        let mut keys = primed();
        assert!(keys.feed(&stick(17_000, 0), 10.0).is_empty());
        assert_eq!(keys.feed(&stick(19_000, 0), 20.0), vec![Key::Right]);
        let mut keys = primed();
        assert_eq!(keys.feed(&stick(0, -19_000), 10.0), vec![Key::Up], "the Y axis points down");
        let mut keys = primed();
        assert_eq!(keys.feed(&stick(0, 19_000), 10.0), vec![Key::Down]);
        let mut keys = primed();
        assert_eq!(keys.feed(&stick(-19_000, 0), 10.0), vec![Key::Left]);
    }

    #[test]
    fn a_stick_near_the_threshold_does_not_chatter() {
        let mut keys = primed();
        assert_eq!(keys.feed(&stick(19_000, 0), 10.0), vec![Key::Right]);
        assert!(keys.feed(&stick(17_000, 0), 20.0).is_empty());
        assert!(keys.feed(&stick(19_000, 0), 30.0).is_empty(), "still held between the thresholds");
        assert!(keys.feed(&stick(5_000, 0), 40.0).is_empty());
        assert_eq!(keys.feed(&stick(19_000, 0), 50.0), vec![Key::Right]);
    }

    #[test]
    fn a_d_pad_press_lends_the_stick_no_hold() {
        let mut keys = primed();
        let mut state = stick(15_000, 0);
        assert!(keys.feed(&state, 0.0).is_empty());
        state.buttons = DPAD_RIGHT;
        assert_eq!(keys.feed(&state, 10.0), vec![Key::Right]);
        state.buttons = 0;
        assert!(keys.feed(&state, 20.0).is_empty());
        assert!(keys.feed(&state, 20.0 + REPEAT_DELAY_MS * 2.0).is_empty(), "the stick never crossed the threshold");
        state.buttons = DPAD_RIGHT;
        assert_eq!(keys.feed(&state, 2_000.0), vec![Key::Right], "Right was let go");
    }

    #[test]
    fn triggers_jump_letters_past_a_quarter() {
        let mut keys = primed();
        let mut state = pad(0);
        state.rt = u16::MAX / 5;
        assert!(keys.feed(&state, 10.0).is_empty());
        state.rt = u16::MAX / 3;
        assert_eq!(keys.feed(&state, 20.0), vec![Key::NextLetter]);
        state.rt = u16::MAX / 6;
        assert!(keys.feed(&state, 30.0).is_empty(), "released only below an eighth");
        state.rt = u16::MAX / 3;
        assert!(keys.feed(&state, 40.0).is_empty());
        state.rt = 0;
        state.lt = u16::MAX / 2;
        assert_eq!(keys.feed(&state, 50.0), vec![Key::PreviousLetter]);
    }

    #[test]
    fn a_held_direction_repeats_after_a_pause() {
        let mut keys = primed();
        assert_eq!(keys.feed(&pad(DPAD_DOWN), 0.0), vec![Key::Down]);
        assert!(keys.feed(&pad(DPAD_DOWN), REPEAT_DELAY_MS - 1.0).is_empty());
        assert_eq!(keys.feed(&pad(DPAD_DOWN), REPEAT_DELAY_MS), vec![Key::Down]);
        assert!(keys.feed(&pad(DPAD_DOWN), REPEAT_DELAY_MS + REPEAT_EVERY_MS - 1.0).is_empty());
        assert_eq!(keys.feed(&pad(DPAD_DOWN), REPEAT_DELAY_MS + REPEAT_EVERY_MS), vec![Key::Down]);
        assert!(keys.feed(&pad(0), 2_000.0).is_empty(), "release stops the repeat");
        assert!(keys.feed(&pad(0), 3_000.0).is_empty());
    }

    #[test]
    fn the_stick_repeats_too() {
        let mut keys = primed();
        assert_eq!(keys.feed(&stick(0, 30_000), 0.0), vec![Key::Down]);
        assert_eq!(keys.feed(&stick(0, 30_000), REPEAT_DELAY_MS), vec![Key::Down]);
    }

    #[test]
    fn only_directions_repeat() {
        for button in [SOUTH, EAST, LB, RB, MENU, VIEW] {
            let mut keys = primed();
            assert_eq!(keys.feed(&pad(button), 0.0).len(), 1);
            assert!(keys.feed(&pad(button), REPEAT_DELAY_MS * 4.0).is_empty(), "button {button}");
        }
    }

    #[test]
    fn the_last_pressed_direction_repeats() {
        let mut keys = primed();
        assert_eq!(keys.feed(&pad(DPAD_DOWN), 0.0), vec![Key::Down]);
        assert_eq!(keys.feed(&pad(DPAD_DOWN | DPAD_RIGHT), 100.0), vec![Key::Right]);
        assert!(keys.feed(&pad(DPAD_DOWN | DPAD_RIGHT), 100.0 + REPEAT_DELAY_MS - 1.0).is_empty());
        assert_eq!(keys.feed(&pad(DPAD_DOWN | DPAD_RIGHT), 100.0 + REPEAT_DELAY_MS), vec![Key::Right]);
    }

    #[test]
    fn codes_round_trip() {
        for key in Key::ALL {
            assert_eq!(Key::from_code(key as u8), Some(key));
        }
        assert_eq!(Key::from_code(Key::ALL.len() as u8), None);
    }

    // A list of five over a grid of seven in rows of three over two buttons:
    //   0
    //   1 .. 4          (list, one column)
    //   0 1 2
    //   3 4 5
    //   6               (grid)
    //   0 1             (buttons)
    const SCREEN: [Group; 3] = [
        Group { count: 5, columns: 1, row_start: false },
        Group { count: 7, columns: 3, row_start: false },
        Group { count: 2, columns: 2, row_start: false },
    ];

    fn at(group: usize, index: usize) -> Focus {
        Focus { group, index }
    }

    #[test]
    fn a_list_moves_up_and_down() {
        assert_eq!(step(&SCREEN, at(0, 1), Key::Down), at(0, 2));
        assert_eq!(step(&SCREEN, at(0, 1), Key::Up), at(0, 0));
        assert_eq!(step(&SCREEN, at(0, 0), Key::Up), at(0, 0), "nothing above the first group");
    }

    #[test]
    fn a_grid_moves_by_rows_and_columns() {
        assert_eq!(step(&SCREEN, at(1, 1), Key::Down), at(1, 4));
        assert_eq!(step(&SCREEN, at(1, 4), Key::Up), at(1, 1));
        assert_eq!(step(&SCREEN, at(1, 4), Key::Right), at(1, 5));
        assert_eq!(step(&SCREEN, at(1, 4), Key::Left), at(1, 3));
    }

    #[test]
    fn left_and_right_run_on_across_rows_like_steamos() {
        assert_eq!(step(&SCREEN, at(1, 2), Key::Right), at(1, 3));
        assert_eq!(step(&SCREEN, at(1, 3), Key::Left), at(1, 2));
        assert_eq!(step(&SCREEN, at(1, 6), Key::Right), at(1, 6), "the last item stays");
        assert_eq!(step(&SCREEN, at(1, 0), Key::Left), at(1, 0));
    }

    #[test]
    fn down_into_a_short_last_row_takes_its_last_item() {
        assert_eq!(step(&SCREEN, at(1, 5), Key::Down), at(1, 6));
    }

    #[test]
    fn down_from_the_last_row_enters_the_next_group_in_the_same_column() {
        assert_eq!(step(&SCREEN, at(1, 6), Key::Down), at(2, 0));
        assert_eq!(step(&SCREEN, at(0, 4), Key::Down), at(1, 0));
        assert_eq!(step(&SCREEN, at(2, 1), Key::Down), at(2, 1), "nothing below the last group");
    }

    #[test]
    fn up_from_the_first_row_enters_the_last_row_above() {
        assert_eq!(step(&SCREEN, at(2, 1), Key::Up), at(1, 6), "the column is past the short row");
        assert_eq!(step(&SCREEN, at(2, 0), Key::Up), at(1, 6));
        assert_eq!(step(&SCREEN, at(1, 2), Key::Up), at(0, 4));
    }

    #[test]
    fn the_column_is_kept_where_the_next_group_has_it() {
        let groups = [Group { count: 3, columns: 3, row_start: false }, Group { count: 6, columns: 3, row_start: false }];
        assert_eq!(step(&groups, at(0, 2), Key::Down), at(1, 2));
        assert_eq!(step(&groups, at(1, 1), Key::Up), at(0, 1));
    }

    #[test]
    fn a_row_entered_at_its_start_is_entered_there_from_any_column() {
        // The running game's Resume and Quit above a grid of three across.
        let shelf = Group { count: 2, columns: 2, row_start: true };
        let groups = [shelf, Group { count: 6, columns: 3, row_start: false }];
        assert_eq!(step(&groups, at(1, 2), Key::Up), at(0, 0), "Up from the third column reached Quit");
        assert_eq!(step(&groups, at(1, 1), Key::Up), at(0, 0));
        assert_eq!(step(&groups, at(0, 0), Key::Right), at(0, 1), "Quit is a step aside");
        let above = [Group { count: 3, columns: 3, row_start: false }, shelf];
        assert_eq!(step(&above, at(0, 2), Key::Down), at(1, 0));
    }

    #[test]
    fn empty_groups_are_skipped() {
        let groups = [Group { count: 2, columns: 1, row_start: false }, Group { count: 0, columns: 3, row_start: false }, Group { count: 1, columns: 1, row_start: false }];
        assert_eq!(step(&groups, at(0, 1), Key::Down), at(2, 0));
        assert_eq!(step(&groups, at(2, 0), Key::Up), at(0, 1));
    }

    #[test]
    fn a_selection_that_is_gone_comes_back_inside() {
        assert_eq!(step(&SCREEN, at(1, 40), Key::Accept), at(1, 6), "a shorter group");
        assert_eq!(step(&SCREEN, at(9, 0), Key::Down), at(0, 0), "a group that is gone");
        let groups = [Group { count: 0, columns: 1, row_start: false }, Group { count: 2, columns: 1, row_start: false }];
        assert_eq!(step(&groups, at(0, 0), Key::Up), at(1, 0));
        assert_eq!(step(&[], at(0, 0), Key::Down), at(0, 0));
    }

    #[test]
    fn zero_columns_count_as_one() {
        let groups = [Group { count: 3, columns: 0, row_start: false }];
        assert_eq!(step(&groups, at(0, 0), Key::Down), at(0, 1));
    }

    #[test]
    fn steamos_text_keys_parse() {
        assert_eq!(Key::parse("previous-tab"), Some(Key::PreviousTab));
        assert_eq!(Key::parse("enter"), Some(Key::Accept));
        assert_eq!(Key::parse("nope"), None);
    }
}
