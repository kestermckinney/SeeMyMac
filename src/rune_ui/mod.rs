//! macOS Rune client, drawn in the GPUI client's design (`src/view.rs`).

mod input;
mod theme;
mod views;

use std::{path::PathBuf, time::Instant};

use crate::{
    hp::{self, filecopy::mac_candidates},
    model::{parse_quick_host, Connection, CredentialMode, Proto, Store},
    rdp,
    rfb::{self, Handle, Input},
    settings::Settings,
    shortcuts::KEY_COMBOS,
    vault,
};
use rune::{AppSpec, ColorScheme, DragItem, Pixels, SecretInput, TextEdit, Tx};

use input::RemoteInput;

/// Width and height asked of an Apple HP session.
const REMOTE_SIZE: (u32, u32) = (960, 540);

pub(crate) struct Session {
    handle: Option<Handle>,
    picture: Pixels,
    version: Option<u64>,
    connected: bool,
    demo: bool,
    protocol: Proto,
    connections: Vec<Connection>,
    /// The connection open in the window (connecting, connected or failed).
    active: Option<Active>,
    /// The latest connection stage, shown while connecting.
    stage: String,
    /// Why the active connection ended, while it is shown as failed.
    failure: Option<String>,
    started: Instant,
    /// Whole seconds since `started`, so the connecting view redraws once a second.
    elapsed: u64,
    /// The connections menu under the toolbar's menu button.
    menu: bool,
    quick: TextEdit,
    /// The open drop-down or toolbar picker.
    pick: Option<&'static str>,
    password: Option<PasswordPrompt>,
    editor: Option<ConnectionEditor>,
    preferences: Option<Preferences>,
    clipboard: bool,
    session_id: u64,
    input: RemoteInput,
    files: FileTransfers,
}

/// What a session was opened with, so it can be named, retried and reopened.
struct Active {
    connection: Connection,
    password: String,
}

impl Session {
    fn new() -> Self {
        let mut session = Self::with_connections(Store::load(Store::default_path()).connections);
        if let Some(id) = std::env::var_os("SEEMYMAC_RUNE_CONNECTION") {
            session.open(id.to_str().unwrap_or_default());
        }
        session
    }

    fn with_connections(connections: Vec<Connection>) -> Self {
        Self {
            handle: None,
            picture: Pixels::new(),
            version: None,
            connected: false,
            demo: false,
            protocol: Proto::Apple,
            connections,
            active: None,
            stage: String::new(),
            failure: None,
            started: Instant::now(),
            elapsed: 0,
            menu: false,
            quick: TextEdit::new(String::new()),
            pick: None,
            password: None,
            editor: None,
            preferences: None,
            clipboard: false,
            session_id: 0,
            input: RemoteInput::default(),
            files: FileTransfers::default(),
        }
    }

    fn open_demo(&mut self) {
        self.menu = false;
        let mut connection = Connection::blank(String::new());
        connection.name = "Demo".into();
        connection.host = "demo".into();
        self.start(
            hp::connect(hp::Config {
                host: "demo".into(),
                port: 5900,
                username: String::new(),
                password: String::new(),
                width: REMOTE_SIZE.0,
                height: REMOTE_SIZE.1,
                virtual_display: false,
                virtual_displays: 1,
                demo: true,
            }),
            Active { connection, password: String::new() },
            true,
        );
    }

    fn open(&mut self, id: &str) {
        self.menu = false;
        let Some(c) = self.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        if c.validate().is_err() {
            self.edit(Some(id));
            return;
        }
        if c.credentials == CredentialMode::Vault {
            if let Ok(Some(password)) = vault::get(id) {
                self.connect(c, password);
                return;
            }
        }
        self.ask_password(c, None);
    }

    fn ask_password(&mut self, connection: Connection, error: Option<String>) {
        self.password = Some(PasswordPrompt {
            user: TextEdit::new(connection.user.clone()),
            secret: SecretInput::empty().single_line(),
            save: connection.credentials == CredentialMode::Vault,
            connection,
            error,
        });
    }

    fn submit_password(&mut self) {
        let Some(prompt) = self.password.take() else {
            return;
        };
        let password = prompt.secret.expose_secret(str::to_owned);
        let mut connection = prompt.connection;
        connection.user = prompt.user.text.trim().into();
        if prompt.save && !connection.id.is_empty() {
            if vault::set(&connection.id, &password).is_ok() {
                connection.credentials = CredentialMode::Vault;
            }
            let mut store = Store::load(Store::default_path());
            if let Some(saved) = store.get_mut(&connection.id) {
                saved.user = connection.user.clone();
                saved.credentials = connection.credentials;
                if store.save().is_ok() {
                    self.connections = store.connections;
                }
            }
        }
        self.connect(connection, password);
    }

