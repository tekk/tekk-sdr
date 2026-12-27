#!/usr/bin/env python3
"""
TekkSDR Local HTTP + WebSocket SDR Gateway Server (default: http://127.0.0.1:18420)
- Serves the static Rust/WebAssembly TekkSDR frontend from ./web
- Exposes /ws/usrp for Ettus USRP & MicroPhase ANTSDR (via /opt/antsdr-uhd / libuhd)
- Exposes /ws/tcp for local LAN raw-TCP SDR servers (rtl_tcp, SpyServer, iiod, SoapyRemote)
"""

import argparse
import asyncio
import ctypes
import json
import logging
import math
import os
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

ANTSDR_UHD_LIB = "/opt/antsdr-uhd/lib"
ANTSDR_UHD_PY = "/opt/antsdr-uhd/lib/python3.14/site-packages"

# Ensure dynamic linker finds /opt/antsdr-uhd/lib/libuhd.so.4.1.0 before importing uhd
if os.path.isdir(ANTSDR_UHD_LIB) and os.environ.get("_TEKKSDR_REEXEC") != "1":
    ld_cur = os.environ.get("LD_LIBRARY_PATH", "")
    if ANTSDR_UHD_LIB not in ld_cur.split(":"):
        env = dict(os.environ)
        env["LD_LIBRARY_PATH"] = f"{ANTSDR_UHD_LIB}:{ld_cur}" if ld_cur else ANTSDR_UHD_LIB
        env["_TEKKSDR_REEXEC"] = "1"
        os.execve(sys.executable, [sys.executable, *sys.argv], env)

if os.path.isdir(ANTSDR_UHD_PY) and ANTSDR_UHD_PY not in sys.path:
    sys.path.insert(0, ANTSDR_UHD_PY)

from aiohttp import WSMsgType, web
import numpy as np

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s [%(levelname)s] %(message)s",
)
log = logging.getLogger("tekksdr")

WEB_ROOT = Path(__file__).resolve().parent / "web"

MIME_OVERRIDES = {
    ".wasm": "application/wasm",
    ".js": "text/javascript; charset=utf-8",
    ".html": "text/html; charset=utf-8",
    ".webmanifest": "application/manifest+json",
    ".json": "application/json",
    ".css": "text/css; charset=utf-8",
}


