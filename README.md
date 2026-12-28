# TekkSDR

**TekkSDR** is a browser-native Software-Defined Radio (SDR) receiver inspired by **SDR++**, written from scratch in pure **Rust** (`eframe` / `egui` + WebGL2 `glow`) and compiled to **WebAssembly** (`wasm32-unknown-unknown`).

- **Product Page:** [https://sdr.om7tek.com](https://sdr.om7tek.com)
- **Live WebAssembly Demo:** [https://sdr.om7tek.com/demo/](https://sdr.om7tek.com/demo/)

## Highlights

- **SDR++ Dark Workflow:** 10-digit scroll-wheel / click VFO with automatic passband offset tuning, live SNR bar, split high-rate FFT spectrum (2048–16384 pt) + circular WebGL2 waterfall (5 colormaps), and 6 fixed modules (`Source`, `Radio`, `Audio`, `Display`, `Frequency Manager`, `Recorder`).
- **Direct WebUSB Hardware Drivers:**
  - **RTL-SDR** (`RTL2832U` + `R820T` / `R828D`, including RTL-SDR Blog v3/v4, bias-tee, AGC, PPM correction)
  - **HackRF One** (1 MHz – 6 GHz, up to 20 MS/s, RF amp, LNA/VGA gain, bias-tee)
  - **Airspy R2 / Airspy Mini** (real IF + half-band complex DDC, LNA/Mixer/VGA gain & AGC)
  - **ADALM-Pluto (PlutoSDR)** (AD9361/AD9363 over WebUSB bulk IIOD)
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
