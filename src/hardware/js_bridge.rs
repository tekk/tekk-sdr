//! Browser capability bindings for WebAudio (AudioWorklet), WebUSB, WebSocket,
//! Chromium Direct Sockets (`TCPSocket` for Isolated Web Apps), and WAV file downloads.

#[cfg(target_arch = "wasm32")]
mod wasm_imp {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
const usbDevices = new Map();
const usbStreams = new Map();
let nextUsbId = 1;

const netConns = new Map();
let nextNetId = 1;

let audioState = {
    ctx: null,
    node: null,
    usingWorklet: false,
    fallbackQueue: [],
    fallbackReadOffset: 0,
    queuedFrames: 0,
    sampleRate: 48000,
    starting: false,
};

const WORKLET_CODE = `
class TekkSdrAudioProcessor extends AudioWorkletProcessor {
    constructor() {
        super();
        this.cap = 48000 * 2;
        this.bufL = new Float32Array(this.cap);
        this.bufR = new Float32Array(this.cap);
        this.readPos = 0;
        this.writePos = 0;
        this.count = 0;
        this.port.onmessage = (e) => {
            const interleaved = e.data;
            if (!interleaved || !interleaved.length) return;
            const frames = (interleaved.length / 2) | 0;
            const maxFrames = (sampleRate * 0.28) | 0;
            if (this.count + frames > maxFrames) {
                const drop = (this.count + frames) - ((sampleRate * 0.14) | 0);
                if (drop > 0 && drop <= this.count) {
                    this.readPos = (this.readPos + drop) % this.cap;
                    this.count -= drop;
                } else if (drop > this.count) {
                    this.readPos = this.writePos;
                    this.count = 0;
                }
            }
            for (let i = 0; i < frames; i++) {
                if (this.count >= this.cap) {
                    this.readPos = (this.readPos + 1) % this.cap;
                    this.count--;
                }
                this.bufL[this.writePos] = interleaved[i * 2];
                this.bufR[this.writePos] = interleaved[i * 2 + 1];
                this.writePos = (this.writePos + 1) % this.cap;
                this.count++;
            }
        };
    }

    process(_inputs, outputs) {
        const out = outputs[0];
        if (!out || out.length === 0) return true;
        const outL = out[0];
        const outR = out.length > 1 ? out[1] : out[0];
        const n = outL.length;
        for (let i = 0; i < n; i++) {
            if (this.count > 0) {
                outL[i] = this.bufL[this.readPos];
                outR[i] = this.bufR[this.readPos];
                this.readPos = (this.readPos + 1) % this.cap;
                this.count--;
            } else {
                outL[i] = 0.0;
                outR[i] = 0.0;
            }
        }
        return true;
    }
}
registerProcessor('tekksdr-audio-proc', TekkSdrAudioProcessor);
`;

export async function js_audio_init() {
    if (audioState.ctx) {
        if (audioState.ctx.state === 'suspended') {
            try { await audioState.ctx.resume(); } catch (_) {}
        }
        return audioState.ctx.sampleRate;
    }
    if (audioState.starting) return audioState.sampleRate;
    audioState.starting = true;
    try {
        const AudioCtx = globalThis.AudioContext || globalThis.webkitAudioContext;
        if (!AudioCtx) throw new Error('WebAudio API is not supported in this browser.');
        const ctx = new AudioCtx({ latencyHint: 'interactive', sampleRate: 48000 });
        audioState.ctx = ctx;
        audioState.sampleRate = ctx.sampleRate || 48000;

        if (ctx.audioWorklet) {
            try {
                const blob = new Blob([WORKLET_CODE], { type: 'application/javascript' });
                const url = URL.createObjectURL(blob);
                await ctx.audioWorklet.addModule(url);
                URL.revokeObjectURL(url);
                const node = new AudioWorkletNode(ctx, 'tekksdr-audio-proc', {
                    numberOfInputs: 0,
                    numberOfOutputs: 1,
                    outputChannelCount: [2],
                });
                node.connect(ctx.destination);
                audioState.node = node;
                audioState.usingWorklet = true;
            } catch (e) {
                console.warn('[TekkSDR] AudioWorklet fallback to ScriptProcessor:', e);
            }
        }

        if (!audioState.node) {
            const proc = ctx.createScriptProcessor(2048, 0, 2);
            proc.onaudioprocess = (ev) => {
                const outL = ev.outputBuffer.getChannelData(0);
                const outR = ev.outputBuffer.getChannelData(1);
                let written = 0;
                while (written < outL.length && audioState.fallbackQueue.length > 0) {
                    const head = audioState.fallbackQueue[0];
                    const avail = ((head.length - audioState.fallbackReadOffset) / 2) | 0;
                    const take = Math.min(outL.length - written, avail);
                    for (let i = 0; i < take; i++) {
                        const base = audioState.fallbackReadOffset + i * 2;
                        outL[written + i] = head[base];
                        outR[written + i] = head[base + 1];
                    }
                    written += take;
                    audioState.fallbackReadOffset += take * 2;
                    audioState.queuedFrames = Math.max(0, audioState.queuedFrames - take);
                    if (audioState.fallbackReadOffset >= head.length) {
                        audioState.fallbackQueue.shift();
                        audioState.fallbackReadOffset = 0;
                    }
                }
                for (let i = written; i < outL.length; i++) {
                    outL[i] = 0.0;
                    outR[i] = 0.0;
                }
            };
            proc.connect(ctx.destination);
            audioState.node = proc;
            audioState.usingWorklet = false;
        }

        if (ctx.state === 'suspended') {
            try { await ctx.resume(); } catch (_) {}
        }
        return audioState.sampleRate;
    } finally {
        audioState.starting = false;
    }
}

export function js_audio_sample_rate() {
    return audioState.ctx ? audioState.ctx.sampleRate : 48000;
}

export function js_audio_state_label() {
    if (!audioState.ctx) return 'Idle';
    const mode = audioState.usingWorklet ? 'AudioWorklet' : 'ScriptProcessor';
    return `${audioState.ctx.state} (${mode})`;
}

export function js_audio_push_interleaved(samples) {
    if (!audioState.ctx || !audioState.node || !samples || samples.length === 0) return;
    if (audioState.ctx.state === 'suspended') {
        audioState.ctx.resume().catch(() => {});
    }
    const copy = new Float32Array(samples);
    if (audioState.usingWorklet) {
        audioState.node.port.postMessage(copy, [copy.buffer]);
    } else {
        const frames = (copy.length / 2) | 0;
        const maxFrames = (audioState.sampleRate * 0.25) | 0;
        if (audioState.queuedFrames + frames > maxFrames) {
            audioState.fallbackQueue.length = 0;
            audioState.fallbackReadOffset = 0;
            audioState.queuedFrames = 0;
        }
        audioState.fallbackQueue.push(copy);
        audioState.queuedFrames += frames;
    }
}

// ---------------- WebUSB ----------------

export function js_webusb_supported() {
    return Boolean(globalThis.navigator && globalThis.navigator.usb);
}

function registerUsbDevice(dev) {
    for (const [id, existing] of usbDevices.entries()) {
        if (existing === dev) {
            return {
                id,
                vendorId: dev.vendorId,
                productId: dev.productId,
                productName: dev.productName || 'USB SDR Device',
                manufacturerName: dev.manufacturerName || '',
                serialNumber: dev.serialNumber || '',
            };
        }
    }
    const id = nextUsbId++;
    usbDevices.set(id, dev);
    return {
        id,
        vendorId: dev.vendorId,
        productId: dev.productId,
        productName: dev.productName || 'USB SDR Device',
        manufacturerName: dev.manufacturerName || '',
        serialNumber: dev.serialNumber || '',
    };
}

export async function js_webusb_list_paired() {
    if (!js_webusb_supported()) return JSON.stringify([]);
    const devs = await navigator.usb.getDevices();
    const list = devs.map(registerUsbDevice);
    console.info('[TekkSDR WebUSB] Authorized USB devices:', list);
    return JSON.stringify(list);
}

export async function js_webusb_request_device(filtersJson) {
    if (!js_webusb_supported()) {
        throw new Error('WebUSB is not available in this browser (use Chromium/Chrome/Edge over HTTPS or localhost).');
    }
    const filters = JSON.parse(filtersJson);
    console.info('[TekkSDR WebUSB] Requesting USB device with filters:', filters);
    const dev = await navigator.usb.requestDevice({ filters });
    const info = registerUsbDevice(dev);
    console.info('[TekkSDR WebUSB] Paired device:', info);
    return JSON.stringify(info);
}

export async function js_webusb_open_and_claim(devId, configValue, preferredInterface, altSetting) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device handle not found. Pair the device first.');
    if (!dev.opened) {
        await dev.open();
    }
    if (!dev.configuration || (configValue > 0 && dev.configuration.configurationValue !== configValue)) {
        const cfgVal = configValue > 0 ? configValue : (dev.configurations[0]?.configurationValue || 1);
        await dev.selectConfiguration(cfgVal);
    }

