# SeeMyMac performance implementation plan

Base commit `3578840` on develop. Work on `feature/performance-boost`. The goals are faster launch, a shorter wait for the first remote picture, and smoother video without accumulating input lag. The observations below come from source review. No baseline timings have been collected.

## Instructions for the implementing agent

1. Read this file and run `git status --short --branch`. Preserve unrelated work. Start with M1. On later runs pick the first unchecked task whose dependencies and platform are available.
2. Work on one checkbox per change. Inspect the named functions in the current checkout. Treat each platform or codec in a research task as a separate experiment. Keep existing software paths usable. Avoid unrelated formatting, dependency upgrades and generated build outputs.
3. Add a focused regression test for the failure mode named in the task when practical. Run the applicable checks below. Record results in the log at the end, including failed attempts and unavailable devices. Leave a task unchecked if acceptance is pending. Continue with independent tasks when blocked.
4. Check off a task only after verifying its acceptance criteria. Commit the implementation and its log entry together. Report the task ID, changed files, measurements, remaining risks and next eligible task. Stop after one task unless assigned a batch.

## Measurement and verification

- Desktop Rust changes — run `cargo test --locked -p see_my_mac --lib` and `cargo build --locked --release -p see_my_mac`. For shared Rust or bridge changes also run `cargo test --locked -p seemymac_ffi`. See README.md for the UI driver and tools/rdp-test-server for local RDP checks.
- Apple mobile — follow ios/README.md. Run `ios/generate.sh` for a release core and project generation, then build the SeeMyMac scheme in Xcode. Edit ios/project.yml for project changes. Use the simulator for correctness and physical iPhone and iPad for timing. Rebuild the Rust core after shared changes.
- Compare release builds on identical hardware, server, network, resolution, refresh rate, and power settings. Record build hashes. Time 10 fresh process launches with empty and populated stores. Report median and range. Record the first launch after reboot separately. Use OS launch tracing for time before application entry.
- For each affected protocol, replay the same 60-second workload three times before and after. Include a static desktop with small edits, scrolling, windowed video and full-screen motion at 1080p and 4K where available. Include LAN and a reproducible constrained link. Record negotiated codec, resolution and actual refresh. Compare median and p95 frame times, CPU, memory, throughput, missed presentations and input latency. Check audio sync on sessions with audio.
- Exercise resize, reconnect, background/foreground, monitor switching and spanning where supported. Check color, opacity, cursor, keyboard, clipboard and final screen after motion stops. For shared changes track macOS, Windows, Linux, iPhone and iPad separately across VNC, RDP and Apple High Performance (HP). Mark unsupported combinations explicitly.
- Proposed decision rule — retain an optimization when the target metric improves beyond run-to-run variation and correctness checks pass. Investigate a repeatable regression above 5% in startup, p95 latency, CPU or memory before enabling by default. Revert only the experiment if it fails. Never equate received, decoded, submitted and displayed FPS.

## 1. Establish a baseline

- [ ] **M1 · Launch timing.** Add opt-in monotonic timestamps in src/main.rs, src/app.rs, ios/SeeMyMac/SeeMyMacApp.swift and ConnectionsView.swift. Capture entry, store ready, first visible UI and interactive list. Measure font lookup separately. Verify event ordering with empty and populated stores. Label a render callback as a proxy if actual presentation is unavailable.
- [ ] **M2 · Session timing.** Trace connect request, authentication completion where observable, first decoded update and first presentation. Reuse Framebuffer.published, version counters, hp_refresh and ScreenRenderer.takeDraws. Count bytes copied, lock wait/hold, decode time, presentation age and skipped versions per stream. Aggregate once per second behind a diagnostics switch. Verify counters reset on reconnect and disabled diagnostics have negligible overhead. Exclude addresses, credentials and screen contents.
- [ ] **M3 · Diagnostics display (after M2).** Expose those counters through an optional session overlay. Show unavailable metrics as unknown. Verify toggling it on a static screen does not rebuild the remote image or inflate FPS. Use external input-to-visible-response measurement when evaluating end-to-end latency.

