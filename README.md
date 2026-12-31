# TekkSDR

[![Live Demo](https://img.shields.io/badge/Live_Demo-sdr.om7tek.com%2Fdemo-F5BE41?style=flat-square&logo=webassembly&logoColor=140E02)](https://sdr.om7tek.com/demo/)
[![Website](https://img.shields.io/badge/Website-sdr.om7tek.com-66C7E0?style=flat-square)](https://sdr.om7tek.com)
[![Release](https://img.shields.io/github/v/tag/tekk/tekk-sdr?label=release&style=flat-square&color=2eb056)](https://github.com/tekk/tekk-sdr/tags)
[![Rust + WASM](https://img.shields.io/badge/Rust-wasm-DEA584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![WebUSB | WebHID | WebSocket](https://img.shields.io/badge/Transport-WebUSB_%7C_WebHID_%7C_WebSocket-3B82F6?style=flat-square)](https://sdr.om7tek.com/#hardware)
[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/License-PolyForm_Noncommercial_1.0.0-F5BE41?style=flat-square)](LICENSE)
[![Sponsor @tekk](https://img.shields.io/badge/Sponsor-%40tekk-EA4AAA?style=flat-square&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/tekk)

**TekkSDR** is a browser-native Software-Defined Radio (SDR) console inspired by **SDR++**, written from scratch in pure **Rust** (`eframe` / `egui` + WebGL2 `glow`) and compiled to **WebAssembly** (`wasm32-unknown-unknown`). Plug in a USB SDR receiver, open a Chromium browser tab, and demodulate live RF with zero local daemon or native installation.

- **Product Page:** [https://sdr.om7tek.com](https://sdr.om7tek.com)
- **Live WebAssembly Receiver:** [https://sdr.om7tek.com/demo/](https://sdr.om7tek.com/demo/)

[![TekkSDR Live Reception Screenshot](site/img/hero-live-rf.webp)](https://sdr.om7tek.com/demo/)

## Highlights

- **SDR++ Dark Instrument Workflow:** 10-digit scroll-wheel / click VFO with automatic passband offset tuning, live SNR peak bar, interactive bookmark flags (with automatic overlap pop-down & click-to-apply), split high-rate FFT spectrum (`2048`–`16384` pt) + circular 60 fps WebGL2 waterfall (5 colormaps + Canvas 2D software fallback), and 10 collapsible modules (`Source`, `Radio`, `Audio`, `Display`, `Frequency Manager`, `Recorder`, `HF Digital`, `SSTV`, `ISM decode`, `Debug Log`).
- **Universal SDR Auto-Detection & Direct Browser Drivers (`WebUSB` / `WebHID` / `WebAudio`):**
  - Automatic USB/HID hotplug detection, passive read-only board/firmware/sample-rate probing, and per-model hardware presets across all receiver families.
- **Pure-Rust `SSTV` Auto-Detect Image Decoder & PNG Saver (16 Modes):** Automatic **VIS Digital Header** + **Mid-Transmission Free-Run Horizontal Sync** detection across **Martin** (`M1`, `M2`), **Scottie** (`S1`, `S2`, `DX`), **PD / ISS ARISS** (`PD 50`, `PD 90`, `PD 120`, `PD 160`, `PD 180`, `PD 240`), **Robot** (`36`, `72`, `24 B/W`), **Wraase `SC2-180`**, and **Pasokon `P3`** — featuring `1900 Hz` leader AFC, real-time `Slant (ppm)` skew re-rendering, live scanline preview + detachable floating gallery, and one-click **`Save PNG`** / **`Auto-Save PNG`** lossless export with embedded radio metadata.
- **Pure-Rust `HF Digital` Suite (24 Modes — WSJT-X, PSK, FreeDV RADE v1/v2 & VARA):** Browser-native demodulation across **all 13 WSJT-X modes** (`FT8`, `FT4`, `WSPR`, `JT65`, `JT9`, `JT4`, `Q65`, `MSK144`, `FST4`, `FST4W`, `SuperFox`, `Echo`, `FreqCal`), **7 PSK conversational modes** (`BPSK31/63/125/250` & `QPSK31/63/125` with ITU-R M.2034 Varicode & Viterbi FEC), **FreeDV `RADE v1` & `RADE v2` HF digital voice** (with live `48 kHz` WebAudio speech synthesis & `EOO` callsign decode), and **`VARA HF` / `VARA FM`** OFDM link & speed-level (`SL1–SL15`) monitoring — complete with one-click IARU band presets, detachable colored WSJT-X `Band Activity` terminal, and `ALL.TXT` / `.jsonl` export.
- **Pure-Rust Digital Voice (`DV`) Decoders & Speech Vocoders:** Real-time browser-native demodulation and live voice synthesis for **DMR** (Tier I/II 2-slot TDMA), **C4FM / YSF** (Yaesu System Fusion `DN` & `VW`), **D-STAR** (JARL `4800 bps` GMSK), **APCO P25 Phase 1**, **NXDN48 / NXDN96 & dPMR446**, and **M17** (`Codec2 3200`) — complete with parallel `Auto` protocol detection, clean-room `AMBE+2` / `AMBE` / `IMBE` / `Codec2` vocoders, digital sync squelch, Yaesu-style `AMS` analog FM fallback, automatic encrypted-stream muting, and live QSO callsign / Talkgroup history.
- **Pure-Rust `rtl_433` Sub-GHz `ISM decode` Module:** Independent 250 kS/s OOK/2-FSK baseband decoder supporting 18 weather, thermo-hygrometer, TPMS, and remote sensor protocols with a detachable colored terminal (`KV` & `JSON`), `-A` pulse analyzer, and `.jsonl` export.
- **Analog DSP, Voice De-Inversion (Descrambler), WFM Stereo RDS & AudioWorklet:** `WFM` (19 kHz stereo pilot PLL, 57 kHz IEC 62106 BPSK RDS decoder with EBU G0 / UTF-8 / Central European charset auto-detection, & 50/75 µs de-emphasis), `NFM`, `AM`, `USB`, `LSB`, `CW`, `DV`, and `RAW` IQ, **pure-Rust analog Voice De-Inversion & Split-Band Descrambler** (8 Selectone ST-20B presets `2632–3729 Hz` + PMR/Marine/Land presets, `800–5000 Hz` custom carrier, dual-branch Split-Band `-s`, `Q0–Q3` Kaiser FIR filters, & `280 Hz` CTCSS subtone cut), squelch, AGC, and client-side `Int16` / `Float32` WAV audio & baseband recording.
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

## Voice De-Inversion & Split-Band Descrambler

Enable **`Voice De-Invert`** directly inside the **Radio** panel whenever `NFM`, `AM`, `USB`, or `LSB` is active to descramble analog frequency-inverted and split-band voice transmissions in real time — implemented from scratch in pure Rust (`src/dsp/deinvert.rs`, inspired by `windytan/deinvert`) and compiled to WebAssembly with zero external audio piping.

- **12 Verified Carrier Presets + Fine Manual Tuning (`800–5000 Hz`):** Instant one-click selection across all 8 **Selectone ST-20B** crystal/PLL inversion channels (`P1 2632 Hz` through `P8 3729 Hz`), common Land Mobile / PMR446 / Marine carriers (`3100 Hz`, `3300 Hz`, `3400 Hz`, `4096 Hz`), plus a continuous `1 Hz`-step carrier slider.
- **Dual-Branch Split-Band Mode (`Split -s`) & `Q0–Q3` Kaiser FIR Filters:** Toggle **`Split-Band (-s)`** to descramble two-band split-inversion systems around an adjustable split point, choose filter steepness from low-latency `Q0` (`15`-tap) up to steep `Q3` (`141`-tap `65 dB` folded Kaiser-windowed sinc FIR), strip sub-audible CTCSS/DCS tones via the **`280 Hz` 4th-order Butterworth High-Pass**, verify audio offline with **`Test`**, and capture descrambled speech directly in the WAV **Recorder**.

| Mode / Stage | Parameters & Presets | Pure-Rust DSP Architecture |
| --- | --- | --- |
| **Simple Voice Inversion** | `Selectone ST-20B P1–P8` (`2632`, `2718`, `2868`, `3023`, `3196`, `3339`, `3495`, `3729 Hz`), `3100 / 3300 / 3400 / 4096 Hz`, or `800–5000 Hz` custom | Quadrature NCO ring modulation + sharp low-pass Kaiser-windowed sinc image rejection |
| **Split-Band Inversion (`-s`)** | Adjustable split point (`500–2800 Hz`) + upper inversion carrier (`800–5000 Hz`) | Dual parallel lower/upper sub-band NCO mixers + folded symmetric FIR band-limiting |
| **Filter Quality & CTCSS Cut** | `Q0` (`15` taps) · `Q1` (`43` taps) · `Q2` (`77` taps) · `Q3` (`141` taps, `65 dB`) + optional `280 Hz` HPF | `f64` moving-average DC blocker, 4th-order Butterworth CTCSS/DCS subtone high-pass & synthetic `Test` burst |

## HF Digital Modes (`WSJT-X`, `PSK`, `FreeDV RADE v1/v2` & `VARA`)

Open the **`HF Digital`** module in the left sidebar (or pop out its floating **`Band Activity`** terminal window) to decode 24 HF/6m/VHF weak-signal, conversational, OFDM data, and HF digital voice modes directly from the demodulated `USB` / `LSB` / `NFM` passband in WebAssembly — with zero external `WSJT-X`, `fldigi`, `FreeDV`, or `VARA.exe` soundcard piping.

- **One-Click Verified IARU Dial Presets:** Click any band button (`2200m`, `630m`, `160m`, `80m`, `40m`, `30m`, `20m`, `17m`, `15m`, `10m`, `6m`, `2m`, `70cm`) to switch `USB`/`LSB`/`NFM` passband width, tune the VFO to the official IARU / FreeDV / WSPR / Winlink dial frequency, and start decoding immediately.
- **Detachable Colored `Band Activity` Terminal & Export:** Highlights `CQ` calls in WSJT-X green and `RR73` / `73` confirmations in cyan, supports live callsign/grid filtering, switches between standard `ALL.TXT (WSJT-X)` and `JSON (-F json)` views, and downloads `.txt` / `.jsonl` logs.
- **Live `48 kHz` FreeDV `RADE v1` & `RADE v2` Voice Synthesis:** When `RADE v2` (`820 Hz` 14-carrier pilotless OFDM) or `RADE v1` (`1 500 Hz` 30-carrier pilot OFDM) is selected with **`Listen RADE Voice`**, TekkSDR mutes raw OFDM modem buzz, decodes `EOO` callsigns, and routes synthesized `48 kHz` speech directly to WebAudio (with optional **`SSB Fallback`**).

| Family / Mode | Air Interface & Timing | Pure-Rust FEC / Vocoder | Decoded Output & Telemetry |
| --- | --- | --- | --- |
| **FT8 & FT4** *(WSJT-X)* | `15 s` 8-GFSK (`6.25 Bd`) · `7.5 s` 4-GFSK (`20.83 Bd`) | `(174, 91)` Sum-Product LDPC + `0x2757` CRC-14 | Multi-signal `3 kHz` passband decode, `77-bit` standard/nonstandard/free-text QSOs, `SNR`, `DT`, `AF Hz` |
| **WSPR** *(WSJT-X)* | `120 s` 4-FSK (`1.4648 Bd`, `6 Hz` BW) | `K=32, r=1/2` Fano Sequential + 162-bit bit-reversal | `50-bit` propagation beacon (`Callsign`, `4-char Grid`, `dBm` power) |
| **JT65, JT9 & JT4** *(WSJT-X)* | `60 s` 65-FSK / 9-FSK / 4-FSK (HF & EME) | `GF(64)` `(63,12)` Reed-Solomon & `K=32` Fano | `72-bit` HF & EME weak-signal QSOs (`Callsigns`, `Grid`, `Report`, `RRR`/`RO`/`73`) |
| **Q65** *(WSJT-X)* | `15–300 s` 65-FSK (EME / Ionoscatter / Tropo) | `GF(64)` `(63,15)` Reed-Solomon + CRC-13 | `77-bit` WSJT-X payload over 63 data + 22 sync tones |
| **MSK144** *(WSJT-X)* | `2 000 Bd` MSK (`72 ms` meteor-scatter pings) | `(128, 80)` LDPC + CRC-13 | Continuous high-speed meteor ping scanner (`1000 / 2000 Hz` tones) |
| **FST4 & FST4W** *(WSJT-X)* | `15–1800 s` 4-GFSK (`2200m / 630m / 160m` LF/MF) | `(240, 101)` & `(240, 74)` LDPC + CRC-24 | `77-bit` LF/MF QSOs (`FST4`) & `50-bit` LF/MF beacons (`FST4W`) |
| **SuperFox** *(WSJT-X 2.7+)* | `15 s` 128-FSK (`1 512 Hz` constant-envelope DX) | `GF(128)` `(127,50)` Reed-Solomon | Up to 4 simultaneous `77-bit` Hound QSO slots + DXpedition `verified` signature badge |
| **Echo & FreqCal** *(WSJT-X)* | Coherent `1 500 Hz` EME & calibration carriers | Split-window coherent phase estimator | Lunar EME Doppler offset, libration spread & `2500 Hz` SNR (`Echo`); sub-`0.01 Hz` & `ppm` error (`FreqCal`) |
| **BPSK & QPSK** *(`31/63/125/250`)* | `31.25 / 62.5 / 125 / 250 Bd` DBPSK & DQPSK | ITU-R M.2034 G3PLX Varicode + `K=5` Viterbi (QPSK) | Costas AFC + Gardiner timing lock & live streaming conversational RX text |
| **FreeDV RADE v2 & v1** | `820 Hz` 14-carr pilotless (`v2`) · `1 500 Hz` 30-carr pilot (`v1`) | ML/autoencoder latent decoder + `48 kHz` speech synth | Live WebAudio voice playback, blind CP timing/CFO/PAPR telemetry & `EOO` callsign |
| **VARA HF & VARA FM** | `500/2300/2750 Hz` `37.5 Bd` OFDM · `Narrow/Wide` `42 Bd` OFDM | Clean-room OFDM PHY + 24-bit callsign hash | `Connect Request` target callsign matcher, `ACK/NAK`, `SL1–SL15` (`BPSK`–`32-QAM`) bitrate & `[WL2K-...]` banners |

## SSTV Image Decoder (`Auto-Detect` & Lossless `PNG` Export)

Open the **`SSTV`** module in the left sidebar (or detach its resizable floating **`SSTV — Auto-Detect Image Decoder & PNG Gallery`** window) to receive Slow-Scan Television images on HF (`80m`–`10m` SSB) and VHF satellites (**ISS / ARISS `145.800 MHz` NFM**) directly inside the browser tab.

- **Dual-Stage Auto-Detection (`VIS Header` + `Free-Run Sync`):** Leave Mode on **`Auto (VIS + Free-Run Sync)`** to automatically identify any incoming transmission from its 8-bit `1900 / 1200 / 1100 / 1300 Hz` VIS digital calibration header (with soft-bit parity recovery and automatic **`AFC`** carrier-offset tracking up to `±100 Hz`), **or** lock onto an already-in-progress transmission mid-image within 3 horizontal `1200 Hz` sync pulses!
- **One-Click `Save PNG`, `Auto-Save PNG` & 12-Frame Gallery:** Click **`Save PNG`** at any time (during or after reception) to download a zero-dependency lossless 24-bit RGB `.png` (`tekksdr_sstv_<MODE>_<FREQ>_<TIMESTAMP>.png`) containing embedded `PNG tEXt` log metadata (mode, resolution, dial frequency, UTC timestamp, and AFC offset), or enable **`Auto-Save PNG`** for unattended ISS passes and 20m SSTV monitoring.
- **Live `Slant (ppm)` Skew Re-Rendering & Verified Presets:** Drag the **`Slant`** slider (`-400 .. +400 ppm`) to straighten tilted images in real time without re-receiving, and jump directly to verified IARU / ARISS calling frequencies (`3.730`, `7.171`, `14.230`, `14.233`, `21.340`, `28.680`, and `145.800 MHz`).

| SSTV Family & Modes | VIS Codes | Native Resolution | Color Encoding & Frame Duration |
| --- | --- | --- | --- |
| **Martin M1 & M2** *(Europe HF Standard)* | `VIS 44`, `VIS 40` | `320 × 256` | Sequential `G-B-R` RGB · `114.3 s` (`M1`), `58.1 s` (`M2`) |
| **Scottie S1, S2 & DX** *(North America & DX)* | `VIS 60`, `56`, `76` | `320 × 256` | Mid-line sync `G-B-[Sync]-R` RGB · `109.6 s` (`S1`), `71.1 s` (`S2`), `268.9 s` (`DX`) |
| **PD 120 & PD 180** *(ISS / ARISS Space Station)* | `VIS 95`, `VIS 96` | `640 × 496` | Dual-line `Y0 · R-Y · B-Y · Y1` YCrCb · `126.1 s` (`PD120`), `187.1 s` (`PD180`) |
| **PD 50, PD 90, PD 160 & PD 240** | `VIS 93`, `99`, `98`, `97` | `320×256` / `512×400` / `640×496` | Dual-line `Y0 · R-Y · B-Y · Y1` YCrCb · `50.6 s` to `248.0 s` |
| **Robot 36, Robot 72 & Robot 24 B/W** | `VIS 8`, `12`, `10` | `320 × 240` | `4:2:0` (`1500/2300 Hz` R-Y/B-Y separator, `36 s`), `4:2:2` (`72 s`) & Monochrome (`24 s`) |
| **Wraase SC2-180 & Pasokon P3** *(High-SNR DX)* | `VIS 55`, `VIS 113` | `320 × 256` / `640 × 496` | Sequential `R-G-B` · `182.0 s` (`SC2-180`), `203.0 s` (`Pasokon P3`) |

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

## Building, Running Locally & Strict Self-Hosting

```bash
# Run unit tests
cargo test

# Build WebAssembly bundle into ./web/pkg and start local dev server on http://127.0.0.1:18420
./build.sh
./server.py --host 127.0.0.1 --port 18420

# Assemble full Cloudflare Pages bundle (product site at / + live app at /demo) into ./dist
./build_pages.sh
```

- **Zero-Phone-Home Self-Hosting:** Self-hosted deployments (`./web` or `./dist` on your own domain, LAN, or air-gapped workstation) **never** phone home to `sdr.om7tek.com`. TekkSDR queries strictly same-origin `./api/rf-context` and falls back automatically to built-in offline `ITU Region 1/2/3` band plans when hosted as pure static files (with optional opt-in override via `window.__TEKKSDR_RF_CONTEXT_URL` before boot).
- **Hardened Edge Worker (`site/_worker.js`):** When deployed on Cloudflare Pages, `/api/rf-context` enforces a strict `Host` allowlist, same-origin Fetch Metadata (`Sec-Fetch-Site` / `Origin` / `X-TekkSDR-Client`), zero third-party CORS, crawler/CLI blocking, regional `request.cf` geo-fencing, and per-IP sliding-window rate limiting.

## Contributing (Humans & AI Coding Agents)

Bug reports (with a `Debug Log` diagnostic export), hardware verification reports for `Beta` SDRs, and focused pull requests are welcome! Read **[CONTRIBUTING.md](CONTRIBUTING.md)** (written for both human engineers and autonomous coding agents) and **[AGENTS.md](AGENTS.md)** for the codebase map, WebUSB/Android OTG invariants, `egui 0.38` testing rules, and inbound contributor license grant.

## Sponsoring

If TekkSDR is useful in your shack, lab, or RF experiments, consider supporting ongoing SDR driver and DSP development via **[GitHub Sponsors (`@tekk`)](https://github.com/sponsors/tekk)**.

## License & Commercial Licensing

TekkSDR is dual-licensed (see **[LICENSE](LICENSE)**):

- **Noncommercial Use ([PolyForm Noncommercial License 1.0.0](LICENSE)):** Source code is public and free to use, study, modify, and redistribute for personal, amateur radio, hobbyist, academic, educational, research, and nonprofit/public-sector noncommercial purposes.
- **Commercial License:** Any commercial use — including selling TekkSDR or derivatives, bundling it with commercial SDR hardware, embedding its WebUSB drivers or Rust DSP in commercial products, running a commercial hosted service, or internal use by a for-profit company — requires a separate commercial license from **Peter Javorský (`OM7TEK`)** ([tekk.sk@gmail.com](mailto:tekk.sk@gmail.com) · [om7tek.com](https://om7tek.com)).
