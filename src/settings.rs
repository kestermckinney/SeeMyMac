//! Application settings (the menu's "Settings"), saved to settings.json beside the
//! connection list. The design handoff does not define this screen; it reuses the
//! dialog styling and exposes only options that have an effect.

use crate::model::{Connection, Proto, Scaling, StartIn};
use crate::shortcuts::Shortcuts;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The app's colour scheme: its own light or dark palette, or the operating
/// system's (`System`, the default, so the window follows the OS setting and
/// changes when the OS setting changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// The next choice, for the toolbar button that cycles through them.
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    /// Whether this choice is dark, given whether the OS appearance is dark.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Which local key is sent to the Mac as its Command key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandKey {
    /// The Windows/Super key is Command (Apple's layout position).
    SuperIsCommand,
    /// Ctrl is Command, so Ctrl+C / Ctrl+V behave like Cmd+C / Cmd+V on the Mac.
    CtrlIsCommand,
}

impl CommandKey {
    pub const ALL: [CommandKey; 2] = [Self::SuperIsCommand, Self::CtrlIsCommand];
    pub fn label(self) -> &'static str {
        match (self, cfg!(target_os = "macos")) {
            (Self::SuperIsCommand, true) => "Keys as pressed",
            (Self::CtrlIsCommand, true) => "Swap Control and Command",
            (Self::SuperIsCommand, false) => "Windows/Super key is Command",
            (Self::CtrlIsCommand, false) => "Ctrl is Command (swap Ctrl and Super)",
        }
    }
}

/// Which local key is sent to a Windows PC (Remote Desktop sessions) as its Ctrl key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowsKeys {
    /// Ctrl is Ctrl, and Command (Mac) or the Windows key is the Windows key.
    AsPressed,
    /// Command (Mac) or the Windows key is Ctrl too, so Cmd+C / Cmd+V copy and paste as on a
    /// Mac while Ctrl+C / Ctrl+V still work as on Windows. The Windows key itself is on the
    /// Keys menu.
    CommandIsCtrl,
}

impl WindowsKeys {
    pub const ALL: [WindowsKeys; 2] = [Self::CommandIsCtrl, Self::AsPressed];
    pub fn label(self) -> &'static str {
        match (self, cfg!(target_os = "macos")) {
            (Self::CommandIsCtrl, true) => "Command is Ctrl (Cmd+C, Cmd+V… as on a Mac)",
            (Self::AsPressed, true) => "Keys as pressed (Command is the Windows key)",
            (Self::CommandIsCtrl, false) => "The Windows key is Ctrl too",
            (Self::AsPressed, false) => "Keys as pressed",
        }
    }

    /// On a Mac, Command does what Ctrl does on Windows; elsewhere the keys already agree.
    pub fn default_here() -> Self {
        if cfg!(target_os = "macos") { Self::CommandIsCtrl } else { Self::AsPressed }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub default_proto: Proto,
    pub default_start_in: StartIn,
    pub default_scaling: Scaling,
    pub default_virtual_display: bool,
    /// Automatic reconnect attempts after a dropped session (when the connection allows it).
    pub max_reconnects: u32,
    pub command_key: CommandKey,
    /// The same for Windows PCs (Remote Desktop sessions).
    pub windows_keys: WindowsKeys,
    /// SeeMyMac's own shortcuts, where the user changed them.
    pub shortcuts: Shortcuts,
    /// Ask the desktop to pass its own shortcuts (Super, Super+Space, Alt+Tab…) to the Mac.
    pub capture_system_keys: bool,
    /// While zoomed in, pushing the pointer against a window edge scrolls the picture that way.
    pub edge_scroll: bool,
    /// How far the remote scrolls for the wheel or touchpad, in percent (one of `SCROLL_SPEEDS`).
    pub scroll_speed: u32,
    /// Look for a newer SeeMyMac at start-up and every few hours while running, and offer to
    /// install it. "Check for updates" on the About screen works either way.
    pub check_updates: bool,
    /// When the last automatic check started (seconds since 1970), for the periodic check.
    pub last_update_check: u64,
    /// Where files fetched from the Mac are saved (`~` is this user's home).
    pub download_dir: String,
    /// Show the toolbar (or its pull tab) inside the window. Only macOS may turn it off:
    /// every command is also in the macOS menu bar there.
    pub show_toolbar: bool,
    /// Background opacity of the toolbar's island, in percent.
    #[serde(alias = "pinned_toolbar_opacity")]
    pub island_opacity: u8,
    /// Keep a small screenshot of each computer, taken after connecting, for the boxes view.
    pub save_screenshots: bool,
    /// Light, dark, or the operating system's own scheme.
    pub appearance: Appearance,
    #[serde(skip)]
    path: Option<PathBuf>,
    #[serde(skip)]
    loaded_defaults_after_error: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_proto: Proto::Apple,
            default_start_in: StartIn::WindowUnpinned,
            default_scaling: Scaling::Fit,
            default_virtual_display: true,
            max_reconnects: 5,
            command_key: CommandKey::SuperIsCommand,
            windows_keys: WindowsKeys::default_here(),
            shortcuts: Shortcuts::default(),
            capture_system_keys: true,
            edge_scroll: true,
            scroll_speed: 100,
            check_updates: true,
            last_update_check: 0,
            download_dir: "~/Downloads".into(),
            show_toolbar: true,
            island_opacity: 100,
            save_screenshots: true,
            appearance: Appearance::System,
            path: None,
            loaded_defaults_after_error: false,
        }
    }
}

