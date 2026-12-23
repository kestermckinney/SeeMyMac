//! Connection manager and application settings: two modal panels in the same visual
//! language as the connection dialog (ui_design/README.md §9).

use crate::app::{App, Field, SettingsTab, UpdateStatus};
use crate::model::*;
use crate::settings::{scroll_speed_label, Appearance, CommandKey, Settings, WindowsKeys, RECONNECT_CHOICES, SCROLL_SPEEDS};
use crate::shortcuts::Action;
use crate::view::*;
use gpui::prelude::*;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

struct IslandOpacityDrag;

fn small_btn(theme: Theme, id: impl Into<ElementId>, label: impl Into<SharedString>, color: u32) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .flex_none()
        .rounded(px(6.0))
        .cursor_pointer()
        .text_size(px(12.0))
        .text_color(rgb(color))
        .border_1()
        .border_color(rgb(theme.border))
        .hover(move |s| s.bg(rgb(theme.selected)))
        .child(label.into())
}

fn form_row(theme: Theme, label: &str, control: AnyElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .min_h(px(40.0))
        .child(div().w(px(190.0)).flex_none().child(label_text(theme, label)))
        .child(div().flex_1().min_w_0().child(control))
}

impl App {
    /// The dark scrim plus a centred panel. Clicking the scrim closes it.
    fn modal(
        &self,
        scrim_id: &'static str,
        selector: &'static str,
        width: f32,
        title: &str,
        tabs: Option<AnyElement>,
        body: AnyElement,
        footer: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        div()
            .id(scrim_id)
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(rgba(0x010409B3))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
            .child(
                div()
                    .id(selector)
                    .debug_selector(move || selector.into())
                    .w(px(width))
                    .max_w_full()
                    .rounded(px(12.0))
                    .bg(rgb(theme.surface))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(div().px(px(20.0)).pt(px(16.0)).text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
                    .child(div().flex().px(px(12.0)).mt(px(8.0)).border_b_1().border_color(rgb(theme.divider)).children(tabs))
                    .child(div().id("modal-body").px(px(20.0)).py(px(12.0)).w_full().max_h(px((f32::from(self.area.get().size.height) - 170.0).max(240.0))).overflow_y_scroll().child(body))
                    .child(div().flex().items_center().gap(px(8.0)).px(px(20.0)).py(px(14.0)).border_t_1().border_color(rgb(theme.divider)).child(footer)),
            )
            .into_any_element()
    }

    // ----- connection manager ------------------------------------------------

    pub(crate) fn manage_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let all: Vec<Connection> = self.store.search(&self.manage_query).into_iter().cloned().collect();
        let total = self.store.connections.len();

        let mut list = div().id("manage-list").flex().flex_col().max_h(px(340.0)).overflow_y_scroll();
        for (i, c) in all.iter().enumerate() {
            let open = self.st.is_open(&c.id);
            let armed = self.confirm_delete.as_deref() == Some(c.id.as_str());
            let (cid, eid, did, xid) = (c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone());
            list = list.child(
                div()
                    .id(("mrow", i))
                    .min_h(px(52.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(rgb(theme.divider))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(c.display_name().to_string()))
                            .child(div().truncate().text_size(px(12.0)).text_color(rgb(theme.muted)).child(format!("{} · {}:{}{}", c.proto.label(), c.host, c.port_number(), if c.user.is_empty() { String::new() } else { format!(" · {}", c.user) }))),
                    )
                    .when(open, |d| d.child(div().px(px(6.0)).py(px(1.0)).rounded(px(4.0)).bg(rgb(theme.selected)).border_1().border_color(rgb(theme.border)).text_size(px(11.0)).child("Open")))
                    .child(small_btn(theme, ("mconn", i), "Connect", theme.text).on_click(cx.listener(move |this, _, window, cx| this.open_connection(&cid, window, cx))))
                    .child(small_btn(theme, ("medit", i), "Edit", theme.text).on_click(cx.listener(move |this, _, window, cx| this.edit_connection_dialog(&eid, window, cx))))
                    .child(small_btn(theme, ("mdup", i), "Copy", theme.text).on_click(cx.listener(move |this, _, _, cx| this.duplicate_connection(&did, cx))))
                    .child(
                        small_btn(theme, ("mdel", i), if armed { "Sure?" } else { "Delete" }, theme.danger)
                            .when(armed, |d| d.border_color(rgb(theme.danger)))
                            .on_click(cx.listener(move |this, _, window, cx| this.delete_connection(&xid, window, cx))),
                    ),
            );
        }
        if all.is_empty() {
            list = list.child(div().p(px(16.0)).text_color(rgb(theme.muted)).child(if total == 0 { "No saved connections yet. Choose New connection… to add one." } else { "No connections match your search." }));
        }

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.text_field("manage-search", Field::Manage, &self.manage_query, &format!("Search {total} saved connection{}", if total == 1 { "" } else { "s" }), false, cx))
            .child(list)
            .child(div().text_size(px(12.0)).text_color(rgb(theme.muted)).child("Press Delete twice to remove a connection and its saved password."))
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.0))
            .child(secondary_btn(theme, "manage-new", "New connection…").on_click(cx.listener(|this, _, window, cx| {
                this.new_connection_dialog(window, cx);
                this.dialog_return = crate::state::View::Manage;
            })))
            .child(div().flex_1())
            .child(primary_btn(theme, "manage-close", "Close").on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
            .into_any_element();

        self.modal("manage-scrim", "manage", 720.0, "All connections", None, body, footer, cx)
    }

    // ----- settings -----------------------------------------------------------

    fn island_opacity_slider(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let value = self.settings.island_opacity;
        let fraction = f32::from(value) / 100.0;
        let inset = px(6.5);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measure = bounds.clone();
        let drag_bounds = bounds.clone();
        let app = cx.entity().downgrade();
        let value_at = move |x: Pixels, bounds: Bounds<Pixels>| {
            let width = (bounds.size.width - inset * 2.0).max(px(1.0));
            let fraction = f32::from(x - bounds.left() - inset) / f32::from(width);
            (fraction.clamp(0.0, 1.0) * 100.0).round() as u8
        };

        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .id("s-island-opacity")
                    .debug_selector(|| "s-island-opacity".into())
                    .tab_index(0)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.0))
                    .cursor_pointer()
                    .rounded(px(4.0))
                    .focus_visible(move |s| s.border_1().border_color(rgb(theme.focus)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.set_island_opacity(value_at(ev.position.x, bounds.get()), cx);
                    }))
                    .on_drag(IslandOpacityDrag, move |_, _, window, cx| {
                        let value = value_at(window.mouse_position().x, drag_bounds.get());
                        let _ = app.update(cx, |this, cx| this.set_island_opacity(value, cx));
                        cx.new(|_| Empty)
                    })
                    .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<IslandOpacityDrag>, _, cx| {
                        this.set_island_opacity(value_at(ev.event.position.x, ev.bounds), cx);
                    }))
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                        let value = this.settings.island_opacity;
                        let next = match ev.keystroke.key.as_str() {
                            "left" | "down" => value.saturating_sub(1),
                            "right" | "up" => (value + 1).min(100),
                            "home" => 0,
                            "end" => 100,
                            _ => return,
                        };
                        cx.stop_propagation();
                        this.set_island_opacity(next, cx);
                    }))
                    .child(canvas(move |bounds, _, _| measure.set(bounds), |_, _, _, _| ()).absolute().size_full())
                    .child(
                        div()
                            .absolute()
                            .left(inset)
                            .right(inset)
                            .top(px(14.0))
                            .h(px(4.0))
                            .rounded_full()
                            .bg(rgb(theme.border))
                            .child(div().w(relative(fraction)).h_full().rounded_full().bg(rgb(theme.accent)))
                            .child(div().absolute().left(relative(fraction)).ml(-inset).top(px(-4.5)).size(px(13.0)).rounded_full().bg(rgb(theme.focus))),
                    ),
            )
            .child(div().w(px(40.0)).flex_none().text_right().child(format!("{value}%")))
            .into_any_element()
    }

    fn set_island_opacity(&mut self, value: u8, cx: &mut Context<Self>) {
        if self.settings.island_opacity != value {
            self.settings.island_opacity = value;
            self.save_settings();
            cx.notify();
        }
    }

    fn settings_cycle<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        all: &'static [T],
        current: T,
        label: impl Fn(T) -> String,
        apply: impl Fn(&mut Settings, T) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let labels = all.iter().map(|v| SharedString::from(label(*v))).collect();
        let cur = all.iter().position(|x| *x == current).unwrap_or(0);
        self.dropdown(id, labels, cur, Rc::new(move |this, i| {
            apply(&mut this.settings, all[i]);
            this.save_settings();
        }), cx)
    }

    fn settings_check(&self, id: &'static str, text: &'static str, on: bool, apply: impl Fn(&mut Settings, bool) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let sw = self.switch(id, text, on, Rc::new(move |this, v| {
            apply(&mut this.settings, v);
            this.save_settings();
        }), cx);
        div().flex().items_center().gap(px(12.0)).min_h(px(40.0)).child(div().w(px(190.0)).flex_none().child(label_text(theme, text))).child(div().flex_1().min_w_0().child(sw)).into_any_element()
    }

    pub(crate) fn settings_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let st = &self.settings;
        let tab = |id: &'static str, text: &'static str, t: SettingsTab, cx: &mut Context<Self>| {
            let sel = self.settings_tab == t;
            div()
                .id(id)
                .px(px(14.0))
                .h(px(36.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .border_b_2()
                .border_color(rgb(if sel { theme.focus } else { theme.surface }))
                .text_color(rgb(if sel { theme.text } else { theme.muted }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings_tab = t;
                    this.field = Field::None;
                    this.recording = None;
                    this.shortcut_note = None;
                    cx.notify();
                }))
                .child(text)
        };
        let tabs = div().flex().child(tab("st-general", "General", SettingsTab::General, cx)).child(tab("st-input", "Keyboard", SettingsTab::Input, cx)).child(tab("st-keys", "Shortcuts", SettingsTab::Shortcuts, cx)).child(tab("st-hp", "Apple HP", SettingsTab::AppleHp, cx)).into_any_element();

        let body: AnyElement = match self.settings_tab {
            SettingsTab::General => {
                let data_path = Store::default_path().map(|p| p.display().to_string()).unwrap_or_else(|| "(not available)".into());
                div()
                    .flex()
                    .flex_col()
                    .child(form_row(theme, "Appearance", self.settings_cycle("s-appearance", &Appearance::ALL, st.appearance, |a| a.label().to_string(), |s, v| s.appearance = v, cx)))
                    .child(div().pl(px(202.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("System follows this computer's own light/dark setting and changes with it. The appearance button on the toolbar cycles through these choices."))
                    .child(div().pt(px(6.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Defaults for new connections"))
                    .child(form_row(theme, "Protocol", self.settings_cycle("s-proto", &Proto::ALL, st.default_proto, |p| p.label().to_string(), |s, v| s.default_proto = v, cx)))
                    .child(form_row(theme, "Start in", self.settings_cycle("s-start", &StartIn::ALL, st.default_start_in, |p| p.label().to_string(), |s, v| s.default_start_in = v, cx)))
                    .child(form_row(theme, "Scaling", self.settings_cycle("s-scale", &Scaling::ALL, st.default_scaling, |p| p.label().to_string(), |s, v| s.default_scaling = v, cx)))
                    .child(self.settings_check("s-virtual", "Use a virtual display for Apple HP", st.default_virtual_display, |s, v| s.default_virtual_display = v, cx))
                    .child(div().pl(px(202.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child(format!("Sessions start on the Mac's own screen. Keep that screen to view existing windows. Use virtual display{} switches to a separate display, which may start with an empty desktop.", Some(st.shortcuts.label(Action::VirtualDisplay)).filter(|l| !l.is_empty()).map(|l| format!(" ({l})")).unwrap_or_default())))
                    // The App Sandbox always saves to Downloads, so there is nothing to choose.
                    .when(!crate::settings::APP_SANDBOX, |d| {
                        d.child(div().pt(px(10.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Files"))
                            .child(form_row(theme, "Save files from the Mac in", self.text_field("s-download", Field::Download, &st.download_dir, "~/Downloads", false, cx).into_any_element()))
                    })
                    .child(div().pt(px(10.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Toolbar"))
                    .child(form_row(theme, "Island opacity", self.island_opacity_slider(cx)))
                    .when(cfg!(target_os = "macos"), |d| {
                        d.child(self.settings_check("s-toolbar", "Show the toolbar in the window", st.show_toolbar, |s, v| s.show_toolbar = v, cx))
                            .child(div().pl(px(202.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Every command is also in the macOS menu bar. Turn the toolbar off to use only the menu bar; in full screen, move the pointer to the top of the screen to show it."))
                    })
                    .when(!crate::update::MANAGED_BY_STORE, |d| {
                        d.child(div().pt(px(10.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Updates"))
                            .child(self.settings_check("s-updates", "Check for updates automatically", st.check_updates, |s, v| s.check_updates = v, cx))
                            .child(div().pl(px(202.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child(if cfg!(target_os = "linux") {
                                "Looks for new GitHub releases and shows a link when a newer version is available. Check for updates under About works either way."
                            } else {
                                "Looks for a new version at start-up and every 6 hours, and asks before installing it. Check for updates under About works either way."
                            }))
                    })
                    .child(div().pt(px(10.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Connections"))
                    .child(form_row(theme, "Save a screenshot after connecting", self.switch("s-shots", "Save a screenshot after connecting", st.save_screenshots, Rc::new(|this, v| this.set_save_screenshots(v)), cx).into_any_element()))
                    .child(div().pl(px(202.0)).pb(px(4.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Shows each computer's last screen in its box. The pictures stay on this computer; turning this off deletes them."))
                    .child(form_row(theme, "Reconnect attempts", self.settings_cycle("s-reconnect", &RECONNECT_CHOICES, st.max_reconnects, |n| if n == 0 { "Never reconnect".into() } else { format!("Up to {n}") }, |s, v| s.max_reconnects = v, cx)))
                    .child(form_row(theme, 
                        "Saved passwords",
                        div()
                            .flex()
                            .child(
                                small_btn(theme, "s-forget", if self.confirm_forget { "Click again to forget every saved password" } else { "Forget all saved passwords" }, theme.danger)
                                    .when(self.confirm_forget, |d| d.border_color(rgb(theme.danger)))
                                    .on_click(cx.listener(|this, _, _, cx| this.forget_all_passwords(cx))),
                            )
                            .into_any_element(),
                    ))
                    .child(div().pt(px(6.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child(format!("Connections are stored in {data_path}. Passwords are kept in the system keyring, never in that file.")))
                    .into_any_element()
            }
            SettingsTab::Input => {
                let scroll_keys = st.shortcuts.label(Action::ScrollPicture);
                let scroll_off = if scroll_keys.is_empty() { "Scroll with the wheel only".to_string() } else { format!("Scroll with the wheel or {scroll_keys} only") };
                let (local_cmd, local_ctrl) = if cfg!(target_os = "macos") { ("Command", "Control") } else { ("the Windows key", "Ctrl") };
                div()
                    .flex()
                    .flex_col()
                    .child(form_row(theme, "Mac and VNC sessions", self.settings_cycle("s-cmd", &CommandKey::ALL, st.command_key, |c| c.label().to_string(), |s, v| s.command_key = v, cx)))
                    .child(form_row(theme, "Windows sessions (RDP)", self.settings_cycle("s-winkeys", &WindowsKeys::ALL, st.windows_keys, |c| c.label().to_string(), |s, v| s.windows_keys = v, cx)))
                    .child(div().pl(px(202.0)).pb(px(6.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child(format!(
                        "A Mac's shortcuts use Command where Windows uses Ctrl. With Command is Ctrl, {local_cmd}+C, +V, +X, +Z, +A and the rest copy, paste and undo on Windows as they do here, and {local_ctrl}+C and the rest still work as on Windows. Tapping {local_cmd} by itself still presses the Windows key (the Start menu, or Activities on GNOME), which is also on the Keys menu."
                    )))
                    .child(form_row(theme, 
                        "System shortcuts",
                        self.settings_cycle("s-syskeys", &[true, false], st.capture_system_keys, |on| if on { "Send to the Mac (Super, Super+Space, Alt+Tab…)".into() } else { "Keep for this PC".into() }, |s, v| s.capture_system_keys = v, cx),
                    ))
                    .child(form_row(theme, "Scroll speed", self.settings_cycle("s-scroll", &SCROLL_SPEEDS, st.scroll_speed, scroll_speed_label, |s, v| s.scroll_speed = v, cx)))
                    .child(form_row(theme, 
                        "Zoomed in",
                        self.settings_cycle("s-edge", &[true, false], st.edge_scroll, move |on| if on { "Scroll when the pointer touches a window edge".into() } else { scroll_off.clone() }, |s, v| s.edge_scroll = v, cx),
                    ))
                    .child(div().pb(px(6.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("GNOME asks once whether to allow this. Super+Escape gives the shortcuts back to this PC until you click the session again."))
                    .into_any_element()
            }
            SettingsTab::Shortcuts => self.shortcuts_tab(cx),
            SettingsTab::AppleHp => div()
                .w_full()
                .flex()
                .flex_col()
                .child(div().pb(px(6.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Apple High Performance is built in. SeeMyMac negotiates the session with the Mac directly and decodes its H.264 video with a bundled decoder; no other software is needed."))
                .child(div().pb(px(6.0)).text_size(px(12.0)).text_color(rgb(theme.muted)).child("Requirements: a Mac with Apple silicon running macOS 14 or later, Screen Sharing turned on, an IPv4 address, and UDP ports 5900 and 5901 (the connection port and the next one) open between this computer and the Mac."))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .py(px(8.0))
                        .child(secondary_btn(theme, "s-check", "Check decoder").on_click(cx.listener(|this, _, _, cx| this.check_hp(cx))))
                        .children(self.hp_result.clone().map(|r| div().flex_1().min_w_0().text_size(px(12.0)).text_color(rgb(if r.starts_with("Ready") { theme.ok } else { theme.danger })).child(r))),
                )
                .into_any_element(),
        };

        let footer = div()
            .flex()
            .w_full()
            .child(div().flex_1())
            .child(primary_btn(theme, "settings-close", "Done").on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
            .into_any_element();
        self.modal("settings-scrim", "settings", 640.0, "Settings", Some(tabs), div().w_full().min_h(px(400.0)).child(body).into_any_element(), footer, cx)
    }

    /// Settings > Shortcuts: each of SeeMyMac's own shortcuts, with a button that records new
    /// keys for it.
    fn shortcuts_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let keys = &self.settings.shortcuts;
        let mut list = div().flex().flex_col();
        for action in Action::ALL {
            let recording = self.recording == Some(action);
            let label = keys.label(action);
            let shown = if recording { "Press the new keys…".to_string() } else if label.is_empty() { "Off".to_string() } else { label };
            let id = format!("sc-{action:?}");
            let button = div()
                .id(SharedString::from(id.clone()))
                .w(px(200.0))
                .h(px(28.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .flex_none()
                .rounded(px(6.0))
                .cursor_pointer()
                .text_size(px(13.0))
                .border_1()
                .border_color(rgb(if recording { theme.accent } else { theme.border }))
                .text_color(rgb(if recording { theme.accent } else { theme.text }))
                .hover(move |s| s.bg(rgb(theme.selected)))
                .child(shown)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.recording = if this.recording == Some(action) { None } else { Some(action) };
                    this.shortcut_note = None;
                    this.field = Field::None;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }));
            let reset = (!keys.is_default(action)).then(|| {
                small_btn(theme, SharedString::from(format!("{id}-reset")), "Reset", theme.muted).on_click(cx.listener(move |this, _, _, cx| {
                    this.settings.shortcuts.reset(action);
                    this.recording = None;
                    this.shortcut_note = None;
                    this.save_settings();
                    cx.notify();
                }))
            });
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(34.0))
                    .child(div().w(px(230.0)).flex_none().child(label_text(theme, action.label())))
                    .child(button)
                    .children(reset),
            );
        }
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(34.0))
                .child(div().w(px(230.0)).flex_none().child(label_text(theme, "Close a panel")))
                .child(div().px(px(11.0)).text_color(rgb(theme.muted)).child("Esc")),
        );
        let hint = match (&self.shortcut_note, self.recording) {
            (Some(note), _) => div().text_color(rgb(theme.danger)).child(note.clone()),
            (None, Some(a)) if a.group().is_some() => div().text_color(rgb(theme.muted)).child("Hold the modifiers you want and press one of the keys, such as Ctrl+Alt+1. Esc cancels; Backspace turns the shortcut off."),
            (None, Some(_)) => div().text_color(rgb(theme.muted)).child("Press the keys, with Ctrl, Alt or Cmd. Esc cancels; Backspace turns the shortcut off."),
            (None, None) => div().text_color(rgb(theme.muted)).child("Click a shortcut to change it. A shortcut's keys are kept by SeeMyMac; every other key goes to the remote."),
        };
        div()
            .flex()
            .flex_col()
            .child(list)
            .child(div().pt(px(8.0)).min_h(px(40.0)).text_size(px(12.0)).child(hint))
            .when(!keys.all_default(), |d| {
                d.child(div().flex().pt(px(4.0)).child(small_btn(theme, "sc-reset-all", "Restore all defaults", theme.text).on_click(cx.listener(|this, _, _, cx| {
                    this.settings.shortcuts.reset_all();
                    this.recording = None;
                    this.shortcut_note = None;
                    this.save_settings();
                    cx.notify();
                }))))
            })
            .into_any_element()
    }

    // ----- about ----------------------------------------------------------------

    pub(crate) fn about_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let link = |id: &'static str, text: &'static str, url: &'static str, cx: &mut Context<Self>| {
            div()
                .id(id)
                .cursor_pointer()
                .text_color(rgb(theme.accent))
                .hover(|s| s.underline())
                .child(text)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url)))
        };
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .py(px(8.0))
            .children(app_icon().map(|i| img(i).w(px(96.0)).h(px(96.0)).object_fit(ObjectFit::Contain)))
            .child(div().mt(px(6.0)).text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD).child("SeeMyMac"))
            .child(div().text_color(rgb(theme.muted)).child(format!("Version {}", env!("CARGO_PKG_VERSION"))))
            .child(div().text_size(px(12.0)).text_color(rgb(theme.muted)).child(format!("Built {}", env!("SEEMYMAC_BUILD_TIME"))))
            .child(self.update_status_line(cx))
            .child(div().mt(px(8.0)).child(link("about-github", "github.com/kestermckinney/SeeMyMac", "https://github.com/kestermckinney/SeeMyMac", cx)))
            .child(div().w_full().h(px(1.0)).bg(rgb(theme.divider)).my(px(10.0)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Project managers: meet Project Notes"))
            .child(
                div()
                    .max_w(px(380.0))
                    .text_align(TextAlign::Center)
                    .text_color(rgb(theme.muted))
                    .child("Keep project notes, action items and status reports in one place so nothing slips. Try Project Notes, our project notes and action items software, free."),
            )
            .child(link("about-pnp", "www.projectnotespro.com", "https://www.projectnotespro.com", cx))
            .into_any_element();
        let busy = matches!(self.update, UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing);
        let footer = div()
            .flex()
            .w_full()
            .when(!crate::update::MANAGED_BY_STORE, |d| d.child(secondary_btn(theme, "about-update", if busy { "Checking…" } else { "Check for updates" }).on_click(cx.listener(|this, _, _, cx| this.start_update_check(true, cx)))))
            .child(div().flex_1())
            .child(primary_btn(theme, "about-close", "Close").on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))))
            .into_any_element();
        self.modal("about-scrim", "about", 460.0, "About SeeMyMac", None, body, footer, cx)
    }

    /// The line under the version on the About screen that says how an update check went.
    fn update_status_line(&self, _cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let (text, color) = match &self.update {
            UpdateStatus::Checking => ("Checking for updates…".to_string(), theme.muted),
            UpdateStatus::UpToDate if cfg!(target_os = "linux") => ("No newer release was found on GitHub.".to_string(), theme.muted),
            UpdateStatus::UpToDate => ("You have the latest version.".to_string(), theme.muted),
            UpdateStatus::Info(m) => (m.clone(), theme.muted),
            UpdateStatus::Failed(m) => (m.clone(), theme.danger),
            _ => return div().into_any_element(),
        };
        div().mt(px(6.0)).max_w(px(380.0)).text_align(TextAlign::Center).text_size(px(12.0)).text_color(rgb(color)).child(text).into_any_element()
    }

    // ----- software update prompt --------------------------------------------------

    pub(crate) fn update_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let mb = |n: u64| format!("{:.1} MB", n as f64 / 1_048_576.0);
        let (title, body, footer): (String, AnyElement, AnyElement) = match &self.update {
            UpdateStatus::Available(r) => {
                let notes = r.notes.trim();
                (
                    format!("SeeMyMac {} is available", r.version),
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().child(format!("You have version {}. Download and install version {} now? SeeMyMac will restart.", crate::update::current_version(), r.version)))
                        .children((!notes.is_empty()).then(|| div().id("update-notes").max_h(px(220.0)).overflow_y_scroll().p(px(10.0)).rounded(px(6.0)).border_1().border_color(rgb(theme.border)).text_size(px(12.0)).text_color(rgb(theme.muted)).child(notes.to_owned())))
                        .into_any_element(),
                    div()
                        .flex()
                        .w_full()
                        .gap(px(8.0))
                        .child(div().flex_1())
                        .child(secondary_btn(theme, "update-later", "Later").on_click(cx.listener(|this, _, window, cx| this.dismiss_update(window, cx))))
                        .child(primary_btn(theme, "update-install", "Install and restart").on_click(cx.listener(|this, _, _, cx| this.start_update_download(cx))))
                        .into_any_element(),
                )
            }
            UpdateStatus::GitHubNotice(version) => (
                format!("SeeMyMac {version} is available"),
                div().child(format!(
                    "You have version {}. Visit the SeeMyMac project on GitHub for the latest release and Linux installation instructions.",
                    crate::update::current_version()
                )).into_any_element(),
                div()
                    .flex()
                    .w_full()
                    .gap(px(8.0))
                    .child(div().flex_1())
                    .child(secondary_btn(theme, "update-later", "Later").on_click(cx.listener(|this, _, window, cx| this.dismiss_update(window, cx))))
                    .child(primary_btn(theme, "update-github", "Open GitHub project").debug_selector(|| "update-github".into()).on_click(cx.listener(|this, _, window, cx| {
                        cx.open_url(crate::update::GITHUB_PROJECT_URL);
                        this.dismiss_update(window, cx);
                    })))
                    .into_any_element(),
            ),
            UpdateStatus::Downloading { received, total } => {
                let frac = total.filter(|t| *t > 0).map(|t| (*received as f32 / t as f32).clamp(0.0, 1.0));
                let label = match total {
                    Some(t) => format!("Downloading… {} of {}", mb(*received), mb(*t)),
                    None => format!("Downloading… {}", mb(*received)),
                };
                (
                    "Downloading the update".to_string(),
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().child(label))
                        .child(div().w_full().h(px(6.0)).rounded(px(3.0)).bg(rgb(theme.border)).child(div().h_full().rounded(px(3.0)).bg(rgb(theme.accent)).w(relative(frac.unwrap_or(0.05)))))
                        .child(div().text_size(px(12.0)).text_color(rgb(theme.muted)).child("SeeMyMac restarts by itself when the update is installed."))
                        .into_any_element(),
                    div()
                        .flex()
                        .w_full()
                        .child(div().flex_1())
                        .child(secondary_btn(theme, "update-cancel", "Cancel").on_click(cx.listener(|this, _, window, cx| this.dismiss_update(window, cx))))
                        .into_any_element(),
                )
            }
            UpdateStatus::Installing => (
                "Installing the update".to_string(),
                div().child("Restarting SeeMyMac…").into_any_element(),
                div().into_any_element(),
            ),
            UpdateStatus::Failed(m) => (
                "The update did not install".to_string(),
                div().max_w(px(440.0)).text_color(rgb(theme.danger)).child(m.clone()).into_any_element(),
                div().flex().w_full().child(div().flex_1()).child(primary_btn(theme, "update-close", "Close").on_click(cx.listener(|this, _, window, cx| this.dismiss_update(window, cx)))).into_any_element(),
            ),
            _ => return div().into_any_element(),
        };
        self.modal("update-scrim", "update", 480.0, &title, None, body, footer, cx)
    }
}
