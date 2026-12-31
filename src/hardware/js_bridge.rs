//! Browser capability bindings for WebAudio (AudioWorklet), WebUSB,
//! Chrome Local Network Access + WebSocket IQ streaming, structured diagnostic logging,
//! and WAV / log file downloads.

#[cfg(target_arch = "wasm32")]
mod wasm_imp {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
const usbDevices = new Map();
const usbStreams = new Map();
const usbStreamOwners = new Set();
const usbProbeLocks = new Map();
let nextUsbId = 1;
let usbHotplugBound = false;
let usbHotplugDirty = false;
let usbVerboseTrace = true;
let usbRapidBurstCount = 0;
let usbRapidBurstLastReq = -1;
const RSP_KNOWN_SERIALS_KEY = 'tekksdr_known_rsp_serials_v1';

const USER_AGENT_STR = typeof navigator !== 'undefined' ? (navigator.userAgent || '') : '';
const IS_ANDROID = /\bAndroid\b/i.test(USER_AGENT_STR);
const IS_ANDROID_WEBVIEW =
    IS_ANDROID && (/;\s*wv\)/i.test(USER_AGENT_STR) || /\b(?:FBAN|FBAV|Instagram|Telegram|Line\/|Twitter|MicroMessenger)\b/i.test(USER_AGENT_STR));
// Android USB OTG host stack (`UsbRequest` / `usbfs`) enforces or performs best at 16 KB (divisible by 4096, 1024, 512, 4, 2)
const ANDROID_MAX_BULK_URB_BYTES = 16384;

const netConns = new Map();
let nextNetId = 1;

let wasmLogHook = null;
const earlyLogQueue = [];

function hex16(v) {
    return '0x' + ((v >>> 0) & 0xffff).toString(16).padStart(4, '0');
}
function hex8(v) {
    return '0x' + ((v >>> 0) & 0xff).toString(16).padStart(2, '0');
}
function describeUsbDev(dev) {
    if (!dev) return 'null';
    const vid = ((dev.vendorId >>> 0) & 0xffff).toString(16).padStart(4, '0');
    const pid = ((dev.productId >>> 0) & 0xffff).toString(16).padStart(4, '0');
    const sn = dev.serialNumber ? ` SN=${dev.serialNumber}` : '';
    const name = dev.productName ? ` "${dev.productName}"` : '';
    return `${vid}:${pid}${name}${sn}`;
}

function maybeForwardDevServerLog(level, subsystem, message) {
    if (level !== 'ERR' && level !== 'WRN') return;
    try {
        const host = typeof location !== 'undefined' ? (location.hostname || '') : '';
        if (host !== 'localhost' && host !== '127.0.0.1' && !host.endsWith('.localhost')) return;
        const payload = JSON.stringify({ level, subsystem, message, ts: Date.now() });
        if (navigator?.sendBeacon) {
            navigator.sendBeacon('./api/client-log', new Blob([payload], { type: 'application/json' }));
        }
    } catch (_) {}
}

export function js_console_mirror(level, subsystem, message) {
    const tag = `[TekkSDR ${subsystem}] ${message}`;
    if (level === 'ERR') console.error(tag);
    else if (level === 'WRN') console.warn(tag);
    else if (level === 'INF') console.info(tag);
    else console.debug(tag);
    maybeForwardDevServerLog(level, subsystem, message);
}

function tekksdrLog(level, subsystem, message) {
    js_console_mirror(level, subsystem, message);
    if (wasmLogHook) {
        try {
            wasmLogHook(level, subsystem, message);
        } catch (_) {}
    } else {
        if (earlyLogQueue.length < 256) {
            earlyLogQueue.push([level, subsystem, message]);
        }
    }
}
globalThis.__tekksdr_js_log = tekksdrLog;

export function js_register_log_hook(fn) {
    wasmLogHook = fn;
    while (earlyLogQueue.length > 0) {
        const [lvl, sub, msg] = earlyLogQueue.shift();
        try { wasmLogHook(lvl, sub, msg); } catch (_) {}
    }
}

export function js_set_usb_verbose_trace(enabled) {
    usbVerboseTrace = Boolean(enabled);
    tekksdrLog('INF', 'WebUSB', `Verbose USB control transfer tracing ${usbVerboseTrace ? 'enabled' : 'disabled'}`);
}

export function js_is_android() {
    return IS_ANDROID;
}

export function js_is_android_webview() {
    return IS_ANDROID_WEBVIEW;
}

