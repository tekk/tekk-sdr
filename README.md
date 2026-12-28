# TekkSDR

**TekkSDR** is a browser-native Software-Defined Radio (SDR) receiver inspired by **SDR++**, written from scratch in pure **Rust** (`eframe` / `egui` + WebGL2 `glow`) and compiled to **WebAssembly** (`wasm32-unknown-unknown`).

- **Product Page:** [https://sdr.om7tek.com](https://sdr.om7tek.com)
- **Live WebAssembly Demo:** [https://sdr.om7tek.com/demo/](https://sdr.om7tek.com/demo/)

## Highlights

- **SDR++ Dark Workflow:** 10-digit scroll-wheel / click VFO with automatic passband offset tuning, live SNR bar, split high-rate FFT spectrum (2048–16384 pt) + circular WebGL2 waterfall (5 colormaps), and 6 fixed modules (`Source`, `Radio`, `Audio`, `Display`, `Frequency Manager`, `Recorder`).
- **Direct USB Hardware Drivers (WebUSB / WebHID / USB Audio IQ):**
  - **RTL-SDR** (`RTL2832U` + `R820T` / `R828D`, including RTL-SDR Blog v3/v4, bias-tee, AGC, PPM correction)
  - **RX-888 / MkII / MkIII & SDDC Family** (`RX-888`, `MkII`, `MkIII`, `RX-666`, `RX-999`, `BBRF103`, `HF103` — automatic Cypress FX3 `SDDC_FX3.img` RAM firmware loader, 32/64 MS/s LTC2208 HF direct sampling + R828D VHF/UHF downconversion)
  - **SDRplay RSP & Mirics MSi2500 / MSi001** (`RSP1`, `RSP1A`, `RSP1B`, `RSP2/pro`, `RSPduo`, `RSPdx`, `RSPdx-R2`, `MSI.SDR`, OEM MSi2500 — 14/12/10+2/8-bit packet unpackers, `< 50 MHz` +120 MHz AM upconverter, Ant A/B/Hi-Z, FM/DAB notch, Bulk & Isochronous)
  - **Airspy R2 / Airspy Mini** (real IF + half-band complex DDC, LNA/Mixer/VGA gain & AGC)
  - **Airspy HF+ / Dual Port / Discovery** (factory flash calibration, big-endian kHz synthesizer + sub-kHz fine NCO, HF AGC, +6 dB preamp, 0–48 dB attenuator)
  - **HackRF One** (1 MHz – 6 GHz, up to 20 MS/s, RF amp, LNA/VGA gain, bias-tee)
  - **ADALM-Pluto (PlutoSDR)** (AD9361/AD9363 over WebUSB bulk IIOD)
  - **Nuand bladeRF 1.0 & bladeRF 2.0 micro** (`x40`/`x115` LMS6002D & `xA4`/`xA5`/`xA9` AD9361, NIOS-II retune & `SC16 Q11` 12-bit IQ)
  - **LimeSDR-USB & LimeSDR-Mini v1/v2** (Cypress FX3 & FTDI FT601 `LMS64C` control + 4096-byte 12/16-bit FPGA MIMO stream packets)
  - **FUNcube Dongle Pro / Pro+ & USB Audio IQ** (`WebHID` VFO/gain control + 48/96/192 kS/s raw stereo USB Audio IQ for FUNcube, SoftRock, QRP Labs QDX/QMX, Peaberry, KX2/KX3)
- **Browser-Native Network Streaming:** Direct `WebSocket IQ` (`ws://` via Chrome Local Network Access permission prompt for LAN devices, or `wss://` over TLS) supporting `CS16`, `CU8`, `CS8`, and `CF32` complex streams.
- **Analog DSP, RDS & AudioWorklet:** `WFM` (with 19 kHz stereo pilot PLL, 57 kHz IEC 62106 BPSK RDS decoder, & 50/75 µs de-emphasis), `NFM`, `AM`, `USB`, `LSB`, `CW`, and `RAW` IQ, squelch, AGC, and client-side `Int16` / `Float32` WAV audio & baseband recording.
- **Location-Aware Frequency Manager:** Automatically detects approximate city/region and populates 6 groups (`General`, `FM Broadcast`, `Aviation & Marine`, `Amateur Radio`, `Satellites`, `ISM & PMR`) with local FM/DAB+ transmitters, nearby ICAO airport ATC frequencies, local amateur radio repeaters, hemisphere-matched satellites, and national weather radiosondes.

## Building & Running Locally

```bash
# Run unit tests
cargo test

# Build WebAssembly bundle into ./web/pkg and start local gateway on http://127.0.0.1:18420
./build.sh
./server.py --host 127.0.0.1 --port 18420

# Assemble full Cloudflare Pages bundle (product site at / + live app at /demo) into ./dist
./build_pages.sh
```
