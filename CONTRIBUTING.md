# Contributing to TekkSDR (Guide for Humans & AI Coding Agents)

Welcome to **TekkSDR** — a browser-native Software-Defined Radio workstation inspired by SDR++, written in pure Rust (`eframe 0.38` / `egui 0.38` + WebGL2 `glow` + Canvas 2D software fallback) targeting `wasm32-unknown-unknown`.

This document is structured intentionally for **both human contributors and autonomous AI coding agents** (Antigravity, Claude Code, Codex, Cursor, GitHub Copilot, Windsurf). Read it before modifying code, adding SDR hardware drivers, or opening an issue / pull request.

---

## 1. Core Architectural Invariants

1. **Zero-Daemon Browser-First Execution (`wasm32-unknown-unknown`)**:
   - All core SDR drivers (`WebUSB`, `WebHID`, `WebAudio` Stereo IQ, `WebSocket` IQ), FFT/waterfall rendering, analog demodulators (`WFM`, `NFM`, `AM`, `USB`, `LSB`, `CW`, `RAW`), pure-Rust analog Voice De-Inversion & Split-Band Descrambling, IEC 62106 `RDS`, VHF/UHF Digital Voice (`DV`), 24-mode `HF Digital` (`WSJT-X`, `PSK`, `FreeDV RADE v1/v2`, `VARA`), 16-mode auto-detect `SSTV` image decoding & PNG export, WAV recording, and pure-Rust `rtl_433` Sub-GHz `ISM decode` run **100% client-side inside the browser tab** with zero native helper daemon.
   - `server.py` is strictly an **optional** local HTTP dev server + LAN gateway for legacy raw-TCP (`rtl_tcp`, SpyServer, IIOD, SoapyRemote) and Ettus/ANTSDR `libuhd` bridges. Never make browser operation depend on `server.py`.
   - `site/_worker.js` is the hardened Cloudflare Pages edge worker powering same-origin `/api/rf-context` (with zero cross-origin phone-home from self-hosted instances). Keep `/api/rf-context` behavior in sync between `site/_worker.js` and `server.py`.

2. **Codebase Map (`src/`)**:
   - `src/lib.rs` — WASM entrypoint (`TekkSdrHandle`), WebGL2 `eframe::WebRunner` launch (with `browser_glyph_rasterizer()` for full Unicode coverage), automatic fallback to `Canvas2dRunner`, and JS automation hooks.
   - `src/app.rs` — Top-level state machine (`TekkSdrApp`), VFO offset-tuning logic, telemetry snapshot export, mobile auto-collapsing drawer & collapsed-sidebar hardware alert bar.
   - `src/canvas2d_runner.rs` & `src/sw_rasterizer.rs` — Zero-dependency fixed-point software triangle rasterizer & HTML5 Canvas 2D runner when WebGL2 is disabled.
   - `src/hardware/` — Hardware abstraction & browser JS interop:
     - `mod.rs` — `SourceKind`, `SourceSettings`, `HardwareController`, pipelined Bulk/Isochronous WASM session runners.
     - `autodetect.rs` — VID/PID/serial heuristics + strictly read-only passive `EP0 IN` board probing (`probe_usb_device_passive`) and per-model hardware presets (`apply_detected_preset`).
     - `js_bridge.rs` — Inline JS bindings for WebUSB, WebHID, WebAudio (`AudioWorklet`), WebSocket + Chrome Local Network Access, Android OTG compatibility, and diagnostic downloads.
     - `webusb/` — Clean-room pure-Rust protocol drivers: `rtlsdr.rs`, `sdrplay.rs` + `sdrplay_fw.rs`, `airspy.rs`, `airspyhf.rs`, `rx888.rs`, `hackrf.rs`, `plutosdr.rs`, `bladerf.rs`, `limesdr.rs`, `funcube.rs`.
   - `src/dsp/` — Real-time DSP pipeline:
     - `demod.rs`, `deinvert.rs`, `filters.rs`, `agc.rs`, `spectrum.rs` — Channel DDC, FIR filtering, analog demodulation, pure-Rust frequency-inversion & split-band voice descrambling, stereo pilot PLL, FFT windowing & peak hold.
     - `rds.rs` — 57 kHz BPSK RDS synchronization, syndrome FEC, Group `0A/0B/2A/2B/3A/4A`, EBU G0 (`EN 50067`) + UTF-8 (`eRT`) + Central European (`CP1250` / `ISO-8859-2`) auto-disambiguation.
     - `digital_voice/` — Multi-protocol 4-FSK/GMSK Digital Voice demodulator (`DMR`, `C4FM/YSF`, `D-STAR`, `P25 Phase 1`, `NXDN/dPMR`, `M17`) and clean-room `AMBE+2` / `AMBE` / `IMBE` / `Codec2` speech vocoders (`vocoder.rs`, `protocols.rs`, `mod.rs`).
     - `hf_digital/` — 24-mode HF Digital suite (`wsjtx_msg.rs`, `wsjtx_fec.rs`, `wsjtx_modes.rs` for all 13 WSJT-X modes; `varicode_psk.rs` for `BPSK31–250` & `QPSK31–125`; `rade.rs` for FreeDV `RADE v1` & `RADE v2` OFDM + `48 kHz` speech synthesis; `vara.rs` for clean-room `VARA HF / FM` OFDM monitoring; `mod.rs` engine).
     - `sstv/` — 16-mode Slow-Scan Television image decoder with dual VIS + Free-Run sync auto-detection, 1900 Hz leader AFC, live `Slant (ppm)` re-rendering, 12-frame gallery, and zero-dependency lossless RGB24 PNG encoder (`modes_png.rs`, `mod.rs`).
     - `rtl433/` — Pure-Rust 250 kS/s OOK/2-FSK pulse slicer, `-A` pulse analyzer, and 18 Sub-GHz sensor protocol decoders.
   - `src/ui/` — SDR++ dark instrument panels: `top_bar.rs`, `sidebar.rs`, `spectrum.rs`, `waterfall.rs`, `hf_digital_panel.rs`, `sstv_panel.rs`, `ism_terminal.rs`, `debug_log_panel.rs`, `icons.rs`.
   - `src/freq_manager.rs` & `src/geo_presets.rs` — Location-aware bookmarks, ITU Region 1/2/3/Japan band plans, and verified local RF preset ingestion.