export function js_open_in_android_chrome() {
    try {
        if (typeof location === 'undefined') return;
        const raw = location.href;
        const withoutScheme = raw.replace(/^https?:\/\//i, '');
        const scheme = location.protocol === 'http:' ? 'http' : 'https';
        location.href = `intent://${withoutScheme}#Intent;scheme=${scheme};package=com.android.chrome;end`;
    } catch (_) {}
}

export function js_env_summary() {
    const ua = typeof navigator !== 'undefined' ? (navigator.userAgent || 'unknown') : 'unknown';
    const url = typeof location !== 'undefined' ? (location.href || '') : '';
    const webusb = Boolean(globalThis.navigator && globalThis.navigator.usb);
    const webhid = Boolean(globalThis.navigator && globalThis.navigator.hid);
    return `url=${url} webusb=${webusb} webhid=${webhid} android=${IS_ANDROID} webview=${IS_ANDROID_WEBVIEW} ua="${ua}"`;
}

export function js_copy_to_clipboard(text) {
    try {
        if (globalThis.navigator?.clipboard?.writeText) {
            globalThis.navigator.clipboard.writeText(text).catch(() => {});
        }
    } catch (_) {}
}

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

function createAudioContextSafe() {
    const AudioCtx = globalThis.AudioContext || globalThis.webkitAudioContext;
    if (!AudioCtx) return null;
    try {
        return new AudioCtx({ latencyHint: 'interactive', sampleRate: 48000 });
    } catch (_) {
        try {
            return new AudioCtx({ latencyHint: 'interactive' });
        } catch (_) {
            return new AudioCtx();
        }
    }
}

let audioWanted = false;
globalThis.__tekksdr_on_user_gesture = () => {
    if (audioWanted && audioState.ctx && audioState.ctx.state === 'suspended') {
        audioState.ctx.resume().catch(() => {});
    }
};

export function js_audio_unlock_gesture() {
    audioWanted = true;
    try {
        if (!audioState.ctx) {
            const ctx = createAudioContextSafe();
            if (ctx) {
                audioState.ctx = ctx;
                audioState.sampleRate = ctx.sampleRate || 48000;
            }
        }
        if (audioState.ctx && audioState.ctx.state === 'suspended') {
            audioState.ctx.resume().catch(() => {});
        }
    } catch (e) {
        tekksdrLog('WRN', 'Audio', `Gesture audio unlock warning: ${e?.message || e}`);
    }
    js_audio_init().catch(() => {});
}

export async function js_audio_init() {
    audioWanted = true;
    if (audioState.ctx && audioState.node) {
        if (audioState.ctx.state === 'suspended') {
            try { await audioState.ctx.resume(); } catch (_) {}
        }
        return audioState.ctx.sampleRate;
    }
    if (audioState.starting) return audioState.sampleRate;
    audioState.starting = true;
    try {
        let ctx = audioState.ctx;
        if (!ctx) {
            ctx = createAudioContextSafe();
            if (!ctx) throw new Error('WebAudio API is not supported in this browser.');
            audioState.ctx = ctx;
            audioState.sampleRate = ctx.sampleRate || 48000;
        }
        if (ctx.state === 'suspended') {
            ctx.resume().catch(() => {});
        }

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
                tekksdrLog('WRN', 'Audio', `AudioWorklet fallback to ScriptProcessor: ${e?.message || e}`);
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
        tekksdrLog(
            'INF',
            'Audio',
            `Initialized WebAudio (${audioState.sampleRate} Hz, ${audioState.usingWorklet ? 'AudioWorklet' : 'ScriptProcessor'}, state=${ctx.state})`
        );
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

export function js_take_usb_hotplug_dirty() {
    const dirty = usbHotplugDirty;
    usbHotplugDirty = false;
    return dirty;
}

export function js_is_known_rsp_serial(serial) {
    if (!serial) return false;
    try {
        const raw = globalThis.localStorage?.getItem(RSP_KNOWN_SERIALS_KEY);
        if (!raw) return false;
        const arr = JSON.parse(raw);
        return Array.isArray(arr) && arr.includes(String(serial));
    } catch (_) {
        return false;
    }
}

export function js_mark_known_rsp_serial(serial) {
    if (!serial) return;
    try {
        const s = String(serial);
        const raw = globalThis.localStorage?.getItem(RSP_KNOWN_SERIALS_KEY);
        const arr = raw ? JSON.parse(raw) : [];
        const list = Array.isArray(arr) ? arr : [];
        if (!list.includes(s)) {
            list.push(s);
            globalThis.localStorage?.setItem(RSP_KNOWN_SERIALS_KEY, JSON.stringify(list.slice(-32)));
        }
    } catch (_) {}
}

function maybeRecordKnownRspDevice(dev) {
    if (!dev || !dev.serialNumber) return;
    if (dev.vendorId === 0x1df7 || (dev.vendorId === 0x16d0 && dev.productId === 0x158c)) {
        js_mark_known_rsp_serial(dev.serialNumber);
    }
}

function ensureUsbHotplugListeners() {
    if (usbHotplugBound || !js_webusb_supported()) return;
    usbHotplugBound = true;
    try {
        navigator.usb.addEventListener('connect', (ev) => {
            if (ev && ev.device) {
                const info = registerUsbDevice(ev.device);
                usbHotplugDirty = true;
                tekksdrLog('INF', 'WebUSB', `USB hotplug connect: id=${info.id} ${describeUsbDev(ev.device)}`);
            }
        });
        navigator.usb.addEventListener('disconnect', (ev) => {
            const dead = ev ? ev.device : null;
            usbHotplugDirty = true;
            for (const [id, existing] of usbDevices.entries()) {
                if (existing === dead) {
                    js_webusb_stop_bulk_stream(id);
                    usbDevices.delete(id);
                    tekksdrLog('WRN', 'WebUSB', `USB disconnect: evicted stale handle id=${id} (${describeUsbDev(dead)})`);
                }
            }
        });
    } catch (_) {}
}

function registerUsbDevice(dev) {
    ensureUsbHotplugListeners();
    maybeRecordKnownRspDevice(dev);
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
    ensureUsbHotplugListeners();
    const devs = await navigator.usb.getDevices();
    // Prune any cached USBDevice handles that disconnected or rebooted off the bus
    for (const [id, cached] of Array.from(usbDevices.entries())) {
        if (!devs.includes(cached)) {
            js_webusb_stop_bulk_stream(id);
            usbDevices.delete(id);
            tekksdrLog('DBG', 'WebUSB', `Pruned disconnected USB handle id=${id} (${describeUsbDev(cached)})`);
        }
    }
    const list = devs.map(registerUsbDevice);
    tekksdrLog(
        'INF',
        'WebUSB',
        `Enumerated ${list.length} authorized WebUSB device(s): ${list.map((d) => `#${d.id}=${d.vendorId.toString(16).padStart(4,'0')}:${d.productId.toString(16).padStart(4,'0')}${d.serialNumber ? '[' + d.serialNumber + ']' : ''}`).join(', ') || 'none'}`
    );
    return JSON.stringify(list);
}

export function js_webusb_request_device_promise(filtersJson) {
    if (!js_webusb_supported()) {
        const msg = IS_ANDROID_WEBVIEW
            ? 'WebUSB is disabled inside Android in-app WebViews. Tap "Open in Chrome" (or open sdr.om7tek.com/demo in Google Chrome) with a USB-C OTG adapter.'
            : IS_ANDROID
                ? 'WebUSB is not available in this Android browser. Open sdr.om7tek.com/demo in Google Chrome or Edge for Android over HTTPS with a USB-C OTG adapter.'
                : 'WebUSB is not available in this browser (use Chromium/Chrome/Edge over HTTPS or localhost).';
        return Promise.reject(new Error(msg));
    }
    ensureUsbHotplugListeners();
    let filters = [];
    try {
        filters = JSON.parse(filtersJson);
    } catch (e) {
        return Promise.reject(e);
    }
    const active = Boolean(globalThis.navigator?.userActivation?.isActive);
    tekksdrLog('INF', 'WebUSB', `Opening WebUSB device chooser (${filters.length} VID/PID filters, userActivation=${active}, android=${IS_ANDROID})...`);
    // Invoke navigator.usb.requestDevice synchronously with ZERO prior await so Android/Desktop user activation is never lost
    return navigator.usb.requestDevice({ filters }).then(
        (dev) => {
            const info = registerUsbDevice(dev);
            tekksdrLog('INF', 'WebUSB', `Paired USB device id=${info.id}: ${describeUsbDev(dev)}`);
            return JSON.stringify(info);
        },
        (err) => {
            tekksdrLog('WRN', 'WebUSB', `Device chooser closed/failed: ${err?.name || ''} ${err?.message || err}`);
            throw err;
        }
    );
}

export async function js_webusb_request_device(filtersJson) {
    return await js_webusb_request_device_promise(filtersJson);
}

export function js_webusb_set_stream_owner(devId, active) {
    if (active) {
        usbStreamOwners.add(devId);
    } else {
        usbStreamOwners.delete(devId);
    }
}

export function js_webusb_is_stream_owned(devId) {
    return usbStreamOwners.has(devId);
}

export async function js_webusb_acquire_stream_owner(devId) {
    const p = usbProbeLocks.get(devId);
    usbStreamOwners.add(devId);
    if (p) {
        tekksdrLog('DBG', 'WebUSB', `Waiting for passive probe on id=${devId} to finish before opening stream...`);
        try { await p; } catch (_) {}
    }
}

export function js_webusb_begin_probe(devId) {
    if (usbStreamOwners.has(devId) || usbStreams.has(devId) || usbProbeLocks.has(devId)) {
        return false;
    }
    const dev = usbDevices.get(devId);
    if (dev && dev.opened) {
        return false;
    }
    let releaseFn = null;
    const lockPromise = new Promise((resolve) => {
        releaseFn = resolve;
    });
    lockPromise._release = releaseFn;
    usbProbeLocks.set(devId, lockPromise);
    return true;
}

export async function js_webusb_end_probe(devId) {
    try {
        if (!usbStreams.has(devId)) {
            await js_webusb_close(devId);
        }
    } finally {
        const p = usbProbeLocks.get(devId);
        if (p && typeof p._release === 'function') {
            usbProbeLocks.delete(devId);
            p._release();
        }
    }
}

export async function js_webusb_open_and_claim(devId, configValue, preferredInterface, altSetting) {
    const dev = usbDevices.get(devId);
    if (!dev) {
        tekksdrLog('WRN', 'WebUSB', `open_and_claim(id=${devId}): handle not found in usbDevices map`);
        throw new Error('USB device disconnected (handle not found).');
    }
    const t0 = performance.now();
    if (!dev.opened) {
        let lastOpenErr = null;
        const maxAttempts = IS_ANDROID ? 3 : 1;
        for (let attempt = 1; attempt <= maxAttempts; attempt++) {
            try {
                await dev.open();
                lastOpenErr = null;
                break;
            } catch (err) {
                lastOpenErr = err;
                const msg = String(err?.message || err);
                const fatalDisconnect = msg.toLowerCase().includes('disconnected') || err?.name === 'NotFoundError';
                if (fatalDisconnect || attempt === maxAttempts) {
                    tekksdrLog('ERR', 'WebUSB', `dev.open() failed on id=${devId} (${describeUsbDev(dev)}): ${err?.name || ''} ${msg}`);
                    if (fatalDisconnect) {
                        usbDevices.delete(devId);
                    }
                    throw err;
                }
                tekksdrLog('WRN', 'WebUSB', `Android USB permission settling on id=${devId} (attempt ${attempt}/${maxAttempts}): ${msg}; retrying in 180 ms...`);
                await new Promise((r) => setTimeout(r, 180));
            }
        }
        if (lastOpenErr) throw lastOpenErr;
    }

    if (!dev.configuration || (configValue > 0 && dev.configuration.configurationValue !== configValue)) {
        const cfgVal = configValue > 0 ? configValue : (dev.configurations?.[0]?.configurationValue || 1);
        try {
            await dev.selectConfiguration(cfgVal);
        } catch (cfgErr) {
            // On many Android kernels (UsbDeviceConnection.setConfiguration), Configuration 1 is already
            // active from OS OTG enumeration and setConfiguration returns false even though claimInterface succeeds.
            if (dev.configuration || (dev.configurations && dev.configurations.length > 0)) {
                tekksdrLog(
                    'WRN',
                    'WebUSB',
                    `selectConfiguration(${cfgVal}) skipped on host (${cfgErr?.message || cfgErr}); proceeding with active USB configuration`
                );
            } else {
                throw cfgErr;
            }
        }
    }

    let activeCfg = dev.configuration || dev.configurations?.[0] || null;
    let ifaceNum = preferredInterface;
    let bulkInEp = 1;
    let bulkOutEp = 2;
    let isocInEp = 0;
    let isocPacketSize = 0;
    let chosenAlt = 0;

    if (activeCfg && activeCfg.interfaces) {
        if (preferredInterface === 255) {
            for (const iface of activeCfg.interfaces) {
                const alt = iface.alternates?.[0];
                if (!alt) continue;
                const hasIn = alt.endpoints?.some(
                    (e) => (e.type === 'bulk' || e.type === 'isochronous') && e.direction === 'in'
                );
                const hasOut = alt.endpoints?.some((e) => e.type === 'bulk' && e.direction === 'out');
                if (alt.interfaceClass === 0xff && (hasIn || hasOut)) {
                    ifaceNum = iface.interfaceNumber;
                    break;
                }
            }
            if (ifaceNum === 255 && activeCfg.interfaces.length > 0) {
                ifaceNum = activeCfg.interfaces[0].interfaceNumber;
            }
        }

        let claimed = activeCfg.interfaces.find((i) => i.interfaceNumber === ifaceNum);
        if (!claimed || !claimed.claimed) {
            try {
                await dev.claimInterface(ifaceNum);
            } catch (err) {
                // Fallback: on composite USB devices where interface 0 is claimed by OS audio/CDC/HID,
                // try claiming the first vendor-specific (0xFF) data interface if different from ifaceNum.
                const altVendorIface = activeCfg.interfaces.find((i) => {
                    if (i.interfaceNumber === ifaceNum) return false;
                    const a0 = i.alternates?.[0];
                    return a0 && a0.interfaceClass === 0xff && a0.endpoints?.some((e) => e.direction === 'in');
                });
                if (altVendorIface) {
                    try {
                        await dev.claimInterface(altVendorIface.interfaceNumber);
                        ifaceNum = altVendorIface.interfaceNumber;
                        tekksdrLog('INF', 'WebUSB', `Claimed fallback vendor interface ${ifaceNum} on composite USB device`);
                    } catch (_) {
                        altVendorIface.claimed = false;
                    }
                }
                activeCfg = dev.configuration || activeCfg;
                claimed = activeCfg.interfaces.find((i) => i.interfaceNumber === ifaceNum);
                if (!claimed || !claimed.claimed) {
                    const hint = IS_ANDROID
                        ? 'Close any background Android SDR app (SDR Touch, RF Analyzer, RTL2832U driver) holding the USB OTG device, replug the USB-C OTG adapter, and tap Play.'
                        : 'Close any other browser tab or SDR app using this device, and on Linux ensure udev rules grant user access and kernel DVB/SDR drivers are unloaded.';
                    const detail = `Unable to claim USB interface ${ifaceNum}: ${err.message || err}. ${hint}`;
                    tekksdrLog('ERR', 'WebUSB', detail);
                    throw new Error(detail);
                }
            }
        }

        activeCfg = dev.configuration || activeCfg;
        claimed = activeCfg.interfaces.find((i) => i.interfaceNumber === ifaceNum) || claimed;

        if (altSetting === -2 && claimed && claimed.alternates) {
            const bulkAlt = claimed.alternates.find(
                (a) => a.endpoints && a.endpoints.some((e) => e.type === 'bulk' && e.direction === 'in')
            );
            if (bulkAlt) {
                try {
                    await dev.selectAlternateInterface(ifaceNum, bulkAlt.alternateSetting);
                    chosenAlt = bulkAlt.alternateSetting;
                } catch (e) {
                    tekksdrLog('WRN', 'WebUSB', `selectAlternateInterface(${ifaceNum}, ${bulkAlt.alternateSetting}) warning: ${e?.message || e}`);
                }
            }
        } else if (altSetting === -3 && claimed && claimed.alternates) {
            const isocAlt = claimed.alternates.find(
                (a) => a.endpoints && a.endpoints.some((e) => e.type === 'isochronous' && e.direction === 'in')
            );
            if (isocAlt) {
                try {
                    await dev.selectAlternateInterface(ifaceNum, isocAlt.alternateSetting);
                    chosenAlt = isocAlt.alternateSetting;
                } catch (e) {
                    tekksdrLog('WRN', 'WebUSB', `selectAlternateInterface(${ifaceNum}, ${isocAlt.alternateSetting}) warning: ${e?.message || e}`);
                }
            }
        } else if (altSetting >= 0) {
            try {
                await dev.selectAlternateInterface(ifaceNum, altSetting);
                chosenAlt = altSetting;
            } catch (e) {
                tekksdrLog('WRN', 'WebUSB', `selectAlternateInterface(${ifaceNum}, ${altSetting}) warning: ${e?.message || e}`);
            }
        }

        activeCfg = dev.configuration || activeCfg;
        claimed = activeCfg.interfaces.find((i) => i.interfaceNumber === ifaceNum) || claimed;
        const activeAlt =
            claimed?.alternate ||
            claimed?.alternates?.find((a) => a.alternateSetting === chosenAlt) ||
            claimed?.alternates?.[0];
        if (activeAlt) {
            chosenAlt = activeAlt.alternateSetting ?? chosenAlt;
            if (activeAlt.endpoints) {
                const epIn = activeAlt.endpoints.find((e) => e.type === 'bulk' && e.direction === 'in');
                const epOut = activeAlt.endpoints.find((e) => e.type === 'bulk' && e.direction === 'out');
                const epIsoc = activeAlt.endpoints.find(
                    (e) => e.type === 'isochronous' && e.direction === 'in'
                );
                if (epIn) bulkInEp = epIn.endpointNumber;
                if (epOut) bulkOutEp = epOut.endpointNumber;
                if (epIsoc) {
                    isocInEp = epIsoc.endpointNumber;
                    isocPacketSize = epIsoc.packetSize || 3072;
                }
            }
        }
    }

    const dt = (performance.now() - t0).toFixed(1);
    tekksdrLog(
        'INF',
        'WebUSB',
        `Claimed id=${devId} (${describeUsbDev(dev)}) iface=${ifaceNum} alt=${chosenAlt} bulkIn=${bulkInEp} isocIn=${isocInEp}(${isocPacketSize}B) in ${dt} ms`
    );
    return JSON.stringify({ interfaceNumber: ifaceNum, bulkInEp, bulkOutEp, isocInEp, isocPacketSize });
}

function withUsbControlTimeout(promise, ms, label) {
    let timer = null;
    const timeout = new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(`${label} timed out after ${ms} ms`)), ms);
    });
    return Promise.race([promise, timeout]).finally(() => {
        if (timer) clearTimeout(timer);
    });
}

