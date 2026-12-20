// Release builds on Windows are GUI-subsystem apps so no console window opens with them.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(all(target_os = "macos", feature = "rune-ui"))]
fn main() {
    see_my_mac::rune_ui::run();
}

#[cfg(all(
    not(all(target_os = "macos", feature = "rune-ui")),
    feature = "gpui-ui"
))]
fn main() {
    see_my_mac::gpui_launcher::run();
}

#[cfg(not(any(all(target_os = "macos", feature = "rune-ui"), feature = "gpui-ui")))]
fn main() {
    eprintln!("Enable rune-ui on macOS or gpui-ui to launch SeeMyMac.");
    std::process::exit(1);
}