## 2. Startup and first picture (after M1, also M2 for session work)

- [ ] **S1 · Desktop fonts.** Replace all_font_names in src/main.rs with a targeted family lookup if GPUI supports one. Otherwise benchmark the system default. Verify fonts, clipping and layout with Inter installed and absent on each desktop OS. Compare time to first paint.
- [ ] **S2 · Desktop initialization.** Measure Store::load, Settings::load, icon setup and auto_update_check. The network check already runs on a worker. Trial deferring its kickoff until first paint. Move only measured slow reads off the UI thread. Keep appearance settings ready before display. Test update preference, corrupt files and quitting during load. Never overwrite saved data with temporary empty state.
- [ ] **S3 · Mobile initialization.** Profile ConnectionStore.init and TailnetNode.resume with small and large stores. If decoding blocks first paint, decode a snapshot off the main actor and apply once on it. Guard edits until ready. Verify stored order, deep navigation, foreground transitions and a first connection over Tailscale.
- [ ] **S4 · Metal setup.** Measure ScreenRenderer initialization. First cache compatible pipelines per device and prepare them during connection. Then evaluate moving shader strings into a .metal file using the default library. Verify Metal build tools on clean builds, simulator and device before adopting. Test both BGRA and hardware video, repeated sessions and cancellation. Update ios/README.md if build prerequisites change.
- [ ] **S5 · Idle wakeups.** In App::with_settings inspect every tick consumer before slowing the 33 ms fallback while idle. Keep bounded picture wakeups. Verify discovery, updates, connection errors and clipboard timers still progress with no frames. Compare idle wakeups and time to first picture. Cargo.toml already enables release opt-level 3, LTO and one codegen unit.

## 3. Shared rendering (after M2)

- [ ] **R1 · Dirty region correctness.** Study src/rfb.rs Framebuffer::mark/take_dirty and ios/core/src/lib.rs smm_session_upload. Enable tracking for desktop incremental sessions. Accumulate damage until consumed. Use a full refresh after resize, missing history, failed upload or monitor switch. Test two distant edits, skipped versions, CopyRect and an inactive tab returning to the foreground against a full-frame reference.
- [ ] **R2 · Reduce lock time (after R1).** In src/app.rs App::tick copy changed rows to reusable owned staging buffers under the lock with their version and geometry. Release before image construction or GPU work. Preserve hp_refresh whole-frame ownership transfer. Verify no torn pictures during resizing and compare lock times and allocations. Bound memory per stream.
- [ ] **R3 · Desktop texture feasibility (after R2).** Inspect the pinned GPUI renderer and src/view.rs. Prototype updating a single monitor texture in place. If unsupported, compare cached fixed-size RenderImage tiles with a native surface integration. Record the working API, measured upload bytes and complexity before choosing. Avoid a renderer fork for this experiment.
- [ ] **R4 · Incremental desktop rendering (after R3).** Implement the selected path per monitor. Merge nearby regions only when economical, switching to full upload for dense damage. Preserve scaling, cursor alignment, span windows and texture retirement. Verify pixel equality and no seams at fractional zoom. A small edit must avoid a full-monitor copy. Stress repeated reconnects for resource leaks.
- [ ] **R5 · Presentation pacing (after M2).** Compare existing event-driven drawing against one pending presentation per local refresh. Preserve all predictive decode dependencies and incremental updates. Coalesce only completed presentation work. Keep input independent. Test 60 Hz and higher refresh, slow GPU, stalled network and dual displays. Verify the last frame always appears and latency stays bounded.
- [ ] **R6 · Mobile uploads.** Profile smm_session_upload callbacks and ScreenRenderer.copy on the main thread. If lock contention dominates, trial owned staging with bounded in-flight buffers. Keep Swift actor isolation and never retain borrowed Rust pointers. Compare added copy cost with reduced stalls. Preserve the existing hardware surface path.

## 4. Protocol-specific changes (after M2)