function shouldTraceUsbControl(request) {
    if (!usbVerboseTrace) return false;
    if (request === usbRapidBurstLastReq) {
        usbRapidBurstCount++;
        if (usbRapidBurstCount === 8) {
            tekksdrLog('DBG', 'WebUSB', `... throttling repeated control req=${hex8(request)} burst ...`);
        }
        return usbRapidBurstCount < 8;
    }
    usbRapidBurstLastReq = request;
    usbRapidBurstCount = 1;
    return true;
}

export async function js_webusb_control_in(devId, requestType, recipient, request, value, index, length) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const t0 = performance.now();
    try {
        const res = await withUsbControlTimeout(
            dev.controlTransferIn({ requestType, recipient, request, value, index }, length),
            2500,
            `USB controlTransferIn (req=${hex8(request)})`
        );
        const dt = (performance.now() - t0).toFixed(1);
        if (res.status !== 'ok') {
            tekksdrLog(
                'ERR',
                'WebUSB',
                `ctrlIn FAILED id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} len=${length} -> status=${res.status} (${dt} ms)`
            );
            throw new Error(`USB controlTransferIn failed with status: ${res.status}`);
        }
        const arr = new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength);
        if (shouldTraceUsbControl(request)) {
            const preview = Array.from(arr.slice(0, 8)).map((b) => b.toString(16).padStart(2, '0')).join(' ');
            tekksdrLog(
                'DBG',
                'WebUSB',
                `ctrlIn id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} -> ${arr.byteLength}B [${preview}] (${dt} ms)`
            );
        }
        return arr;
    } catch (err) {
        const dt = (performance.now() - t0).toFixed(1);
        tekksdrLog(
            'ERR',
            'WebUSB',
            `ctrlIn ERROR id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} len=${length} (${dt} ms): ${err?.message || err}`
        );
        throw err;
    }
}

export async function js_webusb_control_out(devId, requestType, recipient, request, value, index, data) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const t0 = performance.now();
    const byteLen = data ? data.byteLength : 0;
    try {
        const res = await withUsbControlTimeout(
            dev.controlTransferOut({ requestType, recipient, request, value, index }, data),
            2500,
            `USB controlTransferOut (req=${hex8(request)})`
        );
        const dt = (performance.now() - t0).toFixed(1);
        if (res.status !== 'ok') {
            tekksdrLog(
                'ERR',
                'WebUSB',
                `ctrlOut FAILED id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} len=${byteLen} -> status=${res.status} (${dt} ms)`
            );
            throw new Error(`USB controlTransferOut failed with status: ${res.status}`);
        }
        if (shouldTraceUsbControl(request)) {
            tekksdrLog(
                'DBG',
                'WebUSB',
                `ctrlOut id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} len=${byteLen} -> ok (${dt} ms)`
            );
        }
    } catch (err) {
        const dt = (performance.now() - t0).toFixed(1);
        tekksdrLog(
            'ERR',
            'WebUSB',
            `ctrlOut ERROR id=${devId} ${recipient} req=${hex8(request)} val=${hex16(value)} idx=${hex16(index)} len=${byteLen} (${dt} ms): ${err?.message || err}`
        );
        throw err;
    }
}

export async function js_webusb_bulk_in(devId, endpointNumber, length) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const safeLen = IS_ANDROID ? Math.min(length >>> 0, ANDROID_MAX_BULK_URB_BYTES) : (length >>> 0);
    const res = await dev.transferIn(endpointNumber, safeLen);
    if (res.status === 'stall') {
        tekksdrLog('WRN', 'WebUSB', `Bulk IN EP 0x${(0x80 | endpointNumber).toString(16)} stalled; issuing clearHalt`);
        await dev.clearHalt('in', endpointNumber);
        return new Uint8Array(0);
    }
    if (res.status === 'babble') {
        return res.data
            ? new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength)
            : new Uint8Array(0);
    }
    if (res.status !== 'ok' || !res.data) {
        throw new Error(`USB transferIn failed: ${res.status}`);
    }
    return new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength);
}

export async function js_webusb_clear_halt_in(devId, endpointNumber) {
    const dev = usbDevices.get(devId);
    if (!dev || !dev.opened) return;
    try {
        await dev.clearHalt('in', endpointNumber);
    } catch (_) {}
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
    let urbBytes = IS_ANDROID
        ? Math.min(Math.max(4096, transferSize | 0), ANDROID_MAX_BULK_URB_BYTES)
        : Math.max(4096, transferSize | 0);
    const count = Math.max(1, Math.min(numUrbs | 0, IS_ANDROID ? 6 : 12));
    const tStart = performance.now();
    const state = {
        active: true,
        mode: 'Bulk',
        ep: endpointNumber,
        chunks: 0,
        bytes: 0,
        consecutiveErrors: 0,
        tStart,
        watchdog: null,
    };
    state.watchdog = setTimeout(() => {
        if (state.active && state.bytes === 0) {
            tekksdrLog(
                'WRN',
                'WebUSB',
                `Zero Bulk IN packets received after 1800 ms on id=${devId} EP 0x${(0x80 | endpointNumber).toString(16)} (${describeUsbDev(dev)})`
            );
        }
    }, 1800);
    usbStreams.set(devId, state);

    tekksdrLog(
        'INF',
        'WebUSB',
        `Started Bulk IN stream on id=${devId} EP 0x${(0x80 | endpointNumber).toString(16)} (${count} URBs x ${urbBytes} B, android=${IS_ANDROID})`
    );

    const pumpOneUrb = async () => {
        while (state.active && dev.opened) {
            try {
                const res = await dev.transferIn(endpointNumber, urbBytes);
                if (!state.active) break;
                if (res.status === 'stall') {
                    tekksdrLog('WRN', 'WebUSB', `Bulk stream EP 0x${(0x80 | endpointNumber).toString(16)} stalled; clearing halt`);
                    try { await dev.clearHalt('in', endpointNumber); } catch (_) {}
                    continue;
                }
                if ((res.status === 'ok' || res.status === 'babble') && res.data && res.data.byteLength > 0) {
                    const n = res.data.byteLength;
                    state.consecutiveErrors = 0;
                    if (state.chunks === 0) {
                        tekksdrLog(
                            'INF',
                            'WebUSB',
                            `First Bulk IN packet received on id=${devId}: ${n} B after ${(performance.now() - tStart).toFixed(1)} ms`
                        );
                    }
                    state.chunks++;
                    state.bytes += n;
                    onChunk(new Uint8Array(res.data.buffer, res.data.byteOffset, n));
                }
            } catch (err) {
                if (!state.active) break;
                const msg = String(err?.message || err);
                const lower = msg.toLowerCase();
                const fatal =
                    !dev.opened ||
                    err?.name === 'NotFoundError' ||
                    lower.includes('disconnected') ||
                    lower.includes('no device') ||
                    lower.includes('must be opened');
                state.consecutiveErrors++;
                if (!fatal && state.chunks === 0 && urbBytes > ANDROID_MAX_BULK_URB_BYTES) {
                    urbBytes = ANDROID_MAX_BULK_URB_BYTES;
                    tekksdrLog('WRN', 'WebUSB', `Reducing Bulk IN URB size to ${urbBytes} B after initial transfer error: ${msg}`);
                    continue;
                }
                if (!fatal && state.consecutiveErrors <= 6) {
                    tekksdrLog('WRN', 'WebUSB', `Transient Bulk IN glitch (${state.consecutiveErrors}/6) on id=${devId}: ${msg}`);
                    try { await dev.clearHalt('in', endpointNumber); } catch (_) {}
                    await new Promise((r) => setTimeout(r, 18));
                    continue;
                }
                state.active = false;
                tekksdrLog('ERR', 'WebUSB', `Bulk IN stream error on id=${devId}: ${msg}`);
                onError(msg);
                break;
            }
        }
    };

    for (let i = 0; i < count; i++) {
        pumpOneUrb();
    }
}

