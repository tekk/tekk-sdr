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
    ".img": "application/octet-stream",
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


_RF_CACHE: dict = {}
_AIRPORTS_INDEX: list[dict] | None = None

ISO2_TO_ITU = {
    "AW": "ABW", "AF": "AFG", "AI": "AIA", "AL": "ALB", "DZ": "ALG", "AD": "AND", "AR": "ARG",
    "AM": "ARM", "SA": "ARS", "AG": "ATG", "AU": "AUS", "AT": "AUT", "AZ": "AZE", "BR": "B",
    "BS": "BAH", "BE": "BEL", "BM": "BER", "BQ": "BES", "BD": "BGD", "BH": "BHR", "BA": "BIH",
    "BL": "BLM", "BY": "BLR", "BZ": "BLZ", "BO": "BOL", "BB": "BRB", "BT": "BTN", "BG": "BUL",
    "CA": "CAN", "CL": "CHL", "CN": "CHN", "CK": "CKH", "CO": "CLM", "LK": "CLN", "CR": "CTR",
    "CU": "CUB", "CW": "CUW", "VA": "CVA", "KY": "CYM", "CY": "CYP", "CZ": "CZE", "DE": "D",
    "DM": "DMA", "DK": "DNK", "DO": "DOM", "ES": "E", "EG": "EGY", "EC": "EQA", "EE": "EST",
    "FR": "F", "FI": "FIN", "FJ": "FJI", "FK": "FLK", "FO": "FRO", "FM": "FSM", "GB": "G",
    "GE": "GEO", "GI": "GIB", "GP": "GLP", "GR": "GRC", "GD": "GRD", "GL": "GRL", "GT": "GTM",
    "GF": "GUF", "GU": "GUM", "GY": "GUY", "HK": "HKG", "HN": "HND", "HU": "HNG", "NL": "HOL",
    "HR": "HRV", "HT": "HTI", "IT": "I", "IN": "IND", "IE": "IRL", "IR": "IRN", "IQ": "IRQ",
    "IS": "ISL", "IL": "ISR", "JM": "JMC", "JO": "JOR", "KZ": "KAZ", "KG": "KGZ", "KI": "KIR",
    "KN": "KNA", "KW": "KWT", "LA": "LAO", "LB": "LBN", "LY": "LBY", "LC": "LCA", "LI": "LIE",
    "LT": "LTU", "LU": "LUX", "LV": "LVA", "MO": "MAC", "MF": "MAF", "MC": "MCO", "MD": "MDA",
    "MX": "MEX", "MH": "MHL", "MK": "MKD", "ML": "MLI", "MT": "MLT", "ME": "MNE", "MN": "MNG",
    "MP": "MRA", "MA": "MRC", "MU": "MRT", "MS": "MSR", "MR": "MTN", "MM": "MYA", "NI": "NCG",
    "NC": "NCL", "NF": "NFK", "NU": "NIU", "NO": "NOR", "NP": "NPL", "NR": "NRU", "NZ": "NZL",
    "PF": "OCE", "OM": "OMA", "PK": "PAK", "PW": "PLW", "PG": "PNG", "PA": "PNR", "PL": "POL",
    "PT": "POR", "PY": "PRG", "PE": "PRU", "PS": "PSE", "PR": "PTR", "QA": "QAT", "XK": "RKS",
    "RO": "ROU", "PH": "RP", "RU": "RUS", "SE": "S", "SB": "SLM", "SV": "SLV", "SX": "SXM",
    "WS": "SMO", "SM": "SMR", "PM": "SPM", "RS": "SRB", "CH": "SUI", "SR": "SUR", "SK": "SVK",
    "SI": "SVN", "SY": "SYR", "TC": "TCA", "TD": "TCD", "TH": "THA", "TJ": "TJK", "TM": "TKM",
    "TK": "TOK", "TO": "TON", "TT": "TRD", "TN": "TUN", "TR": "TUR", "TV": "TUV", "TW": "TWN",
    "AE": "UAE", "UA": "UKR", "UY": "URG", "US": "USA", "UZ": "UZB", "VC": "VCT", "VE": "VEN",
    "VI": "VIR", "VG": "VRG", "VN": "VTN", "VU": "VUT", "WF": "WAL",
}
ITU_NEIGHBORS = {
    "SVK": ["AUT", "CZE", "HNG", "POL", "UKR"],
    "CZE": ["SVK", "AUT", "D", "POL"],
    "AUT": ["SVK", "CZE", "HNG", "SVN", "I", "SUI", "D"],
    "HNG": ["SVK", "AUT", "SVN", "HRV", "SRB", "ROU"],
    "POL": ["SVK", "CZE", "D", "LTU", "BLR", "UKR"],
    "D": ["AUT", "SUI", "F", "LUX", "BEL", "HOL", "DNK", "POL", "CZE"],
    "SUI": ["D", "F", "I", "AUT"],
    "F": ["BEL", "LUX", "D", "SUI", "I", "E", "G"],
    "HOL": ["BEL", "D"],
    "BEL": ["HOL", "F", "D", "LUX"],
    "USA": ["CAN", "MEX"],
    "CAN": ["USA", "ALS"],
    "ALS": ["CAN"],
    "MEX": ["USA", "GTM", "BLZ"],
    "B": ["ARG", "URG", "PRG", "BOL", "PRU", "CLM", "VEN"],
    "ARG": ["CHL", "URG", "B", "PRG", "BOL"],
}
ISO2_TO_RB_COUNTRY = {
    "SK": "Slovakia", "CZ": "Czech Republic", "AT": "Austria", "HU": "Hungary",
    "PL": "Poland", "DE": "Germany", "CH": "Switzerland", "FR": "France",
    "GB": "United Kingdom", "IE": "Ireland", "IT": "Italy", "ES": "Spain",
    "PT": "Portugal", "NL": "Netherlands", "BE": "Belgium", "LU": "Luxembourg",
    "DK": "Denmark", "SE": "Sweden", "NO": "Norway", "FI": "Finland",
    "SI": "Slovenia", "HR": "Croatia", "RS": "Serbia", "RO": "Romania",
    "BG": "Bulgaria", "GR": "Greece", "TR": "Turkey", "UA": "Ukraine",
    "US": "United States", "CA": "Canada", "MX": "Mexico", "BR": "Brazil",
    "AR": "Argentina", "CL": "Chile", "CO": "Colombia", "PE": "Peru",
    "AU": "Australia", "NZ": "New Zealand", "JP": "Japan", "KR": "South Korea",
    "TW": "Taiwan", "HK": "Hong Kong", "SG": "Singapore", "MY": "Malaysia",
    "TH": "Thailand", "PH": "Philippines", "ID": "Indonesia", "IN": "India",
    "IL": "Israel", "AE": "United Arab Emirates", "ZA": "South Africa",
}