    let ifaceNum = preferredInterface;
    let bulkInEp = 1;
    let bulkOutEp = 2;

    if (dev.configuration) {
        if (preferredInterface === 255) {
            for (const iface of dev.configuration.interfaces) {
                const alt = iface.alternates[0];
                if (!alt) continue;
                const hasIn = alt.endpoints.some((e) => e.type === 'bulk' && e.direction === 'in');
                const hasOut = alt.endpoints.some((e) => e.type === 'bulk' && e.direction === 'out');
                if (alt.interfaceClass === 0xff && hasIn && hasOut) {
                    ifaceNum = iface.interfaceNumber;
                    break;
                }
            }
            if (ifaceNum === 255 && dev.configuration.interfaces.length > 0) {
                ifaceNum = dev.configuration.interfaces[0].interfaceNumber;
            }
        }

        try {
            await dev.claimInterface(ifaceNum);
        } catch (err) {
            throw new Error(
                `Unable to claim USB interface ${ifaceNum}: ${err.message || err}. ` +
                `On Linux, ensure udev rules grant user access and kernel DVB driver is unloaded (sudo rmmod dvb_usb_rtl28xxu).`
            );
        }

        if (altSetting >= 0) {
            try { await dev.selectAlternateInterface(ifaceNum, altSetting); } catch (_) {}
        }

        const claimed = dev.configuration.interfaces.find((i) => i.interfaceNumber === ifaceNum);
        const activeAlt = claimed?.alternate || claimed?.alternates?.[0];
        if (activeAlt && activeAlt.endpoints) {
            const epIn = activeAlt.endpoints.find((e) => e.type === 'bulk' && e.direction === 'in');
            const epOut = activeAlt.endpoints.find((e) => e.type === 'bulk' && e.direction === 'out');
            if (epIn) bulkInEp = epIn.endpointNumber;
            if (epOut) bulkOutEp = epOut.endpointNumber;
        }
    }