export function js_webusb_start_isoc_stream(devId, endpointNumber, packetSize, numPackets, numUrbs, onChunk, onError) {
    js_webusb_stop_bulk_stream(devId);
    const dev = usbDevices.get(devId);
    if (!dev) {
        onError('USB device disconnected');
        return;
    }
    if (typeof dev.isochronousTransferIn !== 'function') {
        onError('WebUSB isochronousTransferIn is not supported here; switch Transfer Mode to Bulk.');
        return;
    }
    const pktLen = Math.max(512, packetSize | 0);
    const pktCount = Math.max(4, Math.min(numPackets | 0, 128));
    const count = Math.max(1, Math.min(numUrbs | 0, 8));
    const lengths = new Array(pktCount).fill(pktLen);
    const tStart = performance.now();
    const state = {
        active: true,
        mode: 'Isochronous',
        ep: endpointNumber,
        chunks: 0,
        bytes: 0,
        tStart,
        watchdog: null,
    };
    state.watchdog = setTimeout(() => {
        if (state.active && state.bytes === 0) {
            tekksdrLog(
                'WRN',
                'WebUSB',
                `Zero Isochronous IN packets received after 1800 ms on id=${devId} EP 0x${(0x80 | endpointNumber).toString(16)} (${describeUsbDev(dev)})`
            );
        }
    }, 1800);
    usbStreams.set(devId, state);

    tekksdrLog(
        'INF',
        'WebUSB',
        `Started Isochronous IN stream on id=${devId} EP 0x${(0x80 | endpointNumber).toString(16)} (${count} URBs x ${pktCount} pkts x ${pktLen} B)`
    );

    const pumpOneIsocUrb = async () => {
        while (state.active && dev.opened) {
            try {
                const res = await dev.isochronousTransferIn(endpointNumber, lengths);
                if (!state.active) break;
                if (!res || !res.packets) continue;
                let total = 0;
                for (const p of res.packets) {
                    if (p.status === 'ok' && p.data && p.data.byteLength > 0) {
                        total += p.data.byteLength;
                    }
                }
                if (total > 0) {
                    const merged = new Uint8Array(total);
                    let off = 0;
                    for (const p of res.packets) {
                        if (p.status === 'ok' && p.data && p.data.byteLength > 0) {
                            merged.set(
                                new Uint8Array(p.data.buffer, p.data.byteOffset, p.data.byteLength),
                                off
                            );
                            off += p.data.byteLength;
                        }
                    }
                    if (state.chunks === 0) {
                        tekksdrLog(
                            'INF',
                            'WebUSB',
                            `First Isochronous IN burst received on id=${devId}: ${total} B after ${(performance.now() - tStart).toFixed(1)} ms`
                        );
                    }
                    state.chunks++;
                    state.bytes += total;
                    onChunk(merged);
                }
            } catch (err) {
                if (state.active) {
                    state.active = false;
                    const msg = String(err?.message || err);
                    tekksdrLog('ERR', 'WebUSB', `Isochronous IN stream error on id=${devId}: ${msg}`);
                    onError(msg);
                }
                break;
            }
        }
    };

    for (let i = 0; i < count; i++) {
        pumpOneIsocUrb();
    }
}

export function js_webusb_stop_bulk_stream(devId) {
    const st = usbStreams.get(devId);
    if (st) {
        st.active = false;
        if (st.watchdog) clearTimeout(st.watchdog);
        usbStreams.delete(devId);
        const elapsedS = Math.max(0.001, (performance.now() - (st.tStart || performance.now())) / 1000);
        const mbps = ((st.bytes || 0) / (1024 * 1024) / elapsedS).toFixed(2);
        tekksdrLog(
            'INF',
            'WebUSB',
            `Stopped ${st.mode || 'USB'} stream on id=${devId}: ${st.chunks || 0} chunks, ${st.bytes || 0} B (${mbps} MB/s avg)`
        );
    }
}

export async function js_webusb_close(devId) {
    js_webusb_stop_bulk_stream(devId);
    const dev = usbDevices.get(devId);
    if (!dev) return;
    try {
        if (dev.opened) {
            if (dev.configuration && dev.configuration.interfaces) {
                for (const iface of dev.configuration.interfaces) {
                    if (iface.claimed) {
                        try { await dev.releaseInterface(iface.interfaceNumber); } catch (_) {}
                    }
                }
            }
            await dev.close();
            tekksdrLog('INF', 'WebUSB', `Released interfaces and closed USB device id=${devId} (${describeUsbDev(dev)})`);
        }
    } catch (e) {
        tekksdrLog('DBG', 'WebUSB', `Close cleanup note on id=${devId}: ${e?.message || e}`);
    }
}

export async function js_webusb_evict(devId) {
    await js_webusb_close(devId);
    usbDevices.delete(devId);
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
    tekksdrLog('INF', 'WebUSB', `Disconnected and forgot USB device id=${devId} (${describeUsbDev(dev)})`);
}

export async function js_fetch_binary_asset(url) {
    tekksdrLog('INF', 'WebUSB', `Fetching binary firmware asset: ${url}`);
    const r = await fetch(url, { cache: 'force-cache' });
    if (!r.ok) {
        throw new Error(`Failed to load firmware image ${url} (HTTP ${r.status})`);
    }
    const buf = await r.arrayBuffer();
    tekksdrLog('INF', 'WebUSB', `Loaded firmware asset ${url} (${buf.byteLength} bytes)`);
    return new Uint8Array(buf);
}

// ---------------- WebHID (FUNcube Dongle Pro / Pro+) & Raw Stereo USB Audio IQ ----------------

let fcdHidDevice = null;
let hidHotplugBound = false;
let hidOrAudioHotplugDirty = false;
let audioIqCapture = {
    ctx: null,
    stream: null,
    source: null,
    proc: null,
    muteGain: null,
    active: false,
};

function ensureHidAndAudioHotplugListeners() {
    if (hidHotplugBound) return;
    hidHotplugBound = true;
    try {
        if (globalThis.navigator?.hid) {
            navigator.hid.addEventListener('connect', () => {
                hidOrAudioHotplugDirty = true;
            });
            navigator.hid.addEventListener('disconnect', (ev) => {
                if (ev && ev.device && fcdHidDevice === ev.device) {
                    fcdHidDevice = null;
                }
                hidOrAudioHotplugDirty = true;
            });
        }
    } catch (_) {}
    try {
        if (globalThis.navigator?.mediaDevices?.addEventListener) {
            navigator.mediaDevices.addEventListener('devicechange', () => {
                hidOrAudioHotplugDirty = true;
            });
        }
    } catch (_) {}
}

export function js_take_hid_or_audio_hotplug_dirty() {
    ensureHidAndAudioHotplugListeners();
    const dirty = hidOrAudioHotplugDirty;
    hidOrAudioHotplugDirty = false;
    return dirty;
}

export function js_webhid_supported() {
    return Boolean(globalThis.navigator && globalThis.navigator.hid);
}

export async function js_webhid_list_paired() {
    ensureHidAndAudioHotplugListeners();
    if (!js_webhid_supported()) {
        return JSON.stringify([]);
    }
    try {
        const granted = await navigator.hid.getDevices();
        const fcds = (granted || []).filter(
            (d) => d.vendorId === 0x04d8 && (d.productId === 0xfb56 || d.productId === 0xfb31)
        );
        if (!fcdHidDevice && fcds.length > 0) {
            fcdHidDevice = fcds[0];
        }
        return JSON.stringify(
            fcds.map((d) => ({
                vendorId: d.vendorId >>> 0,
                productId: d.productId >>> 0,
                productName: d.productName || '',
            }))
        );
    } catch (_) {
        return JSON.stringify([]);
    }
}

export async function js_webhid_pair_funcube() {
    ensureHidAndAudioHotplugListeners();
    if (!js_webhid_supported()) {
        throw new Error('WebHID is not available in this browser (use Chromium/Chrome/Edge over HTTPS or localhost).');
    }
    const devs = await navigator.hid.requestDevice({
        filters: [
            { vendorId: 0x04d8, productId: 0xfb56 },
            { vendorId: 0x04d8, productId: 0xfb31 },
        ],
    });
    if (!devs || devs.length === 0) {
        throw new Error('No FUNcube HID device selected');
    }
    fcdHidDevice = devs[0];
    if (!fcdHidDevice.opened) {
        await fcdHidDevice.open();
    }
    hidOrAudioHotplugDirty = true;
    const fallbackName = fcdHidDevice.productId === 0xfb31 ? 'FUNcube Dongle Pro+' : 'FUNcube Dongle Pro';
    const name = fcdHidDevice.productName || fallbackName;
    tekksdrLog('INF', 'WebHID', `Paired FUNcube WebHID device: ${name}`);
    return name;
}

