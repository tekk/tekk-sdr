//! Browser capability bindings for WebAudio (AudioWorklet), WebUSB,
//! Chrome Local Network Access + WebSocket IQ streaming, and WAV file downloads.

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
    let isocInEp = 0;
    let isocPacketSize = 0;

    if (dev.configuration) {
        if (preferredInterface === 255) {
            for (const iface of dev.configuration.interfaces) {
                const alt = iface.alternates[0];
                if (!alt) continue;
                const hasIn = alt.endpoints.some(
                    (e) => (e.type === 'bulk' || e.type === 'isochronous') && e.direction === 'in'
                );
                const hasOut = alt.endpoints.some((e) => e.type === 'bulk' && e.direction === 'out');
                if (alt.interfaceClass === 0xff && (hasIn || hasOut)) {
                    ifaceNum = iface.interfaceNumber;
                    break;
                }
            }
            if (ifaceNum === 255 && dev.configuration.interfaces.length > 0) {
                ifaceNum = dev.configuration.interfaces[0].interfaceNumber;
            }
        }

        const claimed = dev.configuration.interfaces.find((i) => i.interfaceNumber === ifaceNum);
        if (!claimed || !claimed.claimed) {
            try {
                await dev.claimInterface(ifaceNum);
            } catch (err) {
                throw new Error(
                    `Unable to claim USB interface ${ifaceNum}: ${err.message || err}. ` +
                    `Close any other browser tab or SDR app using this device, and on Linux ensure udev rules grant user access and kernel DVB/SDR drivers are unloaded.`
                );
            }
        }
        if (altSetting === -2 && claimed && claimed.alternates) {
            const bulkAlt = claimed.alternates.find(
                (a) => a.endpoints && a.endpoints.some((e) => e.type === 'bulk' && e.direction === 'in')
            );
            if (bulkAlt) {
                try { await dev.selectAlternateInterface(ifaceNum, bulkAlt.alternateSetting); } catch (_) {}
            }
        } else if (altSetting === -3 && claimed && claimed.alternates) {
            const isocAlt = claimed.alternates.find(
                (a) => a.endpoints && a.endpoints.some((e) => e.type === 'isochronous' && e.direction === 'in')
            );
            if (isocAlt) {
                try { await dev.selectAlternateInterface(ifaceNum, isocAlt.alternateSetting); } catch (_) {}
            }
        } else if (altSetting >= 0) {
            try { await dev.selectAlternateInterface(ifaceNum, altSetting); } catch (_) {}
        }

        const activeAlt = claimed?.alternate || claimed?.alternates?.[0];
        if (activeAlt && activeAlt.endpoints) {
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

export async function js_webusb_control_in(devId, requestType, recipient, request, value, index, length) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await withUsbControlTimeout(
        dev.controlTransferIn({ requestType, recipient, request, value, index }, length),
        2500,
        `USB controlTransferIn (req=0x${request.toString(16)})`
    );
    if (res.status !== 'ok') {
        throw new Error(`USB controlTransferIn failed with status: ${res.status}`);
    }
    return new Uint8Array(res.data.buffer, res.data.byteOffset, res.data.byteLength);
}

export async function js_webusb_control_out(devId, requestType, recipient, request, value, index, data) {
    const dev = usbDevices.get(devId);
    if (!dev) throw new Error('USB device disconnected');
    const res = await withUsbControlTimeout(
        dev.controlTransferOut({ requestType, recipient, request, value, index }, data),
        2500,
        `USB controlTransferOut (req=0x${request.toString(16)})`
    );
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
    const state = { active: true };
    usbStreams.set(devId, state);
    const pktLen = Math.max(512, packetSize | 0);
    const pktCount = Math.max(4, Math.min(numPackets | 0, 128));
    const lengths = new Array(pktCount).fill(pktLen);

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
                    onChunk(merged);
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

    const count = Math.max(1, Math.min(numUrbs | 0, 8));
    for (let i = 0; i < count; i++) {
        pumpOneIsocUrb();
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
        if (dev.opened) {
            if (dev.configuration && dev.configuration.interfaces) {
                for (const iface of dev.configuration.interfaces) {
                    if (iface.claimed) {
                        try { await dev.releaseInterface(iface.interfaceNumber); } catch (_) {}
                    }
                }
            }
            await dev.close();
        }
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

export async function js_fetch_binary_asset(url) {
    const r = await fetch(url, { cache: 'force-cache' });
    if (!r.ok) {
        throw new Error(`Failed to load firmware image ${url} (HTTP ${r.status})`);
    }
    const buf = await r.arrayBuffer();
    return new Uint8Array(buf);
}

// ---------------- WebHID (FUNcube Dongle Pro / Pro+) & Raw Stereo USB Audio IQ ----------------

let fcdHidDevice = null;
let audioIqCapture = {
    ctx: null,
    stream: null,
    source: null,
    proc: null,
    muteGain: null,
    active: false,
};

export function js_webhid_supported() {
    return Boolean(globalThis.navigator && globalThis.navigator.hid);
}

export async function js_webhid_pair_funcube() {
    if (!js_webhid_supported()) {
        throw new Error('WebHID is not available in this browser (use Chromium/Chrome/Edge over HTTPS or localhost).');
    }
    const devs = await navigator.hid.requestDevice({
        filters: [
            { vendorId: 0x04d8, productId: 0xfb56 }, // FUNcube Dongle Pro
            { vendorId: 0x04d8, productId: 0xfb31 }, // FUNcube Dongle Pro+
        ],
    });
    if (!devs || devs.length === 0) {
        throw new Error('No FUNcube HID device selected');
    }
    fcdHidDevice = devs[0];
    if (!fcdHidDevice.opened) {
        await fcdHidDevice.open();
    }
    return fcdHidDevice.productName || 'FUNcube Dongle';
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
    const ctx = new AudioCtx({ sampleRate, latencyHint: 'interactive' });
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
    return JSON.stringify({
        sampleRate: Math.round(ctx.sampleRate || sampleRate),
        label: (track && track.label) ? track.label : 'USB Stereo Audio IQ',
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

    // Trigger Chrome's native "wants to look for and connect to any device on your local network"
    // popup using fetch() with explicit `targetAddressSpace` before opening the WebSocket stream.
    const probePort = parsed.port > 0 && parsed.port <= 65535 ? parsed.port : 80;
    const probeUrl = `http://${formatHostForUrl(parsed.host)}:${probePort}/`;
    console.info(`[TekkSDR LNA] Requesting Chrome ${targetSpace} network permission via ${probeUrl}`);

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
                    reject(new Error(`Timed out connecting to ${wsUrl}`));
                }
            }, timeoutMs)
            : null;

        ws.onopen = () => {
            if (timer) clearTimeout(timer);
            settled = true;
            console.info('[TekkSDR WS] Connected via WebSocket:', wsUrl);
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
                reject(new Error(`WebSocket connection to ${wsUrl} failed.`));
            }
        };
        ws.onclose = (ev) => {
            if (timer) clearTimeout(timer);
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

async function fetchWithTimeout(url, opts = {}, timeoutMs = 8000) {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), timeoutMs);
    try {
        return await fetch(url, { ...opts, signal: ctrl.signal });
    } finally {
        clearTimeout(timer);
    }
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

export async function js_fetch_local_rf_context() {
    // Query the Cloudflare Pages Edge Worker / local server.py verified RF directory endpoint.
    // Performs all FMLIST, RepeaterBook, SZR, and OurAirports lookups at the edge so mobile
    // browsers never download multi-megabyte CSVs or get blocked by 3rd-party Geo-IP trackers.
    try {
        const r = await fetchWithTimeout('./api/rf-context', { headers: { 'Accept': 'application/json' } }, 9500);
        if (r.ok) {
            const payload = await r.json();
            if (payload && typeof payload.latitude === 'number') {
                console.info('[TekkSDR RF] Loaded verified RF frequencies:', payload);
                return JSON.stringify(payload);
            }
        }
    } catch (e) {
        console.warn('[TekkSDR RF] Edge RF context unavailable, falling back to timezone ITU/CEPT allocations:', e);
    }

    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || '';
    const base = TZ_FALLBACKS[tz] || {
        city: '',
        countryCode: 'SK',
        continentCode: 'EU',
        latitude: 48.7386,
        longitude: 19.1477,
    };
    return JSON.stringify({
        region: '',
        ...base,
        fmStations: [],
        nearbyAirports: [],
        nearbyRepeaters: [],
        verifiedSources: ['ITU/CEPT'],
        repeaterbookConfigured: false,
    });
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        pub async fn js_audio_init() -> Result<JsValue, JsValue>;
        pub fn js_audio_sample_rate() -> f32;
        pub fn js_audio_state_label() -> String;
        pub fn js_audio_push_interleaved(samples: &[f32]);

        pub fn js_webusb_supported() -> bool;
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
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_close(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_webusb_disconnect(dev_id: u32) -> Result<(), JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn js_fetch_binary_asset(url: &str) -> Result<JsValue, JsValue>;

        pub fn js_webhid_supported() -> bool;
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
        pub async fn js_fetch_local_rf_context() -> Result<JsValue, JsValue>;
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
    pub fn js_webhid_supported() -> bool {
        false
    }
    pub fn js_download_file(_filename: &str, _mime_type: &str, _bytes: &[u8]) {}
    pub fn js_timestamp_tag() -> String {
        "00-00-00_01-01-2026".to_string()
    }
    pub fn js_iso_local_time() -> String {
        "2026-12-28 17:45:00".to_string()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_stub::*;