    fn connect(&mut self, c: Connection, password: String) {
        let handle = match c.proto {
            Proto::Apple => hp::connect(hp::Config {
                host: c.host.clone(),
                port: c.port_number(),
                username: c.user.clone(),
                password: password.clone(),
                width: REMOTE_SIZE.0,
                height: REMOTE_SIZE.1,
                virtual_display: false,
                virtual_displays: 1,
                demo: false,
            }),
            Proto::Vnc => rfb::connect(rfb::Config {
                host: c.host.clone(),
                port: c.port_number(),
                username: c.user.clone(),
                password: password.clone(),
            }),
            Proto::Rdp => {
                let mut config =
                    rdp::Config::new(c.host.clone(), c.port_number(), c.user.clone(), password.clone());
                config.clipboard = c.local.clipboard;
                config.audio = c.local.audio;
                config.download_dir = Settings::load(Settings::default_path()).download_path();
                config.gateway = Some(c.gateway.trim().to_string()).filter(|g| !g.is_empty());
                config.remote_app = Some(c.remote_app.trim().to_string()).filter(|g| !g.is_empty());
                rdp::connect(config)
            }
        };
        let clipboard = c.local.clipboard;
        self.start(handle, Active { connection: c, password }, false);
        self.clipboard = clipboard;
    }

    /// Connects again with what the failed session used, or asks for a login when that was
    /// what failed.
    fn retry(&mut self) {
        let Some(active) = self.active.take() else {
            return;
        };
        let wants_login = self.failure.as_deref().is_some_and(rfb::wants_login);
        if active.connection.host == "demo" && active.connection.id.is_empty() {
            self.open_demo();
        } else if wants_login {
            let error = self.failure.clone();
            self.close();
            self.ask_password(active.connection, error);
        } else {
            self.connect(active.connection, active.password);
        }
    }

    fn edit(&mut self, id: Option<&str>) {
        self.menu = false;
        let connection = match id {
            Some(id) => {
                let Some(connection) = self.connections.iter().find(|c| c.id == id) else {
                    return;
                };
                connection.clone()
            }
            None => {
                let mut connection = Connection::blank(String::new());
                Settings::load(Settings::default_path()).apply_defaults(&mut connection);
                connection
            }
        };
        self.editor = Some(ConnectionEditor::new(connection));
    }

    /// Quick connect: Enter in the menu's search field opens the only match, or starts a new
    /// connection to the host typed.
    fn quick_connect(&mut self) {
        let query = self.quick.text.trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let matches: Vec<_> = self.connections.iter().filter(|c| matches_query(c, &query)).collect();
        if let [only] = matches[..] {
            let id = only.id.clone();
            self.quick.replace_text(String::new());
            self.open(&id);
            return;
        }
        if let Some((host, port)) = parse_quick_host(self.quick.text.trim()) {
            self.edit(None);
            if let Some(editor) = &mut self.editor {
                editor.host.replace_text(host);
                if let Some(port) = port {
                    editor.port.replace_text(port.to_string());
                }
            }
            self.quick.replace_text(String::new());
        }
    }

