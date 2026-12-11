# rust_h264, patched for SeeMyMac

A copy of rust_h264 from <https://github.com/roticv/rust_h264> at commit
`c7f55da131b6091f27a0dd9666184775cc797e62` (main, 2 December 2026: 0.6.1
plus the fixes since, which are not on crates.io yet), packaged with
`cargo package` (see `.cargo_vcs_info.json`). It is used through
`[patch.crates-io]` in SeeMyMac's Cargo.toml. Every change is marked
`SeeMyMac`:

- `src/decoder.rs`: `Decoder::set_fill_truncated_p_slices`. Apple's encoder
  ends a single-slice P picture after its last coded macroblock, sometimes
  without the arithmetic code's final bytes; the macroblocks it leaves out are
  decoded as P_Skip (with the same deblocking information as a coded P_Skip)
  instead of failing. A macroblock that fails after the data ran out (such as
  "mb_qp_delta out of range", which upstream checks since commit 87753d2) is
  treated as the end of the truncated slice too.
- `src/threading.rs`, on `ThreadedDecoder`:
  - `set_fill_truncated_p_slices`: the same, for the threaded decoder.
  - `set_low_delay`: output each picture as soon as it is decoded, in coded
    order (Apple's screen stream has no B-frames).
  - `set_report_damaged_pictures`: a picture with a failed slice is reported
    as an error, as 0.6.1 did, instead of being output with the macroblocks
    decoded before the failure (upstream commit f245e83). SeeMyMac asks the Mac
    for a keyframe when it sees an error.
  - `end_picture`, `poll` and `in_flight`: start a single-slice picture at
    once, collect finished frames without waiting (with any error pending,
    without losing the frames), and count pictures in flight.

`tests/seemymac_patches.rs` checks these changes. It needs upstream's
`testdata/`, which the package leaves out: copy it into a clone of upstream
with the patched `src/` and run `cargo test --release --test seemymac_patches`.

To update: package the new upstream commit the same way, then re-apply these
changes (or drop the patch once upstream has an equivalent).
