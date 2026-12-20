//! The window: toolbar, remote area, connections menu and dialogs, laid out as the GPUI
//! client's `view.rs` lays them out.

use rune::{col, el, row, Color, Cursor, Cx, El, PointerButton, ScrollSpec, SurfaceFit, Tx};

use super::{
    input, matches_query, outgoing_files, stage_copied_files,
    theme::*,
    ConnectionEditor, EditorTab, PasswordPrompt, Preferences, Session, Status,
};
use crate::{
    model::{Connection, CredentialMode, Proto},
    rfb::Input,
    shortcuts::KEY_COMBOS,
};

pub(super) fn view(s: &Session, cx: &mut Cx<Session>) -> El {
    let (_, window_h) = cx.window_size();
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(rgb(BG_CHROME))
        .child(toolbar(s, cx.is_full_screen()))
        .child(remote_area(s));
    if s.menu {
        root = root.child(menu(s, window_h));
    }
    if s.pick == Some("tb-keys") {
        let labels: Vec<&str> = KEY_COMBOS.iter().map(|c| c.label).collect();
        root = root.child(
            popup_list("tb-keys-list", 220.0, &labels, None, |s, i| s.send_key_combo(i))
                .pin(None, Some(TOOLBAR_H + 2.0), Some(8.0), None),
        );
    }
    if let Some(preferences) = &s.preferences {
        root = root.child(settings_panel(preferences));
    }
    if let Some(editor) = &s.editor {
        root = root.child(editor_dialog(editor, s.pick));
        if let Some(list) = editor_list(editor, s.pick) {
            root = root.child(list);
        }
    }
    if let Some(prompt) = &s.password {
        root = root.child(password_prompt(prompt));
    }
    root
}

// ----- chrome ---------------------------------------------------------------

fn toolbar(s: &Session, full: bool) -> El {
    let mut bar = row()
        .key("toolbar")
        .w_full()
        .h(TOOLBAR_H)
        .items_center()
        .gap(4.0)
        .px(4.0)
        .fill(rgb(BG_CHROME))
        .border_sides([0.0, 0.0, 1.0, 0.0], rgb(DIVIDER))
        .child(
            icon_btn("btn-connections", "Connections", &MENU, 15.3)
                .expanded(s.menu)
                .on_press(|s: &mut Session| {
                    s.menu = !s.menu;
                    s.pick = None;
                }),
        );
    if let Some(active) = &s.active {
        bar = bar.child(session_tab(active.connection.display_name(), s.status()));
    }
    bar = bar
        .child(
            tool_btn("btn-new", "New connection")
                .child(label("+", BODY, TEXT))
                .on_press(|s: &mut Session| s.edit(None)),
        )
        .child(spacer());
    if s.connected && s.input.frame.0 > 0 {
        let (w, h) = s.input.frame;
        bar = bar.child(el().px(8.0).child(label(format!("{w} × {h} · Fit"), BODY, MUTED)));
    }
    if s.connected && s.clipboard {
        bar = bar.child(
            tool_btn("send-clipboard", "Send clipboard")
                .child(label("Send clipboard", BODY, TEXT))
                .on_press(Session::send_clipboard),
        );
    }
    if s.connected {
        bar = bar.child(
            tool_btn("btn-cad", "Send keys")
                .gap(4.0)
                .child(glyph(&KEYS, 16.0, TEXT))
                .child(label("▾", BODY, MUTED))
                .expanded(s.pick == Some("tb-keys"))
                .on_press(|s: &mut Session| {
                    s.pick = if s.pick == Some("tb-keys") { None } else { Some("tb-keys") };
                }),
        );
    }
    bar.child(
        icon_btn(
            "toggle-fullscreen",
            if full { "Exit full screen" } else { "Full screen" },
            if full { &FULLSCREEN_EXIT } else { &FULLSCREEN },
            16.0,
        )
        .on_press(|_: &mut Session, tx: &mut Tx| tx.toggle_full_screen()),
    )
}