export async function js_webhid_fcd_send(reportBytes) {
    if (!fcdHidDevice && js_webhid_supported()) {
        try {
            const granted = await navigator.hid.getDevices();
            const found = granted.find(
                (d) => d.vendorId === 0x04d8 && (d.productId === 0xfb56 || d.productId === 0xfb31)
            );
            if (found) fcdHidDevice = found;
        } catch (_) {}
    }
    if (!fcdHidDevice) return false;
    if (!fcdHidDevice.opened) {
        await fcdHidDevice.open();
    }
    await fcdHidDevice.sendReport(0, reportBytes);
    return true;
}

export async function js_audio_iq_list_inputs() {
    if (!globalThis.navigator?.mediaDevices?.enumerateDevices) {
        return JSON.stringify([]);
    }
    const devs = await navigator.mediaDevices.enumerateDevices();
    const inputs = devs
        .filter((d) => d.kind === 'audioinput')
        .map((d, idx) => ({
            id: d.deviceId || '',
            label: d.label || `Audio Input #${idx + 1}`,
        }));
    return JSON.stringify(inputs);
}

export function js_audio_iq_stop() {
    audioIqCapture.active = false;
    try { if (audioIqCapture.proc) audioIqCapture.proc.disconnect(); } catch (_) {}
    try { if (audioIqCapture.source) audioIqCapture.source.disconnect(); } catch (_) {}
    try { if (audioIqCapture.muteGain) audioIqCapture.muteGain.disconnect(); } catch (_) {}
    if (audioIqCapture.stream) {
        for (const t of audioIqCapture.stream.getTracks()) {
            try { t.stop(); } catch (_) {}
        }
    }
    if (audioIqCapture.ctx) {
        try { audioIqCapture.ctx.close(); } catch (_) {}
    }
    audioIqCapture = { ctx: null, stream: null, source: null, proc: null, muteGain: null, active: false };
}

export async function js_audio_iq_start(deviceId, sampleRate, onChunk, onError) {
    js_audio_iq_stop();
    if (!globalThis.navigator?.mediaDevices?.getUserMedia) {
        throw new Error('navigator.mediaDevices.getUserMedia is not available in this browser.');
    }
    const audioConstraints = {
        channelCount: { ideal: 2 },
        sampleRate: { ideal: sampleRate },
        echoCancellation: false,
        noiseSuppression: false,
        autoGainControl: false,
    };
    if (deviceId && deviceId !== 'default' && deviceId.length > 0) {
        audioConstraints.deviceId = { exact: deviceId };
    }
    const stream = await navigator.mediaDevices.getUserMedia({ audio: audioConstraints, video: false });
    const AudioCtx = globalThis.AudioContext || globalThis.webkitAudioContext;
    let ctx;
    try {
        ctx = new AudioCtx({ sampleRate, latencyHint: 'interactive' });
    } catch (_) {
        ctx = new AudioCtx({ latencyHint: 'interactive' });
    }
    if (ctx.state === 'suspended') {
        try { await ctx.resume(); } catch (_) {}
    }
    const source = ctx.createMediaStreamSource(stream);
    const proc = ctx.createScriptProcessor(4096, 2, 2);
    const muteGain = ctx.createGain();
    muteGain.gain.value = 0.0;

    audioIqCapture = { ctx, stream, source, proc, muteGain, active: true };

    proc.onaudioprocess = (ev) => {
        if (!audioIqCapture.active) return;
        try {
            const inBuf = ev.inputBuffer;
            const ch0 = inBuf.getChannelData(0);
            const ch1 = inBuf.numberOfChannels > 1 ? inBuf.getChannelData(1) : ch0;
            const n = ch0.length;
            const interleaved = new Float32Array(n * 2);
            for (let i = 0; i < n; i++) {
                interleaved[i * 2] = ch0[i];
                interleaved[i * 2 + 1] = ch1[i];
            }
            onChunk(new Uint8Array(interleaved.buffer));
        } catch (e) {
            if (audioIqCapture.active) {
                audioIqCapture.active = false;
                onError(String(e?.message || e));
            }
        }
    };

    source.connect(proc);
    proc.connect(muteGain);
    muteGain.connect(ctx.destination);

    const track = stream.getAudioTracks()[0];
    const label = (track && track.label) ? track.label : 'USB Stereo Audio IQ';
    tekksdrLog('INF', 'AudioIQ', `Started stereo USB Audio IQ capture: "${label}" @ ${Math.round(ctx.sampleRate || sampleRate)} Hz`);
    return JSON.stringify({
        sampleRate: Math.round(ctx.sampleRate || sampleRate),
        label,
    });
}

// ---------------- Network (Chrome Local Network Access + Browser WebSocket IQ) ----------------

function parseHostAndPort(rawInput, defaultPort = 0) {
    let s = String(rawInput || '').trim();
    for (const pfx of ['ws://', 'wss://', 'http://', 'https://']) {
        if (s.toLowerCase().startsWith(pfx)) {
            s = s.slice(pfx.length);
            break;
        }
    }
    const slashIdx = s.indexOf('/');
    if (slashIdx >= 0) s = s.slice(0, slashIdx);

    if (s.startsWith('[')) {
        const closeIdx = s.indexOf(']');
        if (closeIdx > 0) {
            const host = s.slice(1, closeIdx).trim();
            const rest = s.slice(closeIdx + 1).trim();
            if (rest.startsWith(':')) {
                const p = parseInt(rest.slice(1), 10);
                if (Number.isFinite(p) && p > 0 && p <= 65535) {
                    return { host, port: p, explicitPort: true };
                }
            }
            return { host, port: defaultPort, explicitPort: false };
        }
    }

    const firstColon = s.indexOf(':');
    const lastColon = s.lastIndexOf(':');
    if (firstColon > 0 && firstColon === lastColon) {
        const host = s.slice(0, firstColon).trim();
        const p = parseInt(s.slice(firstColon + 1), 10);
        if (Number.isFinite(p) && p > 0 && p <= 65535) {
            return { host, port: p, explicitPort: true };
        }
    }
    return { host: s, port: defaultPort, explicitPort: false };
}

function formatHostForUrl(host) {
    const clean = String(host || '').trim().replace(/^\[|\]$/g, '');
    return clean.includes(':') ? `[${clean}]` : clean;
}

function classifyAddressSpace(rawInput) {
    const host = parseHostAndPort(rawInput, 0).host.toLowerCase().replace(/\.$/, '');
    if (!host || host === 'localhost' || host.endsWith('.localhost') || host === '::1' || host === '0:0:0:0:0:0:0:1') {
        return 'loopback';
    }
    const ipv4 = host.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
    if (ipv4) {
        const a = Number(ipv4[1]);
        const b = Number(ipv4[2]);
        const c = Number(ipv4[3]);
        const d = Number(ipv4[4]);
        if (a <= 255 && b <= 255 && c <= 255 && d <= 255) {
            if (a === 127) return 'loopback';
            if (a === 10) return 'local';
            if (a === 192 && b === 168) return 'local';
            if (a === 172 && b >= 16 && b <= 31) return 'local';
            if (a === 169 && b === 254) return 'local';
            if (a === 100 && b >= 64 && b <= 127) return 'local';
            return 'public';
        }
    }
    if (host.includes(':')) {
        if (/^(?:f[cd][0-9a-f]{0,2}|fe[89ab][0-9a-f]?):/i.test(host)) {
            return 'local';
        }
        return 'public';
    }
    if (
        !host.includes('.') ||
        host.endsWith('.local') ||
        host.endsWith('.lan') ||
        host.endsWith('.home') ||
        host.endsWith('.home.arpa') ||
        host.endsWith('.internal') ||
        host.endsWith('.intranet')
    ) {
        return 'local';
    }
    return 'public';
}

function isPreResolvedLocalToken(rawInput) {
    const host = parseHostAndPort(rawInput, 0).host.toLowerCase().replace(/\.$/, '');
    if (!host || host === 'localhost' || host.endsWith('.localhost') || host.endsWith('.local')) {
        return true;
    }
    if (/^(\d{1,3}\.){3}\d{1,3}$/.test(host) || host.includes(':')) {
        return true;
    }
    return false;
}

async function querySinglePermission(name) {
    if (typeof navigator === 'undefined' || !navigator.permissions || typeof navigator.permissions.query !== 'function') {
        return null;
    }
    try {
        return await navigator.permissions.query({ name });
    } catch (_) {
        return null;
    }
}

async function queryLnaPermissionObject(space) {
    if (space === 'loopback') {
        return (
            (await querySinglePermission('loopback-network')) ||
            (await querySinglePermission('local-network-access')) ||
            (await querySinglePermission('local-network'))
        );
    }
    return (
        (await querySinglePermission('local-network')) ||
        (await querySinglePermission('local-network-access'))
    );
}

export async function js_lna_query_permissions() {
    const originHost = typeof location !== 'undefined' ? (location.hostname || '') : '';
    const originSpace = classifyAddressSpace(originHost);
    if (originSpace === 'loopback') {
        return JSON.stringify({
            originSpace,
            localNetwork: 'not_required',
            loopbackNetwork: 'not_required',
        });
    }
    const [localObj, loopObj] = await Promise.all([
        queryLnaPermissionObject('local'),
        queryLnaPermissionObject('loopback'),
    ]);
    return JSON.stringify({
        originSpace,
        localNetwork: localObj ? localObj.state : 'unknown',
        loopbackNetwork: loopObj ? loopObj.state : 'unknown',
    });
}