- [ ] **V1 · VNC allocations.** In src/rfb.rs reuse bounded compressed, Raw and ZRLE scratch buffers. Preserve the persistent zlib stream and size checks. Test sequential rectangles, corrupt data and resize. Compare allocations and decode time before considering SIMD.
- [ ] **V2 · ContinuousUpdates.** Prototype capability negotiation and enable only after server confirmation. Preserve incremental requests for older servers and resume correctly after resize. Verify both paths under added latency and check idle traffic.
- [ ] **V3 · Tight JPEG.** Confirm support on target servers first. Implement and test required Tight subencodings, stream resets and bounded JPEG decoding before advertising Tight. Preserve ZRLE, Raw and CopyRect fallback. Compare text fidelity, motion quality, CPU and bandwidth. Only then trial adaptive encoding preferences.
- [ ] **D1 · RDP damage.** In src/rdp.rs replace the single dirty union with a bounded region list. Reuse existing damage logic where compatible. Test opposite-corner edits, overlapping rectangles, forced flush and resize. Confirm fewer bytes copied and identical output.
- [ ] **D2 · RDP opacity.** Profile publish. Trial opaque sampling only where every consumer guarantees opacity. Otherwise benchmark fused copy and alpha normalization. Test zero and random source alpha on desktop and mobile, including cursor composition.
- [ ] **D3 · RDP pacing (after R5).** Compare PUBLISH_EVERY at 8 ms with demand-based publication. Ensure pending damage flushes when traffic stops. Verify final pixels, typing latency and publication counts at 60 and 120 Hz.
- [ ] **D4 · RDP graphics investigation.** RDPGFX is already advertised and registered with an empty Gfx handler. Trace the pinned IronRDP client through capability negotiation, surface updates and acknowledgments. Document actual AVC420/444 support with server traces. Preserve GNOME compatibility. Implement each supported mode separately only after validating decode, reset, fallback and color correctness.
- [ ] **H1 · HP software conversion.** Profile src/hp/decode.rs and src/hp/session.rs. Trial reusable planes and shader YUV conversion if conversion dominates. Validate chroma, color range, stride and odd dimensions against CPU output. Keep the software fallback.
- [ ] **H2 · macOS HP prototype (after R3).** Audit iOS-only gates in src/hp/mod.rs, vt.rs, frame types and Cargo dependencies. Reuse VideoToolbox on macOS for a supported stream. Prove retained buffer lifetime through GPU completion and playback after decoder errors before enabling. Measure actual CPU copies and first-frame cost.
- [ ] **H3 · Windows HP backend (after R3 and W1).** Probe Media Foundation/D3D11 support per negotiated format. Verify device sharing, device loss and fallback on x64 and ARM64. Compare against software at identical quality.
- [ ] **H4 · Linux HP backend (after R3).** Probe VA-API and texture import on supported drivers. Evaluate Vulkan Video only if justified by device coverage. Test missing drivers, Flatpak permissions, Wayland and X11. Require clean software fallback.

## 5. Distribution and adaptive settings

- [ ] **W1 · Windows x64 (after M1 and M2).** Add x86_64-pc-windows-msvc alongside x86 and ARM64 in tools/build-windows.ps1 and tools/build-installers.ps1. Inspect packaging/windows/seemymac.iss, CI and update asset selection. Test clean installs and existing x86 upgrades on x64, retained settings, native ARM64 and x86 fallback. Compare CPU and memory with the current build before changing installer defaults. Update README.md when verified.
- [ ] **Q1 · Adaptive quality (after R5 and protocol measurements).** Inventory server controls per protocol. Trial one supported control at a time using sustained overload and recovery thresholds with cooldown. Verify stability under fluctuating bandwidth, audio sync and input responsiveness. Avoid changing remote desktop geometry without user opt-in.
- [ ] **Q2 · Preferences (after Q1).** Add Automatic, Battery Saver, Balanced and High Performance presets with optional video preference. Reuse existing settings and connection persistence on both clients. Preserve prior behavior for old records until validated. Display only supported controls. Test migration, reconnect, background sessions and low-power mode.

## Implementation log

Append one row per run. Include exact commands or a local result reference and identify pending platform coverage.

| Task | Platform and workload | Before → after | Checks and decision | Remaining work |
| --- | --- | --- | --- | --- |