/// The open session's tab: status light, name and a close button.
fn session_tab(name: &str, status: Status) -> El {
    row()
        .key("session-tab")
        .h_full()
        .px(10.0)
        .gap(8.0)
        .items_center()
        .fill(rgb(SELECTED))
        .border_sides([0.0, 0.0, 2.0, 0.0], rgb(ACCENT_DARK))
        .child(dot(status.color()))
        .child(label(name, BODY, TEXT).truncate().max_w(160.0))
        .child(
            el().key("close-session")
                .role("button")
                .label("Close session")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(18.0, 18.0)
                .center()
                .radius(4.0)
                .hover_fill(rgb(BORDER))
                .child(label("×", BODY, MUTED))
                .on_press(Session::close),
        )
}

// ----- remote area ----------------------------------------------------------

fn remote_area(s: &Session) -> El {
    let host = s.active.as_ref().map_or("", |a| a.connection.host.as_str());
    let content = match (&s.active, &s.failure) {
        (None, _) => empty_state(),
        (Some(_), Some(reason)) => failed(host, reason),
        (Some(_), None) if s.connected => screen(s, host),
        (Some(_), None) => connecting(s, host),
    };
    let mut area = col().key("remote").w_full().grow(1.0).fill(Color::BLACK).child(content);
    if let Some(note) = file_note(s) {
        area = area.child(note);
    }
    area
}

fn centred() -> El {
    col().w_full().grow(1.0).center().padding(24.0)
}

fn empty_state() -> El {
    centred()
        .gap(14.0)
        .child(label("No active sessions", HEADING, TEXT))
        .child(label("Open a saved connection or create a new one.", BODY, MUTED))
        .child(primary_btn("open-connections", "Open connections").on_press(|s: &mut Session| s.menu = true))
}

fn failed(host: &str, reason: &str) -> El {
    centred()
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(dot(DANGER))
                .child(label(format!("Could not connect to {host}"), MEDIUM, TEXT)),
        )
        .child(label(reason, BODY, MUTED).wrap().max_w(520.0))
        .child(
            row()
                .gap(8.0)
                .child(primary_btn("retry", "Try again").on_press(Session::retry))
                .child(secondary_btn("close-failed", "Close").on_press(Session::close)),
        )
}

fn connecting(s: &Session, host: &str) -> El {
    let hint = "Taking a while? Check the address, that Screen Sharing is on, and whether the Mac is asking you to approve the connection.";
    let mut view = centred()
        .gap(10.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(dot(WARN))
                .child(label(format!("Connecting to {host}…"), MEDIUM, TEXT))
                .child(label(format!("{}s", s.elapsed), BODY, MUTED)),
        )
        .child(label(&s.stage, BODY, MUTED).wrap().max_w(560.0));
    if s.elapsed >= 8 {
        view = view.child(label(hint, BODY, MUTED).wrap().max_w(560.0));
    }
    view.child(secondary_btn("cancel-connect", "Cancel").on_press(Session::close))
}

/// The live remote picture, which takes the pointer, wheel, keys and dropped files.
fn screen(s: &Session, host: &str) -> El {
    let mut screen = el()
        .key("remote-screen")
        .w_full()
        .grow(1.0)
        .fill(Color::BLACK)
        .pixels_fit(&s.picture, SurfaceFit::Fit)
        .focusable(true)
        .no_focus_ring()
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .on_layout(|s: &mut Session, [_, _, w, h]| s.input.viewport = (w, h))
        .on_drag(input::drag)
        .on_pointer_move_local(input::hover)
        .on_wheel(input::wheel)
        .on_physical_input(input::key_up)
        .on_key_preview(input::key_down)
        .on_focus_lost(|s: &mut Session, _| {
            if let Some(handle) = &s.handle {
                s.input.release(handle);
            }
        })
        .accepts_drag(|s: &Session, files| s.accepts_files() && s.files.pending == 0 && !files.is_empty())
        .on_drop_files(|s: &mut Session, files, _| {
            if let Some(handle) = s.handle.as_ref().filter(|_| s.accepts_files() && s.files.pending == 0) {
                s.files.uploads += files.len();
                handle.send(Input::SendFiles(files.to_vec()));
                s.files.note("Starting the copy to the Mac…".into(), false);
            }
        });
    if s.version.is_none() {
        screen = screen.center().child(
            row()
                .items_center()
                .gap(8.0)
                .child(dot(WARN))
                .child(label(format!("Waiting for the first screen image from {host}…"), MEDIUM, TEXT)),
        );
    }
    screen
}