async function ensureLocalNetworkPermission(rawTarget, portHint = 80) {
    const originHost = typeof location !== 'undefined' ? (location.hostname || '') : '';
    const originSpace = classifyAddressSpace(originHost);
    const parsed = parseHostAndPort(rawTarget, portHint || 80);
    const targetSpace = classifyAddressSpace(parsed.host);

    if (
        targetSpace === 'public' ||
        originSpace === 'loopback' ||
        (originSpace === 'local' && targetSpace === 'local')
    ) {
        return 'not_required';
    }

    const permLabel = targetSpace === 'loopback' ? 'Local network / Apps on device' : 'Local network';
    const permObj = await queryLnaPermissionObject(targetSpace);
    if (permObj && permObj.state === 'granted') {
        return 'granted';
    }
    if (permObj && permObj.state === 'denied') {
        throw new Error(
            `Chrome blocked Local Network Access for ${originHost || 'this site'}. ` +
            `Click the site settings icon in Chrome's address bar and set "${permLabel}" to Allow.`
        );
    }

    const probePort = parsed.port > 0 && parsed.port <= 65535 ? parsed.port : 80;
    const probeUrl = `http://${formatHostForUrl(parsed.host)}:${probePort}/`;
    tekksdrLog('INF', 'Network', `Requesting Chrome ${targetSpace} network permission via ${probeUrl}`);

    const ctrl = new AbortController();
    let pollTimer = null;
    let maxTimer = null;

    try {
        const fetchTask = fetch(probeUrl, {
            method: 'GET',
            mode: 'no-cors',
            cache: 'no-store',
            credentials: 'omit',
            targetAddressSpace: targetSpace,
            signal: ctrl.signal,
        })
            .then(() => 'settled')
            .catch(() => 'settled');

        const tasks = [fetchTask];

        if (permObj) {
            const watchPerm = new Promise((resolve) => {
                const check = () => {
                    if (permObj.state !== 'prompt') {
                        resolve(permObj.state);
                    }
                };
                try {
                    permObj.addEventListener('change', check, { once: true });
                } catch (_) {
                    permObj.onchange = check;
                }
                pollTimer = setInterval(check, 200);
            });
            tasks.push(watchPerm);
            tasks.push(
                new Promise((resolve) => {
                    maxTimer = setTimeout(() => resolve('timeout'), 60000);
                })
            );
        } else {
            tasks.push(
                new Promise((resolve) => {
                    maxTimer = setTimeout(() => resolve('timeout'), 3500);
                })
            );
        }

        await Promise.race(tasks);
        try { ctrl.abort(); } catch (_) {}

        await new Promise((r) => setTimeout(r, 80));
        const afterObj = (await queryLnaPermissionObject(targetSpace)) || permObj;
        if (afterObj && afterObj.state === 'denied') {
            throw new Error(
                `Local Network Access was denied in Chrome's permission prompt. ` +
                `Click the site settings icon in Chrome's address bar and set "${permLabel}" to Allow.`
            );
        }
        return afterObj ? afterObj.state : 'unknown';
    } finally {
        if (pollTimer) clearInterval(pollTimer);
        if (maxTimer) clearTimeout(maxTimer);
        try { ctrl.abort(); } catch (_) {}
    }
}

export async function js_lna_request_access(rawUrl, portHint) {
    const cleanTarget = String(rawUrl || '').trim();
    if (cleanTarget) {
        await ensureLocalNetworkPermission(cleanTarget, portHint || 80);
    }
    return await js_lna_query_permissions();
}

function normalizeBrowserWsUrl(rawInput) {
    const clean = String(rawInput || '').trim();
    if (!clean) {
        throw new Error('Enter a WebSocket URL (e.g. ws://192.168.1.50:8080/iq).');
    }
    if (clean.startsWith('ws://') || clean.startsWith('wss://')) {
        return clean;
    }
    if (clean.startsWith('http://')) {
        return 'ws://' + clean.slice('http://'.length);
    }
    if (clean.startsWith('https://')) {
        return 'wss://' + clean.slice('https://'.length);
    }
    const space = classifyAddressSpace(clean);
    const scheme = (space === 'local' || space === 'loopback')
        ? 'ws'
        : (typeof location !== 'undefined' && location.protocol === 'https:' ? 'wss' : 'ws');
    return `${scheme}://${clean}`;
}

function openWebSocketPromise(wsUrl, id, onChunk, onClose, targetSpace = 'public', timeoutMs = 8000) {
    return new Promise((resolve, reject) => {
        let settled = false;
        let ws;
        tekksdrLog('INF', 'Network', `Opening WebSocket #${id} -> ${wsUrl} (space=${targetSpace}, timeout=${timeoutMs} ms)`);
        try {
            if (
                (targetSpace === 'local' || targetSpace === 'loopback') &&
                wsUrl.startsWith('ws://') &&
                !isPreResolvedLocalToken(wsUrl)
            ) {
                try {
                    ws = new WebSocket(wsUrl, { targetAddressSpace: targetSpace });
                } catch (_) {
                    ws = new WebSocket(wsUrl);
                }
            } else {
                ws = new WebSocket(wsUrl);
            }
        } catch (e) {
            reject(new Error(`Invalid WebSocket URL (${wsUrl}): ${e.message || e}`));
            return;
        }
        ws.binaryType = 'arraybuffer';
        const entry = { ws, closed: false };
        netConns.set(id, entry);

        const timer = timeoutMs > 0
            ? setTimeout(() => {
                if (!settled) {
                    settled = true;
                    entry.closed = true;
                    netConns.delete(id);
                    try { ws.close(); } catch (_) {}
                    tekksdrLog('ERR', 'Network', `WebSocket #${id} timed out connecting to ${wsUrl}`);
                    reject(new Error(`Timed out connecting to ${wsUrl}`));
                }
            }, timeoutMs)
            : null;

        ws.onopen = () => {
            if (timer) clearTimeout(timer);
            settled = true;
            tekksdrLog('INF', 'Network', `WebSocket #${id} connected: ${wsUrl}`);
            const label = targetSpace === 'local' || targetSpace === 'loopback'
                ? `Local Network WS (${wsUrl})`
                : `WebSocket (${wsUrl})`;
            resolve({ id, transport: label });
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
                if (timer) clearTimeout(timer);
                settled = true;
                netConns.delete(id);
                tekksdrLog('ERR', 'Network', `WebSocket #${id} handshake error on ${wsUrl}`);
                reject(new Error(`WebSocket connection to ${wsUrl} failed.`));
            }
        };
        ws.onclose = (ev) => {
            if (timer) clearTimeout(timer);
            netConns.delete(id);
            tekksdrLog('INF', 'Network', `WebSocket #${id} closed (code=${ev.code}, reason="${ev.reason || ''}")`);
            if (!settled) {
                settled = true;
                reject(new Error(`Connection closed during handshake (${wsUrl}, code ${ev.code})`));
            } else if (!entry.closed) {
                onClose(ev.reason ? `${ev.reason} (code ${ev.code})` : `Disconnected (code ${ev.code})`);
            }
        };
    });
}

export async function js_ws_connect(rawUrl, onChunk, onClose) {
    const id = nextNetId++;
    const wsUrl = normalizeBrowserWsUrl(rawUrl);
    const defaultPort = wsUrl.startsWith('wss://') ? 443 : 80;
    const parsed = parseHostAndPort(wsUrl, defaultPort);
    const targetSpace = classifyAddressSpace(parsed.host);

    const permState = await ensureLocalNetworkPermission(parsed.host, parsed.port);
    const timeoutMs = (permState === 'granted' || permState === 'not_required') ? 7000 : 45000;

    const info = await openWebSocketPromise(wsUrl, id, onChunk, onClose, targetSpace, timeoutMs);
    return JSON.stringify(info);
}

export async function js_ws_send_text(connId, text) {
    const entry = netConns.get(connId);
    if (!entry || entry.closed) throw new Error('WebSocket connection is closed');
    if (entry.ws.readyState === WebSocket.OPEN) {
        tekksdrLog('DBG', 'Network', `WS #${connId} TX: ${text}`);
        entry.ws.send(text);
    } else {
        throw new Error('WebSocket is not open');
    }
}

