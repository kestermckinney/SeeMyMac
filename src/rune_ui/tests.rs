use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
};

use rune::{Mods, PhysicalKeyCode};

use super::{input::RemoteInput, outgoing_files, views::view, Active, ConnectionEditor, FileTransfers, Session};
use crate::{
    hp::filecopy::Progress,
    model::{Connection, Proto},
    rfb::{self, Event, Handle, Input},
};

fn runtime(session: Session) -> rune::Runtime<Session> {
    rune::Runtime::new(session, view, (960.0, 640.0), rune::Env::new(true, 2.0))
}

/// A session connected to a fake remote whose inputs arrive on the returned receiver.
fn connected(demo: bool, events: mpsc::Receiver<Event>) -> (Session, mpsc::Receiver<Input>) {
    let (sender, sent) = mpsc::channel();
    let mut connection = Connection::blank("saved".into());
    connection.host = "mac.example".into();
    let mut session = Session::with_connections(Vec::new());
    session.handle = Some(Handle::from_parts(events, Default::default(), sender, Default::default()));
    session.active = Some(Active { connection, password: String::new() });
    session.connected = true;
    session.demo = demo;
    (session, sent)
}

#[test]
fn protocol_change_keeps_a_custom_port() {
    let mut editor = ConnectionEditor::new(Connection::blank(String::new()));
    editor.set_protocol(Proto::Rdp);
    assert_eq!(editor.port.text, "3389");
    editor.port.replace_text("4444");
    editor.set_protocol(Proto::Vnc);
    assert_eq!(editor.port.text, "4444");
}

#[test]
fn ask_connection_opens_password_prompt_without_starting_network_io() {
    let mut connection = Connection::blank("saved".into());
    connection.host = "example.invalid".into();
    let mut runtime = runtime(Session::with_connections(vec![connection]));
    runtime.state.open("saved");
    runtime.frame(0.0);
    assert!(runtime.find("connection-password").is_some());
    assert!(runtime.state.handle.is_none());
}

#[test]
fn empty_window_offers_the_connections_menu() {
    let mut runtime = runtime(Session::with_connections(Vec::new()));
    runtime.frame(0.0);
    assert!(runtime.find("menu").is_none());
    let (x, y) = runtime.find("open-connections").expect("empty state button");
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
    assert!(runtime.state.menu);
    assert!(runtime.find("menu").is_some());
    assert!(runtime.find("open-demo").is_some());
}

#[test]
fn failed_connection_shows_retry() {
    let (events, receiver) = mpsc::channel();
    let (mut session, _) = connected(false, receiver);
    session.connected = false;
    events.send(Event::Disconnected(Some("Connection refused".into()))).unwrap();
    let mut runtime = runtime(session);
    runtime.poll = Some(super::input::poll);
    runtime.frame(0.0);
    runtime.frame(1.0 / 60.0);
    assert_eq!(runtime.state.failure.as_deref(), Some("Connection refused"));
    assert!(runtime.state.handle.is_none());
    assert!(runtime.find("retry").is_some());
    assert!(runtime.find("session-tab").is_some());
}

#[test]
fn pointer_ignores_letterbox_but_clamps_an_active_drag() {
    let input = RemoteInput { frame: (1920, 1080), viewport: (960.0, 640.0), ..RemoteInput::default() };
    assert_eq!(input.position(480.0, 320.0, 2.0, false), Some((960, 540)));
    assert_eq!(input.position(480.0, 49.0, 2.0, false), None);
    assert_eq!(input.position(960.0, 590.0, 2.0, true), Some((1919, 1079)));
}

#[test]
fn rune_view_forwards_drag_until_release_outside_the_picture() {
    let (_, events) = mpsc::channel();
    let (mut session, sent) = connected(true, events);
    session.input.frame = (960, 540);
    let mut runtime = runtime(session);
    runtime.frame(0.0);
    let (x, y) = runtime.find("remote-screen").expect("remote screen");
    runtime.pointer_down(x, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_move(x + 20.0, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_up(x, 0.0);
    runtime.frame(1.0 / 60.0);
    let pointers: Vec<_> = sent
        .try_iter()
        .filter_map(|input| match input {
            Input::Pointer { y, buttons, .. } => Some((y, buttons)),
            _ => None,
        })
        .collect();
    assert!(pointers.iter().filter(|(_, buttons)| *buttons == 1).count() >= 2);
    assert_eq!(pointers.last(), Some(&(0, 0)));
}

#[test]
fn copied_apple_files_become_native_drag_paths_after_download() {
    let (events, receiver) = mpsc::channel();
    let (mut session, sent) = connected(false, receiver);
    session.files = FileTransfers { user: "me".into(), ..FileTransfers::default() };
    events.send(Event::ServerFiles(vec!["report.txt".into()])).unwrap();
    let mut runtime = runtime(session);
    runtime.poll = Some(super::input::poll);
    runtime.frame(0.0);
    assert!(outgoing_files(&runtime.state).is_none());
    let (x, y) = runtime.find("stage-files").expect("download button");
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
    assert!(matches!(
        sent.try_recv(),
        Ok(Input::GetFile { paths, .. }) if paths.first().is_some_and(|p| p == "/Users/me/Desktop/report.txt")
    ));
    let downloaded = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    events.send(Event::FileCopy(Progress::Received { saved: downloaded.clone() })).unwrap();
    runtime.frame(2.0 / 60.0);
    let item = outgoing_files(&runtime.state).expect("native drag item");
    assert_eq!(item.paths(), &[downloaded]);
    assert_eq!(runtime.state.files.pending, 0);
    assert!(runtime.find("drag-downloaded-files").is_some());
}

#[test]
fn focus_loss_releases_remote_keys_modifiers_and_pointer() {
    let (_, events) = mpsc::channel();
    let (sender, sent) = mpsc::channel();
    let handle = Handle::from_parts(events, Default::default(), sender, Arc::new(Mutex::new(None)));
    let mut input = RemoteInput { position: (30, 40), buttons: 1, ..RemoteInput::default() };
    input.keys.insert(PhysicalKeyCode::KeyA, u32::from(b'a'));
    input.sync_modifiers(&handle, Mods::SHIFT);
    input.release(&handle);
    assert!(matches!(sent.try_recv(), Ok(Input::Key { keysym: rfb::KEYSYM_SHIFT, down: true })));
    assert!(matches!(sent.try_recv(), Ok(Input::Key { keysym: 97, down: false })));
    assert!(matches!(sent.try_recv(), Ok(Input::Key { keysym: rfb::KEYSYM_SHIFT, down: false })));
    assert!(matches!(sent.try_recv(), Ok(Input::Pointer { x: 30, y: 40, buttons: 0 })));
    input.release(&handle);
    assert!(sent.try_recv().is_err());
}