/// Copies to and from the Mac: progress, and what to do with copied items, in a bar at the
/// bottom of the screen (`file_note` in `view.rs`).
fn file_note(s: &Session) -> Option<El> {
    let files = &s.files;
    let can_get = s.accepts_files() && files.pending == 0 && files.uploads == 0 && !files.copied.is_empty();
    let can_drag = files.pending == 0 && !files.downloaded.is_empty();
    if !can_get && !can_drag && files.note.is_none() {
        return None;
    }
    let error = files.note.as_ref().is_some_and(|n| n.error);
    let message = match &files.note {
        Some(note) if !can_get => note.text.clone(),
        _ => match files.copied.len() {
            1 => "1 item copied on the Mac".to_string(),
            n => format!("{n} items copied on the Mac"),
        },
    };
    let mut bar = row()
        .key("file-note")
        .items_center()
        .gap(12.0)
        .px(14.0)
        .py(8.0)
        .radius(8.0)
        .fill(rgba(0x0D1117E6))
        .border(1.0, rgb(if error { 0xE5534B } else { BORDER }))
        .child(label(message, SMALL, TEXT).truncate().max_w(520.0));
    if can_drag {
        let count = files.downloaded.len();
        bar = bar.child(
            el().key("drag-downloaded-files")
                .label("Drag downloaded items to Finder")
                .h(28.0)
                .px(10.0)
                .items_center()
                .radius(6.0)
                .border(1.0, rgb(BORDER))
                .hover_fill(rgb(SELECTED))
                .cursor(Cursor::Grab)
                .child(label(
                    if count == 1 { "Drag to Finder".to_string() } else { format!("Drag {count} items to Finder") },
                    SMALL,
                    TEXT,
                ))
                .drag_out(outgoing_files),
        );
    }
    if can_get {
        bar = bar.child(primary_btn("stage-files", "Get").on_press(stage_copied_files));
    }
    if files.pending == 0 && files.uploads == 0 {
        bar = bar.child(
            el().key("file-note-close")
                .role("button")
                .label("Dismiss")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(18.0, 18.0)
                .center()
                .radius(4.0)
                .hover_fill(rgb(BORDER))
                .child(label("×", BODY, MUTED))
                .on_press(|s: &mut Session| {
                    s.files.note = None;
                    s.files.copied.clear();
                    s.files.downloaded.clear();
                }),
        );
    }
    Some(row().pin(Some(0.0), None, Some(0.0), Some(16.0)).justify_center().child(bar))
}

// ----- connections menu -----------------------------------------------------

fn section(name: &str) -> El {
    el().px(14.0).pt(10.0).pb(4.0).child(label(name, SECTION, MUTED))
}

/// A menu row: 40 pt tall, highlighted on hover.
fn menu_row(key: &str, name: &str) -> El {
    row()
        .key(key)
        .role("menuitem")
        .label(name)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .min_h(40.0)
        .px(14.0)
        .gap(10.0)
        .items_center()
        .hover_fill(rgb(SELECTED))
}

fn badge(name: &str) -> El {
    el().px(6.0)
        .py(1.0)
        .radius(4.0)
        .fill(rgb(SELECTED))
        .border(1.0, rgb(BORDER))
        .child(label(name, TINY, TEXT))
}

fn connection_row(c: &Connection, open: bool) -> El {
    let (id, edit_id) = (c.id.clone(), c.id.clone());
    let mut item = menu_row(&format!("connection/{id}"), c.display_name())
        .on_press(move |s: &mut Session| s.open(&id))
        .child(glyph(&CONNECTIONS, 18.0, TEXT))
        .child(label(c.display_name(), BODY, TEXT).truncate().grow(1.0).shrink());
    if open {
        item = item.child(badge("Open"));
    }
    item.child(
        el().key(format!("edit/{edit_id}"))
            .role("button")
            .label("Edit")
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(28.0, 28.0)
            .center()
            .radius(6.0)
            .hover_fill(rgb(BORDER))
            .child(label("✎", BODY, MUTED))
            .on_press(move |s: &mut Session| s.edit(Some(&edit_id))),
    )
}