    return JSON.stringify({ interfaceNumber: ifaceNum, bulkInEp, bulkOutEp });
}

export async function js_webusb_control_in(devId, requestType, recipient, request, value, index, length) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await dev.controlTransferIn({ requestType, recipient, request, value, index }, length);
    if (res.status !== 'ok') {
        throw new Error(`USB controlTransferIn failed with status: ${res.status}`);
    }
    return new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength);
}

export async function js_webusb_control_out(devId, requestType, recipient, request, value, index, data) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await dev.controlTransferOut({ requestType, recipient, request, value, index }, data);
    if (res.status !== 'ok') {
        throw new Error(`USB controlTransferOut failed with status: ${res.status}`);
    }
}

export async function js_webusb_bulk_in(devId, endpointNumber, length) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await dev.transferIn(endpointNumber, length);
    if (res.status === 'stall') {
        await dev.clearHalt('in', endpointNumber);
        return new Uint8Array(0);
    }
    if (res.status !== 'ok' || !res.data) {
        throw new Error(`USB transferIn failed: ${res.status}`);
    }
    return new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength);
}

export async function js_webusb_bulk_out(devId, endpointNumber, data) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await dev.transferOut(endpointNumber, data);
    if (res.status === 'stall') {
        await dev.clearHalt('out', endpointNumber);
        return;
    }
    if (res.status !== 'ok') {
        throw new Error(`USB transferOut failed: ${res.status}`);
    }
}

export function js_webusb_start_bulk_stream(devId, endpointNumber, transferSize, numUrbs, onChunk, onError) {
    js_webusb_stop_bulk_stream(devId);
    const dev = usbDevices.get(devId);
    if (!dev) {
        onError('USB device disconnected');
        return;
    }
    const state = { active: true };
    usbStreams.set(devId, state);

    const pumpOneUrb = async () => {
        while (state.active && dev.opened) {
            try {
                const res = await dev.transferIn(endpointNumber, transferSize);
                if (!state.active) break;
                if (res.status === 'stall') {
                    await dev.clearHalt('in', endpointNumber);
                    continue;
                }
                if (res.status === 'ok' && res.data && res.data.byteLength > 0) {
                    onChunk(new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength));
                }
            } catch (err) {
                if (state.active) {
                    state.active = false;
                    onError(String(err?.message || err));
                }
                break;
            }
        }
    };

    const count = Math.max(1, Math.min(numUrbs | 0, 12));
    for (let i = 0; i < count; i++) {
        pumpOneUrb();
    }
}

export function js_webusb_stop_bulk_stream(devId) {
    const st = usbStreams.get(devId);
    if (st) {
        st.active = false;
        usbStreams.delete(devId);
    }
}

export async function js_webusb_close(devId) {
    js_webusb_stop_bulk_stream(devId);
    const dev = usbDevices.get(devId);
    if (!dev) return;
    try {
        if (dev.opened) await dev.close();
    } catch (_) {}
}

