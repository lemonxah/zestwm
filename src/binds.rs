use crate::tree::Direction;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms, xkb};
use std::fmt::{self, Display, Formatter, Write};
use std::ops::RangeInclusive;

pub(crate) const LEFT_BUTTON: u32 = 0x110;
pub(crate) const MEDIA_KEYS: RangeInclusive<u32> = 0x1008_ff01..=0x1008_ffff;
const FUNCTION_KEYS: RangeInclusive<u32> = keysyms::KEY_F1..=keysyms::KEY_F35;
const LONE_KEYS: [u32; 3] = [
    keysyms::KEY_Pause,
    keysyms::KEY_Scroll_Lock,
    keysyms::KEY_Print,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Terminal,
    Close,
    Exit,
    Fullscreen,
    Float,
    PickColour,
    Shortcuts,
    PutAside,
    TurnAside,
    TurnTab,
    NextTab,
    PreviousTab,
    ZoomIn,
    ZoomOut,
    ZoomOff,
    Join(Direction),
    TurnTabbed,
    TurnStacked,
    MakeTiled,
    NextLayout,
    PreviousLayout,
    Maximise,
    TurnSplit,
    NextWindow,
    LastWindow,
    Focus(Direction),
    Move(Direction),
    Workspace(u32),
    MoveToWorkspace(u32),
}