fn menu(s: &Session, window_h: f32) -> El {
    let query = s.quick.text.trim().to_lowercase();
    let found: Vec<&Connection> = s.connections.iter().filter(|c| matches_query(c, &query)).collect();
    let mut list = col().key("saved-connections").w_full();
    if let Some(active) = &s.active {
        let status = s.status();
        list = list.child(section("ACTIVE (1)")).child(
            menu_row("menu-active", active.connection.display_name())
                .fill(rgb(SELECTED))
                .on_press(|s: &mut Session| s.menu = false)
                .child(dot(status.color()))
                .child(label(active.connection.display_name(), BODY, TEXT).truncate().grow(1.0).shrink())
                .child(label(status.label(), SMALL, MUTED)),
        );
    }
    if !found.is_empty() {
        list = list.child(section("CONNECTIONS"));
        let open_id = s.active.as_ref().map(|a| a.connection.id.as_str());
        for c in found {
            list = list.child(connection_row(c, open_id == Some(c.id.as_str()) && !c.id.is_empty()));
        }
    } else if s.active.is_none() {
        let message = if query.is_empty() {
            "No saved connections yet.".to_string()
        } else {
            format!("No match. Press Enter to connect to “{}”.", s.quick.text.trim())
        };
        list = list.child(el().px(14.0).py(12.0).child(label(message, BODY, MUTED).wrap()));
    }

    // The menu fills at most the remote area, less 8 pt above and below; the actions take 254.
    let list_h = (window_h - TOOLBAR_H - 16.0 - 52.0 - 254.0).max(80.0);
    let action = |key: &str, name: &str, i: &'static rune::Icon| {
        menu_row(key, name).child(glyph(i, 18.0, TEXT)).child(label(name, BODY, TEXT).grow(1.0))
    };
    col()
        .key("menu")
        .role("menu")
        .label("Connections")
        .absolute(8.0, TOOLBAR_H)
        .w(380.0)
        .radius(10.0)
        .fill(rgb(SURFACE))
        .border(1.0, rgb(BORDER))
        .shadow(8.0, 24.0, rgba(0x00000080))
        .clip_rounded(10.0)
        .transition(rune::Transition::none())
        .modal(true, |s: &mut Session| s.menu = false)
        .on_escape(|s: &mut Session, _| s.menu = false)
        .child(
            el().w_full().padding(10.0).child(
                text_field("quick", &s.quick, "Quick connect: search or enter a host name", |s| Some(&mut s.quick))
                    .autofocus()
                    .on_submit(|s: &mut Session, _| s.quick_connect()),
            ),
        )
        .child(col().w_full().max_h(list_h).scroll(ScrollSpec::default()).child(list))
        .child(el().w_full().mt(6.0).child(divider()))
        .child(action("act-new", "New connection…", &NEW).on_press(|s: &mut Session| s.edit(None)))
        .child(action("open-demo", "Open demo", &INFO).on_press(Session::open_demo))
        .child(action("act-settings", "Settings", &SETTINGS).on_press(Session::show_preferences))
        .child(divider())
        .child(action("act-exit", "Exit", &EXIT).on_press(|_: &mut Session, tx: &mut Tx| tx.quit()))
}

// ----- dialogs --------------------------------------------------------------

fn yes_no(on: bool) -> &'static str {
    if on { "Yes" } else { "No" }
}

