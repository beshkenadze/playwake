//! The stream menu every client shows: its items, when each shows, in which
//! order, and their titles. A client draws them and acts on the item chosen,
//! never on its place in the list.

/// A menu item; the values are the codes of the C ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Item {
    Resume = 0,
    Guide = 1,
    Statistics = 2,
    Mouse = 3,
    Touch = 4,
    Keyboard = 5,
    Controls = 6,
    Reconnect = 7,
    End = 8,
}

const ORDER: [Item; 9] = [Item::Resume, Item::Guide, Item::Statistics, Item::Mouse, Item::Touch, Item::Keyboard,
    Item::Controls, Item::Reconnect, Item::End];

impl Item {
    pub fn from_code(code: u32) -> Option<Self> {
        ORDER.into_iter().find(|item| *item as u32 == code)
    }
}

/// What the client and the stream offer besides resuming, the Guide,
/// reconnecting and ending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    /// The stream is from a PC, whose Guide is no Xbox's.
    pub pc: bool,
    pub statistics: bool,
    /// A switch between the game's mouse and the desktop's.
    pub mouse: bool,
    /// Touch modes and a soft keyboard, for a stream that takes touches.
    pub touch: bool,
    /// An editor for the client's on-screen controller.
    pub controls: bool,
}

impl Offers {
    /// The SteamOS menus: the worker's own (`native`) has statistics, and a
    /// PC stream's the mouse switch; the app's fallback has neither.
    pub fn steam_deck(native: bool, pc: bool) -> Self {
        Self { pc, statistics: native, mouse: native && pc, touch: false, controls: false }
    }
}

/// The items shown, in order.
pub fn items(offers: Offers) -> Vec<Item> {
    ORDER.into_iter().filter(|item| match item {
        Item::Statistics => offers.statistics,
        Item::Mouse => offers.mouse,
        Item::Touch | Item::Keyboard => offers.touch,
        Item::Controls => offers.controls,
        Item::Resume | Item::Guide | Item::Reconnect | Item::End => true,
    }).collect()
}

/// An item's title; a client adds the state it shows, such as a mode.
pub fn title(item: Item, pc: bool, russian: bool) -> &'static str {
    let (ru, en) = match item {
        Item::Resume => ("Продолжить", "Resume"),
        Item::Guide if pc => ("Guide", "Guide"),
        Item::Guide => ("Xbox Guide", "Xbox Guide"),
        Item::Statistics => ("Статистика", "Statistics"),
        Item::Mouse => ("Мышь", "Mouse"),
        Item::Touch => ("Касания", "Touch"),
        Item::Keyboard => ("Клавиатура", "Keyboard"),
        Item::Controls => ("Экранный геймпад", "On-screen controller"),
        Item::Reconnect => ("Переподключить", "Reconnect"),
        Item::End => ("Завершить стрим", "End stream"),
    };
    if russian { ru } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_shows_in_one_order_when_offered() {
        let all = Offers { pc: true, statistics: true, mouse: true, touch: true, controls: true };
        assert_eq!(items(all), ORDER.to_vec());
        assert_eq!(items(Offers::default()), vec![Item::Resume, Item::Guide, Item::Reconnect, Item::End]);
        assert_eq!(items(Offers { touch: true, ..Offers::default() }),
            vec![Item::Resume, Item::Guide, Item::Touch, Item::Keyboard, Item::Reconnect, Item::End]);
    }

    #[test]
    fn the_steam_deck_menus_offer_what_their_player_has() {
        assert_eq!(items(Offers::steam_deck(false, false)), vec![Item::Resume, Item::Guide, Item::Reconnect, Item::End]);
        assert_eq!(items(Offers::steam_deck(true, false)).len(), 5);
        assert_eq!(items(Offers::steam_deck(true, true)),
            vec![Item::Resume, Item::Guide, Item::Statistics, Item::Mouse, Item::Reconnect, Item::End]);
    }

    #[test]
    fn a_pcs_guide_is_no_xbox_guide() {
        assert_eq!(title(Item::Guide, true, false), "Guide");
        assert_eq!(title(Item::Guide, false, true), "Xbox Guide");
        assert_eq!(title(Item::End, false, true), "Завершить стрим");
    }

    #[test]
    fn the_codes_name_the_items() {
        assert!(ORDER.iter().enumerate().all(|(code, item)| Item::from_code(code as u32) == Some(*item)));
        assert_eq!(Item::from_code(9), None);
    }
}
