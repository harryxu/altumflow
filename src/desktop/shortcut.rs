use anyhow::Result;

/// Global shortcut actions that can be bound in desktop settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlobalShortcutAction {
    TranslateSelection,
    Translate,
}

impl GlobalShortcutAction {
    pub const ALL: [Self; 2] = [Self::TranslateSelection, Self::Translate];

    pub const fn config_key(self) -> &'static str {
        match self {
            Self::TranslateSelection => "translate_selection",
            Self::Translate => "translate",
        }
    }
}

/// Platform-independent seam for managing global shortcuts.
pub trait GlobalShortcutHost: Send + Sync {
    /// Returns `true` when the desktop platform allows Altumflow to record and
    /// register global shortcuts directly inside Settings.
    fn supports_in_app_binding(&self) -> bool;

    /// Registers, updates, or unregisters (`None`) the given global shortcut action.
    fn set_shortcut(
        &self,
        action: GlobalShortcutAction,
        shortcut: Option<GlobalShortcut>,
    ) -> Result<()>;

    /// Temporarily pauses or resumes global shortcut dispatch (e.g. while recording).
    fn set_paused(&self, paused: bool);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShortcutModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl ShortcutModifiers {
    pub const fn any(self) -> bool {
        self.control || self.alt || self.shift || self.meta
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutKey {
    Letter(char),
    Digit(char),
    Function(u8),
    Space,
    Tab,
    Enter,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Minus,
    Equal,
    LeftBracket,
    RightBracket,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    Backtick,
}

impl ShortcutKey {
    pub fn parse(token: &str) -> Option<Self> {
        let lower = token.trim().to_ascii_lowercase();
        if lower.len() == 1 {
            let ch = lower.chars().next()?;
            return match ch {
                'a'..='z' => Some(Self::Letter(ch)),
                '0'..='9' => Some(Self::Digit(ch)),
                '-' => Some(Self::Minus),
                '=' => Some(Self::Equal),
                '[' => Some(Self::LeftBracket),
                ']' => Some(Self::RightBracket),
                '\\' => Some(Self::Backslash),
                ';' => Some(Self::Semicolon),
                '\'' => Some(Self::Quote),
                ',' => Some(Self::Comma),
                '.' => Some(Self::Period),
                '/' => Some(Self::Slash),
                '`' => Some(Self::Backtick),
                _ => None,
            };
        }
        if let Some(rest) = lower.strip_prefix('f')
            && let Ok(n) = rest.parse::<u8>()
            && (1..=12).contains(&n)
        {
            return Some(Self::Function(n));
        }
        match lower.as_str() {
            "space" => Some(Self::Space),
            "tab" => Some(Self::Tab),
            "enter" | "return" => Some(Self::Enter),
            "backspace" => Some(Self::Backspace),
            "delete" => Some(Self::Delete),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }

    pub fn config_token(self) -> String {
        match self {
            Self::Letter(ch) | Self::Digit(ch) => ch.to_string(),
            Self::Function(n) => format!("f{n}"),
            Self::Space => "space".into(),
            Self::Tab => "tab".into(),
            Self::Enter => "enter".into(),
            Self::Backspace => "backspace".into(),
            Self::Delete => "delete".into(),
            Self::Up => "up".into(),
            Self::Down => "down".into(),
            Self::Left => "left".into(),
            Self::Right => "right".into(),
            Self::Minus => "-".into(),
            Self::Equal => "=".into(),
            Self::LeftBracket => "[".into(),
            Self::RightBracket => "]".into(),
            Self::Backslash => "\\".into(),
            Self::Semicolon => ";".into(),
            Self::Quote => "'".into(),
            Self::Comma => ",".into(),
            Self::Period => ".".into(),
            Self::Slash => "/".into(),
            Self::Backtick => "`".into(),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Letter(ch) => ch.to_ascii_uppercase().to_string(),
            Self::Digit(ch) => ch.to_string(),
            Self::Function(n) => format!("F{n}"),
            Self::Space => "Space".into(),
            Self::Tab => "Tab".into(),
            Self::Enter => "Return".into(),
            Self::Backspace => "⌫".into(),
            Self::Delete => "⌦".into(),
            Self::Up => "↑".into(),
            Self::Down => "↓".into(),
            Self::Left => "←".into(),
            Self::Right => "→".into(),
            Self::Minus => "-".into(),
            Self::Equal => "=".into(),
            Self::LeftBracket => "[".into(),
            Self::RightBracket => "]".into(),
            Self::Backslash => "\\".into(),
            Self::Semicolon => ";".into(),
            Self::Quote => "'".into(),
            Self::Comma => ",".into(),
            Self::Period => ".".into(),
            Self::Slash => "/".into(),
            Self::Backtick => "`".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlobalShortcut {
    pub modifiers: ShortcutModifiers,
    pub key: ShortcutKey,
}

impl GlobalShortcut {
    pub const fn default_macos() -> Self {
        Self {
            modifiers: ShortcutModifiers {
                control: true,
                alt: true,
                shift: false,
                meta: false,
            },
            key: ShortcutKey::Letter('t'),
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let mut modifiers = ShortcutModifiers::default();
        let mut key = None;
        for part in input.split('+') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            match token.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers.control = true,
                "alt" | "opt" | "option" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "cmd" | "command" | "meta" | "super" => modifiers.meta = true,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(ShortcutKey::parse(token)?);
                }
            }
        }
        if !modifiers.any() {
            return None;
        }
        Some(Self {
            modifiers,
            key: key?,
        })
    }

    pub fn from_keystroke(keystroke: &gpui::Keystroke) -> Option<Self> {
        let modifiers = ShortcutModifiers {
            control: keystroke.modifiers.control,
            alt: keystroke.modifiers.alt,
            shift: keystroke.modifiers.shift,
            meta: keystroke.modifiers.platform,
        };
        if !modifiers.any() {
            return None;
        }
        let key = ShortcutKey::parse(&keystroke.key)?;
        Some(Self { modifiers, key })
    }

    pub fn to_config_string(self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.modifiers.control {
            parts.push("ctrl".to_owned());
        }
        if self.modifiers.alt {
            parts.push("alt".to_owned());
        }
        if self.modifiers.shift {
            parts.push("shift".to_owned());
        }
        if self.modifiers.meta {
            parts.push("cmd".to_owned());
        }
        parts.push(self.key.config_token());
        parts.join("+")
    }

    pub fn key_label(self) -> String {
        self.key.label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_shortcuts_and_rejects_invalid_inputs() {
        let default = GlobalShortcut::default_macos();
        assert_eq!(default.to_config_string(), "ctrl+alt+t");
        assert_eq!(GlobalShortcut::parse("ctrl+alt+t"), Some(default));
        assert_eq!(GlobalShortcut::parse("Control+Option+T"), Some(default));

        let cmd_shift_s = GlobalShortcut::parse("cmd+shift+s").unwrap();
        assert_eq!(cmd_shift_s.to_config_string(), "shift+cmd+s");
        assert_eq!(GlobalShortcut::parse("shift+cmd+s"), Some(cmd_shift_s));
        assert!(cmd_shift_s.modifiers.meta);
        assert!(cmd_shift_s.modifiers.shift);
        assert!(!cmd_shift_s.modifiers.control);
        assert!(!cmd_shift_s.modifiers.alt);
        assert_eq!(cmd_shift_s.key_label(), "S");

        // Must require at least one modifier and a recognized key.
        assert_eq!(GlobalShortcut::parse("t"), None);
        assert_eq!(GlobalShortcut::parse("ctrl+alt"), None);
        assert_eq!(GlobalShortcut::parse("ctrl+escape"), None);
        assert_eq!(GlobalShortcut::parse(""), None);
    }

    #[test]
    fn converts_gpui_keystroke_into_global_shortcut() {
        let keystroke = gpui::Keystroke::parse("cmd-shift-s").unwrap();
        assert_eq!(
            GlobalShortcut::from_keystroke(&keystroke),
            GlobalShortcut::parse("cmd+shift+s")
        );

        let bare = gpui::Keystroke::parse("s").unwrap();
        assert_eq!(GlobalShortcut::from_keystroke(&bare), None);

        let escape = gpui::Keystroke::parse("escape").unwrap();
        assert_eq!(GlobalShortcut::from_keystroke(&escape), None);
    }
}
