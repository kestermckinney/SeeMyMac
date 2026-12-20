//! The GPUI client's visual tokens and controls (`src/view.rs`, `src/panels.rs`), drawn with
//! Rune so both clients look the same.

use std::rc::Rc;

use rune::{
    col, el, icon, row, secret_input, text, text_input, Align, Color, Cursor, El, Icon,
    IntoTextStr, SecretInput, Side, TextEdit, TextStyle, Transition,
};

use super::Session;

// Colours (design §9), the same values as `view.rs`.
pub const BG_CHROME: u32 = 0x0D1117;
pub const SURFACE: u32 = 0x161B22;
pub const SELECTED: u32 = 0x1F2630;
pub const BORDER: u32 = 0x30363D;
pub const DIVIDER: u32 = 0x262C36;
pub const TEXT: u32 = 0xE6EDF3;
pub const MUTED: u32 = 0x9198A1;
pub const ACCENT: u32 = 0x2F6FEB;
pub const ACCENT_DARK: u32 = 0x6CA4FF;
pub const OK: u32 = 0x3FB950;
pub const WARN: u32 = 0xD29922;
pub const DANGER: u32 = 0xF47067;
pub const WHITE: u32 = 0xFFFFFF;

pub const TOOLBAR_H: f32 = 34.0;

// Type: 13 pt body text, as the GPUI root sets.
pub const BODY: TextStyle = TextStyle::new(13.0, 400.0);
pub const MEDIUM: TextStyle = TextStyle::new(13.0, 500.0);
pub const STRONG: TextStyle = TextStyle::new(13.0, 600.0);
pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
pub const TINY: TextStyle = TextStyle::new(11.0, 400.0);
pub const SECTION: TextStyle = TextStyle::new(11.0, 600.0);
pub const HEADING: TextStyle = TextStyle::new(16.0, 500.0);
pub const TITLE: TextStyle = TextStyle::new(16.0, 600.0);

pub fn rgb(c: u32) -> Color {
    Color::srgb(c)
}

pub fn rgba(c: u32) -> Color {
    Color::srgba(c)
}

/// Text in one style and colour (Rune text doesn't inherit either from its parent).
pub fn label(content: impl IntoTextStr, style: TextStyle, color: u32) -> El {
    text(content).font(style).color(rgb(color))
}

/// A 12 pt muted caption, as `label_text` in `view.rs`.
pub fn caption(content: impl IntoTextStr) -> El {
    label(content, SMALL, MUTED)
}

// Icons from `assets/ui`, drawn in their element's colour.
pub static MENU: Icon = Icon::svg("menu", include_str!("../../assets/ui/menu.svg"));
pub static NEW: Icon = Icon::svg("new", include_str!("../../assets/ui/new.svg"));
pub static CONNECTIONS: Icon =
    Icon::svg("connections", include_str!("../../assets/ui/connections.svg"));
pub static SETTINGS: Icon = Icon::svg("settings", include_str!("../../assets/ui/settings.svg"));
pub static INFO: Icon = Icon::svg("info", include_str!("../../assets/ui/info.svg"));
pub static EXIT: Icon = Icon::svg("exit", include_str!("../../assets/ui/exit.svg"));
pub static KEYS: Icon = Icon::svg("keys", include_str!("../../assets/ui/keys.svg"));
pub static FULLSCREEN: Icon =
    Icon::svg("fullscreen", include_str!("../../assets/ui/fullscreen.svg"));
pub static FULLSCREEN_EXIT: Icon =
    Icon::svg("fullscreen-exit", include_str!("../../assets/ui/fullscreen-exit.svg"));

pub fn glyph(i: &'static Icon, size: f32, color: u32) -> El {
    icon(i, size).color(rgb(color))
}

/// A status light.
pub fn dot(color: u32) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(rgb(color))
}

/// The shared base of every pressable control.
fn pressable(key: &str, name: &str) -> El {
    el().key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .items_center()
}

/// A borderless toolbar button, 32 pt tall, highlighted on hover.
pub fn tool_btn(key: &str, name: &str) -> El {
    pressable(key, name)
        .h(32.0)
        .px(10.0)
        .gap(6.0)
        .radius(6.0)
        .hover_fill(rgb(SELECTED))
}

/// A toolbar button that shows only an icon.
pub fn icon_btn(key: &str, name: &str, i: &'static Icon, size: f32) -> El {
    tool_btn(key, name).child(glyph(i, size, TEXT))
}

pub fn primary_btn(key: &str, name: &str) -> El {
    pressable(key, name)
        .h(32.0)
        .px(14.0)
        .radius(6.0)
        .fill(rgb(ACCENT))
        .hover_fill(rgb(ACCENT).mix(rgb(SURFACE), 0.1))
        .child(label(name, STRONG, WHITE))
}

