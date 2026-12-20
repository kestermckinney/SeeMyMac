//! SeeMyMac's own keyboard shortcuts (switch session, full screen, settings…), which the
//! user can change in Settings > Shortcuts. Every other keystroke goes to the remote.
//!
//! A binding is stored in settings.json in gpui's keystroke form, such as `ctrl-alt-tab`.
//! "Go to session" and "Scroll a zoomed-in picture" stand for a group of keys (the digits
//! 1–9, the four arrows), so their binding is the modifiers alone, such as `ctrl-alt`.

#[cfg(feature = "gpui-ui")]
use gpui::Keystroke;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    SwitchSession,
    GoToSession,
    MonitorOne,
    MonitorTwo,
    BothMonitors,
    FullScreen,
    ScrollPicture,
    VirtualDisplay,
    NewConnection,
    ManageConnections,
    Settings,
}

/// The keys a modifiers-only binding applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Digits,
    Arrows,
}

impl Group {
    #[cfg(feature = "gpui-ui")]
    fn keys(self) -> &'static [&'static str] {
        match self {
            Group::Digits => &["1", "2", "3", "4", "5", "6", "7", "8", "9"],
            Group::Arrows => &["left", "right", "up", "down"],
        }
    }
}

impl Action {
    pub const ALL: [Action; 11] = [
        Action::SwitchSession,
        Action::GoToSession,
        Action::MonitorOne,
        Action::MonitorTwo,
        Action::BothMonitors,
        Action::FullScreen,
        Action::ScrollPicture,
        Action::VirtualDisplay,
        Action::NewConnection,
        Action::ManageConnections,
        Action::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::SwitchSession => "Switch session",
            Action::GoToSession => "Go to session 1–9",
            Action::MonitorOne => "Monitor 1",
            Action::MonitorTwo => "Monitor 2",
            Action::BothMonitors => "Both monitors",
            Action::FullScreen => "Full screen",
            Action::ScrollPicture => "Scroll a zoomed-in picture",
            Action::VirtualDisplay => "Apple HP: use the virtual display",
            Action::NewConnection => "New connection",
            Action::ManageConnections => "Manage all connections",
            Action::Settings => "Settings",
        }
    }

    pub fn group(self) -> Option<Group> {
        match self {
            Action::GoToSession => Some(Group::Digits),
            Action::ScrollPicture => Some(Group::Arrows),
            _ => None,
        }
    }

    pub fn default_binding(self) -> Binding {
        let s = match self {
            Action::SwitchSession => "ctrl-alt-tab",
            Action::GoToSession => "ctrl-alt",
            Action::MonitorOne => "ctrl-alt-pageup",
            Action::MonitorTwo => "ctrl-alt-pagedown",
            Action::BothMonitors => "ctrl-alt-home",
            Action::FullScreen => "ctrl-alt-enter",
            Action::ScrollPicture => "ctrl-alt",
            Action::VirtualDisplay => "ctrl-alt-v",
            Action::NewConnection => "ctrl-n",
            Action::ManageConnections => "ctrl-m",
            Action::Settings => "ctrl-,",
        };
        Binding::parse(s).expect("default bindings parse")
    }
}

/// A key with the modifiers that must be held with it, exactly. `key` is empty for a binding
/// that stands for a group of keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Binding {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Command on a Mac, the Windows key on Windows, Super on Linux.
    pub cmd: bool,
    pub key: String,
}

impl Binding {
    /// Parse the stored form, such as `ctrl-alt-tab`, `ctrl-alt` or `cmd-,`.
    pub fn parse(s: &str) -> Option<Binding> {
        let mut b = Binding::default();
        let mut rest = s.trim();
        loop {
            let Some((head, tail)) = rest.split_once('-') else { break };
            match head {
                "ctrl" => b.ctrl = true,
                "alt" => b.alt = true,
                "shift" => b.shift = true,
                "cmd" | "super" | "win" | "platform" => b.cmd = true,
                _ => break,
            }
            rest = tail;
        }
        match rest {
            "ctrl" => b.ctrl = true,
            "alt" => b.alt = true,
            "shift" => b.shift = true,
            "cmd" | "super" | "win" | "platform" => b.cmd = true,
            k => b.key = k.to_string(),
        }
        (b.ctrl || b.alt || b.cmd || !b.key.is_empty()).then_some(b)
    }

    /// The stored form.
    pub fn to_config(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for (on, name) in [(self.ctrl, "ctrl"), (self.alt, "alt"), (self.shift, "shift"), (self.cmd, "cmd")] {
            if on {
                parts.push(name);
            }
        }
        if !self.key.is_empty() {
            parts.push(&self.key);
        }
        parts.join("-")
    }