---

## 2. Build, Test & Verification Commands

Every change **must** pass both native unit tests (`cargo test`) and a clean `wasm32-unknown-unknown` release build (`./build_pages.sh`) with **zero compiler errors and zero warnings**:

```bash
# 1. Run all unit, DSP, RDS, rtl_433, and headless software-rasterizer UI tests
cargo test

# 2. Build optimized WebAssembly bundle into ./web/pkg (stamps cache-busting asset hash)
./build.sh

# 3. Start local dev server on http://127.0.0.1:18420 (optional local manual/browser testing)
./server.py --host 127.0.0.1 --port 18420

# 4. Build complete production bundle into ./dist (product site at / + live app at /demo/)
./build_pages.sh
```

Prerequisites: stable Rust toolchain with `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`) and `wasm-pack` (`cargo install wasm-pack`).

---

## 3. Hard Guardrails & Known Gotchas (Read Carefully!)

### WebUSB, Android OTG & Hardware Safety
- **Preserve User Activation for `requestDevice`**: Always initiate `navigator.usb.requestDevice` synchronously inside the user's click/tap frame via `webusb::io::request_device_sync_promise` **before** `spawn_local` or any `await` (otherwise Chrome on Android drops transient user activation).
- **Read-Only Passive Probing & Stream Locks**: `autodetect::probe_usb_device_passive` must **only** issue non-destructive `EP0 IN` status/version reads, wrapped in `js_webusb_begin_probe(id)` / `js_webusb_end_probe(id)`. Never reset hardware, toggle GPIO/bias-tee, or close a device owned by an active stream (`js_webusb_acquire_stream_owner`).
- **Android USB OTG Quirks**:
  - Android kernels frequently pre-apply `Configuration 1` on OTG enumeration and reject `selectConfiguration(1)` even though `claimInterface(0)` works — never fail open when an active configuration already exists.
  - Keep Bulk IN URBs capped to `16 384 B` (`16 KB`, divisible by `4096/1024/512/4/2`) on Android (`ANDROID_MAX_BULK_URB_BYTES` in `js_bridge.rs`), and use Bulk `Alt 3` instead of Isochronous on Android for `SDRplay / MSi2500`.
- **WebAudio Gesture Unlock**: Call `js_audio_unlock_gesture()` synchronously inside every `Play` gesture so `AudioContext` resumes reliably even if Android suspended it during an OS USB permission dialog, and always provide a fallback if `new AudioContext({ sampleRate })` rejects a non-native sample rate.

### `egui 0.38` / `eframe 0.38` UI & Input Rules
- **Clear `TexturesDelta` in Unit Tests**: In `egui 0.38`, dropping a non-empty `FullOutput::textures_delta` triggers a debug panic (`Dropped TexturesDelta`). In headless `ctx.run_ui(...)` tests, always call `out.textures_delta.clear()` (or pass it to `SoftwareRasterizer::apply_textures_delta`).
- **Monochrome Vector Icons**: All module/sidebar/dialog action buttons must use crisp monochrome vector primitives in `src/ui/icons.rs` (`IconGlyph`). The **only** colored icons in the chrome are the flat green vector **Play** triangle and flat red vector **Stop** square in the top toolbar (no outlines, shadows, or emoji icons).
- **Discrete Mouse Wheel Controls**: Never use `i.smooth_scroll_delta` for discrete single-step controls (such as the 10-digit VFO readout in `src/ui/top_bar.rs`), because `egui 0.38` decays one wheel notch across ~8 consecutive frames. Consume `egui::Event::MouseWheel` directly.
- **Android Touch Deduplication**: `web/index.html` suppresses duplicate touch-originated `PointerEvent`s while WebGL2 `eframe::WebRunner` is active so `ComboBox` popups and buttons do not double-fire on `touchend`, while leaving `PointerEvent` untouched when `Canvas2dRunner` is active.
- **Mobile Viewports**: Keep both mobile portrait (`390x844`) and landscape (`844x390`) layouts usable and panic-free. Errors must remain visible when the left sidebar drawer is collapsed (`sdrpp_collapsed_hw_alert_bar` in `src/app.rs`).