def _resolve_primary_itu(cc: str, region: str, lat: float, lon: float) -> str | None:
    cc = cc.upper()
    reg = region.upper()
    if cc == "US":
        if reg in ("AK", "ALASKA") or (lat >= 51.0 and lon <= -129.0):
            return "ALS"
        if reg in ("HI", "HAWAII") or (18.5 <= lat <= 23.0 and lon <= -154.0):
            return "HWA"
        return "USA"
    if cc == "ES" and (reg == "CN" or (lat < 30.0 and lon < -13.0)):
        return "CNR"
    if cc == "PT":
        if lon < -20.0:
            return "AZR"
        if lat < 34.0 and lon < -15.0:
            return "MDR"
    if cc == "CL" and lon < -105.0:
        return "PAQ"
    return ISO2_TO_ITU.get(cc)


def _load_airports_index() -> list[dict]:
    global _AIRPORTS_INDEX
    if _AIRPORTS_INDEX is not None:
        return _AIRPORTS_INDEX
    tsv_path = Path(__file__).resolve().parent / "site" / "assets" / "ourairports-vhf.tsv"
    if not tsv_path.is_file():
        tsv_path = WEB_ROOT / "assets" / "ourairports-vhf.tsv"
    rows: list[dict] = []
    if tsv_path.is_file():
        for line in tsv_path.read_text(encoding="utf-8", errors="ignore").splitlines():
            p = line.split("\t")
            if len(p) < 8:
                continue
            try:
                lat = float(p[1])
                lon = float(p[2])
            except ValueError:
                continue
            rows.append(
                {
                    "icao": p[0],
                    "lat": lat,
                    "lon": lon,
                    "cc": p[3],
                    "cont": p[4],
                    "reg": p[5],
                    "city": p[6],
                    "name": p[7],
                    "freqs": p[8] if len(p) > 8 else "",
                }
            )
    _AIRPORTS_INDEX = rows
    return rows