pub const RECONNECT_CHOICES: [u32; 5] = [0, 1, 3, 5, 10];

/// Settings → Scroll speed, in percent.
pub const SCROLL_SPEEDS: [u32; 5] = [100, 150, 200, 300, 400];

pub fn scroll_speed_label(p: u32) -> String {
    if p == 100 { "Normal".into() } else { format!("{}× as fast", p as f32 / 100.0) }
}

/// The Mac App Store build runs in the App Sandbox: it can save to the Downloads folder but not
/// to a folder typed in Settings, and it cannot start other programs.
pub const APP_SANDBOX: bool = cfg!(all(feature = "store", target_os = "macos"));

impl Settings {
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("SeeMyMac").join("settings.json"))
    }

    /// Load, falling back to defaults when the file is missing or unreadable.
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut s = Self::default();
        if let Some(path) = &path {
            match std::fs::read_to_string(path) {
                Ok(text) => match serde_json::from_str::<Self>(&text) {
                    Ok(saved) => s = saved,
                    Err(_) => s.loaded_defaults_after_error = true,
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => s.loaded_defaults_after_error = true,
            }
        }
        s.island_opacity = s.island_opacity.min(100);
        s.path = path;
        s
    }

    /// Persist the check time only when the preferences were readable or absent.
    pub(crate) fn save_update_check_time(&self) -> std::io::Result<()> {
        if self.loaded_defaults_after_error {
            return Ok(());
        }
        self.save()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }

    /// Where screenshots are kept: beside settings.json (nowhere when settings are not saved).
    pub fn screenshots_dir(&self) -> Option<PathBuf> {
        self.path.as_ref()?.parent().map(|d| d.join("screenshots"))
    }

    /// The folder for files fetched from the Mac, with `~` expanded.
    pub fn download_path(&self) -> PathBuf {
        let d = if APP_SANDBOX { "" } else { self.download_dir.trim() };
        let home = || dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        match d {
            "" => home().join("Downloads"),
            "~" => home(),
            _ => match d.strip_prefix("~/") {
                Some(rest) => home().join(rest),
                None => PathBuf::from(d),
            },
        }
    }

    /// Fill a brand-new connection with the user's defaults.
    pub fn apply_defaults(&self, c: &mut Connection) {
        c.proto = self.default_proto;
        c.port = self.default_proto.default_port().to_string();
        c.start_in = self.default_start_in;
        c.scaling = self.default_scaling;
        c.virtual_display = self.default_virtual_display;
    }

    /// Whether the in-window toolbar (or its pull tab) is drawn. Always on where there is
    /// no global menu bar to reach the commands from instead.
    pub fn toolbar_shown(&self) -> bool {
        self.show_toolbar || !cfg!(target_os = "macos")
    }

    /// Which modifier keys to send to the remote, given the local state: (Control, and
    /// Command on a Mac or the Windows key on a PC). `windows` is a Remote Desktop session.
    pub fn remote_modifiers(&self, local_ctrl: bool, local_super: bool, windows: bool) -> (bool, bool) {
        if windows {
            // Both keys are Ctrl: Windows users keep pressing Control, Mac users Command.
            return if self.windows_keys == WindowsKeys::CommandIsCtrl { (local_ctrl || local_super, false) } else { (local_ctrl, local_super) };
        }
        if self.command_key == CommandKey::CtrlIsCommand { (local_super, local_ctrl) } else { (local_ctrl, local_super) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sensible() {
        let s = Settings::default();
        assert_eq!(s.default_proto, Proto::Apple);
        assert_eq!(s.max_reconnects, 5);
        assert!(RECONNECT_CHOICES.contains(&s.max_reconnects));
        assert_eq!(s.download_dir, "~/Downloads");
        assert!(s.download_path().ends_with("Downloads"));
        assert!(s.capture_system_keys, "Super and Super+Space reach the Mac by default");
    }

    #[test]
    fn round_trip_and_partial_files() {
        let dir = std::env::temp_dir().join(format!("smm-set-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = Settings::load(Some(path.clone()));
        assert_eq!(s, Settings::default().tap_path(&path));
        s.max_reconnects = 10;
        s.command_key = CommandKey::CtrlIsCommand;
        s.island_opacity = 37;
        s.save().unwrap();
        let back = Settings::load(Some(path.clone()));
        assert_eq!((back.max_reconnects, back.command_key), (10, CommandKey::CtrlIsCommand));
        assert_eq!(back.island_opacity, 37);
        // Files from versions that used the Python bridge still load.
        std::fs::write(&path, r#"{"max_reconnects": 4, "bridge_script": "/opt/bridge.py", "bridge_python": ""}"#).unwrap();
        assert_eq!(Settings::load(Some(path.clone())).max_reconnects, 4);
        // A file written by an older version (missing fields) still loads.
        std::fs::write(&path, r#"{"max_reconnects": 3}"#).unwrap();
        let old = Settings::load(Some(path.clone()));
        assert_eq!(old.max_reconnects, 3);
        assert_eq!(old.default_proto, Proto::Apple);
        assert_eq!(old.island_opacity, 100);
        assert!(old.save_screenshots);
        let mut old = old;
        old.last_update_check = 123;
        old.save_update_check_time().unwrap();
        let saved = Settings::load(Some(path.clone()));
        assert_eq!((saved.max_reconnects, saved.last_update_check), (3, 123));
        // Corrupt file: defaults, not a crash.
        std::fs::write(&path, "{nope").unwrap();
        let mut fallback = Settings::load(Some(path.clone()));
        assert_eq!(fallback.max_reconnects, 5);
        fallback.last_update_check = 456;
        fallback.save_update_check_time().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{nope");
        let _ = std::fs::remove_dir_all(dir);
    }

    impl Settings {
        fn tap_path(mut self, p: &std::path::Path) -> Self {
            self.path = Some(p.to_path_buf());
            self
        }
    }

    #[test]
    fn new_connections_get_the_defaults() {
        let s = Settings { default_proto: Proto::Vnc, default_start_in: StartIn::FullScreen, default_scaling: Scaling::Fill, default_virtual_display: false, ..Settings::default() };
        let mut c = Connection::blank("c1".into());
        s.apply_defaults(&mut c);
        assert_eq!((c.proto, c.port.as_str(), c.start_in, c.scaling, c.virtual_display), (Proto::Vnc, "5900", StartIn::FullScreen, Scaling::Fill, false));
        let rdp = Settings { default_proto: Proto::Rdp, ..Settings::default() };
        rdp.apply_defaults(&mut c);
        assert_eq!(c.port, "3389");
    }

    #[test]
    fn command_key_mapping_swaps_ctrl_and_super() {
        let normal = Settings { windows_keys: WindowsKeys::AsPressed, ..Settings::default() };
        assert_eq!(normal.remote_modifiers(true, false, false), (true, false));
        assert_eq!(normal.remote_modifiers(false, true, false), (false, true));
        assert_eq!(normal.remote_modifiers(false, true, true), (false, true));
        let swap = Settings { command_key: CommandKey::CtrlIsCommand, ..normal.clone() };
        assert_eq!(swap.remote_modifiers(true, false, false), (false, true), "local Ctrl becomes Command");
        assert_eq!(swap.remote_modifiers(false, true, false), (true, false), "local Super becomes Ctrl");
        assert_eq!(swap.remote_modifiers(true, false, true), (true, false), "Windows sessions have their own setting");
    }

    #[test]
    fn command_is_ctrl_for_windows_sessions() {
        let s = Settings { windows_keys: WindowsKeys::CommandIsCtrl, ..Settings::default() };
        assert_eq!(s.remote_modifiers(false, true, true), (true, false), "Cmd+C is Ctrl+C on Windows");
        assert_eq!(s.remote_modifiers(true, false, true), (true, false), "Ctrl+C is still Ctrl+C");
        assert_eq!(s.remote_modifiers(true, true, true), (true, false));
        assert_eq!(s.remote_modifiers(false, true, false), (false, true), "Mac sessions keep Command");
        assert_eq!(Settings::default().windows_keys == WindowsKeys::CommandIsCtrl, cfg!(target_os = "macos"));
    }
}