pub fn secondary_btn(key: &str, name: &str) -> El {
    pressable(key, name)
        .h(32.0)
        .px(14.0)
        .radius(6.0)
        .border(1.0, rgb(BORDER))
        .hover_fill(rgb(SELECTED))
        .child(label(name, BODY, TEXT))
}

/// A text button in the danger colour, as the dialog's Delete.
pub fn danger_btn(key: &str, name: &str) -> El {
    pressable(key, name)
        .h(32.0)
        .px(14.0)
        .radius(6.0)
        .hover_fill(rgb(SELECTED))
        .child(label(name, BODY, DANGER))
}

/// The look of a one-line field: dark well, hairline border that turns blue while focused.
fn field_look(e: El) -> El {
    e.w_full()
        .min_h(32.0)
        .px(10.0)
        .py(7.0)
        .radius(6.0)
        .fill(rgb(BG_CHROME))
        .border(1.0, rgb(BORDER))
        // A 1 pt ring over the border while focused, by pointer or keyboard (CSS
        // `:focus-within { outline: 1px solid; outline-offset: -1px }`).
        .focus_within_ring(1.0, -1.0, rgb(ACCENT_DARK))
        .caret_color(rgb(ACCENT_DARK))
        .selection_color(rgb(ACCENT).alpha(0.55))
        .cursor(Cursor::Text)
}

pub fn text_field(
    key: &str,
    edit: &TextEdit,
    placeholder: &str,
    access: impl for<'a> Fn(&'a mut Session) -> Option<&'a mut TextEdit> + 'static,
) -> El {
    field_look(
        text_input(edit, BODY)
            .key(key)
            .label(placeholder)
            .single_line()
            .color(rgb(TEXT))
            .placeholder(placeholder, rgb(MUTED))
            .on_edit_opt(access),
    )
}

pub fn secret_field(
    key: &str,
    secret: &SecretInput,
    placeholder: &str,
    access: impl for<'a> Fn(&'a mut Session) -> Option<&'a mut SecretInput> + 'static,
) -> El {
    field_look(
        secret_input(secret, BODY)
            .key(key)
            .label(placeholder)
            .focusable(true)
            .color(rgb(TEXT))
            .placeholder(placeholder, rgb(MUTED))
            .on_secret_edit_opt(access),
    )
}

/// A label column 190 pt wide, then the control (`form_row` in `panels.rs`).
pub fn form_row(name: &str, control: El) -> El {
    row()
        .w_full()
        .items_center()
        .gap(12.0)
        .min_h(40.0)
        .child(el().w(190.0).child(caption(name)))
        .child(el().grow(1.0).shrink().child(control))
}

/// One choice of a segmented control (the protocol picker).
pub fn segment(key: &str, name: &str, selected: bool) -> El {
    pressable(key, name)
        .h(26.0)
        .px(14.0)
        .radius(4.0)
        .fill(rgb(if selected { ACCENT } else { BG_CHROME }))
        .checked(selected)
        .child(label(name, BODY, if selected { WHITE } else { TEXT }))
}

pub fn segments() -> El {
    row().gap(2.0).padding(2.0).radius(6.0).border(1.0, rgb(BORDER))
}

/// A dialog tab with a blue underline when selected.
pub fn tab(key: &str, name: &str, selected: bool) -> El {
    pressable(key, name)
        .h(36.0)
        .px(14.0)
        .border_sides([0.0, 0.0, 2.0, 0.0], rgb(if selected { ACCENT_DARK } else { SURFACE }))
        .checked(selected)
        .child(label(name, BODY, if selected { TEXT } else { MUTED }))
}

/// A square checkbox and its label.
pub fn checkbox(key: &str, name: &str, on: bool) -> El {
    pressable(key, name)
        .gap(8.0)
        .checked(on)
        .child(
            el().size(16.0, 16.0)
                .radius(4.0)
                .center()
                .fill(rgb(if on { ACCENT } else { SURFACE }))
                .border(1.0, rgb(if on { ACCENT } else { BORDER }))
                .child(if on { label("✓", TINY, TEXT) } else { el() }),
        )
        .child(label(name, BODY, TEXT))
}

/// The button of a drop-down picker: the current choice and a caret.
pub fn dropdown(key: &str, name: &str, current: &str, open: bool) -> El {
    pressable(key, name)
        .h(32.0)
        .w_full()
        .px(10.0)
        .justify_between()
        .radius(6.0)
        .fill(rgb(BG_CHROME))
        .border(1.0, rgb(if open { ACCENT_DARK } else { BORDER }))
        .hover_border(rgb(ACCENT_DARK))
        .expanded(open)
        .child(label(current, BODY, TEXT))
        .child(label("▾", BODY, MUTED))
}

