#[cfg(target_os = "macos")]
fn main() {
    see_my_mac::rune_ui::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The SeeMyMac Rune client requires macOS.");
    std::process::exit(1);
}