def probe_usrp_network(host: str, timeout: float = 0.8) -> dict:
    """Fast non-blocking preflight probe for ANTSDR (UDP 49100), Ettus USRP (UDP 49152/49600), and IIO (TCP 30431)."""
    result = {
        "host": host,
        "antsdr_49100": False,
        "antsdr_model": "",
        "antsdr_serial": "",
        "ettus_49152": False,
        "iio_30431": False,
        "icmp_ping": False,
    }

    # 1. MicroPhase ANTSDR E200 / E310 discovery on UDP 49100
    try:
        u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        u.settimeout(timeout)
        pkt = struct.pack("!IIII32s8s", ord("1"), ord("m"), ord("9"), ord("j"), b"\x00" * 32, b"\x00" * 8)
        u.sendto(pkt, (host, 49100))
        data, _ = u.recvfrom(512)
        if len(data) >= 16:
            chk, cid, ser, auth = struct.unpack("!IIII", data[:16])
            if chk == ord("1") and cid == ord("M"):
                result["antsdr_49100"] = True
                if len(data) >= 56:
                    serial_raw = data[16:48].split(b"\x00", 1)[0].decode("ascii", "ignore").strip()
                    board_raw = data[48:56].split(b"\x00", 1)[0].decode("ascii", "ignore").strip()
                    result["antsdr_serial"] = serial_raw
                    result["antsdr_model"] = board_raw or "E200"
        u.close()
    except Exception:
        pass

    # 2. Ettus USRP2 / N2xx / X3xx discovery on UDP 49152
    if not result["antsdr_49100"]:
        try:
            u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            u.settimeout(timeout)
            u.sendto(struct.pack("!II", 11, ord("a")) + b"\x00" * 28, (host, 49152))
            data, _ = u.recvfrom(512)
            if data:
                result["ettus_49152"] = True
            u.close()
        except Exception:
            pass

    # 3. Analog Devices / ANTSDR IIO firmware on TCP 30431
    try:
        s = socket.create_connection((host, 30431), timeout=0.4)
        s.close()
        result["iio_30431"] = True
    except Exception:
        pass

    # 4. Quick 1-packet ICMP ping check
    if not (result["antsdr_49100"] or result["ettus_49152"] or result["iio_30431"]):
        try:
            rc = subprocess.call(
                ["ping", "-c", "1", "-W", "1", host],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            result["icmp_ping"] = (rc == 0)
        except Exception:
            pass

    return result


async def handle_ws_usrp(request: web.Request) -> web.WebSocketResponse:
    ws = web.WebSocketResponse(max_msg_size=4 * 1024 * 1024)
    await ws.prepare(request)
    log.info("[/ws/usrp] Client connected from %s", request.remote)

    stop_event = threading.Event()
    cmd_queue: " list[dict] " = []
    cmd_lock = threading.Lock()
    worker_thread: threading.Thread | None = None
    loop = asyncio.get_running_loop()

    def send_json_threadsafe(payload: dict):
        raw = json.dumps(payload).encode("utf-8")
        asyncio.run_coroutine_threadsafe(ws.send_bytes(raw), loop)

    def send_iq_threadsafe(raw_bytes: bytes):
        asyncio.run_coroutine_threadsafe(ws.send_bytes(raw_bytes), loop)

    def usrp_worker(open_cfg: dict):
        host = str(open_cfg.get("host", "192.168.5.10")).strip() or "192.168.5.10"
        extra_args = str(open_cfg.get("args", "")).strip()
        freq = float(open_cfg.get("freq", 100_100_000))
        rate = float(open_cfg.get("rate", 2_000_000))
        gain = float(open_cfg.get("gain", 45.0))
        agc = bool(open_cfg.get("agc", False))
        antenna = str(open_cfg.get("antenna", "RX2")).strip() or "RX2"
        channel = int(open_cfg.get("channel", 0))

        log.info("[USRP] Probing %s...", host)
        probe = probe_usrp_network(host)
        log.info("[USRP] Preflight probe result: %s", probe)

        if not (probe["antsdr_49100"] or probe["ettus_49152"] or probe["icmp_ping"] or probe["iio_30431"]):
            msg = (
                f"USRP at {host} is unreachable on the local network "
                f"(no ARP/ICMP response and no UHD UDP 49100/49152 or IIO 30431 reply). "
                f"Check USRP power, Ethernet link, and IP {host}."
            )
            log.error("[USRP] %s", msg)
            send_json_threadsafe({"type": "error", "message": msg})
            return

        if probe["iio_30431"] and not (probe["antsdr_49100"] or probe["ettus_49152"]):
            log.info("[USRP] %s exposes libiio port 30431; streaming via IIOD fallback", host)

        try:
            import uhd
        except Exception as exc:
            msg = f"Failed to import Python UHD library: {exc}"
            log.exception(msg)
            send_json_threadsafe({"type": "error", "message": msg})
            return

        addr_parts = [f"addr={host}"]
        if probe["antsdr_49100"] and "type=" not in extra_args:
            addr_parts.append("type=ant")
            if probe["antsdr_model"] and "product=" not in extra_args:
                addr_parts.append(f"product={probe['antsdr_model']}")
        if extra_args:
            addr_parts.append(extra_args)
        uhd_args = ",".join(addr_parts)

        try:
            log.info("[USRP] Opening MultiUSRP(%r)...", uhd_args)
            usrp = uhd.usrp.MultiUSRP(uhd_args)
            mboard_name = usrp.get_mboard_name(0)
            usrp.set_rx_rate(rate, channel)
            actual_rate = int(round(usrp.get_rx_rate(channel)))
            usrp.set_rx_freq(uhd.libpyuhd.types.tune_request(freq), channel)
            try:
                usrp.set_rx_antenna(antenna, channel)
            except Exception as ant_err:
                log.warning("[USRP] set_rx_antenna(%s) warning: %s", antenna, ant_err)
            try:
                usrp.set_rx_bandwidth(max(rate * 0.85, 200e3), channel)
            except Exception:
                pass
            try:
                usrp.set_rx_agc(agc, channel)
            except Exception:
                pass
            if not agc:
                usrp.set_rx_gain(gain, channel)

            st_args = uhd.usrp.StreamArgs("sc16", "sc16")
            st_args.channels = [channel]
            streamer = usrp.get_rx_stream(st_args)
            max_samps = max(streamer.get_max_num_samps(), 4096)
            recv_samps = min(max(max_samps * 4, 8192), 16384)
            recv_buf = np.zeros((1, recv_samps * 2), dtype=np.int16)
            md = uhd.types.RXMetadata()

            stream_cmd = uhd.types.StreamCMD(uhd.types.StreamMode.start_cont)
            stream_cmd.stream_now = True
            streamer.issue_stream_cmd(stream_cmd)

            send_json_threadsafe(
                {
                    "type": "info",
                    "device": mboard_name,
                    "rate": actual_rate,
                    "message": f"Streaming USRP {mboard_name} ({host})",
                }
            )
            log.info("[USRP] Streaming %s @ %.3f MS/s, %.6f MHz", mboard_name, actual_rate / 1e6, freq / 1e6)

            while not stop_event.is_set():
                pending = []
                with cmd_lock:
                    if cmd_queue:
                        pending = list(cmd_queue)
                        cmd_queue.clear()
                for c in pending:
                    ck = c.get("cmd")
                    if ck == "tune":
                        nf = float(c.get("freq", freq))
                        usrp.set_rx_freq(uhd.libpyuhd.types.tune_request(nf), channel)
                    elif ck == "gain":
                        nagc = bool(c.get("agc", False))
                        ngain = float(c.get("gain", gain))
                        nant = str(c.get("antenna", antenna))
                        try:
                            usrp.set_rx_antenna(nant, channel)
                        except Exception:
                            pass
                        try:
                            usrp.set_rx_agc(nagc, channel)
                        except Exception:
                            pass
                        if not nagc:
                            usrp.set_rx_gain(ngain, channel)

                # Receive sc16 pairs directly from UHD
                samps = streamer.recv(recv_buf, md, 0.1)
                if samps > 0:
                    send_iq_threadsafe(recv_buf[0, : samps * 2].tobytes())

            stop_cmd = uhd.types.StreamCMD(uhd.types.StreamMode.stop_cont)
            streamer.issue_stream_cmd(stop_cmd)
            log.info("[USRP] Stopped stream on %s", host)
        except Exception as exc:
            msg = f"UHD error ({uhd_args}): {exc}"
            log.exception(msg)
            send_json_threadsafe({"type": "error", "message": msg})

    try:
        async for msg in ws:
            if msg.type in (WSMsgType.TEXT, WSMsgType.BINARY):
                raw = msg.data.encode("utf-8") if isinstance(msg.data, str) else msg.data
                try:
                    cmd = json.loads(raw.decode("utf-8"))
                except Exception:
                    continue
                if cmd.get("cmd") == "open" and worker_thread is None:
                    worker_thread = threading.Thread(target=usrp_worker, args=(cmd,), daemon=True)
                    worker_thread.start()
                else:
                    with cmd_lock:
                        cmd_queue.append(cmd)
            elif msg.type in (WSMsgType.ERROR, WSMsgType.CLOSE):
                break
    finally:
        stop_event.set()
        if worker_thread is not None:
            worker_thread.join(timeout=2.0)
        log.info("[/ws/usrp] Session closed")

    return ws


async def handle_ws_rtlsdr(request: web.Request) -> web.WebSocketResponse:
    """Direct librtlsdr.so USB streaming bridge (rtl_tcp binary framing over WebSocket)
    used automatically when an embedded Electron <webview> auto-cancels the WebUSB chooser."""
    ws = web.WebSocketResponse(max_msg_size=4 * 1024 * 1024)
    await ws.prepare(request)
    log.info("[/ws/rtlsdr] Client connected from %s", request.remote)

    try:
        librtl = ctypes.CDLL("/usr/lib/librtlsdr.so")
    except Exception as exc:
        await ws.close(code=1011, message=f"librtlsdr unavailable: {exc}".encode("utf-8")[:120])
        return ws

    dev_p = ctypes.c_void_p()
    rc = librtl.rtlsdr_open(ctypes.byref(dev_p), 0)
    if rc != 0 or not dev_p.value:
        msg = f"rtlsdr_open(0) failed with code {rc} (device busy or disconnected)"
        log.error("[/ws/rtlsdr] %s", msg)
        await ws.close(code=1011, message=msg.encode("utf-8")[:120])
        return ws

    tuner_type = librtl.rtlsdr_get_tuner_type(dev_p)
    librtl.rtlsdr_set_sample_rate(dev_p, 2_400_000)
    librtl.rtlsdr_set_center_freq(dev_p, 100_100_000)
    librtl.rtlsdr_set_tuner_gain_mode(dev_p, 0)
    librtl.rtlsdr_reset_buffer(dev_p)

    # Send 12-byte RTL0 handshake header
    await ws.send_bytes(b"RTL0" + struct.pack("!II", tuner_type, 29))

    stop_event = threading.Event()
    cmd_buf = bytearray()
    cmd_lock = threading.Lock()
    loop = asyncio.get_running_loop()

    def apply_rtl_tcp_cmd(cmd: int, param: int):
        if cmd == 0x01:
            librtl.rtlsdr_set_center_freq(dev_p, ctypes.c_uint32(param))
        elif cmd == 0x02:
            librtl.rtlsdr_set_sample_rate(dev_p, ctypes.c_uint32(param))
        elif cmd == 0x03:
            librtl.rtlsdr_set_tuner_gain_mode(dev_p, ctypes.c_int(param))
        elif cmd == 0x04:
            librtl.rtlsdr_set_tuner_gain(dev_p, ctypes.c_int(param))
        elif cmd == 0x05:
            sppm = struct.unpack("!i", struct.pack("!I", param))[0]
            librtl.rtlsdr_set_freq_correction(dev_p, ctypes.c_int(sppm))
        elif cmd == 0x08:
            librtl.rtlsdr_set_agc_mode(dev_p, ctypes.c_int(param))
        elif cmd == 0x09:
            librtl.rtlsdr_set_direct_sampling(dev_p, ctypes.c_int(param))
        elif cmd == 0x0A:
            librtl.rtlsdr_set_offset_tuning(dev_p, ctypes.c_int(param))
        elif cmd == 0x0E and hasattr(librtl, "rtlsdr_set_bias_tee"):
            librtl.rtlsdr_set_bias_tee(dev_p, ctypes.c_int(param))

    def rtl_reader():
        buf = (ctypes.c_uint8 * 65536)()
        n_read = ctypes.c_int(0)
        try:
            while not stop_event.is_set():
                pending_cmds = []
                with cmd_lock:
                    while len(cmd_buf) >= 5:
                        c = cmd_buf[0]
                        p = struct.unpack("!I", cmd_buf[1:5])[0]
                        del cmd_buf[:5]
                        pending_cmds.append((c, p))
                for c, p in pending_cmds:
                    apply_rtl_tcp_cmd(c, p)

                r = librtl.rtlsdr_read_sync(dev_p, buf, 65536, ctypes.byref(n_read))
                if r != 0:
                    break
                if n_read.value > 0:
                    chunk = ctypes.string_at(buf, n_read.value)
                    asyncio.run_coroutine_threadsafe(ws.send_bytes(chunk), loop)
        finally:
            librtl.rtlsdr_close(dev_p)
            log.info("[/ws/rtlsdr] Closed RTL-SDR device")

    reader_thread = threading.Thread(target=rtl_reader, daemon=True)
    reader_thread.start()

    try:
        async for msg in ws:
            if msg.type == WSMsgType.BINARY:
                with cmd_lock:
                    cmd_buf.extend(msg.data)
            elif msg.type in (WSMsgType.CLOSE, WSMsgType.ERROR):
                break
    finally:
        stop_event.set()
        reader_thread.join(timeout=2.0)

    return ws


async def handle_ws_tcp(request: web.Request) -> web.WebSocketResponse:
    host = request.query.get("host", "127.0.0.1").strip()
    port = int(request.query.get("port", "1234"))
    ws = web.WebSocketResponse(max_msg_size=4 * 1024 * 1024)
    await ws.prepare(request)
    log.info("[/ws/tcp] Bridging WebSocket <-> TCP %s:%d", host, port)

    try:
        reader, writer = await asyncio.wait_for(asyncio.open_connection(host, port), timeout=2.5)
    except Exception as exc:
        log.warning("[/ws/tcp] TCP connect %s:%d failed: %s", host, port, exc)
        await ws.close(code=1011, message=f"TCP {host}:{port} failed: {exc}".encode("utf-8")[:120])
        return ws

    async def tcp_to_ws():
        try:
            while not ws.closed:
                chunk = await reader.read(32768)
                if not chunk:
                    break
                await ws.send_bytes(chunk)
        except Exception:
            pass
        finally:
            if not ws.closed:
                await ws.close()

    pump_task = asyncio.create_task(tcp_to_ws())
    try:
        async for msg in ws:
            if msg.type == WSMsgType.BINARY:
                writer.write(msg.data)
                await writer.drain()
            elif msg.type == WSMsgType.TEXT:
                writer.write(msg.data.encode("utf-8"))
                await writer.drain()
            elif msg.type in (WSMsgType.CLOSE, WSMsgType.ERROR):
                break
    finally:
        pump_task.cancel()
        try:
            writer.close()
            await writer.wait_closed()
        except Exception:
            pass

    return ws


_REPEATER_CACHE: dict = {"ts": 0.0, "rows": []}


def _load_hearham_repeaters() -> list:
    now = time.time()
    if _REPEATER_CACHE["rows"] and (now - _REPEATER_CACHE["ts"]) < 3600:
        return _REPEATER_CACHE["rows"]
    try:
        req = urllib.request.Request(
            "https://hearham.com/api/repeaters/v1",
            headers={"User-Agent": "TekkSDR/0.1"},
        )
        with urllib.request.urlopen(req, timeout=5) as resp:
            rows = json.loads(resp.read().decode("utf-8", "ignore"))
            if isinstance(rows, list):
                _REPEATER_CACHE["rows"] = rows
                _REPEATER_CACHE["ts"] = now
                return rows
    except Exception as exc:
        log.warning("[/api/repeaters] HearHam fetch warning: %s", exc)
    return _REPEATER_CACHE["rows"]


async def handle_api_repeaters(request: web.Request) -> web.Response:
    try:
        lat = float(request.query.get("lat", "0"))
        lon = float(request.query.get("lon", "0"))
    except ValueError:
        return web.json_response([])

    rows = await asyncio.to_thread(_load_hearham_repeaters)
    matches = []
    for r in rows:
        try:
            rlat = float(r.get("latitude", 0))
            rlon = float(r.get("longitude", 0))
            freq = int(r.get("frequency", 0))
            if freq < 28_000_000 or freq > 1_300_000_000:
                continue
            dlat = math.radians(rlat - lat)
            dlon = math.radians(rlon - lon)
            a = (
                math.sin(dlat / 2) ** 2
                + math.cos(math.radians(lat)) * math.cos(math.radians(rlat)) * math.sin(dlon / 2) ** 2
            )
            dist_km = 12742.0 * math.atan2(math.sqrt(a), math.sqrt(max(0.0, 1.0 - a)))
            if dist_km <= 125.0:
                matches.append(
                    {
                        "callsign": str(r.get("callsign", "")).strip(),
                        "city": str(r.get("city", "")).strip(),
                        "mode": str(r.get("mode", "FM")).strip() or "FM",
                        "frequencyHz": freq,
                        "distanceKm": round(dist_km, 1),
                    }
                )
        except Exception:
            continue

    matches.sort(key=lambda x: x["distanceKm"])
    seen_freq = set()
    unique = []
    for m in matches:
        if m["frequencyHz"] not in seen_freq and m["callsign"]:
            seen_freq.add(m["frequencyHz"])
            unique.append(m)
            if len(unique) >= 16:
                break
    return web.json_response(unique)


async def handle_static(request: web.Request) -> web.StreamResponse:
    rel = request.match_info.get("path", "") or "index.html"
    target = (WEB_ROOT / rel).resolve()
    if not str(target).startswith(str(WEB_ROOT)) or not target.is_file():
        return web.Response(status=404, text="Not Found")

    ctype = MIME_OVERRIDES.get(target.suffix.lower())
    headers = {
        "Cache-Control": "no-store, no-cache, must-revalidate, max-age=0",
    }
    resp = web.FileResponse(target, headers=headers)
    if ctype:
        resp.content_type = ctype.split(";")[0]
    return resp


def main():
    parser = argparse.ArgumentParser(description="TekkSDR WebAssembly + USRP/Network Server")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=18420)
    args = parser.parse_args()

    app = web.Application()
    app.router.add_get("/api/repeaters", handle_api_repeaters)
    app.router.add_get("/ws/usrp", handle_ws_usrp)
    app.router.add_get("/ws/rtlsdr", handle_ws_rtlsdr)
    app.router.add_get("/ws/tcp", handle_ws_tcp)
    app.router.add_get("/", handle_static)
    app.router.add_get("/{path:.*}", handle_static)

    threading.Thread(target=_load_hearham_repeaters, daemon=True).start()
    log.info("Starting TekkSDR server on http://%s:%d (serving %s)", args.host, args.port, WEB_ROOT)
    web.run_app(app, host=args.host, port=args.port, print=None)


if __name__ == "__main__":
    main()
