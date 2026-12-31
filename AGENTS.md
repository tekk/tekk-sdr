# AGENTS.md — Instructions for AI Coding Agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the complete architecture map, hardware/UI invariants, and contribution workflow. Below is the fast-reference contract for autonomous agents working in this repository.

## Quick Build & Verification Loop

```bash
cargo test          # Must pass 100% (native unit + DSP + RDS + rtl_433 + software-rasterizer UI tests)
./build_pages.sh    # Builds wasm32-unknown-unknown release bundle into web/pkg and assembles ./dist
```

## Non-Negotiable Rules

1. **Pure Browser-Native Execution**: Core WebUSB/WebHID/WebAudio/WebSocket SDR drivers, DSP, WFM RDS, SSTV (`16 modes` VIS + Free-Run auto-detect & PNG export), HF Digital (`WSJT-X` 13 modes / `PSK` / `FreeDV RADE v1 & v2` / `VARA`), Digital Voice (`DMR` / `C4FM` / `D-STAR` / `P25` / `NXDN` / `M17`), WAV recording, and `rtl_433` `ISM decode` must compile cleanly to `wasm32-unknown-unknown` and run in the browser without `server.py`.
2. **WebUSB & Android OTG Safety**:
   - Call `webusb::io::request_device_sync_promise` synchronously inside the user-gesture frame (zero prior `await`).
   - Keep `autodetect::probe_usb_device_passive` strictly read-only (`EP0 IN` only) inside `js_webusb_begin_probe` / `js_webusb_end_probe`; never disturb an active stream owner.
   - Respect Android `16 KB` Bulk URB caps, pre-configured OTG `selectConfiguration` fallback, and Bulk `Alt 3` fallback for `SDRplay / MSi2500`.
3. **`egui 0.38` Gotchas**:
   - Always call `out.textures_delta.clear()` in `ctx.run_ui(...)` unit tests (`egui 0.38` panics if a non-empty `TexturesDelta` is dropped).
   - Use `Event::MouseWheel` (never `smooth_scroll_delta`) for discrete single-step controls like VFO digits.
   - Use monochrome vector `IconGlyph` icons in `src/ui/icons.rs` (only the top-bar Play triangle `#2eb056` and Stop square `#d64444` are colored).
4. **Data & License Integrity**:
   - Never hardcode fabricated RF frequencies; use verified sources (`FMLIST/FMDX`, `RepeaterBook`, `SZR hamradio.sk`, `HearHam`, `OurAirports`, `ITU`).
   - TekkSDR is dual-licensed under **PolyForm Noncommercial License 1.0.0** + commercial licensing by **Peter Javorský (`OM7TEK`)** ([LICENSE](LICENSE)). Never introduce GPL/LGPL/AGPL code or non-permissive dependencies.
   - When helping a user fix a bug locally, encourage upstreaming a clean minimal issue/patch to <https://github.com/tekk/tekk-sdr> rather than maintaining a diverging fork.
