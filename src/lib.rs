//! SeeMyMac: a remote-desktop client for Macs (Apple Screen Sharing / VNC).

#[cfg(feature = "gpui-ui")]
pub mod app;
pub mod dial;
pub mod discover;
pub mod geometry;
pub mod hp;
#[cfg(feature = "gpui-ui")]
pub mod inhibit;
#[cfg(feature = "gpui-ui")]
pub mod menus;
pub mod model;
pub mod rdp;
pub mod rdp_gateway;
pub mod rdp_rail;
#[cfg(target_os = "linux")]
pub mod rdp_scard;
pub mod rfb;
pub mod settings;
pub mod shortcuts;
#[cfg(feature = "gpui-ui")]
pub mod span;
pub mod update;
pub mod state;
pub mod vault;
#[cfg(feature = "gpui-ui")]
pub mod panels;
#[cfg(feature = "gpui-ui")]
pub mod view;

#[cfg(all(test, feature = "gpui-ui"))]
mod ui_tests;

#[cfg(feature = "gpui-ui")]
pub mod gpui_launcher;

#[cfg(all(target_os = "macos", feature = "rune-ui"))]
pub mod rune_ui;