    fn save_connection(&mut self, connect: bool) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let mut connection = editor.connection.clone();
        connection.name = editor.name.text.trim().into();
        connection.host = editor.host.text.trim().into();
        connection.port = editor.port.text.trim().into();
        connection.user = editor.user.text.trim().into();
        connection.gateway = editor.gateway.text.trim().into();
        connection.remote_app = editor.remote_app.text.trim().into();
        if let Err(reason) = connection.validate() {
            editor.error = Some(reason.into());
            return;
        }
        let mut store = Store::load(Store::default_path());
        if connection.id.is_empty() {
            connection.id = store.new_id();
        } else if store.get(&connection.id).is_none() {
            editor.error = Some("This connection was removed.".into());
            return;
        }
        let password = editor.password.expose_secret(str::to_owned);
        if connection.credentials == CredentialMode::Vault && !password.is_empty() {
            if let Err(error) = vault::set(&connection.id, &password) {
                editor.error = Some(format!("Could not save the password: {error}"));
                return;
            }
        }
        let id = connection.id.clone();
        store.upsert(connection);
        if let Err(error) = store.save() {
            editor.error = Some(format!("Could not save the connection: {error}"));
            return;
        }
        self.connections = store.connections;
        self.editor = None;
        if connect {
            self.open(&id);
        }
    }

    fn delete_connection(&mut self) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        let id = editor.connection.id;
        if self.active.as_ref().is_some_and(|a| a.connection.id == id) {
            self.close();
        }
        vault::delete(&id);
        let mut store = Store::load(Store::default_path());
        store.delete(&id);
        if store.save().is_ok() {
            self.connections = store.connections;
        }
    }

    fn show_preferences(&mut self) {
        self.menu = false;
        let settings = Settings::load(Settings::default_path());
        self.preferences = Some(Preferences {
            download: TextEdit::new(settings.download_dir),
            error: None,
        });
    }

    fn save_preferences(&mut self) {
        let Some(preferences) = &mut self.preferences else {
            return;
        };
        let mut settings = Settings::load(Settings::default_path());
        settings.download_dir = preferences.download.text.trim().into();
        match settings.save() {
            Ok(()) => self.preferences = None,
            Err(error) => preferences.error = Some(format!("Could not save settings: {error}")),
        }
    }

    fn send_clipboard(&mut self, tx: &mut Tx) {
        let session_id = self.session_id;
        tx.read_clipboard(move |s: &mut Session, content, _| {
            if s.session_id == session_id && s.connected && s.clipboard {
                if let Some(handle) = &s.handle {
                    handle.send(Input::Clipboard(content.text().to_owned()));
                }
            }
        });
    }

    /// Presses a `KEY_COMBOS` entry on the remote: modifiers down, key down and up, modifiers up.
    fn send_key_combo(&mut self, i: usize) {
        let (Some(combo), Some(handle)) = (KEY_COMBOS.get(i), self.handle.as_ref()) else {
            return;
        };
        if !self.connected {
            return;
        }
        for &keysym in combo.mods {
            handle.send(Input::Key { keysym, down: true });
        }
        handle.send(Input::Key { keysym: combo.key, down: true });
        handle.send(Input::Key { keysym: combo.key, down: false });
        for &keysym in combo.mods.iter().rev() {
            handle.send(Input::Key { keysym, down: false });
        }
    }

    fn start(&mut self, handle: Handle, active: Active, demo: bool) {
        self.close();
        self.files.user = active.connection.user.clone();
        self.handle = Some(handle);
        self.protocol = active.connection.proto;
        self.active = Some(active);
        self.demo = demo;
        self.started = Instant::now();
        self.stage = "Connecting…".into();
    }

    /// Ends the session and shows the empty window.
    fn close(&mut self) {
        self.release();
        self.active = None;
        self.failure = None;
        self.stage.clear();
    }

    /// Stops talking to the remote computer.
    fn release(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.input.release(&handle);
        }
        self.connected = false;
        self.clipboard = false;
        self.pick = None;
        self.session_id = self.session_id.wrapping_add(1);
        self.version = None;
        self.picture = Pixels::new();
        self.input = RemoteInput::default();
        self.files = FileTransfers::default();
    }

    fn accepts_files(&self) -> bool {
        self.connected && !self.demo && self.protocol != Proto::Vnc
    }

    fn status(&self) -> Status {
        if self.failure.is_some() {
            Status::Failed
        } else if self.connected {
            Status::Connected
        } else {
            Status::Connecting
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Connecting,
    Connected,
    Failed,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Connecting => "Connecting",
            Status::Connected => "Connected",
            Status::Failed => "Failed",
        }
    }

    fn color(self) -> u32 {
        match self {
            Status::Connecting => theme::WARN,
            Status::Connected => theme::OK,
            Status::Failed => theme::DANGER,
        }
    }
}

fn matches_query(c: &Connection, query: &str) -> bool {
    query.is_empty() || c.name.to_lowercase().contains(query) || c.host.to_lowercase().contains(query)
}

struct PasswordPrompt {
    connection: Connection,
    user: TextEdit,
    secret: SecretInput,
    save: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    General,
    Local,
}

struct ConnectionEditor {
    connection: Connection,
    tab: EditorTab,
    name: TextEdit,
    host: TextEdit,
    port: TextEdit,
    user: TextEdit,
    gateway: TextEdit,
    remote_app: TextEdit,
    password: SecretInput,
    has_saved_password: bool,
    error: Option<String>,
}

impl ConnectionEditor {
    fn new(connection: Connection) -> Self {
        let has_saved_password =
            !connection.id.is_empty() && matches!(vault::get(&connection.id), Ok(Some(_)));
        Self {
            tab: EditorTab::General,
            name: TextEdit::new(connection.name.clone()),
            host: TextEdit::new(connection.host.clone()),
            port: TextEdit::new(connection.port.clone()),
            user: TextEdit::new(connection.user.clone()),
            gateway: TextEdit::new(connection.gateway.clone()),
            remote_app: TextEdit::new(connection.remote_app.clone()),
            password: SecretInput::empty().single_line(),
            has_saved_password,
            connection,
            error: None,
        }
    }

