# gpui_platform_linux 0.3.0, patched for SeeMyMac

A copy of gpui_platform_linux 0.3.0 from crates.io (gpui's Linux backend), used
through `[patch.crates-io]` in SeeMyMac's Cargo.toml. Only
`src/linux/wayland/clipboard.rs` is changed, each change marked `SeeMyMac patch`:

- A clipboard read waits at most 300 ms for the program that owns the
  clipboard, instead of gpui's 4 s (`PIPE_READ_TIMEOUT`, which drag and drop
  still uses). Reads run on the window's thread; with SeeMyMac's clipboard sync,
  one source that never answered made GNOME report SeeMyMac as not responding.
  The limit applies to each wait for data, as upstream's does.
- Reads are text only (SeeMyMac never reads images from the clipboard).
- A failed read is remembered until the clipboard changes, like a successful
  one, so a source that doesn't answer isn't asked again on every read.

gpui 0.2.2 had none of this (SeeMyMac patched `vendor/gpui`); 0.3.0 added the
time limit, so this patch is smaller. When upgrading gpui, re-apply these
changes or drop the patch once upstream has them.