fn editor_dialog(e: &ConnectionEditor, pick: Option<&str>) -> El {
    let d = &e.connection;
    let is_new = d.id.is_empty();
    let tabs = row()
        .child(
            tab("t-gen", "General", e.tab == EditorTab::General)
                .on_press(|s: &mut Session| set_tab(s, EditorTab::General)),
        )
        .child(
            tab("t-local", "Local resources", e.tab == EditorTab::Local)
                .on_press(|s: &mut Session| set_tab(s, EditorTab::Local)),
        );

    let mut body = col().key("connection-editor").w_full().min_h(376.0);
    match e.tab {
        EditorTab::General => {
            let mut protocols = segments();
            for p in Proto::ALL {
                protocols = protocols.child(segment(&format!("proto-{}", p.label()), p.label(), d.proto == p).on_press(
                    move |s: &mut Session| {
                        if let Some(editor) = &mut s.editor {
                            editor.set_protocol(p);
                        }
                    },
                ));
            }
            let default_port = d.proto.default_port().to_string();
            body = body
                .child(form_row("Display name", text_field("f-name", &e.name, "My Mac", |s| s.editor.as_mut().map(|e| &mut e.name))))
                .child(form_row("Protocol", row().child(protocols)))
                .child(form_row(
                    "Host name or IP address",
                    text_field("f-host", &e.host, "mac.local or 192.168.1.20", |s| s.editor.as_mut().map(|e| &mut e.host)),
                ))
                .child(form_row("Port", text_field("f-port", &e.port, &default_port, |s| s.editor.as_mut().map(|e| &mut e.port))))
                .child(form_row("User name", text_field("f-user", &e.user, "Optional for VNC", |s| s.editor.as_mut().map(|e| &mut e.user))));
            if d.proto == Proto::Rdp {
                body = body
                    .child(form_row(
                        "RD Gateway (optional)",
                        text_field("f-gateway", &e.gateway, "gateway.example.com or host:port", |s| {
                            s.editor.as_mut().map(|e| &mut e.gateway)
                        }),
                    ))
                    .child(form_row(
                        "RemoteApp program (optional)",
                        text_field("f-remoteapp", &e.remote_app, "||notepad or C:\\Windows\\notepad.exe", |s| {
                            s.editor.as_mut().map(|e| &mut e.remote_app)
                        }),
                    ));
            }
            body = body.child(form_row(
                "Credentials",
                dropdown("f-cred", "Credentials", d.credentials.label(), pick == Some("f-cred")).on_press(toggle("f-cred")),
            ));
            if d.credentials == CredentialMode::Vault {
                let placeholder = if e.has_saved_password { "Saved. Type to replace it" } else { "Stored in the system keyring" };
                body = body.child(form_row(
                    "Password",
                    secret_field("f-pass", &e.password, placeholder, |s| s.editor.as_mut().map(|e| &mut e.password))
                        .on_submit(|s: &mut Session, _| s.save_connection(true)),
                ));
            }
        }
        EditorTab::Local => {
            body = body
                .gap(2.0)
                .child(form_row(
                    "Clipboard",
                    dropdown("l-clip", "Clipboard", yes_no(d.local.clipboard), pick == Some("l-clip")).on_press(toggle("l-clip")),
                ))
                .child(form_row(
                    "Audio playback",
                    dropdown("l-audio", "Audio playback", yes_no(d.local.audio), pick == Some("l-audio")).on_press(toggle("l-audio")),
                ));
        }
    }
    if let Some(error) = &e.error {
        body = body.child(el().pt(8.0).child(label(error, BODY, DANGER).wrap()));
    }

    let mut footer = row().w_full().items_center().gap(8.0);
    if !is_new {
        footer = footer.child(danger_btn("btn-delete", "Delete").on_press(Session::delete_connection));
    }
    let footer = footer
        .child(spacer())
        .child(secondary_btn("btn-cancel", "Cancel").on_press(|s: &mut Session| s.editor = None))
        .child(secondary_btn("btn-save", "Save").on_press(|s: &mut Session| s.save_connection(false)))
        .child(primary_btn("btn-save-connect", "Save & connect").on_press(|s: &mut Session| s.save_connection(true)));

    Modal {
        key: "dialog",
        width: 640.0,
        title: if is_new { "New connection" } else { "Edit connection" }.into(),
        tabs: Some(tabs),
        body,
        footer,
        dismiss: |s| {
            s.pick = None;
            s.editor = None;
        },
    }
    .build()
}

fn set_tab(s: &mut Session, tab: EditorTab) {
    s.pick = None;
    if let Some(editor) = &mut s.editor {
        editor.tab = tab;
    }
}