export function js_net_close(connId) {
    const entry = netConns.get(connId);
    if (!entry) return;
    entry.closed = true;
    netConns.delete(connId);
    try { entry.ws.close(); } catch (_) {}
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

export function js_iso_local_time() {
    const d = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

// ---------------- Worldwide Geolocation & Local RF Context ----------------

const TZ_FALLBACKS = {
    'Europe/Bratislava': { city: 'Bratislava', countryCode: 'SK', continentCode: 'EU', latitude: 48.1486, longitude: 17.1077 },
    'Europe/Prague': { city: 'Prague', countryCode: 'CZ', continentCode: 'EU', latitude: 50.0755, longitude: 14.4378 },
    'Europe/Vienna': { city: 'Vienna', countryCode: 'AT', continentCode: 'EU', latitude: 48.2082, longitude: 16.3738 },
    'Europe/Budapest': { city: 'Budapest', countryCode: 'HU', continentCode: 'EU', latitude: 47.4979, longitude: 19.0402 },
    'Europe/Warsaw': { city: 'Warsaw', countryCode: 'PL', continentCode: 'EU', latitude: 52.2297, longitude: 21.0122 },
    'Europe/Berlin': { city: 'Berlin', countryCode: 'DE', continentCode: 'EU', latitude: 52.5200, longitude: 13.4050 },
    'Europe/Zurich': { city: 'Zurich', countryCode: 'CH', continentCode: 'EU', latitude: 47.3769, longitude: 8.5417 },
    'Europe/London': { city: 'London', countryCode: 'GB', continentCode: 'EU', latitude: 51.5074, longitude: -0.1278 },
    'Europe/Dublin': { city: 'Dublin', countryCode: 'IE', continentCode: 'EU', latitude: 53.3498, longitude: -6.2603 },
    'Europe/Paris': { city: 'Paris', countryCode: 'FR', continentCode: 'EU', latitude: 48.8566, longitude: 2.3522 },
    'Europe/Madrid': { city: 'Madrid', countryCode: 'ES', continentCode: 'EU', latitude: 40.4168, longitude: -3.7038 },
    'Europe/Lisbon': { city: 'Lisbon', countryCode: 'PT', continentCode: 'EU', latitude: 38.7223, longitude: -9.1393 },
    'Europe/Rome': { city: 'Rome', countryCode: 'IT', continentCode: 'EU', latitude: 41.9028, longitude: 12.4964 },
    'Europe/Amsterdam': { city: 'Amsterdam', countryCode: 'NL', continentCode: 'EU', latitude: 52.3676, longitude: 4.9041 },
    'Europe/Brussels': { city: 'Brussels', countryCode: 'BE', continentCode: 'EU', latitude: 50.8503, longitude: 4.3517 },
    'Europe/Stockholm': { city: 'Stockholm', countryCode: 'SE', continentCode: 'EU', latitude: 59.3293, longitude: 18.0686 },
    'Europe/Oslo': { city: 'Oslo', countryCode: 'NO', continentCode: 'EU', latitude: 59.9139, longitude: 10.7522 },
    'Europe/Helsinki': { city: 'Helsinki', countryCode: 'FI', continentCode: 'EU', latitude: 60.1699, longitude: 24.9384 },
    'Europe/Copenhagen': { city: 'Copenhagen', countryCode: 'DK', continentCode: 'EU', latitude: 55.6761, longitude: 12.5683 },
    'Europe/Athens': { city: 'Athens', countryCode: 'GR', continentCode: 'EU', latitude: 37.9838, longitude: 23.7275 },
    'Europe/Bucharest': { city: 'Bucharest', countryCode: 'RO', continentCode: 'EU', latitude: 44.4268, longitude: 26.1025 },
    'Europe/Sofia': { city: 'Sofia', countryCode: 'BG', continentCode: 'EU', latitude: 42.6977, longitude: 23.3219 },
    'Europe/Zagreb': { city: 'Zagreb', countryCode: 'HR', continentCode: 'EU', latitude: 45.8150, longitude: 15.9819 },
    'Europe/Ljubljana': { city: 'Ljubljana', countryCode: 'SI', continentCode: 'EU', latitude: 46.0569, longitude: 14.5058 },
    'Europe/Belgrade': { city: 'Belgrade', countryCode: 'RS', continentCode: 'EU', latitude: 44.7866, longitude: 20.4489 },
    'Europe/Kyiv': { city: 'Kyiv', countryCode: 'UA', continentCode: 'EU', latitude: 50.4501, longitude: 30.5234 },
    'Europe/Istanbul': { city: 'Istanbul', countryCode: 'TR', continentCode: 'EU', latitude: 41.0082, longitude: 28.9784 },
    'Atlantic/Reykjavik': { city: 'Reykjavik', countryCode: 'IS', continentCode: 'EU', latitude: 64.1466, longitude: -21.9426 },
    'America/New_York': { city: 'New York', countryCode: 'US', continentCode: 'NA', latitude: 40.7128, longitude: -74.0060 },
    'America/Chicago': { city: 'Chicago', countryCode: 'US', continentCode: 'NA', latitude: 41.8781, longitude: -87.6298 },
    'America/Denver': { city: 'Denver', countryCode: 'US', continentCode: 'NA', latitude: 39.7392, longitude: -104.9903 },
    'America/Phoenix': { city: 'Phoenix', countryCode: 'US', continentCode: 'NA', latitude: 33.4484, longitude: -112.0740 },
    'America/Los_Angeles': { city: 'Los Angeles', countryCode: 'US', continentCode: 'NA', latitude: 34.0522, longitude: -118.2437 },
    'America/Anchorage': { city: 'Anchorage', countryCode: 'US', continentCode: 'NA', latitude: 61.2181, longitude: -149.9003 },
    'Pacific/Honolulu': { city: 'Honolulu', countryCode: 'US', continentCode: 'OC', latitude: 21.3069, longitude: -157.8583 },
    'America/Toronto': { city: 'Toronto', countryCode: 'CA', continentCode: 'NA', latitude: 43.6532, longitude: -79.3832 },
    'America/Vancouver': { city: 'Vancouver', countryCode: 'CA', continentCode: 'NA', latitude: 49.2827, longitude: -123.1207 },
    'America/Mexico_City': { city: 'Mexico City', countryCode: 'MX', continentCode: 'NA', latitude: 19.4326, longitude: -99.1332 },
    'America/Sao_Paulo': { city: 'São Paulo', countryCode: 'BR', continentCode: 'SA', latitude: -23.5505, longitude: -46.6333 },
    'America/Argentina/Buenos_Aires': { city: 'Buenos Aires', countryCode: 'AR', continentCode: 'SA', latitude: -34.6037, longitude: -58.3816 },
    'America/Santiago': { city: 'Santiago', countryCode: 'CL', continentCode: 'SA', latitude: -33.4489, longitude: -70.6693 },
    'America/Bogota': { city: 'Bogotá', countryCode: 'CO', continentCode: 'SA', latitude: 4.7110, longitude: -74.0721 },
    'America/Lima': { city: 'Lima', countryCode: 'PE', continentCode: 'SA', latitude: -12.0464, longitude: -77.0428 },
    'Asia/Tokyo': { city: 'Tokyo', countryCode: 'JP', continentCode: 'AS', latitude: 35.6762, longitude: 139.6503 },
    'Asia/Seoul': { city: 'Seoul', countryCode: 'KR', continentCode: 'AS', latitude: 37.5665, longitude: 126.9780 },
    'Asia/Taipei': { city: 'Taipei', countryCode: 'TW', continentCode: 'AS', latitude: 25.0330, longitude: 121.5654 },
    'Asia/Hong_Kong': { city: 'Hong Kong', countryCode: 'HK', continentCode: 'AS', latitude: 22.3193, longitude: 114.1694 },
    'Asia/Shanghai': { city: 'Shanghai', countryCode: 'CN', continentCode: 'AS', latitude: 31.2304, longitude: 121.4737 },
    'Asia/Singapore': { city: 'Singapore', countryCode: 'SG', continentCode: 'AS', latitude: 1.3521, longitude: 103.8198 },
    'Asia/Kuala_Lumpur': { city: 'Kuala Lumpur', countryCode: 'MY', continentCode: 'AS', latitude: 3.1390, longitude: 101.6869 },
    'Asia/Bangkok': { city: 'Bangkok', countryCode: 'TH', continentCode: 'AS', latitude: 13.7563, longitude: 100.5018 },
    'Asia/Jakarta': { city: 'Jakarta', countryCode: 'ID', continentCode: 'AS', latitude: -6.2088, longitude: 106.8456 },
    'Asia/Manila': { city: 'Manila', countryCode: 'PH', continentCode: 'AS', latitude: 14.5995, longitude: 120.9842 },
    'Asia/Kolkata': { city: 'New Delhi', countryCode: 'IN', continentCode: 'AS', latitude: 28.6139, longitude: 77.2090 },
    'Asia/Dubai': { city: 'Dubai', countryCode: 'AE', continentCode: 'AS', latitude: 25.2048, longitude: 55.2708 },
    'Asia/Jerusalem': { city: 'Tel Aviv', countryCode: 'IL', continentCode: 'AS', latitude: 32.0853, longitude: 34.7818 },
    'Africa/Johannesburg': { city: 'Johannesburg', countryCode: 'ZA', continentCode: 'AF', latitude: -26.2041, longitude: 28.0473 },
    'Africa/Nairobi': { city: 'Nairobi', countryCode: 'KE', continentCode: 'AF', latitude: -1.2921, longitude: 36.8219 },
    'Africa/Lagos': { city: 'Lagos', countryCode: 'NG', continentCode: 'AF', latitude: 6.5244, longitude: 3.3792 },
    'Africa/Cairo': { city: 'Cairo', countryCode: 'EG', continentCode: 'AF', latitude: 30.0444, longitude: 31.2357 },
    'Africa/Casablanca': { city: 'Casablanca', countryCode: 'MA', continentCode: 'AF', latitude: 33.5731, longitude: -7.5898 },
    'Australia/Sydney': { city: 'Sydney', countryCode: 'AU', continentCode: 'OC', latitude: -33.8688, longitude: 151.2093 },
    'Australia/Melbourne': { city: 'Melbourne', countryCode: 'AU', continentCode: 'OC', latitude: -37.8136, longitude: 144.9631 },
    'Australia/Perth': { city: 'Perth', countryCode: 'AU', continentCode: 'OC', latitude: -31.9505, longitude: 115.8605 },
    'Pacific/Auckland': { city: 'Auckland', countryCode: 'NZ', continentCode: 'OC', latitude: -36.8485, longitude: 174.7633 },
};

function inferOfflineTimezoneFallback(tz) {
    if (TZ_FALLBACKS[tz]) return TZ_FALLBACKS[tz];
    const cityGuess = (tz.split('/').pop() || '').replace(/_/g, ' ');
    if (tz.startsWith('America/')) return { city: cityGuess, countryCode: 'US', continentCode: 'NA', latitude: 39.8283, longitude: -98.5795 };
    if (tz.startsWith('Australia/')) return { city: cityGuess, countryCode: 'AU', continentCode: 'OC', latitude: -33.8688, longitude: 151.2093 };
    if (tz.startsWith('Pacific/')) return { city: cityGuess, countryCode: 'NZ', continentCode: 'OC', latitude: -36.8485, longitude: 174.7633 };
    if (tz.startsWith('Asia/')) return { city: cityGuess, countryCode: 'SG', continentCode: 'AS', latitude: 1.3521, longitude: 103.8198 };
    if (tz.startsWith('Africa/')) return { city: cityGuess, countryCode: 'ZA', continentCode: 'AF', latitude: -26.2041, longitude: 28.0473 };
    return { city: cityGuess, countryCode: 'DE', continentCode: 'EU', latitude: 50.1109, longitude: 8.6821 };
}

async function fetchWithTimeout(url, opts = {}, timeoutMs = 8000) {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), timeoutMs);
    try {
        return await fetch(url, { ...opts, signal: ctrl.signal });
    } finally {
        clearTimeout(timer);
    }
}