    /// From a key press, keeping only the modifiers this file knows about.
    #[cfg(feature = "gpui-ui")]
    pub fn from_keystroke(k: &Keystroke) -> Binding {
        let m = k.modifiers;
        Binding { ctrl: m.control, alt: m.alt, shift: m.shift, cmd: m.platform, key: k.key.clone() }
    }

    #[cfg(feature = "gpui-ui")]
    fn same_modifiers(&self, k: &Keystroke) -> bool {
        let m = k.modifiers;
        (m.control, m.alt, m.shift, m.platform) == (self.ctrl, self.alt, self.shift, self.cmd)
    }

    /// Whether this binding, for `action`, is the key pressed. For a group, also which key of
    /// the group (its index: 0 for "1" or "left").
    #[cfg(feature = "gpui-ui")]
    pub fn matches(&self, action: Action, k: &Keystroke) -> Option<usize> {
        if !self.same_modifiers(k) {
            return None;
        }
        match action.group() {
            Some(g) => g.keys().iter().position(|g| *g == k.key),
            None => (!self.key.is_empty() && self.key == k.key).then_some(0),
        }
    }

    /// The keys this binding takes for `action`, to find clashes with other bindings.
    #[cfg(feature = "gpui-ui")]
    fn keys(&self, action: Action) -> Vec<&str> {
        match action.group() {
            Some(g) => g.keys().to_vec(),
            None => vec![self.key.as_str()],
        }
    }

    fn modifiers_label(&self) -> String {
        let mut s = String::new();
        let cmd = if cfg!(target_os = "macos") { "Cmd" } else if cfg!(target_os = "windows") { "Win" } else { "Super" };
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, if cfg!(target_os = "macos") { "Option" } else { "Alt" }), (self.shift, "Shift"), (self.cmd, cmd)] {
            if on {
                s.push_str(name);
                s.push('+');
            }
        }
        s
    }

    /// For people: `Ctrl+Alt+Tab`, or for a group `Ctrl+Alt+1 … 9` and `Ctrl+Alt+Arrows`.
    pub fn label(&self, action: Action) -> String {
        let key = match action.group() {
            Some(Group::Digits) => "1 … 9".to_string(),
            Some(Group::Arrows) => "Arrows".to_string(),
            None => key_label(&self.key),
        };
        format!("{}{key}", self.modifiers_label())
    }

    /// The label for one key of a group, such as `Ctrl+Alt+3` for session 3.
    pub fn label_with(&self, key: &str) -> String {
        format!("{}{}", self.modifiers_label(), key_label(key))
    }
}

