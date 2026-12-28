use crate::tree::Direction;
use smithay::input::keyboard::{Keysym, ModifiersState, xkb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Terminal,
    Close,
    Exit,
    Fullscreen,
    Float,
    Focus(Direction),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Action(Action),
    Command(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Keys {
    main: bool,
    alt: bool,
    ctrl: bool,
    shift: bool,
    key: u32,
}

impl Action {
    pub const ALL: [Self; 9] = [
        Self::Terminal,
        Self::Close,
        Self::Fullscreen,
        Self::Float,
        Self::Focus(Direction::Left),
        Self::Focus(Direction::Right),
        Self::Focus(Direction::Up),
        Self::Focus(Direction::Down),
        Self::Exit,
    ];

    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Terminal => ("terminal", "Open a terminal", "Super+Return"),
            Self::Close => ("close", "Close the window", "Super+Q"),
            Self::Exit => ("exit", "End the session", "Super+M"),
            Self::Fullscreen => ("fullscreen", "Fullscreen on or off", "Super+F"),
            Self::Float => ("float", "Floating on or off", "Super+X"),
            Self::Focus(Direction::Left) => ("focus-left", "Go to the left window", "Super+Left"),
            Self::Focus(Direction::Right) => {
                ("focus-right", "Go to the right window", "Super+Right")
            }
            Self::Focus(Direction::Up) => ("focus-up", "Go to the window above", "Super+Up"),
            Self::Focus(Direction::Down) => ("focus-down", "Go to the window below", "Super+Down"),
        }
    }

    pub fn name(self) -> &'static str {
        self.words().0
    }

    pub fn label(self) -> &'static str {
        self.words().1
    }

    pub fn usual(self) -> &'static str {
        self.words().2
    }
}

impl Keys {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut words: Vec<&str> = text.split('+').map(str::trim).collect();
        let name = words.pop().unwrap_or_default();
        let key = xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
        if key == Keysym::NoSymbol {
            return Err(format!("{text}: {name} is not the name of a key"));
        }
        let mut keys = Self {
            key: key.raw(),
            ..Self::default()
        };
        for word in words {
            let held = match word.to_ascii_lowercase().as_str() {
                "super" => &mut keys.main,
                "alt" => &mut keys.alt,
                "ctrl" => &mut keys.ctrl,
                "shift" => &mut keys.shift,
                _ => return Err(format!("{text}: {word} is not Super, Alt, Ctrl or Shift")),
            };
            *held = true;
        }
        Ok(keys)
    }

    pub fn pressed(held: &ModifiersState, key: Keysym, is_nested: bool) -> Self {
        Self {
            main: is_main_held(held, is_nested),
            alt: held.alt && !is_nested,
            ctrl: held.ctrl,
            shift: held.shift,
            key: key.raw(),
        }
    }
}

pub fn is_main_held(held: &ModifiersState, is_nested: bool) -> bool {
    if is_nested { held.alt } else { held.logo }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_in_any_order_and_case() {
        let keys = Keys::read("Super+Shift+Return").unwrap();
        assert_eq!(Keys::read("shift + super + return"), Ok(keys));
        assert_ne!(Keys::read("Super+Return"), Ok(keys));
        assert!(Keys::read("XF86AudioRaiseVolume").is_ok());
        for wrong in ["", "Super+", "Hyper+Q", "Super+Nokey", "Super"] {
            assert!(Keys::read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn pressed_keys_match_the_text() {
        let held = ModifiersState {
            logo: true,
            shift: true,
            ..ModifiersState::default()
        };
        let keys = Keys::read("Super+Shift+Q");
        assert_eq!(Ok(Keys::pressed(&held, Keysym::q, false)), keys);
        assert_ne!(Ok(Keys::pressed(&held, Keysym::w, false)), keys);
    }

    #[test]
    fn alt_takes_the_place_of_super_in_a_window() {
        let alt = ModifiersState {
            alt: true,
            ..ModifiersState::default()
        };
        let keys = Keys::read("Super+Q");
        assert_eq!(Ok(Keys::pressed(&alt, Keysym::q, true)), keys);
        assert_ne!(Ok(Keys::pressed(&alt, Keysym::q, false)), keys);
        assert_eq!(
            Ok(Keys::pressed(&alt, Keysym::q, false)),
            Keys::read("Alt+Q")
        );
    }
}