async function maybeResolveBrowserCoords(preferPrecise) {
    try {
        if (typeof location !== 'undefined' && location.search) {
            const sp = new URLSearchParams(location.search);
            const qlat = parseFloat(sp.get('lat') || '');
            const qlon = parseFloat(sp.get('lon') || '');
            if (Number.isFinite(qlat) && Number.isFinite(qlon)) {
                return {
                    lat: qlat,
                    lon: qlon,
                    cc: (sp.get('cc') || '').trim(),
                    city: (sp.get('city') || '').trim(),
                };
            }
        }
    } catch (_) {}

    if (typeof navigator === 'undefined' || !navigator.geolocation) return null;

    let shouldQueryGps = Boolean(preferPrecise);
    if (!shouldQueryGps && navigator.permissions && typeof navigator.permissions.query === 'function') {
        try {
            const perm = await navigator.permissions.query({ name: 'geolocation' });
            if (perm && perm.state === 'granted') {
                shouldQueryGps = true;
            }
        } catch (_) {}
    }
    if (!shouldQueryGps) return null;

    return await new Promise((resolve) => {
        let settled = false;
        const done = (val) => {
            if (!settled) {
                settled = true;
                resolve(val);
            }
        };
        const timer = setTimeout(() => done(null), 3800);
        try {
            navigator.geolocation.getCurrentPosition(
                (pos) => {
                    clearTimeout(timer);
                    if (pos && pos.coords && Number.isFinite(pos.coords.latitude) && Number.isFinite(pos.coords.longitude)) {
                        done({ lat: pos.coords.latitude, lon: pos.coords.longitude, cc: '', city: '' });
                    } else {
                        done(null);
                    }
                },
                () => {
                    clearTimeout(timer);
                    done(null);
                },
                { enableHighAccuracy: false, timeout: 3500, maximumAge: 300000 }
            );
        } catch (_) {
            clearTimeout(timer);
            done(null);
        }
    });
}

export async function js_request_landscape_fullscreen() {
    try {
        const el = document.documentElement;
        if (!document.fullscreenElement && el.requestFullscreen) {
            await el.requestFullscreen();
        }
        if (screen.orientation && typeof screen.orientation.lock === 'function') {
            await screen.orientation.lock('landscape');
        }
        return true;
    } catch (_) {
        return false;
    }
}

export async function js_fetch_local_rf_context(preferPrecise = false) {
    const coords = await maybeResolveBrowserCoords(preferPrecise);
    const params = new URLSearchParams();
    if (coords && Number.isFinite(coords.lat) && Number.isFinite(coords.lon)) {
        params.set('lat', coords.lat.toFixed(4));
        params.set('lon', coords.lon.toFixed(4));
        if (coords.cc) params.set('cc', coords.cc);
        if (coords.city) params.set('city', coords.city);
    }
    const qs = params.toString() ? `?${params.toString()}` : '';

    // Strict self-hosting isolation: only query same-origin `./api/rf-context` by default
    // (or an explicit opt-in URL if a self-hoster sets `globalThis.__TEKKSDR_RF_CONTEXT_URL`).
    // Never automatically phone home to `sdr.om7tek.com` from third-party/self-hosted origins.
    const optInBase =
        typeof globalThis.__TEKKSDR_RF_CONTEXT_URL === 'string'
            ? globalThis.__TEKKSDR_RF_CONTEXT_URL.trim()
            : '';
    const endpoints = [optInBase ? `${optInBase}${qs}` : `./api/rf-context${qs}`];

    for (const ep of endpoints) {
        try {
            const r = await fetchWithTimeout(
                ep,
                {
                    headers: {
                        'Accept': 'application/json',
                        'X-TekkSDR-Client': 'wasm-1',
                    },
                    cache: 'no-store',
                },
                9500
            );
            if (r.ok) {
                const payload = await r.json();
                if (payload && typeof payload.latitude === 'number' && Number.isFinite(payload.latitude) && payload.countryCode) {
                    const normalized = {
                        city: typeof payload.city === 'string' ? payload.city : '',
                        region: typeof payload.region === 'string' ? payload.region : '',
                        countryCode: String(payload.countryCode || ''),
                        continentCode: typeof payload.continentCode === 'string' ? payload.continentCode : '',
                        latitude: payload.latitude,
                        longitude: Number.isFinite(payload.longitude) ? payload.longitude : 0,
                        fmStations: Array.isArray(payload.fmStations) ? payload.fmStations : [],
                        nearbyRepeaters: Array.isArray(payload.nearbyRepeaters) ? payload.nearbyRepeaters : [],
                        nearbyAirports: Array.isArray(payload.nearbyAirports) ? payload.nearbyAirports : [],
                        verifiedSources: Array.isArray(payload.verifiedSources) ? payload.verifiedSources : [],
                    };
                    tekksdrLog('INF', 'GeoRF', `Loaded verified RF presets for ${normalized.city || normalized.countryCode} (${normalized.fmStations.length} FM, ${normalized.nearbyRepeaters.length} repeaters, ${normalized.nearbyAirports.length} airports)`);
                    return JSON.stringify(normalized);
                }
            }
        } catch (e) {
            tekksdrLog('WRN', 'GeoRF', `RF context endpoint ${ep} unavailable: ${e?.message || e}`);
        }
    }

    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || '';
    const base = inferOfflineTimezoneFallback(tz);
    return JSON.stringify({
        region: '',
        ...base,
        fmStations: [],
        nearbyAirports: [],
        nearbyRepeaters: [],
        verifiedSources: ['ITU Bandplan (Offline)'],
        repeaterbookConfigured: false,
    });
}
"#)]
    extern "C" {
        pub fn js_console_mirror(level: &str, subsystem: &str, message: &str);
        pub fn js_register_log_hook(cb: &js_sys::Function);
        pub fn js_set_usb_verbose_trace(enabled: bool);
        pub fn js_is_android() -> bool;
        pub fn js_is_android_webview() -> bool;
        pub fn js_open_in_android_chrome();
        pub fn js_env_summary() -> String;
        pub fn js_copy_to_clipboard(text: &str);

        pub fn js_audio_unlock_gesture();
        #[wasm_bindgen(catch)]
        pub async fn js_audio_init() -> Result<JsValue, JsValue>;
        pub fn js_audio_sample_rate() -> f32;
        pub fn js_audio_state_label() -> String;
        pub fn js_audio_push_interleaved(samples: &[f32]);

        pub fn js_webusb_supported() -> bool;
        pub fn js_webusb_request_device_promise(filters_json: &str) -> js_sys::Promise;
        pub fn js_webusb_set_stream_owner(dev_id: u32, active: bool);
        pub fn js_webusb_is_stream_owned(dev_id: u32) -> bool;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_acquire_stream_owner(dev_id: u32) -> Result<(), JsValue>;
        pub fn js_webusb_begin_probe(dev_id: u32) -> bool;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_end_probe(dev_id: u32) -> Result<(), JsValue>;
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
        pub async fn js_webusb_clear_halt_in(
            dev_id: u32,
            endpoint_number: u8,
        ) -> Result<(), JsValue>;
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
        pub fn js_webusb_start_isoc_stream(
            dev_id: u32,
            endpoint_number: u8,
            packet_size: u32,
            num_packets: u32,
            num_urbs: u32,
            on_chunk: &js_sys::Function,
            on_error: &js_sys::Function,
        );
        pub fn js_webusb_stop_bulk_stream(dev_id: u32);
        pub fn js_take_usb_hotplug_dirty() -> bool;
        pub fn js_is_known_rsp_serial(serial: &str) -> bool;
        pub fn js_mark_known_rsp_serial(serial: &str);
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_close(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_evict(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_disconnect(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_fetch_binary_asset(url: &str) -> Result<JsValue, JsValue>;

        pub fn js_webhid_supported() -> bool;
        pub fn js_take_hid_or_audio_hotplug_dirty() -> bool;
        #[wasm_bindgen(catch)]
        pub async fn js_webhid_list_paired() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webhid_pair_funcube() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webhid_fcd_send(report_bytes: &[u8]) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_audio_iq_list_inputs() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_audio_iq_start(
            device_id: &str,
            sample_rate: u32,
            on_chunk: &js_sys::Function,
            on_error: &js_sys::Function,
        ) -> Result<JsValue, JsValue>;
        pub fn js_audio_iq_stop();

        #[wasm_bindgen(catch)]
        pub async fn js_lna_query_permissions() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_lna_request_access(
            raw_url: &str,
            port_hint: u16,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_ws_connect(
            raw_url: &str,
            on_chunk: &js_sys::Function,
            on_close: &js_sys::Function,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_ws_send_text(conn_id: u32, text: &str) -> Result<(), JsValue>;
        pub fn js_net_close(conn_id: u32);

        pub fn js_download_file(filename: &str, mime_type: &str, bytes: &[u8]);
        pub fn js_timestamp_tag() -> String;
        pub fn js_iso_local_time() -> String;
        #[wasm_bindgen(catch)]
        pub async fn js_fetch_local_rf_context(prefer_precise: bool) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_request_landscape_fullscreen() -> Result<JsValue, JsValue>;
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
    pub fn js_set_usb_verbose_trace(_enabled: bool) {}
    pub fn js_is_android() -> bool {
        false
    }
    pub fn js_is_android_webview() -> bool {
        false
    }
    pub fn js_open_in_android_chrome() {}
    pub fn js_env_summary() -> String {
        "native-test".to_string()
    }
    pub fn js_copy_to_clipboard(_text: &str) {}
    pub fn js_audio_unlock_gesture() {}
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
    pub fn js_take_usb_hotplug_dirty() -> bool {
        false
    }
    pub fn js_is_known_rsp_serial(_serial: &str) -> bool {
        false
    }
    pub fn js_mark_known_rsp_serial(_serial: &str) {}
    pub fn js_webhid_supported() -> bool {
        false
    }
    pub fn js_take_hid_or_audio_hotplug_dirty() -> bool {
        false
    }
    pub fn js_download_file(_filename: &str, _mime_type: &str, _bytes: &[u8]) {}
    pub fn js_timestamp_tag() -> String {
        "00-00-00_01-01-2026".to_string()
    }
    pub fn js_iso_local_time() -> String {
        "2026-12-29 04:00:00".to_string()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_stub::*;