export async function js_webusb_disconnect(devId) {
    js_webusb_stop_bulk_stream(devId);
    const dev = usbDevices.get(devId);
    usbDevices.delete(devId);
    if (!dev) return;
    try {
        if (dev.opened) await dev.close();
    } catch (_) {}
    try {
        if (typeof dev.forget === 'function') {
            await dev.forget();
        }
    } catch (_) {}
    console.info('[TekkSDR WebUSB] Disconnected USB device id=' + devId);
}

// ---------------- Network (Direct Sockets TCPSocket + WebSocket + Local Gateway) ----------------

export function js_direct_sockets_supported() {
    return typeof globalThis.TCPSocket === 'function';
}

export function js_is_loopback_host() {
    if (typeof location === 'undefined') return false;
    const h = location.hostname || '';
    return h === '127.0.0.1' || h === 'localhost' || h === '[::1]';
}

function openWebSocketPromise(wsUrl, id, onChunk, onClose) {
    return new Promise((resolve, reject) => {
        let settled = false;
        let ws;
        try {
            ws = new WebSocket(wsUrl);
        } catch (e) {
            reject(new Error(`Invalid WebSocket URL (${wsUrl}): ${e.message || e}`));
            return;
        }
        ws.binaryType = 'arraybuffer';
        const entry = { kind: 'ws', ws, closed: false };
        netConns.set(id, entry);

        ws.onopen = () => {
            settled = true;
            console.info('[TekkSDR Net] Connected via WebSocket:', wsUrl);
            resolve({ id, transport: `WebSocket (${wsUrl})` });
        };
        ws.onmessage = (ev) => {
            if (entry.closed) return;
            if (ev.data instanceof ArrayBuffer) {
                if (ev.data.byteLength > 0) onChunk(new Uint8Array(ev.data));
            } else if (typeof ev.data === 'string') {
                const enc = new TextEncoder().encode(ev.data);
                if (enc.byteLength > 0) onChunk(enc);
            }
        };
        ws.onerror = () => {
            if (!settled) {
                settled = true;
                netConns.delete(id);
                reject(new Error(`WebSocket connection to ${wsUrl} failed.`));
            }
        };
        ws.onclose = (ev) => {
            netConns.delete(id);
            if (!settled) {
                settled = true;
                reject(new Error(`Connection closed during handshake (${wsUrl}, code ${ev.code})`));
            } else if (!entry.closed) {
                onClose(ev.reason ? `${ev.reason} (code ${ev.code})` : `Disconnected (code ${ev.code})`);
            }
        };
    });
}