/// The list every drop-down and toolbar picker opens; the caller places it.
pub fn popup_list(
    key: &str,
    width: f32,
    labels: &[&str],
    current: Option<usize>,
    pick: impl Fn(&mut Session, usize) + 'static,
) -> El {
    let pick = Rc::new(pick);
    let mut list = col()
        .key(key)
        .role("listbox")
        .w(width)
        .padding(4.0)
        .radius(6.0)
        .fill(rgb(SURFACE))
        .border(1.0, rgb(BORDER))
        .shadow(8.0, 24.0, rgba(0x00000080))
        .transition(Transition::none())
        .modal(true, |s: &mut Session| s.pick = None)
        .on_escape(|s: &mut Session, _| s.pick = None);
    for (i, name) in labels.iter().enumerate() {
        let pick = pick.clone();
        let selected = current == Some(i);
        list = list.child(
            pressable(&format!("{key}/{i}"), name)
                .role("option")
                .h(28.0)
                .px(8.0)
                .radius(4.0)
                .fill(rgb(if selected { SELECTED } else { SURFACE }))
                .hover_fill(rgb(SELECTED))
                .checked(selected)
                .child(label(*name, BODY, TEXT))
                .on_press(move |s: &mut Session| {
                    s.pick = None;
                    pick(s, i);
                }),
        );
    }
    list
}

/// The dark scrim and a centred panel: title, optional tabs, body and a footer row
/// (`App::modal` in `panels.rs`).
pub struct Modal {
    pub key: &'static str,
    pub width: f32,
    pub title: String,
    pub tabs: Option<El>,
    pub body: El,
    pub footer: El,
    pub dismiss: fn(&mut Session),
}

impl Modal {
    pub fn build(self) -> El {
        let Modal { key, width, title, tabs, body, footer, dismiss } = self;
        let mut panel = col()
            .key(key)
            .role("dialog")
            .label(title.as_str())
            .w(width)
            .max_w_full()
            .radius(12.0)
            .fill(rgb(SURFACE))
            .border(1.0, rgb(BORDER))
            .shadow(12.0, 40.0, rgba(0x00000099))
            .transition(Transition::none())
            .modal(true, dismiss)
            .on_escape(move |s: &mut Session, _| dismiss(s))
            .child(el().px(20.0).pt(16.0).child(label(title, TITLE, TEXT)));
        panel = match tabs {
            Some(tabs) => panel.child(
                tabs.px(12.0)
                    .mt(8.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], rgb(DIVIDER)),
            ),
            None => panel.child(el().h(8.0)),
        };
        let panel = panel
            .child(col().w_full().px(20.0).py(12.0).child(body))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(20.0)
                    .py(14.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], rgb(DIVIDER))
                    .child(footer),
            );
        el().key(format!("{key}-scrim"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .fill(rgba(0x010409B3))
            .transition(Transition::none())
            .child(panel)
    }
}

/// A drop-down's list under its button, as wide as the dialog's controls.
pub fn dropdown_list(
    key: &'static str,
    labels: &[&str],
    current: usize,
    pick: impl Fn(&mut Session, usize) + 'static,
) -> El {
    popup_list(&format!("{key}-list"), 398.0, labels, Some(current), pick)
        .anchored_fit(key, Side::Bottom, Align::Start, 2.0)
}

/// The scrim and a padded panel without header or footer rules (the GPUI password prompt).
pub fn plain_dialog(key: &'static str, width: f32, name: &str, content: El, dismiss: fn(&mut Session)) -> El {
    el().key(format!("{key}-scrim"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(rgba(0x010409B3))
        .transition(Transition::none())
        .child(
            content
                .key(key)
                .role("dialog")
                .label(name)
                .w(width)
                .max_w_full()
                .padding(20.0)
                .gap(10.0)
                .radius(12.0)
                .fill(rgb(SURFACE))
                .border(1.0, rgb(BORDER))
                .shadow(12.0, 40.0, rgba(0x00000099))
                .transition(Transition::none())
                .modal(true, dismiss)
                .on_escape(move |s: &mut Session, _| dismiss(s)),
        )
}

/// A flexible gap that pushes what follows to the far end of a row.
pub fn spacer() -> El {
    el().grow(1.0)
}

/// A one-point rule across a menu or panel.
pub fn divider() -> El {
    el().w_full().h(1.0).fill(rgb(DIVIDER))
}
