//! Keyboard shortcuts for the local stream controls. The primary modifier
//! is Command on Apple platforms and Control on Linux.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum Action {
    Menu,
    End,
    Reconnect,
    Statistics,
    Guide,
}

impl Action {
    pub const ALL: [Self; 5] = [
        Self::Menu,
        Self::End,
        Self::Reconnect,
        Self::Statistics,
        Self::Guide,
    ];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    /// Reconnecting and sending input need an established stream.
    pub fn available(self, first_frame: bool) -> bool {
        first_frame || matches!(self, Self::Menu | Self::End)
    }

    pub fn title(self, russian: bool) -> &'static str {
        use crate::stream_menu::{Item, title};
        let item = match self {
            Self::Menu => {
                return if russian {
                    "Меню стрима"
                } else {
                    "Stream menu"
                };
            }
            Self::End => Item::End,
            Self::Reconnect => Item::Reconnect,
            Self::Statistics => Item::Statistics,
            Self::Guide => Item::Guide,
        };
        title(item, false, russian)
    }
}

/// A letter, digit or period with the primary modifier and optionally Shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub key: char,
    pub shift: bool,
}

impl Chord {
    pub fn choices(shift: bool) -> impl Iterator<Item = Self> {
        ('a'..='z')
            .chain('0'..='9')
            .chain(['.'])
            .filter_map(move |key| Self::new(key, shift))
    }

    pub fn new(key: char, shift: bool) -> Option<Self> {
        let key = key.to_ascii_lowercase();
        let valid = key.is_ascii_lowercase() || key.is_ascii_digit() || key == '.';
        // Keep system shortcuts such as Quit, Hide and Close Window available.
        (valid && key != 'q' && (shift || !matches!(key, 'h' | 'm' | 'w')))
            .then_some(Self { key, shift })
    }

    pub fn label(self, apple: bool) -> String {
        let prefix = match (apple, self.shift) {
            (true, false) => "⌘",
            (true, true) => "⇧⌘",
            (false, false) => "Ctrl+",
            (false, true) => "Ctrl+Shift+",
        };
        format!("{prefix}{}", self.key.to_ascii_uppercase())
    }

    pub fn from_usage(usage: crate::input::Usage) -> Option<char> {
        match usage.vk()? {
            code @ (b'A'..=b'Z' | b'0'..=b'9') => Some(char::from(code.to_ascii_lowercase())),
            0xbe => Some('.'),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bindings([Option<Chord>; Action::ALL.len()]);

impl Default for Bindings {
    fn default() -> Self {
        Self([
            Some(Chord {
                key: 'k',
                shift: false,
            }),
            Some(Chord {
                key: '.',
                shift: false,
            }),
            Some(Chord {
                key: 'r',
                shift: false,
            }),
            Some(Chord {
                key: 's',
                shift: true,
            }),
            Some(Chord {
                key: 'g',
                shift: false,
            }),
        ])
    }
}

impl Bindings {
    pub fn get(self, action: Action) -> Option<Chord> {
        self.0[action as usize]
    }

    pub fn action(self, chord: Chord) -> Option<Action> {
        Action::ALL
            .into_iter()
            .find(|action| self.get(*action) == Some(chord))
    }

    /// Reassign a chord already in use by exchanging the two assignments.
    pub fn assign(&mut self, action: Action, chord: Option<Chord>) {
        let old = self.get(action);
        let chord = chord.and_then(|chord| Chord::new(chord.key, chord.shift));
        if let Some(other) = chord.and_then(|chord| self.action(chord)) {
            self.0[other as usize] = old;
        }
        self.0[action as usize] = chord;
    }

    pub fn normalized(self) -> Self {
        let mut valid = Self([None; Action::ALL.len()]);
        for action in Action::ALL {
            if let Some(chord) = self
                .get(action)
                .and_then(|chord| Chord::new(chord.key, chord.shift))
            {
                if valid.action(chord).is_none() {
                    valid.0[action as usize] = Some(chord);
                }
            }
        }
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reassigning_an_existing_chord_swaps_the_old_binding() {
        let mut keys = Bindings::default();
        let menu = keys.get(Action::Menu);
        let guide = keys.get(Action::Guide);
        keys.assign(Action::Menu, guide);
        assert_eq!(keys.get(Action::Menu), guide);
        assert_eq!(keys.get(Action::Guide), menu);
        keys.assign(Action::Guide, None);
        assert_eq!(keys.action(menu.unwrap()), None);
    }

    #[test]
    fn old_preferences_get_shortcuts_and_invalid_saved_chords_are_ignored() {
        let prefs: crate::session_store::Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.stream_shortcuts, Bindings::default());
        let keys: Bindings =
            serde_json::from_str(r#"[{"key":"K","shift":false},{"key":"k","shift":false},{"key":"q","shift":false},null,null]"#)
                .unwrap();
        assert_eq!(
            keys.normalized().action(Chord::new('k', false).unwrap()),
            Some(Action::Menu)
        );
        assert_eq!(keys.normalized().get(Action::End), None);
        assert_eq!(keys.normalized().get(Action::Reconnect), None);
    }
}