def _reverse_geo_from_coords(lat: float, lon: float) -> dict | None:
    idx = _load_airports_index()
    if not idx:
        return None
    best = None
    best_d = 1e9
    for r in idx:
        if abs(r["lat"] - lat) > 14.0:
            continue
        d = _haversine_km(lat, lon, r["lat"], r["lon"])
        if d < best_d:
            best_d = d
            best = r
    if best is None:
        for r in idx:
            d = _haversine_km(lat, lon, r["lat"], r["lon"])
            if d < best_d:
                best_d = d
                best = r
    if best is None:
        return None
    return {
        "countryCode": best["cc"],
        "continentCode": best["cont"],
        "region": best["reg"],
        "city": (best["city"] or best["name"]) if best_d <= 120.0 else "",
    }


def _haversine_km(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    dlat = math.radians(lat2 - lat1)
    dlon = math.radians(lon2 - lon1)
    a = (
        math.sin(dlat / 2) ** 2
        + math.cos(math.radians(lat1)) * math.cos(math.radians(lat2)) * math.sin(dlon / 2) ** 2
    )
    return 12742.0 * math.atan2(math.sqrt(a), math.sqrt(max(0.0, 1.0 - a)))


def _cached_get_text(url: str, ttl: float = 3600.0, headers: dict | None = None, timeout: float = 7.0) -> str | None:
    now = time.time()
    hit = _RF_CACHE.get(url)
    if hit and (now - hit[0]) < ttl:
        return hit[1]
    hdrs = {"User-Agent": "TekkSDR/0.2.11 (+https://sdr.om7tek.com)"}
    if headers:
        hdrs.update(headers)
    try:
        req = urllib.request.Request(url, headers=hdrs)
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            txt = resp.read().decode("utf-8", "ignore")
            _RF_CACHE[url] = (now, txt)
            return txt
    except Exception as exc:
        log.warning("[rf-cache] %s warning: %s", url, exc)
        return hit[1] if hit else None


def _detect_server_geo() -> dict:
    txt = _cached_get_text("https://get.geojs.io/v1/ip/geo.json", ttl=1800.0, timeout=4.0)
    if txt:
        try:
            j = json.loads(txt)
            lat = float(j.get("latitude"))
            lon = float(j.get("longitude"))
            cc = str(j.get("country_code", "")).strip().upper()
            if cc:
                return {
                    "city": str(j.get("city", "")).strip(),
                    "region": str(j.get("region", "")).strip(),
                    "countryCode": cc,
                    "continentCode": str(j.get("continent_code", "")).strip().upper(),
                    "latitude": lat,
                    "longitude": lon,
                }
        except Exception:
            pass
    txt2 = _cached_get_text("https://ipwho.is/", ttl=1800.0, timeout=4.0)
    if txt2:
        try:
            j = json.loads(txt2)
            if j.get("success") is not False and j.get("country_code"):
                return {
                    "city": str(j.get("city", "")).strip(),
                    "region": str(j.get("region_code") or j.get("region") or "").strip(),
                    "countryCode": str(j.get("country_code", "")).strip().upper(),
                    "continentCode": str(j.get("continent_code", "")).strip().upper(),
                    "latitude": float(j.get("latitude", 0.0)),
                    "longitude": float(j.get("longitude", 0.0)),
                }
        except Exception:
            pass
    return {
        "city": "",
        "region": "",
        "countryCode": "",
        "continentCode": "",
        "latitude": 0.0,
        "longitude": 0.0,
    }


def _fetch_radiobrowser_fm(lat: float, lon: float, cc: str, city: str, region: str) -> list[dict]:
    import re as _re
    import urllib.parse as _up

    if len(cc) != 2:
        return []
    txt = None
    for base in ("https://de1.api.radio-browser.info", "https://fi1.api.radio-browser.info"):
        txt = _cached_get_text(
            f"{base}/json/stations/search?countrycode={_up.quote(cc)}&limit=200&order=clickcount&reverse=true&hidebroken=true",
            ttl=43200.0,
            headers={"Accept": "application/json"},
        )
        if txt:
            break
    if not txt:
        return []
    try:
        rows = json.loads(txt)
    except Exception:
        return []

    lo_mhz, hi_mhz = (76.0, 95.0) if cc == "JP" else ((65.8, 108.0) if cc in ("RU", "BY", "UA", "MD") else (87.5, 108.0))
    city_l = city.lower().strip()
    reg_l = region.lower().strip()
    cands = []
    for r in rows:
        name = _re.sub(r"\s+", " ", str(r.get("name") or "")).strip()
        tags = str(r.get("tags") or "").strip()
        state = str(r.get("state") or "").strip()
        if not name:
            continue
        hay = f"{name} {tags}"
        hay_l = hay.lower()
        matched_freq = None
        for m in _re.finditer(r"(?<![\d.])(\d{2,3}\.\d{1,2})(?:\s*(?:MHz|FM))?(?![\d.])", hay, _re.I):
            val = float(m.group(1))
            if not (lo_mhz <= val <= hi_mhz):
                continue
            frac = m.group(1).split(".")[1]
            if len(frac) == 2 and frac[1] not in ("0", "5") and "mhz" not in hay_l and "fm" not in hay_l:
                continue
            matched_freq = round(val, 2)
            break
        if matched_freq is None:
            continue
        dist = 0.0
        try:
            glat = float(r.get("geo_lat") or 0.0)
            glon = float(r.get("geo_long") or 0.0)
            if abs(glat) > 0.01 or abs(glon) > 0.01:
                dist = round(_haversine_km(lat, lon, glat, glon), 1)
                if dist > 150.0:
                    continue
        except Exception:
            pass
        score = int(r.get("clickcount") or 0) + 10
        loc_blob = f"{hay_l} {state.lower()}"
        if 0.0 < dist <= 65.0:
            score += int(80000 - dist * 400)
        elif len(city_l) >= 2 and city_l in loc_blob:
            score += 55000
        elif len(reg_l) >= 3 and reg_l in loc_blob:
            score += 22000
        cands.append(
            {
                "name": f"{name} ({state})" if state and state.lower() not in name.lower() else name,
                "station": name,
                "site": state,
                "frequencyMhz": matched_freq,
                "erpKw": 0.0,
                "pi": "",
                "distanceKm": dist,
                "source": "RadioBrowser FM",
                "_score": score,
            }
        )
    cands.sort(key=lambda x: -x["_score"])
    picked = []
    for c in cands:
        if not any(abs(p["frequencyMhz"] - c["frequencyMhz"]) < 0.05 for p in picked):
            picked.append({k: v for k, v in c.items() if k != "_score"})
            if len(picked) >= 24:
                break
    picked.sort(key=lambda x: x["frequencyMhz"])
    return picked


def _fetch_verified_fm(lat: float, lon: float, cc: str, city: str = "", region: str = "") -> tuple[list[dict], str | None]:
    primary_itu = _resolve_primary_itu(cc, region, lat, lon)
    if primary_itu:
        itus = [primary_itu] + ITU_NEIGHBORS.get(primary_itu, [])[:3]
        payloads = []
        for itu in itus:
            txt = _cached_get_text(f"https://maps.fmdx.org/api/?itu={itu}", ttl=86400.0, timeout=8.0)
            if txt:
                try:
                    payloads.append(json.loads(txt))
                except Exception:
                    pass

        def _collect(high_km: float, med_km: float, low_km: float) -> list[dict]:
            out_c = []
            for data in payloads:
                for loc in (data.get("locations") or {}).values():
                    try:
                        slat = float(loc.get("lat"))
                        slon = float(loc.get("lon"))
                    except Exception:
                        continue
                    if abs(slat - lat) > 1.5:
                        continue
                    dist = _haversine_km(lat, lon, slat, slon)
                    if dist > high_km:
                        continue
                    site_name = str(loc.get("name", "")).strip()
                    for st in loc.get("stations") or []:
                        st_name = str(st.get("station", "")).strip()
                        try:
                            freq = float(st.get("freq"))
                        except Exception:
                            continue
                        if not st_name or freq < 65.0 or freq > 108.0:
                            continue
                        erp = max(0.0, float(st.get("erp") or 0.0))
                        max_range = high_km if erp >= 10.0 else (med_km if erp >= 1.0 else low_km)
                        if dist > max_range:
                            continue
                        score = max(erp, 0.05) / (max(dist, 1.2) ** 1.55)
                        out_c.append(
                            {
                                "name": f"{st_name} ({site_name})" if site_name else st_name,
                                "station": st_name,
                                "site": site_name,
                                "frequencyMhz": round(freq, 3),
                                "erpKw": round(erp, 2),
                                "pi": str(st.get("pi") or "").strip().upper(),
                                "distanceKm": round(dist, 1),
                                "source": "FMLIST/FMDX",
                                "_score": score,
                            }
                        )
            return out_c

        candidates = _collect(78.0, 52.0, 30.0)
        if len(candidates) < 5:
            candidates = _collect(135.0, 95.0, 55.0)
        candidates.sort(key=lambda x: -x["_score"])
        picked = []
        for c in candidates:
            if not any(abs(p["frequencyMhz"] - c["frequencyMhz"]) < 0.04 for p in picked):
                picked.append({k: v for k, v in c.items() if k != "_score"})
                if len(picked) >= 28:
                    break
        picked.sort(key=lambda x: x["frequencyMhz"])
        if picked:
            return picked, "FMLIST/FMDX"

    rb_fm = _fetch_radiobrowser_fm(lat, lon, cc, city, region)
    return rb_fm, ("RadioBrowser FM" if rb_fm else None)


def _fetch_verified_repeaters(lat: float, lon: float, cc: str) -> tuple[list[dict], bool]:
    import re as _re
    import urllib.parse as _up

    combined = []
    rb_active = False

    # 1. Official RepeaterBook API (if REPEATERBOOK_API_TOKEN env var is set)
    rb_token = os.environ.get("REPEATERBOOK_API_TOKEN", "").strip()
    rb_country = ISO2_TO_RB_COUNTRY.get(cc)
    if rb_token and rb_country:
        is_na = cc in ("US", "CA", "MX")
        ep = "export.php" if is_na else "exportROW.php"
        rb_ua = os.environ.get("REPEATERBOOK_USER_AGENT", "TekkSDR (https://sdr.om7tek.com)").strip()
        txt = _cached_get_text(
            f"https://www.repeaterbook.com/api/{ep}?country={_up.quote(rb_country)}",
            ttl=21600.0,
            headers={"X-RB-App-Token": rb_token, "User-Agent": rb_ua, "Accept": "application/json"},
        )
        if txt:
            try:
                for r in json.loads(txt).get("results") or []:
                    status = str(r.get("Operational Status", "On-Air"))
                    if status and "on-air" not in status.lower():
                        continue
                    rlat = float(r["Lat"])
                    rlon = float(r["Long"])
                    fhz = round(float(r["Frequency"]) * 1_000_000)
                    dist = _haversine_km(lat, lon, rlat, rlon)
                    if 28_000_000 <= fhz <= 1_300_000_000 and dist <= 120.0:
                        modes = [m for k, m in (("FM Analog", "FM"), ("DMR", "DMR"), ("YSF", "C4FM"), ("D-Star", "D-STAR")) if r.get(k) == "Yes"]
                        combined.append(
                            {
                                "callsign": str(r.get("Callsign", "")).strip(),
                                "city": str(r.get("Nearest City") or r.get("Landmark") or "").strip(),
                                "mode": "/".join(modes) or "FM",
                                "frequencyHz": fhz,
                                "distanceKm": round(dist, 1),
                                "source": "RepeaterBook",
                            }
                        )
                        rb_active = True
            except Exception as exc:
                log.warning("[RepeaterBook] parse warning: %s", exc)

    # 2. Official SZR hamradio.sk repeaters for Slovakia & border regions
    if cc == "SK" or (47.3 <= lat <= 49.9 and 16.3 <= lon <= 22.9):
        html = _cached_get_text("https://hamradio.sk/prevadzka/om-prevadzace/", ttl=43200.0)
        if html:
            m = _re.search(r'<script[^>]*class="szr-map-data"[^>]*>(.*?)</script>', html, _re.S | _re.I)
            if m:
                try:
                    for item in json.loads(m.group(1)):
                        fdesc = str(item.get("freq", ""))
                        if "plánovan" in fdesc.lower():
                            continue
                        fm = _re.search(r"(\d{2,4}\.\d{2,4})", fdesc)
                        if not fm:
                            continue
                        fhz = round(float(fm.group(1)) * 1_000_000)
                        dist = _haversine_km(lat, lon, float(item["lat"]), float(item["lon"]))
                        if fhz >= 28_000_000 and dist <= 125.0:
                            mode = "FM/DV" if ("FM" in fdesc and "DV" in fdesc) else ("DV" if "DV" in fdesc else "FM")
                            combined.append(
                                {
                                    "callsign": str(item.get("call", "")).strip(),
                                    "city": str(item.get("qth", "")).strip(),
                                    "mode": mode,
                                    "frequencyHz": fhz,
                                    "distanceKm": round(dist, 1),
                                    "source": "SZR hamradio.sk",
                                }
                            )
                except Exception:
                    pass

    # 3. HearHam global fallback
    hh_txt = _cached_get_text("https://hearham.com/api/repeaters/v1", ttl=3600.0)
    if hh_txt:
        try:
            for r in json.loads(hh_txt):
                if r.get("operational") is not None and int(r.get("operational", 1)) == 0:
                    continue
                fhz = int(round(float(r.get("frequency", 0))))
                if not (28_000_000 <= fhz <= 1_300_000_000):
                    continue
                dist = _haversine_km(lat, lon, float(r["latitude"]), float(r["longitude"]))
                if dist <= 120.0:
                    combined.append(
                        {
                            "callsign": str(r.get("callsign", "")).strip(),
                            "city": str(r.get("city", "")).strip(),
                            "mode": str(r.get("mode", "FM")).strip() or "FM",
                            "frequencyHz": fhz,
                            "distanceKm": round(dist, 1),
                            "source": "HearHam",
                        }
                    )
        except Exception:
            pass

    rank = {"RepeaterBook": 0, "SZR hamradio.sk": 1, "HearHam": 2}
    combined.sort(key=lambda x: (round(x["distanceKm"] / 3.0), rank.get(x["source"], 3), x["distanceKm"]))
    seen_freq = set()
    seen_call = set()
    unique = []
    for item in combined:
        if not item["callsign"]:
            continue
        fb = round(item["frequencyHz"] / 2500)
        cb = f"{item['callsign'].upper()}_{round(item['frequencyHz'] / 10_000_000)}"
        if fb not in seen_freq and cb not in seen_call:
            seen_freq.add(fb)
            seen_call.add(cb)
            unique.append(item)
            if len(unique) >= 18:
                break
    unique.sort(key=lambda x: x["distanceKm"])
    return unique, rb_active


def _fetch_verified_airports(lat: float, lon: float) -> list[dict]:
    idx = _load_airports_index()
    if not idx:
        return []
    near = []
    for r in idx:
        if not r["freqs"] or abs(r["lat"] - lat) > 1.6:
            continue
        d = _haversine_km(lat, lon, r["lat"], r["lon"])
        if d <= 160.0:
            near.append((round(d, 1), r))
    near.sort(key=lambda x: x[0])
    rank = {"TWR": 0, "INFO": 1, "AFIS": 1, "CTAF": 1, "APP": 2, "RAD": 3, "ATIS": 4, "DEP": 5, "GND": 6, "CNTR": 7, "FSS": 8}
    out = []
    for dist, r in near[:10]:
        for pair in r["freqs"].split(";"):
            if ":" not in pair:
                continue
            ftype, m_str = pair.split(":", 1)
            try:
                mhz = float(m_str)
            except ValueError:
                continue
            if 118.0 <= mhz <= 137.0:
                out.append(
                    {
                        "icao": r["icao"],
                        "airportName": r["name"],
                        "freqType": ftype,
                        "description": f"{r['name']} {ftype}",
                        "frequencyMhz": round(mhz, 3),
                        "distanceKm": dist,
                        "source": "OurAirports",
                    }
                )
    out.sort(key=lambda x: (x["distanceKm"], rank.get(x["freqType"], 9)))
    return out[:16]


def _build_rf_context_sync(q_lat: str | None, q_lon: str | None, q_cc: str | None, q_city: str | None) -> dict:
    geo = _detect_server_geo()
    has_q_coords = False
    try:
        if q_lat and q_lon:
            lat = float(q_lat)
            lon = float(q_lon)
            has_q_coords = True
        else:
            lat, lon = geo["latitude"], geo["longitude"]
    except ValueError:
        lat, lon = geo["latitude"], geo["longitude"]

    override_geo = has_q_coords and (
        not geo["countryCode"] or _haversine_km(lat, lon, geo["latitude"], geo["longitude"]) > 60.0
    )
    rev = _reverse_geo_from_coords(lat, lon) if (override_geo or not geo["countryCode"]) else None

    cc = (
        q_cc
        or (rev["countryCode"] if (override_geo and rev) else "")
        or geo["countryCode"]
        or (rev["countryCode"] if rev else "")
    ).strip().upper()
    cont = (
        (rev["continentCode"] if (override_geo and rev) else "")
        or geo.get("continentCode", "")
        or (rev["continentCode"] if rev else "")
    ).strip().upper()
    city = (
        q_city
        if q_city is not None
        else ((rev["city"] if rev else "") if override_geo else (geo["city"] or (rev["city"] if rev else "")))
    ).strip()
    region = (rev["region"] if (override_geo and rev) else geo.get("region", "")).strip()

    fm_stations, fm_tag = _fetch_verified_fm(lat, lon, cc, city, region)
    repeaters, rb_active = _fetch_verified_repeaters(lat, lon, cc)
    airports = _fetch_verified_airports(lat, lon)

    sources = []
    if fm_tag:
        sources.append(fm_tag)
    if rb_active:
        sources.append("RepeaterBook")
    if any(r["source"] == "SZR hamradio.sk" for r in repeaters):
        sources.append("SZR hamradio.sk")
    elif any(r["source"] == "HearHam" for r in repeaters):
        sources.append("HearHam")
    if airports:
        sources.append("OurAirports")
    if cc in ("US", "CA", "MX") or cont in ("NA", "SA"):
        sources.append("ITU-R R2 / FCC")
    elif cc == "JP":
        sources.append("ITU-R R3 / ARIB")
    elif cc in ("AU", "NZ") or cont == "OC":
        sources.append("ITU-R R3 / ACMA")
    elif cont == "AS":
        sources.append("ITU-R R3")
    else:
        sources.append("ITU/CEPT")

    return {
        "city": city,
        "region": region,
        "countryCode": cc,
        "continentCode": cont,
        "latitude": lat,
        "longitude": lon,
        "fmStations": fm_stations,
        "nearbyRepeaters": repeaters,
        "nearbyAirports": airports,
        "verifiedSources": sources,
        "repeaterbookConfigured": bool(os.environ.get("REPEATERBOOK_API_TOKEN", "").strip()),
    }


async def handle_api_rf_context(request: web.Request) -> web.Response:
    payload = await asyncio.to_thread(
        _build_rf_context_sync,
        request.query.get("lat"),
        request.query.get("lon"),
        request.query.get("cc"),
        request.query.get("city"),
    )
    return web.json_response(payload)


async def handle_api_repeaters(request: web.Request) -> web.Response:
    try:
        lat = float(request.query.get("lat", "48.7386"))
        lon = float(request.query.get("lon", "19.1477"))
    except ValueError:
        return web.json_response([])
    cc = str(request.query.get("cc", "SK")).strip().upper()
    repeaters, _ = await asyncio.to_thread(_fetch_verified_repeaters, lat, lon, cc)
    return web.json_response(repeaters)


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


@web.middleware
async def lna_cors_middleware(request: web.Request, handler):
    """Enables cross-origin access from hosted HTTPS TekkSDR (https://sdr.om7tek.com)
    under Chrome's Local Network Access (local-network / loopback-network) and PNA."""
    origin = request.headers.get("Origin", "*")
    cors_headers = {
        "Access-Control-Allow-Origin": origin if origin else "*",
        "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
        "Access-Control-Allow-Headers": "*",
        "Access-Control-Allow-Private-Network": "true",
        "Vary": "Origin",
    }
    if request.method == "OPTIONS":
        return web.Response(status=204, headers=cors_headers)
    resp = await handler(request)
    if not resp.prepared:
        for k, v in cors_headers.items():
            if k not in resp.headers:
                resp.headers[k] = v
    return resp


async def handle_api_health(_request: web.Request) -> web.Response:
    return web.json_response(
        {
            "ok": True,
            "service": "tekksdr-local-gateway",
            "endpoints": ["/ws/usrp", "/ws/tcp", "/ws/rtlsdr", "/api/client-log"],
        }
    )


async def handle_api_client_log(request: web.Request) -> web.Response:
    try:
        payload = await request.json()
        lvl = str(payload.get("level", "INF")).upper()
        sub = str(payload.get("subsystem", "Client"))
        msg = str(payload.get("message", ""))
        if lvl == "ERR":
            log.error("[Browser %s] %s", sub, msg)
        elif lvl == "WRN":
            log.warning("[Browser %s] %s", sub, msg)
        else:
            log.info("[Browser %s] %s", sub, msg)
    except Exception:
        pass
    return web.Response(status=204)


def main():
    parser = argparse.ArgumentParser(description="TekkSDR WebAssembly + USRP/Network Server")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=18420)
    args = parser.parse_args()

    app = web.Application(middlewares=[lna_cors_middleware])
    app.router.add_get("/api/health", handle_api_health)
    app.router.add_post("/api/client-log", handle_api_client_log)
    app.router.add_post("/demo/api/client-log", handle_api_client_log)
    app.router.add_get("/api/rf-context", handle_api_rf_context)
    app.router.add_get("/demo/api/rf-context", handle_api_rf_context)
    app.router.add_get("/api/repeaters", handle_api_repeaters)
    app.router.add_get("/demo/api/repeaters", handle_api_repeaters)
    app.router.add_get("/ws/usrp", handle_ws_usrp)
    app.router.add_get("/ws/rtlsdr", handle_ws_rtlsdr)
    app.router.add_get("/ws/tcp", handle_ws_tcp)
    app.router.add_get("/", handle_static)
    app.router.add_get("/{path:.*}", handle_static)

    log.info("Starting TekkSDR server on http://%s:%d (serving %s)", args.host, args.port, WEB_ROOT)
    web.run_app(app, host=args.host, port=args.port, print=None)


if __name__ == "__main__":
    main()
