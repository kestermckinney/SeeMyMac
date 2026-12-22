// Release builds on Windows are GUI-subsystem apps so no console window opens with them.
// Debug builds keep the console for log output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::{prelude::*, px, size, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions};
use see_my_mac::{app::App, model::Store, settings::Settings};

fn main() {
    let entry = std::time::Instant::now();
    let launch_start = (std::env::var("SEEMYMAC_LAUNCH_TIMING").as_deref() == Ok("1")).then_some(entry);
    if launch_start.is_some() {
        App::trace_launch(std::time::Duration::ZERO, "entry");
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("see_my_mac=info")).format_timestamp_millis().init();
    let platform = gpui_platform::current_platform(false);
    let platform_text = platform.text_system();
    gpui::Application::with_platform(platform).with_assets(see_my_mac::view::Assets).run(move |cx: &mut gpui::App| {
        let store = measure_startup_step(launch_start, "store_load_duration", || Store::load(Store::default_path()));
        if let Some(start) = launch_start {
            App::trace_launch(start.elapsed(), "store_ready");
        }
        let settings = measure_startup_step(launch_start, "settings_load_duration", || Settings::load(Settings::default_path()));
        // Prefer the design's Inter font when installed; otherwise the system default.
        let font_start = launch_start.map(|_| std::time::Instant::now());
        let inter = gpui::font("Inter");
        // On Windows, a failed lookup of an uninstalled family costs about 55 ms before the first
        // frame (PERFORMANCE_PLAN.md S1), so ask DirectWrite whether the family exists first.
        let font = (system_has_font_family("Inter") != Some(false)).then(|| platform_text.font_id(&inter).ok().map(|_| inter.family)).flatten();
        if let Some(start) = font_start {
            App::trace_launch(start.elapsed(), "font_lookup_duration");
        }
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let native_frame = see_my_mac::view::NATIVE_FRAME;
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // macOS and Windows use the native frame; Linux draws a GNOME-style client-side header bar.
                titlebar: Some(TitlebarOptions { title: Some("SeeMyMac".into()), appears_transparent: !native_frame, ..Default::default() }),
                window_decorations: Some(if native_frame { WindowDecorations::Server } else { WindowDecorations::Client }),
                window_min_size: Some(size(px(640.0), px(400.0))),
                window_background: if native_frame { WindowBackgroundAppearance::Opaque } else { WindowBackgroundAppearance::Transparent },
                app_id: Some("io.github.kestermckinney.SeeMyMac".into()),
                ..Default::default()
            },
            move |window, cx| {
                measure_startup_step(launch_start, "window_icon_duration", || set_window_icon(window));
                cx.new(|cx| {
                    let mut app = App::with_settings(store, settings, font, window, cx);
                    app.launch_start = launch_start;
                    app.shortcuts = Some(see_my_mac::inhibit::Shortcuts::for_window(window));
                    app.auto_update_check(cx);
                    app
                })
            },
        );
        // gpui opens the window from a task.
        cx.spawn(async move |cx| match opening.await {
            Ok(main) => cx.update(|cx| {
                see_my_mac::menus::install(main, cx);
                cx.activate(true);
            }),
            Err(e) => {
                eprintln!("SeeMyMac could not open its window: {e:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}

fn measure_startup_step<T>(launch: Option<std::time::Instant>, event: &str, step: impl FnOnce() -> T) -> T {
    let started = launch.map(|_| std::time::Instant::now());
    let result = step();
    if let Some(start) = started {
        App::trace_launch(start.elapsed(), event);
    }
    result
}

/// Whether the system font collection has `family`; `None` where that isn't known cheaply.
#[cfg(target_os = "windows")]
fn system_has_font_family(family: &str) -> Option<bool> {
    use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED};
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, false).ok()?;
        let (mut index, mut exists) = (0u32, windows::core::BOOL::default());
        collection?.FindFamilyName(&windows::core::HSTRING::from(family), &mut index, &mut exists).ok()?;
        Some(exists.as_bool())
    }
}

#[cfg(not(target_os = "windows"))]
fn system_has_font_family(_: &str) -> Option<bool> {
    None
}

#[cfg(target_os = "windows")]
fn set_window_icon(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{Foundation::{HWND, LPARAM, WPARAM}, UI::WindowsAndMessaging::{CreateIconFromResourceEx, SendMessageW, IMAGE_FLAGS, WM_SETICON}};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    // PNG-compressed icon resources are supported by Windows. These handles
    // stay alive until process exit so the window can use them throughout its life.
    for (kind, size) in [(0, 16), (1, 32)] {
        unsafe {
            match CreateIconFromResourceEx(include_bytes!("../assets/icons/seemac.png"), true, 0x00030000, size, size, IMAGE_FLAGS(0)) {
                Ok(icon) => { SendMessageW(HWND(handle.hwnd.get() as *mut _), WM_SETICON, Some(WPARAM(kind)), Some(LPARAM(icon.0 as isize))); }
                Err(error) => log::warn!("could not load window icon: {error}"),
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn set_window_icon(_: &gpui::Window) {}