fn toggle(key: &'static str) -> impl Fn(&mut Session) + 'static {
    move |s: &mut Session| s.pick = if s.pick == Some(key) { None } else { Some(key) }
}

/// The open drop-down's list in the connection dialog.
fn editor_list(e: &ConnectionEditor, pick: Option<&str>) -> Option<El> {
    let d = &e.connection;
    Some(match pick? {
        "f-cred" => {
            let labels: Vec<&str> = CredentialMode::ALL.iter().map(|m| m.label()).collect();
            let current = CredentialMode::ALL.iter().position(|m| *m == d.credentials).unwrap_or(0);
            dropdown_list("f-cred", &labels, current, |s, i| {
                if let Some(editor) = &mut s.editor {
                    editor.connection.credentials = CredentialMode::ALL[i];
                }
            })
        }
        "l-clip" => dropdown_list("l-clip", &["Yes", "No"], usize::from(!d.local.clipboard), |s, i| {
            if let Some(editor) = &mut s.editor {
                editor.connection.local.clipboard = i == 0;
            }
        }),
        "l-audio" => dropdown_list("l-audio", &["Yes", "No"], usize::from(!d.local.audio), |s, i| {
            if let Some(editor) = &mut s.editor {
                editor.connection.local.audio = i == 0;
            }
        }),
        _ => return None,
    })
}

fn password_prompt(p: &PasswordPrompt) -> El {
    let host = p.connection.display_name();
    let mut content = col().child(label(
        match p.error {
            Some(_) => format!("Could not sign in to {host}"),
            None => format!("Sign in to {host}"),
        },
        TITLE,
        TEXT,
    ));
    if let Some(error) = &p.error {
        content = content
            .child(label(error, BODY, DANGER).wrap())
            .child(label("Enter a different user name or password to try again.", SMALL, MUTED).wrap());
    }
    let can_save = !p.connection.id.is_empty();
    content = content
        .child(caption("User name (Apple Screen Sharing needs one)"))
        .child(text_field("pw-user", &p.user, "User name", |s| s.password.as_mut().map(|p| &mut p.user)))
        .child(caption("Password"))
        .child(
            secret_field("connection-password", &p.secret, "Password", |s| s.password.as_mut().map(|p| &mut p.secret))
                .autofocus()
                .on_submit(|s: &mut Session, _| s.submit_password()),
        );
    if can_save {
        content = content.child(el().mt(4.0).child(
            checkbox("pw-save", "Save password in the credential vault", p.save).on_press(|s: &mut Session| {
                if let Some(p) = &mut s.password {
                    p.save = !p.save;
                }
            }),
        ));
    }
    content = content.child(
        row()
            .w_full()
            .mt(6.0)
            .gap(8.0)
            .child(spacer())
            .child(secondary_btn("pw-cancel", "Cancel").on_press(|s: &mut Session| s.password = None))
            .child(primary_btn("pw-ok", "Connect").on_press(Session::submit_password)),
    );
    plain_dialog("pw", 420.0, "Sign in", content, |s| s.password = None)
}

fn settings_panel(p: &Preferences) -> El {
    let mut body = col().w_full().child(form_row(
        "Save files from the Mac in",
        text_field("download-folder", &p.download, "~/Downloads", |s| s.preferences.as_mut().map(|p| &mut p.download))
            .on_submit(|s: &mut Session, _| s.save_preferences()),
    ));
    body = body.child(caption("Files and folders copied from the Mac are saved here.").wrap());
    if let Some(error) = &p.error {
        body = body.child(el().pt(8.0).child(label(error, BODY, DANGER).wrap()));
    }
    Modal {
        key: "settings",
        width: 640.0,
        title: "Settings".into(),
        tabs: None,
        body,
        footer: row()
            .w_full()
            .gap(8.0)
            .child(spacer())
            .child(secondary_btn("settings-cancel", "Cancel").on_press(|s: &mut Session| s.preferences = None))
            .child(primary_btn("settings-close", "Done").on_press(Session::save_preferences)),
        dismiss: |s| s.preferences = None,
    }
    .build()
}