export async function js_net_connect(mode, host, port, path, onChunk, onClose) {
    const id = nextNetId++;
    const cleanHost = (host || '127.0.0.1').trim();
    const locScheme = location.protocol === 'https:' ? 'wss' : 'ws';

    // Embedded webview fallback when host Electron `<webview>` auto-cancels WebUSB picker (<80ms)
    if (mode === 'rtlsdr_ws') {
        const wsUrl = `${locScheme}://${location.host}/ws/rtlsdr`;
        const info = await openWebSocketPromise(wsUrl, id, onChunk, onClose);
        info.transport = 'Local USB Bridge (/ws/rtlsdr)';
        return JSON.stringify(info);
    }

    // Dedicated USRP / UHD WebSocket stream endpoint (`/ws/usrp` on serving host or explicit ws:// URL)
    if (mode === 'usrp_ws') {
        let wsUrl;
        if (cleanHost.startsWith('ws://') || cleanHost.startsWith('wss://')) {
            wsUrl = cleanHost;
        } else if (path && (path.startsWith('ws://') || path.startsWith('wss://'))) {
            wsUrl = path;
        } else {
            wsUrl = `${locScheme}://${location.host}/ws/usrp`;
        }
        const info = await openWebSocketPromise(wsUrl, id, onChunk, onClose);
        return JSON.stringify(info);
    }

    const tryDirectTcp = (mode === 'tcp') || (mode === 'auto' && js_direct_sockets_supported());
    if (tryDirectTcp) {
        try {
            const sock = new globalThis.TCPSocket(cleanHost, port, { noDelay: true });
            const opened = await sock.opened;
            const reader = opened.readable.getReader();
            const writer = opened.writable.getWriter();
            const entry = { kind: 'tcp', sock, reader, writer, closed: false };
            netConns.set(id, entry);

            (async () => {
                try {
                    while (!entry.closed) {
                        const { value, done } = await reader.read();
                        if (done) break;
                        if (value && value.byteLength > 0) {
                            onChunk(value instanceof Uint8Array ? value : new Uint8Array(value));
                        }
                    }
                } catch (e) {
                    if (!entry.closed) onClose(String(e?.message || e));
                    return;
                }
                if (!entry.closed) onClose('TCP connection closed by remote host');
            })();

            return JSON.stringify({ id, transport: 'Direct TCP (IWA)' });
        } catch (err) {
            if (mode === 'tcp') {
                throw new Error(
                    `Direct Sockets TCPSocket(${cleanHost}:${port}) failed: ${err.message || err}.`
                );
            }
            console.info('[TekkSDR Net] Direct TCP unavailable, trying WebSocket:', err);
        }
    }

    // Build direct WebSocket URL
    let directWsUrl;
    if (cleanHost.startsWith('ws://') || cleanHost.startsWith('wss://')) {
        directWsUrl = cleanHost;
    } else {
        const scheme = (mode === 'wss' || (mode === 'auto' && location.protocol === 'https:' && cleanHost !== '127.0.0.1' && cleanHost !== 'localhost'))
            ? 'wss'
            : 'ws';
        const suffix = path && path.startsWith('/') ? path : (path ? `/${path}` : '');
        directWsUrl = `${scheme}://${cleanHost}:${port}${suffix}`;
    }

    try {
        const info = await openWebSocketPromise(directWsUrl, id, onChunk, onClose);
        return JSON.stringify(info);
    } catch (directErr) {
        // In `auto` mode, try the built-in `/ws/tcp` gateway on `location.host` if available
        if (mode === 'auto' && location.host && !cleanHost.startsWith('ws')) {
            const gwUrl = `${locScheme}://${location.host}/ws/tcp?host=${encodeURIComponent(cleanHost)}&port=${port}`;
            try {
                const gwInfo = await openWebSocketPromise(gwUrl, id, onChunk, onClose);
                gwInfo.transport = `WS Gateway (${cleanHost}:${port})`;
                return JSON.stringify(gwInfo);
            } catch (_) {}
        }
        throw new Error(
            `WebSocket connection to ${directWsUrl} failed. Ensure your SDR server is online and reachable.`
        );
    }
}

export async function js_net_send(connId, bytes) {
    const entry = netConns.get(connId);
    if (!entry || entry.closed) throw new Error('Network connection is closed');
    const copy = new Uint8Array(bytes);
    if (entry.kind === 'tcp') {
        await entry.writer.write(copy);
    } else if (entry.kind === 'ws') {
        if (entry.ws.readyState === WebSocket.OPEN) {
            entry.ws.send(copy);
        } else {
            throw new Error('WebSocket is not open');
        }
    }
}

export function js_net_close(connId) {
    const entry = netConns.get(connId);
    if (!entry) return;
    entry.closed = true;
    netConns.delete(connId);
    if (entry.kind === 'tcp') {
        try { entry.reader.cancel().catch(() => {}); } catch (_) {}
        try { entry.writer.close().catch(() => {}); } catch (_) {}
        try { entry.sock.close().catch(() => {}); } catch (_) {}
    } else if (entry.kind === 'ws') {
        try { entry.ws.close(); } catch (_) {}
    }
}

// ---------------- Utilities ----------------

export function js_download_file(filename, mimeType, bytes) {
    const copy = new Uint8Array(bytes);
    const blob = new Blob([copy], { type: mimeType });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
}

export function js_timestamp_tag() {
    const d = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    return `${pad(d.getHours())}-${pad(d.getMinutes())}-${pad(d.getSeconds())}_${pad(d.getDate())}-${pad(d.getMonth() + 1)}-${d.getFullYear()}`;
}

// ---------------- Approximate Geolocation & Local RF Context ----------------