fn key_label(key: &str) -> String {
    match key {
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "escape" => "Esc".into(),
        "backspace" => "Backspace".into(),
        "space" => "Space".into(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k if k.starts_with('f') && k[1..].parse::<u8>().is_ok() => k.to_uppercase(),
        k => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// The user's bindings: only those changed from the defaults are stored. An empty string
/// turns a shortcut off, so its keys go to the remote.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shortcuts(BTreeMap<Action, String>);

/// Why a key press cannot become a binding.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// No Ctrl, Alt or Cmd: the key would stop reaching the remote while typing.
    NeedsModifier,
    /// A group binding was recorded with a key outside its group.
    WrongKey(Group),
    /// Another shortcut already uses it.
    Taken(Action),
}

impl Refused {
    pub fn message(&self) -> String {
        match self {
            Refused::NeedsModifier => format!("Hold Ctrl, {} or {} with the key, so typing still reaches the remote.", if cfg!(target_os = "macos") { "Option" } else { "Alt" }, if cfg!(target_os = "macos") { "Cmd" } else { "the Windows key" }),
            Refused::WrongKey(Group::Digits) => "Press the modifiers with a number key, such as Ctrl+Alt+1.".into(),
            Refused::WrongKey(Group::Arrows) => "Press the modifiers with an arrow key, such as Ctrl+Alt+Left.".into(),
            Refused::Taken(a) => format!("That is already the shortcut for \u{201c}{}\u{201d}.", a.label()),
        }
    }
}

impl Shortcuts {
    /// The binding in use for `action`; `None` when the user turned it off.
    pub fn get(&self, action: Action) -> Option<Binding> {
        match self.0.get(&action) {
            Some(s) => Binding::parse(s),
            None => Some(action.default_binding()),
        }
    }

    /// The label of `action`'s binding, or "" when it is off.
    pub fn label(&self, action: Action) -> String {
        self.get(action).map(|b| b.label(action)).unwrap_or_default()
    }

    /// The label of one key of a group binding (session `n`'s digit, say), or "" when off.
    pub fn label_with(&self, action: Action, key: &str) -> String {
        self.get(action).map(|b| b.label_with(key)).unwrap_or_default()
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.get(action) == Some(action.default_binding())
    }

    /// The shortcut a key press triggers, with the index of the key within a group.
    #[cfg(feature = "gpui-ui")]
    pub fn find(&self, k: &Keystroke) -> Option<(Action, usize)> {
        Action::ALL.iter().find_map(|&a| self.get(a).and_then(|b| b.matches(a, k)).map(|i| (a, i)))
    }

    /// Make the key press `k` the binding for `action`.
    #[cfg(feature = "gpui-ui")]
    pub fn record(&mut self, action: Action, k: &Keystroke) -> Result<(), Refused> {
        let mut b = Binding::from_keystroke(k);
        if !(b.ctrl || b.alt || b.cmd) {
            return Err(Refused::NeedsModifier);
        }
        if let Some(g) = action.group() {
            if !g.keys().contains(&b.key.as_str()) {
                return Err(Refused::WrongKey(g));
            }
            b.key.clear();
        }
        let mine = b.keys(action);
        for other in Action::ALL.into_iter().filter(|o| *o != action) {
            let Some(ob) = self.get(other) else { continue };
            let same_mods = (ob.ctrl, ob.alt, ob.shift, ob.cmd) == (b.ctrl, b.alt, b.shift, b.cmd);
            if same_mods && ob.keys(other).iter().any(|k| mine.contains(k)) {
                return Err(Refused::Taken(other));
            }
        }
        self.set(action, Some(b));
        Ok(())
    }

    /// Set (or with `None`, turn off) `action`'s binding.
    pub fn set(&mut self, action: Action, b: Option<Binding>) {
        if b.as_ref() == Some(&action.default_binding()) {
            self.0.remove(&action);
        } else {
            self.0.insert(action, b.map(|b| b.to_config()).unwrap_or_default());
        }
    }

    pub fn reset(&mut self, action: Action) {
        self.0.remove(&action);
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    pub fn all_default(&self) -> bool {
        Action::ALL.iter().all(|a| self.is_default(*a))
    }
}

#[cfg(all(test, feature = "gpui-ui"))]
mod tests {
    use super::*;

    fn ks(s: &'static str) -> Keystroke {
        Keystroke::parse(s).unwrap()
    }

    #[test]
    fn defaults_match_the_keys_they_always_had() {
        let s = Shortcuts::default();
        assert_eq!(s.find(&ks("ctrl-alt-tab")), Some((Action::SwitchSession, 0)));
        assert_eq!(s.find(&ks("ctrl-alt-3")), Some((Action::GoToSession, 2)));
        assert_eq!(s.find(&ks("ctrl-alt-down")), Some((Action::ScrollPicture, 3)));
        assert_eq!(s.find(&ks("ctrl-,")), Some((Action::Settings, 0)));
        assert_eq!(s.find(&ks("ctrl-alt-0")), None, "0 is not a session");
        assert_eq!(s.find(&ks("ctrl-c")), None);
        assert_eq!(s.find(&ks("ctrl-shift-n")), None, "modifiers must match exactly");
        assert!(s.all_default());
    }

    #[test]
    fn stored_form_round_trips() {
        for a in Action::ALL {
            let b = a.default_binding();
            assert_eq!(Binding::parse(&b.to_config()), Some(b));
        }
        assert_eq!(Binding::parse("cmd-shift-k").unwrap().to_config(), "shift-cmd-k");
        assert_eq!(Binding::parse("ctrl-alt").unwrap().key, "");
        assert_eq!(Binding::parse("ctrl--").unwrap().key, "-");
        assert_eq!(Binding::parse(""), None);
    }

    #[test]
    fn recording_changes_turns_off_and_resets() {
        let mut s = Shortcuts::default();
        s.record(Action::FullScreen, &ks("cmd-shift-f")).unwrap();
        assert_eq!(s.find(&ks("cmd-shift-f")), Some((Action::FullScreen, 0)));
        assert_eq!(s.find(&ks("ctrl-alt-enter")), None, "the old keys go to the remote again");
        assert!(!s.is_default(Action::FullScreen));

        s.record(Action::GoToSession, &ks("ctrl-shift-1")).unwrap();
        assert_eq!(s.find(&ks("ctrl-shift-7")), Some((Action::GoToSession, 6)));
        assert_eq!(s.label(Action::GoToSession), s.get(Action::GoToSession).unwrap().label(Action::GoToSession));

        s.set(Action::Settings, None);
        assert_eq!(s.find(&ks("ctrl-,")), None);
        assert_eq!(s.label(Action::Settings), "");

        let json = serde_json::to_string(&s).unwrap();
        let back: Shortcuts = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);

        s.reset(Action::FullScreen);
        assert!(s.is_default(Action::FullScreen));
        s.reset_all();
        assert!(s.all_default());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }

    #[test]
    fn recording_refuses_clashes_and_bare_keys() {
        let mut s = Shortcuts::default();
        assert_eq!(s.record(Action::FullScreen, &ks("f")), Err(Refused::NeedsModifier));
        assert_eq!(s.record(Action::FullScreen, &ks("shift-f")), Err(Refused::NeedsModifier));
        assert_eq!(s.record(Action::FullScreen, &ks("ctrl-n")), Err(Refused::Taken(Action::NewConnection)));
        assert_eq!(s.record(Action::FullScreen, &ks("ctrl-alt-4")), Err(Refused::Taken(Action::GoToSession)));
        assert_eq!(s.record(Action::GoToSession, &ks("ctrl-alt-v")), Err(Refused::WrongKey(Group::Digits)));
        assert_eq!(s.record(Action::ScrollPicture, &ks("ctrl-m")), Err(Refused::WrongKey(Group::Arrows)));
        // The Go-to-session modifiers can be taken by Scroll: digits and arrows don't overlap.
        assert_eq!(s.record(Action::ScrollPicture, &ks("ctrl-alt-left")), Ok(()));
        // Re-recording a shortcut's own keys is fine.
        assert_eq!(s.record(Action::NewConnection, &ks("ctrl-n")), Ok(()));
        assert!(s.is_default(Action::NewConnection));
    }

    #[test]
    fn labels_read_well() {
        let s = Shortcuts::default();
        let alt = if cfg!(target_os = "macos") { "Option" } else { "Alt" };
        assert_eq!(s.label(Action::SwitchSession), format!("Ctrl+{alt}+Tab"));
        assert_eq!(s.label(Action::MonitorOne), format!("Ctrl+{alt}+PgUp"));
        assert_eq!(s.label(Action::GoToSession), format!("Ctrl+{alt}+1 … 9"));
        assert_eq!(s.label(Action::ScrollPicture), format!("Ctrl+{alt}+Arrows"));
        assert_eq!(s.label_with(Action::GoToSession, "4"), format!("Ctrl+{alt}+4"));
        assert_eq!(s.label(Action::Settings), "Ctrl+,");
    }
}

/// Key combinations that are hard to type locally (the OS or window manager grabs them).
pub struct KeyCombo {
    pub label: &'static str,
    pub mods: &'static [u32],
    pub key: u32,
}

pub const KEY_COMBOS: &[KeyCombo] = &[
    KeyCombo { label: "Ctrl+Alt+Del", mods: &[crate::rfb::KEYSYM_CONTROL, crate::rfb::KEYSYM_ALT], key: crate::rfb::KEYSYM_DELETE },
    KeyCombo { label: "Ctrl+Shift+Esc", mods: &[crate::rfb::KEYSYM_CONTROL, crate::rfb::KEYSYM_SHIFT], key: 0xff1b },
    KeyCombo { label: "Ctrl+Esc", mods: &[crate::rfb::KEYSYM_CONTROL], key: 0xff1b },
    KeyCombo { label: "Alt+Tab", mods: &[crate::rfb::KEYSYM_ALT], key: 0xff09 },
    KeyCombo { label: "Alt+F4", mods: &[crate::rfb::KEYSYM_ALT], key: 0xffc1 },
    KeyCombo { label: "Alt+Esc", mods: &[crate::rfb::KEYSYM_ALT], key: 0xff1b },
    KeyCombo { label: "Win / Super", mods: &[], key: crate::rfb::KEYSYM_SUPER },
    // Super is the Mac's Command key; this Mac's own Spotlight takes Cmd+Space when typed here.
    KeyCombo { label: "Cmd+Space (Spotlight)", mods: &[crate::rfb::KEYSYM_SUPER], key: 0x20 },
    KeyCombo { label: "Win+D (show desktop)", mods: &[crate::rfb::KEYSYM_SUPER], key: 0x64 },
    KeyCombo { label: "Win+E (explorer)", mods: &[crate::rfb::KEYSYM_SUPER], key: 0x65 },
    KeyCombo { label: "Win+L (lock)", mods: &[crate::rfb::KEYSYM_SUPER], key: 0x6c },
    KeyCombo { label: "Win+R (run)", mods: &[crate::rfb::KEYSYM_SUPER], key: 0x72 },
    KeyCombo { label: "Print Screen", mods: &[], key: 0xff61 },
];
