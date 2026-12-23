//! SeeMyMac: a remote-desktop client for Macs (Apple Screen Sharing / VNC).
//!
//! The protocol modules (rfb, hp, rdp, dial, discover, model…) build on every target,
//! iOS included. The GPUI desktop app is behind the `desktop` feature (on by default);
//! the iPhone app (ios/) builds without it and reaches the protocols through ffi/.

// Shared by the desktop app and the iPhone app.
pub mod dial;
pub mod discover;
pub mod geometry;
pub mod hp;
pub mod model;
pub mod rdp;
pub mod rdp_gateway;
pub mod rdp_rail;
#[cfg(target_os = "linux")]
pub mod rdp_scard;
pub mod rfb;
pub mod session_timing;
pub mod state;
pub mod tailnet;
pub mod vault;

// The GPUI desktop app.
#[cfg(feature = "desktop")]
pub mod app;
#[cfg(feature = "desktop")]
mod desktop_tiles;
#[cfg(feature = "desktop")]
pub mod inhibit;
#[cfg(feature = "desktop")]
pub mod menus;
#[cfg(feature = "desktop")]
pub mod panels;
#[cfg(feature = "desktop")]
pub mod settings;
#[cfg(feature = "desktop")]
pub mod shortcuts;
#[cfg(feature = "desktop")]
pub mod shots;
#[cfg(feature = "desktop")]
pub mod span;
#[cfg(feature = "desktop")]
pub mod update;
#[cfg(feature = "desktop")]
pub mod view;

#[cfg(all(test, feature = "desktop"))]
mod ui_tests;
#[cfg(test)]
mod arch_bench;
