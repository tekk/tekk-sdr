# TekkSDR

[![Live Demo](https://img.shields.io/badge/Live_Demo-sdr.om7tek.com%2Fdemo-F5BE41?style=flat-square&logo=webassembly&logoColor=140E02)](https://sdr.om7tek.com/demo/)
[![Website](https://img.shields.io/badge/Website-sdr.om7tek.com-66C7E0?style=flat-square)](https://sdr.om7tek.com)
[![Release](https://img.shields.io/github/v/tag/tekk/tekk-sdr?label=release&style=flat-square&color=2eb056)](https://github.com/tekk/tekk-sdr/tags)
[![Rust + WASM](https://img.shields.io/badge/Rust-wasm32--unknown--unknown-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![WebUSB | WebHID | WebSocket](https://img.shields.io/badge/Transport-WebUSB_%7C_WebHID_%7C_WebSocket-3B82F6?style=flat-square)](https://sdr.om7tek.com/#hardware)
[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/License-PolyForm_Noncommercial_1.0.0-F5BE41?style=flat-square)](LICENSE)
[![Sponsor @tekk](https://img.shields.io/badge/Sponsor-%40tekk-EA4AAA?style=flat-square&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/tekk)

**TekkSDR** is a browser-native Software-Defined Radio (SDR) console inspired by **SDR++**, written from scratch in pure **Rust** (`eframe` / `egui` + WebGL2 `glow`) and compiled to **WebAssembly** (`wasm32-unknown-unknown`). Plug in a USB SDR receiver, open a Chromium browser tab, and demodulate live RF with zero local daemon or native installation.

- **Product Page:** [https://sdr.om7tek.com](https://sdr.om7tek.com)
- **Live WebAssembly Receiver:** [https://sdr.om7tek.com/demo/](https://sdr.om7tek.com/demo/)

[![TekkSDR Live Reception Screenshot](site/img/hero-live-rf.webp)](https://sdr.om7tek.com/demo/)

## Highlights

- **SDR++ Dark Instrument Workflow:** 10-digit scroll-wheel / click VFO with automatic passband offset tuning, live SNR peak bar, interactive bookmark flags (with automatic overlap pop-down & click-to-apply), split high-rate FFT spectrum (`2048`–`16384` pt) + circular 60 fps WebGL2 waterfall (5 colormaps + Canvas 2D software fallback), and 8 collapsible modules (`Source`, `Radio`, `Audio`, `Display`, `Frequency Manager`, `Recorder`, `ISM decode`, `Debug Log`).
- **Universal SDR Auto-Detection & Direct Browser Drivers (`WebUSB` / `WebHID` / `WebAudio`):**
  - Automatic USB/HID hotplug detection, passive read-only board/firmware/sample-rate probing, and per-model hardware presets across all receiver families.
- **Pure-Rust Digital Voice (`DV`) Decoders & Speech Vocoders:** Real-time browser-native demodulation and live voice synthesis for **DMR** (Tier I/II 2-slot TDMA), **C4FM / YSF** (Yaesu System Fusion `DN` & `VW`), **D-STAR** (JARL `4800 bps` GMSK), **APCO P25 Phase 1**, **NXDN48 / NXDN96 & dPMR446**, and **M17** (`Codec2 3200`) — complete with parallel `Auto` protocol detection, clean-room `AMBE+2` / `AMBE` / `IMBE` / `Codec2` vocoders, digital sync squelch, Yaesu-style `AMS` analog FM fallback, automatic encrypted-stream muting, and live QSO callsign / Talkgroup history.
- **Pure-Rust `rtl_433` Sub-GHz `ISM decode` Module:** Independent 250 kS/s OOK/2-FSK baseband decoder supporting 18 weather, thermo-hygrometer, TPMS, and remote sensor protocols with a detachable colored terminal (`KV` & `JSON`), `-A` pulse analyzer, and `.jsonl` export.
- **Analog DSP, WFM Stereo RDS & AudioWorklet:** `WFM` (19 kHz stereo pilot PLL, 57 kHz IEC 62106 BPSK RDS decoder with EBU G0 / UTF-8 / Central European charset auto-detection, & 50/75 µs de-emphasis), `NFM`, `AM`, `USB`, `LSB`, `CW`, `DV`, and `RAW` IQ, squelch, AGC, and client-side `Int16` / `Float32` WAV audio & baseband recording.
- **Location-Aware Frequency Manager:** Queries verified edge RF directories (`FMLIST / FM-DX`, `RepeaterBook`, `SZR hamradio.sk`, `HearHam`, OpenStreetMap + `OurAirports`, and `ITU/CEPT`) to populate local FM/DAB+ transmitters, nearby ICAO airport ATC channels, local 2m/70cm repeaters, satellites, radiosondes, and ISM bands.

## Digital Voice (`DV`) Modes & Speech Vocoders

Select **`DV`** in the **Radio** panel (or click any local `DMR` / `C4FM` / `D-STAR` / `dPMR` repeater bookmark in **Frequency Manager**) to listen to live decoded digital voice directly in the browser tab — compiled 100% to WebAssembly with zero `dsd` / `mbelib` / `codec2` C helpers or local daemons.

- **Parallel `Auto` Sync Detection:** Leave Protocol on **`Auto`** to lock onto whichever digital standard transmits on the frequency, or pin a single protocol (`DMR`, `C4FM / YSF`, `D-STAR`, `P25`, `NXDN / dPMR`, `M17`).
- **Digital Sync Squelch, `AMS` & Encrypted Mute:** Eliminates harsh 4-FSK/GMSK data noise while idle, optionally passes analog NFM voice on mixed-mode repeaters (**`AMS Analog FM`**), and automatically mutes encrypted commercial/public-safety traffic (**`Mute Encrypted`**) while still displaying unencrypted link metadata.

| Mode / Standard | Air Interface | Pure-Rust Vocoder | Decoded Signalling & Live QSO Metadata |
| --- | --- | --- | --- |
| **DMR** *(Tier I / II)* | `4 800 sym/s` 4-FSK · 2-slot TDMA | `AMBE+2` (`3600x2450`) | `TS1` / `TS2` slot filter, `Color Code (0–15)`, `Source DMR ID`, `Talkgroup / Private ID`, BPTC `(196,96)` & Embedded LC |
| **C4FM / YSF** *(System Fusion)* | `4 800 sym/s` 4-FSK (`DN` / `VW` / `VD1`) | `AMBE+2` & `IMBE` | `FICH` Golay/Viterbi mode (`VD1`, `DN`, `VW`), `DG-ID (00–99)` |
| **D-STAR** *(JARL DV)* | `4 800 bps` GMSK (`BT = 0.5`) | `AMBE` (`3600x2400`) | Radio Header (`MY`, `UR`, `RPT1`, `RPT2`), mid-QSO Voice Superframe Sync & 20-char Slow-Data text message |
| **APCO P25** *(Phase 1)* | `4 800 sym/s` C4FM | `IMBE` (`7200x4400`) | `NAC` (`12-bit`), `DUID` (`HDU`, `LDU1`, `LDU2`, `TDU`, `TSBK`) |
| **NXDN / dPMR** | `2 400 / 4 800 sym/s` 4-FSK (`6.25 / 12.5 kHz`) | `AMBE+2` (`3600x2450`) | `NXDN48`, `NXDN96` & `dPMR446` sync, `LICH` & `RAN (0–63)` |
| **M17** *(Open Ham DV)* | `4 800 sym/s` 4-FSK | `Codec2` (`3200 / 1600`) | `LSF` + `Stream` Viterbi, Base-40 `SRC` / `DST` callsigns & `CAN (0–15)` |

## Supported Devices

| Device / Protocol | Transport | Status | Notes |
| --- | --- | --- | --- |
| **RTL-SDR** | `WebUSB` | **Supported** | RTL2832U + R820T/R828D, RTL-SDR Blog V3/V4 HF direct sampling & bias-tee GPIO, AGC, PPM |
| **SDRplay RSP / Mirics** | `WebUSB` | **Supported** | RSP1, RSP1A, RSP1B, RSP2/pro, RSPduo, RSPdx/R2 & MSi2500; automatic Mask-ROM `MSI2500-PPS` RAM FW loader + `MCP23S18` RF front-end |
| **Airspy R2 / Mini** | `WebUSB` | **Supported** | 24 – 1750 MHz, 12-bit real IF + 47-tap half-band DDC, pipelined Bulk URBs, LNA/Mixer/VGA & bias-tee |
| **RX-888 / MkII / SDDC** | `WebUSB` | Beta | RX-888, MkII, MkIII, RX-666, RX-999, BBRF103, HF103; automatic Cypress FX3 RAM FW loader + LTC2208 DDC |
| **Airspy HF+ / Discovery** | `WebUSB` | Beta | 9 kHz – 31 MHz & 60 – 260 MHz, factory flash calibration, sub-kHz NCO, HF AGC & attenuator |
| **HackRF One** | `WebUSB` | Beta | 1 MHz – 6 GHz, 2 – 20 MS/s, RF amp (+14 dB), LNA (0–40 dB), VGA (0–62 dB), bias-tee |
| **ADALM-Pluto** | `WebUSB` | Beta | AD9361/AD9363 70 MHz – 6 GHz direct USB bulk IIOD streaming, hardware AGC & manual gain |
| **Nuand bladeRF 1.0 / 2.0** | `WebUSB` | Beta | bladeRF x40/x115 (LMS6002D) & 2.0 micro xA4/xA5/xA9 (AD9361), NIOS-II retune & `SC16 Q11` IQ |
| **LimeSDR USB / Mini** | `WebUSB` | Beta | Cypress FX3 & FTDI FT601 `LMS64C` control, LMS7002M SXR synthesizer, 12/16-bit MIMO frames |
| **FUNcube / USB Audio IQ** | `WebHID + Audio` | Beta | WebHID VFO/gain for FUNcube Pro/Pro+ & 48/96/192 kS/s stereo IQ for SoftRock, QDX/QMX, Peaberry |
| **WebSocket IQ Stream** | `WebSocket` | Beta | Direct browser `ws://` (Chrome Local Network Access) & `wss://` (`cs16` / `cu8` / `cs8` / `cf32`) |

## Building & Running Locally

```bash
# Run unit tests
cargo test

# Build WebAssembly bundle into ./web/pkg and start local dev server on http://127.0.0.1:18420
./build.sh
./server.py --host 127.0.0.1 --port 18420

# Assemble full Cloudflare Pages bundle (product site at / + live app at /demo) into ./dist
./build_pages.sh
```

## Contributing (Humans & AI Coding Agents)

Bug reports (with a `Debug Log` diagnostic export), hardware verification reports for `Beta` SDRs, and focused pull requests are welcome! Read **[CONTRIBUTING.md](CONTRIBUTING.md)** (written for both human engineers and autonomous coding agents) and **[AGENTS.md](AGENTS.md)** for the codebase map, WebUSB/Android OTG invariants, `egui 0.38` testing rules, and inbound contributor license grant.

## Sponsoring

If TekkSDR is useful in your shack, lab, or RF experiments, consider supporting ongoing SDR driver and DSP development via **[GitHub Sponsors (`@tekk`)](https://github.com/sponsors/tekk)**.

## License & Commercial Licensing

TekkSDR is dual-licensed (see **[LICENSE](LICENSE)**):

- **Noncommercial Use ([PolyForm Noncommercial License 1.0.0](LICENSE)):** Source code is public and free to use, study, modify, and redistribute for personal, amateur radio, hobbyist, academic, educational, research, and nonprofit/public-sector noncommercial purposes.
- **Commercial License:** Any commercial use — including selling TekkSDR or derivatives, bundling it with commercial SDR hardware, embedding its WebUSB drivers or Rust DSP in commercial products, running a commercial hosted service, or internal use by a for-profit company — requires a separate commercial license from **Peter Javorský (`OM7TEK`)** ([tekk.sk@gmail.com](mailto:tekk.sk@gmail.com) · [om7tek.com](https://om7tek.com)).