type Words = (&'static str, &'static str, &'static str);

const WORKSPACES: [Words; 10] = [
    ("workspace-1", "Go to workspace 1", "Super+1"),
    ("workspace-2", "Go to workspace 2", "Super+2"),
    ("workspace-3", "Go to workspace 3", "Super+3"),
    ("workspace-4", "Go to workspace 4", "Super+4"),
    ("workspace-5", "Go to workspace 5", "Super+5"),
    ("workspace-6", "Go to workspace 6", "Super+6"),
    ("workspace-7", "Go to workspace 7", "Super+7"),
    ("workspace-8", "Go to workspace 8", "Super+8"),
    ("workspace-9", "Go to workspace 9", "Super+9"),
    ("workspace-10", "Go to workspace 10", "Super+0"),
];
const MOVES: [Words; 10] = [
    (
        "move-to-workspace-1",
        "Move the window to workspace 1",
        "Super+Shift+1",
    ),
    (
        "move-to-workspace-2",
        "Move the window to workspace 2",
        "Super+Shift+2",
    ),
    (
        "move-to-workspace-3",
        "Move the window to workspace 3",
        "Super+Shift+3",
    ),
    (
        "move-to-workspace-4",
        "Move the window to workspace 4",
        "Super+Shift+4",
    ),
    (
        "move-to-workspace-5",
        "Move the window to workspace 5",
        "Super+Shift+5",
    ),
    (
        "move-to-workspace-6",
        "Move the window to workspace 6",
        "Super+Shift+6",
    ),
    (
        "move-to-workspace-7",
        "Move the window to workspace 7",
        "Super+Shift+7",
    ),
    (
        "move-to-workspace-8",
        "Move the window to workspace 8",
        "Super+Shift+8",
    ),
    (
        "move-to-workspace-9",
        "Move the window to workspace 9",
        "Super+Shift+9",
    ),
    (
        "move-to-workspace-10",
        "Move the window to workspace 10",
        "Super+Shift+0",
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Action(Action),
    Command(String),
    App(String),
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
    pub const ALL: [Self; 56] = [
        Self::Terminal,
        Self::Close,
        Self::Fullscreen,
        Self::Float,
        Self::Focus(Direction::Left),
        Self::Focus(Direction::Right),
        Self::Focus(Direction::Up),
        Self::Focus(Direction::Down),
        Self::NextWindow,
        Self::LastWindow,
        Self::TurnSplit,
        Self::NextLayout,
        Self::PreviousLayout,
        Self::TurnTabbed,
        Self::TurnStacked,
        Self::MakeTiled,
        Self::Maximise,
        Self::TurnTab,
        Self::Join(Direction::Left),
        Self::Join(Direction::Right),
        Self::Join(Direction::Up),
        Self::Join(Direction::Down),
        Self::NextTab,
        Self::PreviousTab,
        Self::PutAside,
        Self::TurnAside,
        Self::Move(Direction::Left),
        Self::Move(Direction::Right),
        Self::Move(Direction::Up),
        Self::Move(Direction::Down),
        Self::Workspace(1),
        Self::Workspace(2),
        Self::Workspace(3),
        Self::Workspace(4),
        Self::Workspace(5),
        Self::Workspace(6),
        Self::Workspace(7),
        Self::Workspace(8),
        Self::Workspace(9),
        Self::Workspace(10),
        Self::MoveToWorkspace(1),
        Self::MoveToWorkspace(2),
        Self::MoveToWorkspace(3),
        Self::MoveToWorkspace(4),
        Self::MoveToWorkspace(5),
        Self::MoveToWorkspace(6),
        Self::MoveToWorkspace(7),
        Self::MoveToWorkspace(8),
        Self::MoveToWorkspace(9),
        Self::MoveToWorkspace(10),
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomOff,
        Self::PickColour,
        Self::Shortcuts,
        Self::Exit,
    ];

    fn words(self) -> Words {
        let numbered = |words: [Words; 10], number: u32| {
            words[usize::try_from(number).unwrap_or(1).clamp(1, words.len()) - 1]
        };
        match self {
            Self::Terminal => ("terminal", "Open a terminal", "Super+Return"),
            Self::Close => ("close", "Close the window", "Super+Q"),
            Self::Exit => ("exit", "End the session", "Super+M"),
            Self::Fullscreen => ("fullscreen", "Fullscreen on or off", "Super+F"),
            Self::Float => ("float", "Floating on or off", "Super+X"),
            Self::ZoomIn => ("zoom-in", "Make the screen larger", "Super+Ctrl+Equal"),
            Self::ZoomOut => ("zoom-out", "Make the screen smaller", "Super+Ctrl+Minus"),
            Self::ZoomOff => ("zoom-off", "Show the whole screen", "Super+Ctrl+0"),
            Self::PickColour => ("pick-colour", "Pick a colour", "Super+Shift+C"),
            Self::Shortcuts => (
                "shortcuts",
                "Take the shortcuts back from a program, or give them to it",
                "Super+Escape",
            ),
            Self::PutAside => ("put-aside", "Put the window aside", "Super+Shift+Minus"),
            Self::TurnAside => (
                "turn-aside",
                "Show or hide the window that was put aside",
                "Super+Minus",
            ),
            Self::TurnTab => (
                "turn-tab",
                "Put the window into a tab with the one before, or take it out",
                "Super+T",
            ),
            Self::NextTab => ("next-tab", "Go to the next tab", "Super+Grave"),
            Self::PreviousTab => ("previous-tab", "Go to the tab before", "Super+Shift+Grave"),
            Self::Join(Direction::Left) => (
                "join-left",
                "Put the window into a tab with the left one",
                "Super+Ctrl+Left",
            ),
            Self::Join(Direction::Right) => (
                "join-right",
                "Put the window into a tab with the right one",
                "Super+Ctrl+Right",
            ),
            Self::Join(Direction::Up) => (
                "join-up",
                "Put the window into a tab with the one above",
                "Super+Ctrl+Up",
            ),
            Self::Join(Direction::Down) => (
                "join-down",
                "Put the window into a tab with the one below",
                "Super+Ctrl+Down",
            ),
            Self::TurnTabbed => (
                "turn-tabbed",
                "Tabbed mode of the workspace on or off",
                "Super+W",
            ),
            Self::TurnStacked => (
                "turn-stacked",
                "Stacked mode of the workspace on or off",
                "Super+S",
            ),
            Self::MakeTiled => (
                "make-tiled",
                "Tiled mode of the workspace, with the layout it had",
                "Super+D",
            ),
            Self::NextLayout => ("next-layout", "Go to the next layout for tiles", "Super+N"),
            Self::PreviousLayout => (
                "previous-layout",
                "Go to the layout for tiles before",
                "Super+Shift+N",
            ),
            Self::Maximise => (
                "maximise",
                "Maximise the window in stacked mode, or make it smaller",
                "Super+Shift+F",
            ),
            Self::Focus(Direction::Left) => ("focus-left", "Go to the left window", "Super+Left"),
            Self::Focus(Direction::Right) => {
                ("focus-right", "Go to the right window", "Super+Right")
            }
            Self::Focus(Direction::Up) => ("focus-up", "Go to the window above", "Super+Up"),
            Self::Focus(Direction::Down) => ("focus-down", "Go to the window below", "Super+Down"),
            Self::NextWindow => ("next-window", "Go to the next window", "Alt+Tab"),
            Self::LastWindow => (
                "last-window",
                "Go to the next tab, or without tabs to the window before",
                "Super+Tab",
            ),
            Self::TurnSplit => (
                "turn-split",
                "Put two windows beside or below each other",
                "Super+J",
            ),
            Self::Move(Direction::Left) => {
                ("move-left", "Move the window left", "Super+Shift+Left")
            }
            Self::Move(Direction::Right) => {
                ("move-right", "Move the window right", "Super+Shift+Right")
            }
            Self::Move(Direction::Up) => ("move-up", "Move the window up", "Super+Shift+Up"),
            Self::Move(Direction::Down) => {
                ("move-down", "Move the window down", "Super+Shift+Down")
            }
            Self::Workspace(number) => numbered(WORKSPACES, number),
            Self::MoveToWorkspace(number) => numbered(MOVES, number),
        }
    }

    pub(crate) fn gives_way(self) -> bool {
        matches!(
            self,
            Self::Shortcuts
                | Self::PutAside
                | Self::TurnAside
                | Self::TurnTab
                | Self::NextTab
                | Self::PreviousTab
                | Self::Join(_)
                | Self::TurnTabbed
                | Self::TurnStacked
                | Self::MakeTiled
                | Self::NextLayout
                | Self::PreviousLayout
                | Self::Maximise
                | Self::ZoomIn
                | Self::ZoomOut
                | Self::ZoomOff
        )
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

    pub(crate) fn are_for_writing(self) -> bool {
        let is_held = self.main || self.alt || self.ctrl;
        let is_lone = [MEDIA_KEYS, FUNCTION_KEYS]
            .iter()
            .any(|keys| keys.contains(&self.key))
            || LONE_KEYS.contains(&self.key);
        !is_held && !is_lone
    }

    pub(crate) fn is_modifier(self) -> bool {
        Keysym::from(self.key).is_modifier_key()
    }

    pub(crate) fn is_cancel(self) -> bool {
        let escape = Self {
            key: keysyms::KEY_Escape,
            ..Self::default()
        };
        self == escape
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

impl Display for Keys {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        for (is_held, name) in [
            (self.main, "Super+"),
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            formatter.write_str(if is_held { name } else { "" })?;
        }
        let name = xkb::keysym_get_name(self.key.into());
        let mut letters = name.chars();
        let first = letters.next().map(|letter| letter.to_ascii_uppercase());
        first
            .into_iter()
            .try_for_each(|first| formatter.write_char(first))?;
        formatter.write_str(letters.as_str())
    }
}

pub(crate) fn typing_problem(text: &str) -> Option<String> {
    let is_for_typing = Keys::read(text).is_ok_and(Keys::are_for_writing);
    is_for_typing
        .then(|| format!("{text} is for typing. Add Super, Alt or Ctrl, or take a function key"))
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
    fn keys_are_written_as_they_are_read() {
        for text in [
            "Super+E",
            "Super+Ctrl+Space",
            "Super+Shift+Grave",
            "Ctrl+Alt+Shift+F5",
            "Print",
            "XF86AudioPlay",
            "Super+1",
            "Alt+Tab",
            "Super+KP_Enter",
        ] {
            assert_eq!(Keys::read(text).unwrap().to_string(), text);
        }
        assert!(Keys::read("Escape").unwrap().is_cancel());
        assert!(!Keys::read("Super+Escape").unwrap().is_cancel());
        assert!(Keys::read("Super+Shift_L").unwrap().is_modifier());
        assert!(!Keys::read("Super+E").unwrap().is_modifier());
    }

    #[test]
    fn keys_for_typing_need_super_alt_or_ctrl() {
        for text in ["g", "Shift+g", "Shift+1", "space", "KP_5", "Shift+Tab"] {
            let problem = typing_problem(text).unwrap();
            assert!(problem.starts_with(&format!("{text} is for typing")));
        }
        for text in [
            "Ctrl+g",
            "Super+Shift+g",
            "Alt+space",
            "F9",
            "Shift+F9",
            "Shift+Print",
            "XF86AudioPlay",
            "",
            "Super+Nokey",
        ] {
            assert_eq!(typing_problem(text), None, "{text}");
        }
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