    fn set_protocol(&mut self, protocol: Proto) {
        let port = self.port.text.trim();
        if port.is_empty() || port == self.connection.proto.default_port().to_string() {
            self.port.replace_text(protocol.default_port().to_string());
        }
        self.connection.proto = protocol;
    }
}

struct Preferences {
    download: TextEdit,
    error: Option<String>,
}

#[derive(Default)]
struct FileTransfers {
    user: String,
    copied: Vec<String>,
    downloaded: Vec<PathBuf>,
    pending: usize,
    uploads: usize,
    /// The progress or result of the latest transfer.
    note: Option<Note>,
}

struct Note {
    text: String,
    error: bool,
}

impl FileTransfers {
    fn note(&mut self, text: String, error: bool) {
        self.note = Some(Note { text, error });
    }
}

fn stage_copied_files(session: &mut Session) {
    let Some(handle) = session.handle.as_ref().filter(|_| session.accepts_files()) else {
        return;
    };
    if session.files.pending != 0 || session.files.uploads != 0 || session.files.copied.is_empty() {
        return;
    }
    let dest = Settings::load(Settings::default_path()).download_path();
    session.files.downloaded.clear();
    for entry in std::mem::take(&mut session.files.copied) {
        let paths = mac_candidates(&entry, &session.files.user);
        handle.send(Input::GetFile { paths, dest: dest.clone() });
        session.files.pending += 1;
    }
    session.files.note("Downloading copied items…".into(), false);
}

fn outgoing_files(session: &Session) -> Option<DragItem> {
    let files = session.files.downloaded.iter().filter(|path| path.exists());
    let item = files.fold(DragItem::new(), |item, path| item.file(path));
    (!item.is_empty()).then_some(item)
}

/// States for headless snapshots (`--scene NAME --snap OUT.png`), with sample connections.
const SCENES: &[(&str, fn(&mut Session))] = &[
    ("empty", |s| sample(s)),
    ("menu", |s| {
        sample(s);
        s.menu = true;
    }),
    ("editor", |s| {
        sample(s);
        s.edit(Some("2"));
    }),
    ("editor-local", |s| {
        sample(s);
        s.edit(None);
        if let Some(e) = &mut s.editor {
            e.tab = EditorTab::Local;
        }
    }),
    ("credentials", |s| {
        sample(s);
        s.edit(Some("1"));
        s.pick = Some("f-cred");
    }),
    ("copied", |s| {
        sample(s);
        s.active = Some(Active { connection: s.connections[0].clone(), password: String::new() });
        s.connected = true;
        s.input.frame = (1920, 1080);
        s.files.copied = vec!["report.pdf".into(), "notes.txt".into()];
    }),
    ("password", |s| {
        sample(s);
        let c = s.connections[0].clone();
        s.ask_password(c, None);
    }),
    ("settings", |s| {
        sample(s);
        s.show_preferences();
    }),
    ("connecting", |s| {
        sample(s);
        s.active = Some(Active { connection: s.connections[0].clone(), password: String::new() });
        s.stage = "Authenticating…".into();
        s.elapsed = 3;
    }),
    ("failed", |s| {
        sample(s);
        s.active = Some(Active { connection: s.connections[1].clone(), password: String::new() });
        s.failure = Some("The Mac refused the connection. Check that Screen Sharing is on.".into());
    }),
];

fn sample(s: &mut Session) {
    let make = |id: &str, name: &str, host: &str, proto: Proto| {
        let mut c = Connection::blank(id.into());
        c.name = name.into();
        c.host = host.into();
        c.proto = proto;
        c.port = proto.default_port().to_string();
        c
    };
    s.close();
    s.connections = vec![
        make("1", "Studio Mac", "studio.local", Proto::Apple),
        make("2", "Build server", "build.example.com", Proto::Vnc),
        make("3", "Office PC", "10.0.0.20", Proto::Rdp),
    ];
}

pub fn run() {
    AppSpec {
        poll: Some(input::poll),
        min_size: Some((640.0, 400.0)),
        scenes: SCENES,
        ..AppSpec::new("SeeMyMac", (1280.0, 800.0), Session::new, views::view)
    }
    .with_init(Session::new)
    .color_scheme(ColorScheme::Dark)
    .centered()
    .run();
}

#[cfg(test)]
mod tests;