const TZ_FALLBACKS = {
    'Europe/Bratislava': { city: 'Bratislava', countryCode: 'SK', continentCode: 'EU', latitude: 48.1486, longitude: 17.1077 },
    'Europe/Prague': { city: 'Prague', countryCode: 'CZ', continentCode: 'EU', latitude: 50.0755, longitude: 14.4378 },
    'Europe/Vienna': { city: 'Vienna', countryCode: 'AT', continentCode: 'EU', latitude: 48.2082, longitude: 16.3738 },
    'Europe/Budapest': { city: 'Budapest', countryCode: 'HU', continentCode: 'EU', latitude: 47.4979, longitude: 19.0402 },
    'Europe/Warsaw': { city: 'Warsaw', countryCode: 'PL', continentCode: 'EU', latitude: 52.2297, longitude: 21.0122 },
    'Europe/Berlin': { city: 'Berlin', countryCode: 'DE', continentCode: 'EU', latitude: 52.5200, longitude: 13.4050 },
    'Europe/Zurich': { city: 'Zurich', countryCode: 'CH', continentCode: 'EU', latitude: 47.3769, longitude: 8.5417 },
    'Europe/London': { city: 'London', countryCode: 'GB', continentCode: 'EU', latitude: 51.5074, longitude: -0.1278 },
    'Europe/Paris': { city: 'Paris', countryCode: 'FR', continentCode: 'EU', latitude: 48.8566, longitude: 2.3522 },
    'America/New_York': { city: 'New York', countryCode: 'US', continentCode: 'NA', latitude: 40.7128, longitude: -74.0060 },
    'America/Chicago': { city: 'Chicago', countryCode: 'US', continentCode: 'NA', latitude: 41.8781, longitude: -87.6298 },
    'America/Los_Angeles': { city: 'Los Angeles', countryCode: 'US', continentCode: 'NA', latitude: 34.0522, longitude: -118.2437 },
    'America/Toronto': { city: 'Toronto', countryCode: 'CA', continentCode: 'NA', latitude: 43.6532, longitude: -79.3832 },
    'Asia/Tokyo': { city: 'Tokyo', countryCode: 'JP', continentCode: 'AS', latitude: 35.6762, longitude: 139.6503 },
    'Australia/Sydney': { city: 'Sydney', countryCode: 'AU', continentCode: 'OC', latitude: -33.8688, longitude: 151.2093 },
};

let cachedAirportCsvText = null;

async function fetchWithTimeout(url, opts = {}, timeoutMs = 4200) {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), timeoutMs);
    try {
        return await fetch(url, { ...opts, signal: ctrl.signal });
    } finally {
        clearTimeout(timer);
    }
}

function haversineKmJs(lat1, lon1, lat2, lon2) {
    const toRad = (d) => (d * Math.PI) / 180.0;
    const dLat = toRad(lat2 - lat1);
    const dLon = toRad(lon2 - lon1);
    const a = Math.sin(dLat / 2) ** 2 + Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLon / 2) ** 2;
    return 12742.0 * Math.atan2(Math.sqrt(a), Math.sqrt(Math.max(0, 1 - a)));
}

async function detectApproxGeo() {
    // 1. geojs.io (CORS *, fast, UTF-8 city names)
    try {
        const r = await fetchWithTimeout('https://get.geojs.io/v1/ip/geo.json', {}, 3500);
        if (r.ok) {
            const j = await r.json();
            const lat = parseFloat(j.latitude);
            const lon = parseFloat(j.longitude);
            if (!Number.isNaN(lat) && !Number.isNaN(lon)) {
                return {
                    city: j.city || '',
                    region: j.region || '',
                    countryCode: j.country_code || '',
                    continentCode: j.continent_code || '',
                    latitude: lat,
                    longitude: lon,
                };
            }
        }
    } catch (_) {}

    // 2. ipwho.is (CORS *)
    try {
        const r = await fetchWithTimeout('https://ipwho.is/', {}, 3500);
        if (r.ok) {
            const j = await r.json();
            if (j && j.success !== false && typeof j.latitude === 'number' && typeof j.longitude === 'number') {
                return {
                    city: j.city || '',
                    region: j.region || '',
                    countryCode: j.country_code || '',
                    continentCode: j.continent_code || '',
                    latitude: j.latitude,
                    longitude: j.longitude,
                };
            }
        }
    } catch (_) {}

    // 3. ipapi.co (CORS *)
    try {
        const r = await fetchWithTimeout('https://ipapi.co/json/', {}, 3500);
        if (r.ok) {
            const j = await r.json();
            const lat = parseFloat(j.latitude);
            const lon = parseFloat(j.longitude);
            if (!Number.isNaN(lat) && !Number.isNaN(lon)) {
                return {
                    city: j.city || '',
                    region: j.region || '',
                    countryCode: j.country_code || '',
                    continentCode: j.continent_code || '',
                    latitude: lat,
                    longitude: lon,
                };
            }
        }
    } catch (_) {}

    // 4. Timezone offline fallback
    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || '';
    if (TZ_FALLBACKS[tz]) {
        return { region: '', ...TZ_FALLBACKS[tz] };
    }
    return {
        city: 'Central Europe',
        region: '',
        countryCode: 'SK',
        continentCode: 'EU',
        latitude: 48.7386,
        longitude: 19.1477,
    };
}