### RF Data, DSP & Licensing Cleanliness
- **Zero Fabricated Frequencies**: Never invent or guess station frequencies, repeater callsigns, or airport channels. Dynamic frequencies must come strictly from verified registries (`FMLIST/FMDX`, `RepeaterBook`, `SZR hamradio.sk`, `HearHam`, `OurAirports`, `Radio-Browser`, and official `ITU` band plans).
- **Real-Time Hot Path Discipline**: Avoid per-sample heap allocations, unbounded queues, or blocking calls inside IQ callbacks, FFT steps, or demodulator loops.
- **Clean-Room Licensing**: Never copy GPL/LGPL/AGPL code, proprietary vendor SDK headers/DLLs, or unredistributable firmware blobs into TekkSDR. Every dependency in `Cargo.toml` must be permissive (`MIT` / `Apache-2.0` / `Zlib` / `BSD`) so the repository remains cleanly dual-licensable.

---

## 4. Recipes for Common Tasks

### Adding a New WebUSB SDR Driver
1. Implement clean-room protocol & sample conversion in `src/hardware/webusb/<driver>.rs` with `FILTERS_JSON` and `matches_vid_pid(vid, pid)`.
2. Register `FILTERS_JSON` in `webusb::all_filters_json()` (`src/hardware/webusb/mod.rs`) and add a `SourceKind` variant in `src/hardware/mod.rs`.
3. Add VID/PID classification, safe presets (`apply_detected_preset`), and optional read-only `EP0 IN` board identification (`probe_usb_device_passive`) in `src/hardware/autodetect.rs`.
4. Wire pipelined streaming (`js_webusb_start_bulk_stream`) and live `SetCenterFreq` / `UpdateGains` commands in `src/hardware/mod.rs`.
5. Add compact SDR++-style gain/rate controls in `src/ui/sidebar.rs` and Linux `udev` rules in `site/index.html`.
6. Add deterministic unit tests covering IQ unpacking, register encoding, and auto-detection presets.

### Adding a New `rtl_433` Sub-GHz Sensor Protocol
1. Add the pulse timing definition and packet/CRC decoder in `src/dsp/rtl433/protocols.rs`.
2. Register the decoder in `src/dsp/rtl433/mod.rs`.
3. Add a unit test synthesizing a modulated OOK or 2-FSK IQ burst and asserting end-to-end packet decoding.

---

## 5. Reporting Bugs & Submitting Changes

### For Humans
- **Bug Reports**: Open a [GitHub Issue](https://github.com/tekk/tekk-sdr/issues) and attach the built-in diagnostic log (**`Debug Log` → `Copy Report` or `Download .log`**), your browser/OS version (e.g. Desktop Chrome, Linux + `udev`, Windows `WinUSB`, or Android Chrome + USB-C OTG), and the exact SDR receiver model.
- **Feature Ideas & Hardware Testing**: Open an issue first for large UI/architectural changes so we align on design before you spend time coding. Reports confirming `Beta` SDR receivers on real hardware are especially appreciated!
- **Pull Requests**: Keep each PR focused on a single fix or feature, run `cargo test && ./build_pages.sh`, and state whether you verified on physical SDR hardware, synthesized IQ unit tests, or live browser UI.

### Specific Instructions for AI Coding Agents
If a user asks you (an AI assistant) to fix a bug or add support for an SDR in TekkSDR:
1. Read this guide and `LICENSE` first; follow existing module boundaries and SDR++ dark visual conventions (`src/theme.rs`).
2. Run `cargo test` and `./build_pages.sh` and fix **all** warnings/errors before declaring the task complete.
3. Do **not** submit massive reformatted diffs, speculative abstractions, or untested hardware protocol guesses — verify register sequences against official open datasheets or hardware traces and add unit tests.
4. Help the user contribute fixes upstream to [`tekk/tekk-sdr`](https://github.com/tekk/tekk-sdr) (via a clean, well-explained Issue with a minimal diff or a focused PR) rather than stranding fixes in an unmaintained private fork.

---

## 6. License & Contributor Grant

TekkSDR is dual-licensed under the **[PolyForm Noncommercial License 1.0.0](LICENSE)** for noncommercial use and a separate commercial license from **Peter Javorský (`OM7TEK`)** for any commercial use.

**Inbound Contributor License Grant:** By submitting a pull request, patch, or code sample for inclusion in TekkSDR, you confirm that the contribution is your original work (and contains no GPL or third-party encumbered code), you retain your copyright, and you grant the maintainer (**Peter Javorský / OM7TEK**) a perpetual, worldwide, non-exclusive, irrevocable, royalty-free license to use, modify, distribute, and sublicense the contribution under both the public `PolyForm-Noncommercial-1.0.0` license and commercial licenses.
