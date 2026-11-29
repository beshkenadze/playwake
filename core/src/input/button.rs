//! The controller buttons, once for every frontend: each one's bit in the
//! Xbox wire format (the pad state the core routes), its label, and its
//! Linux evdev code. A frontend maps its own buttons to these.

/// A controller button; the values are the codes of the C ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Button {
    Guide, Menu, View, A, B, X, Y, DpadUp, DpadDown, DpadLeft, DpadRight, LeftBumper, RightBumper, LeftThumb,
    RightThumb,
}

impl Button {
    pub const ALL: [Self; 15] = [Self::Guide, Self::Menu, Self::View, Self::A, Self::B, Self::X, Self::Y,
        Self::DpadUp, Self::DpadDown, Self::DpadLeft, Self::DpadRight, Self::LeftBumper, Self::RightBumper,
        Self::LeftThumb, Self::RightThumb];

    /// The button's bit in the wire format's button mask.
    pub const fn bit(self) -> u16 {
        1 << (self as u16 + 1)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Guide => "Guide",
            Self::Menu => "Menu",
            Self::View => "View",
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::DpadUp => "Up",
            Self::DpadDown => "Down",
            Self::DpadLeft => "Left",
            Self::DpadRight => "Right",
            Self::LeftBumper => "LB",
            Self::RightBumper => "RB",
            Self::LeftThumb => "LS",
            Self::RightThumb => "RS",
        }
    }

    /// The evdev code a Linux pad reports for the button, where the SteamOS
    /// worker reads it as a key; the D-pad comes as a hat axis there.
    pub fn evdev(self) -> Option<u16> {
        Some(match self {
            Self::A => 304,
            Self::B => 305,
            // The Linux Xbox driver names the top and left buttons the other way round.
            Self::X => 307,
            Self::Y => 308,
            Self::LeftBumper => 310,
            Self::RightBumper => 311,
            Self::View => 314,
            Self::Menu => 315,
            Self::LeftThumb => 317,
            Self::RightThumb => 318,
            _ => return None,
        })
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|button| *button as u8 == code)
    }
}

/// The buttons in `mask` as help names them: "View + Menu + LB + RB".
pub fn chord_label(mask: u16) -> String {
    const ORDER: [Button; 15] = [Button::Guide, Button::View, Button::Menu, Button::LeftBumper, Button::RightBumper,
        Button::A, Button::B, Button::X, Button::Y, Button::LeftThumb, Button::RightThumb, Button::DpadUp,
        Button::DpadDown, Button::DpadLeft, Button::DpadRight];
    ORDER.iter().filter(|button| mask & button.bit() != 0).map(|button| button.label()).collect::<Vec<_>>().join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bits_are_the_wire_formats() {
        let bits: Vec<u16> = Button::ALL.iter().map(|button| button.bit()).collect();
        assert_eq!(bits, [2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768]);
        assert!(Button::ALL.iter().enumerate().all(|(code, button)| Button::from_code(code as u8) == Some(*button)));
    }

    #[test]
    fn a_linux_pad_reports_the_buttons_by_these_evdev_codes() {
        let read: Vec<(u16, u16)> = Button::ALL.iter().filter_map(|button| Some((button.evdev()?, button.bit()))).collect();
        let mut expected = vec![(304, 16), (305, 32), (307, 64), (308, 128), (310, 4096), (311, 8192), (314, 8), (315, 4),
            (317, 16384), (318, 32768)];
        expected.sort_by_key(|(_, bit)| *bit);
        let mut read = read;
        read.sort_by_key(|(_, bit)| *bit);
        assert_eq!(read, expected);
    }

    #[test]
    fn the_chords_read_as_the_help_names_them() {
        assert_eq!(chord_label(crate::route::QUIT_CHORD), "View + Menu + LB + RB");
        assert_eq!(chord_label(crate::route::STATS_CHORD), "View + LB + RB + X");
        assert_eq!(chord_label(crate::route::VIEW_MENU), "View + Menu");
    }
}