async function fetchNearbyAirportsAndOsmFm(lat, lon) {
    const airports = [];
    const osmFm = [];
    try {
        const q = `[out:json][timeout:5];(nwr["aeroway"="aerodrome"]["icao"](around:130000,${lat.toFixed(4)},${lon.toFixed(4)});nwr["communication:radio"="fm"](around:80000,${lat.toFixed(4)},${lon.toFixed(4)});nwr["radio:fm"="yes"](around:80000,${lat.toFixed(4)},${lon.toFixed(4)}););out tags center 80;`;
        const r = await fetchWithTimeout(
            'https://overpass-api.de/api/interpreter',
            {
                method: 'POST',
                headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
                body: 'data=' + encodeURIComponent(q),
            },
            5000
        );
        if (!r.ok) return { airports, osmFm };
        const data = await r.json();
        const rawAerodromes = [];
        for (const el of data.elements || []) {
            const tags = el.tags || {};
            const elLat = el.lat ?? el.center?.lat;
            const elLon = el.lon ?? el.center?.lon;
            if (tags.icao && typeof elLat === 'number' && typeof elLon === 'number') {
                const icao = String(tags.icao).trim().toUpperCase();
                if (/^[A-Z0-9]{4}$/.test(icao)) {
                    rawAerodromes.push({
                        icao,
                        name: tags['name:en'] || tags.name || icao,
                        dist: haversineKmJs(lat, lon, elLat, elLon),
                    });
                }
            }
            const rawFreq = tags['communication:frequency'] || tags['radio:frequency'] || tags.frequency;
            if (rawFreq) {
                const parts = String(rawFreq).split(/[;,/]/);
                for (const part of parts) {
                    const m = part.match(/\b(7[6-9]|8\d|9\d|10[0-8])(?:[.,](\d{1,3}))?\b/);
                    if (m) {
                        const mhz = parseFloat(m[1] + '.' + (m[2] || '0'));
                        if (mhz >= 76.0 && mhz <= 108.0) {
                            osmFm.push({
                                name: tags['communication:radio:name'] || tags.operator || tags.name || `FM ${mhz.toFixed(1)}`,
                                frequencyMhz: mhz,
                            });
                        }
                    }
                }
            }
        }

        rawAerodromes.sort((a, b) => a.dist - b.dist);
        const topAerodromes = [];
        const seenIcao = new Set();
        for (const a of rawAerodromes) {
            if (!seenIcao.has(a.icao)) {
                seenIcao.add(a.icao);
                topAerodromes.push(a);
                if (topAerodromes.length >= 8) break;
            }
        }
        if (topAerodromes.length === 0) return { airports, osmFm: osmFm.slice(0, 20) };

        if (!cachedAirportCsvText) {
            const csvResp = await fetchWithTimeout(
                'https://davidmegginson.github.io/ourairports-data/airport-frequencies.csv',
                {},
                4800
            );
            if (csvResp.ok) {
                cachedAirportCsvText = await csvResp.text();
            }
        }

        if (cachedAirportCsvText) {
            const byIcao = new Map(topAerodromes.map((a) => [a.icao, a]));
            const wantedTypes = new Set([
                'TWR', 'APP', 'DEP', 'ATIS', 'INFO', 'AFIS', 'CTAF',
                'GND', 'CLD', 'UNIC', 'RAD', 'CNTR', 'FSS',
            ]);
            const lines = cachedAirportCsvText.split('\n');
            for (let i = 1; i < lines.length; i++) {
                const line = lines[i];
                if (!line) continue;
                const q1 = line.indexOf('"');
                if (q1 < 0) continue;
                const q2 = line.indexOf('"', q1 + 1);
                if (q2 < 0) continue;
                const ident = line.slice(q1 + 1, q2);
                const meta = byIcao.get(ident);
                if (!meta) continue;

                const parts = line.match(/(".*?"|[^",\r]+)(?=\s*,|\s*$)/g);
                if (!parts || parts.length < 6) continue;
                const strip = (s) => s.replace(/^"|"$/g, '').trim();
                const ftype = strip(parts[3]).toUpperCase();
                const desc = strip(parts[4]);
                const mhz = parseFloat(strip(parts[5]));
                if (wantedTypes.has(ftype) && mhz >= 118.0 && mhz <= 137.0) {
                    airports.push({
                        icao: ident,
                        airportName: meta.name,
                        freqType: ftype,
                        description: desc,
                        frequencyMhz: mhz,
                        distanceKm: meta.dist,
                    });
                }
            }
            const typeRank = {
                TWR: 0, INFO: 1, AFIS: 1, CTAF: 1, APP: 2, DEP: 3,
                RAD: 3, CNTR: 3, ATIS: 4, GND: 5, CLD: 6, UNIC: 7, FSS: 8,
            };
            airports.sort(
                (a, b) =>
                    a.distanceKm - b.distanceKm ||
                    (typeRank[a.freqType] ?? 9) - (typeRank[b.freqType] ?? 9)
            );
        }
    } catch (_) {}
    return { airports: airports.slice(0, 16), osmFm: osmFm.slice(0, 20) };
}

async function fetchNearbyRepeaters(lat, lon) {
    try {
        const r = await fetchWithTimeout(`./api/repeaters?lat=${lat.toFixed(4)}&lon=${lon.toFixed(4)}`, {}, 6500);
        if (r.ok) {
            const j = await r.json();
            if (Array.isArray(j)) return j;
        }
    } catch (_) {}
    return [];
}

export async function js_fetch_local_rf_context() {
    const geo = await detectApproxGeo();
    const [apRes, repRes] = await Promise.allSettled([
        fetchNearbyAirportsAndOsmFm(geo.latitude, geo.longitude),
        fetchNearbyRepeaters(geo.latitude, geo.longitude),
    ]);
    const apData = apRes.status === 'fulfilled' ? apRes.value : { airports: [], osmFm: [] };
    const repeaters = repRes.status === 'fulfilled' ? repRes.value : [];

    const payload = {
        ...geo,
        nearbyAirports: apData.airports,
        nearbyRepeaters: repeaters,
        osmFmStations: apData.osmFm,
    };
    console.info('[TekkSDR Geo] Resolved visitor location & local frequencies:', payload);
    return JSON.stringify(payload);
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        pub async fn js_audio_init() -> Result<JsValue, JsValue>;
        pub fn js_audio_sample_rate() -> f32;
        pub fn js_audio_state_label() -> String;
        pub fn js_audio_push_interleaved(samples: &[f32]);

        pub fn js_webusb_supported() -> bool;
        pub fn js_is_loopback_host() -> bool;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_list_paired() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_request_device(filters_json: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_open_and_claim(
            dev_id: u32,
            config_value: u8,
            preferred_interface: u8,
            alt_setting: i32,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_control_in(
            dev_id: u32,
            request_type: &str,
            recipient: &str,
            request: u8,
            value: u16,
            index: u16,
            length: u16,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_control_out(
            dev_id: u32,
            request_type: &str,
            recipient: &str,
            request: u8,
            value: u16,
            index: u16,
            data: &[u8],
        ) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_bulk_in(
            dev_id: u32,
            endpoint_number: u8,
            length: u32,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_bulk_out(
            dev_id: u32,
            endpoint_number: u8,
            data: &[u8],
        ) -> Result<(), JsValue>;
        pub fn js_webusb_start_bulk_stream(
            dev_id: u32,
            endpoint_number: u8,
            transfer_size: u32,
            num_urbs: u32,
            on_chunk: &js_sys::Function,
            on_error: &js_sys::Function,
        );
        pub fn js_webusb_stop_bulk_stream(dev_id: u32);
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_close(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_disconnect(dev_id: u32) -> Result<(), JsValue>;

        pub fn js_direct_sockets_supported() -> bool;
        #[wasm_bindgen(catch)]
        pub async fn js_net_connect(
            mode: &str,
            host: &str,
            port: u16,
            path: &str,
            on_chunk: &js_sys::Function,
            on_close: &js_sys::Function,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_net_send(conn_id: u32, bytes: &[u8]) -> Result<(), JsValue>;
        pub fn js_net_close(conn_id: u32);

        pub fn js_download_file(filename: &str, mime_type: &str, bytes: &[u8]);
        pub fn js_timestamp_tag() -> String;
        #[wasm_bindgen(catch)]
        pub async fn js_fetch_local_rf_context() -> Result<JsValue, JsValue>;
    }

    pub fn format_js_err(e: JsValue) -> String {
        e.as_string()
            .or_else(|| {
                js_sys::Reflect::get(&e, &JsValue::from_str("message"))
                    .ok()
                    .and_then(|v| v.as_string())
            })
            .unwrap_or_else(|| format!("{e:?}"))
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm_imp::*;

#[cfg(not(target_arch = "wasm32"))]
mod native_stub {
    pub fn js_audio_sample_rate() -> f32 {
        48_000.0
    }
    pub fn js_audio_state_label() -> String {
        "Native Stub".to_string()
    }
    pub fn js_audio_push_interleaved(_samples: &[f32]) {}
    pub fn js_webusb_supported() -> bool {
        false
    }
    pub fn js_is_loopback_host() -> bool {
        false
    }
    pub fn js_direct_sockets_supported() -> bool {
        false
    }
    pub fn js_download_file(_filename: &str, _mime_type: &str, _bytes: &[u8]) {}
    pub fn js_timestamp_tag() -> String {
        "00-00-00_01-01-2026".to_string()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_stub::*;
