// Cloudflare Pages Advanced Mode Worker for TekkSDR (https://sdr.om7tek.com)
// Locked down exclusively to same-origin TekkSDR WebAssembly client requests:
//   - Strict Host whitelist (`sdr.om7tek.com` + localhost dev; blocks `*.pages.dev` API bypass)
//   - Zero cross-origin CORS (`Access-Control-Allow-Origin` omitted; `OPTIONS` rejected)
//   - Browser Fetch Metadata (`Sec-Fetch-Site: same-origin`, `Sec-Fetch-Mode`, `Sec-Fetch-Dest`),
//     `Origin` / `Referer` verification, and `X-TekkSDR-Client: wasm-1` header attestation
//   - Crawler, AI-bot, scraper, and CLI HTTP client blocking + `X-Robots-Tag: noindex, nofollow`
//   - Per-IP sliding-window rate limiting + 0.05° grid quantization + regional `request.cf` geo-fence
//   - Internal `/assets/ourairports-vhf.tsv` shielded from direct public downloading

const USER_AGENT = "TekkSDR/0.6.0 (+https://sdr.om7tek.com)";
const HEARHAM_URL = "https://hearham.com/api/repeaters/v1";
const SZR_REPEATERS_URL = "https://hamradio.sk/prevadzka/om-prevadzace/";
const FMDX_API_BASE = "https://maps.fmdx.org/api/";
const RADIO_BROWSER_BASES = [
  "https://de1.api.radio-browser.info",
  "https://fi1.api.radio-browser.info",
];

const ALLOWED_API_HOSTS = new Set(["sdr.om7tek.com", "localhost", "127.0.0.1"]);
const ALLOWED_RF_QUERY_KEYS = new Set(["lat", "lon", "cc", "city"]);
const MAX_UPSTREAM_BYTES = 6 * 1024 * 1024;
const RATE_WINDOW_MS = 60_000;
const RATE_MAX_REQUESTS_PER_WINDOW = 10;
const MAX_RATE_BUCKETS = 4096;

const BOT_OR_CLI_UA_RE =
  /(?:bot|crawl|spider|slurp|archiver|scrape|curl\/|wget\/|python-requests|python-urllib|aiohttp|httpx|go-http-client|java\/|libwww|axios\/|node-fetch|undici|okhttp|postman|insomnia|GPTBot|CCBot|ClaudeBot|Bytespider|Amazonbot|AhrefsBot|SemrushBot|MJ12bot|DotBot|PetalBot|HeadlessChrome|PhantomJS)/i;

const API_SECURITY_HEADERS = {
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "Cross-Origin-Resource-Policy": "same-origin",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "X-Robots-Tag": "noindex, nofollow, noarchive, nosnippet",
};

// Bounded per-isolate IP rate-limit counter map (keyed strictly by CF-Connecting-IP; never stores user data)
const _IP_RATE_BUCKETS = new Map();

function jsonError(status, message, extraHeaders = {}) {
  return new Response(JSON.stringify({ error: message }), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "private, no-store",
      ...API_SECURITY_HEADERS,
      ...extraHeaders,
    },
  });
}

function isLocalDevHost(hostname) {
  return hostname === "localhost" || hostname === "127.0.0.1";
}

function checkIpRateLimit(request) {
  const ip = (request.headers.get("CF-Connecting-IP") || "local").trim();
  const now = Date.now();
  const existing = _IP_RATE_BUCKETS.get(ip);

  if (existing && now - existing.windowStart < RATE_WINDOW_MS) {
    existing.count += 1;
    if (existing.count > RATE_MAX_REQUESTS_PER_WINDOW) {
      return false;
    }
    return true;
  }

  if (_IP_RATE_BUCKETS.size >= MAX_RATE_BUCKETS) {
    for (const [k, v] of _IP_RATE_BUCKETS) {
      if (now - v.windowStart >= RATE_WINDOW_MS) {
        _IP_RATE_BUCKETS.delete(k);
      }
      if (_IP_RATE_BUCKETS.size < MAX_RATE_BUCKETS - 256) break;
    }
    if (_IP_RATE_BUCKETS.size >= MAX_RATE_BUCKETS) {
      const oldestKey = _IP_RATE_BUCKETS.keys().next().value;
      if (oldestKey !== undefined) _IP_RATE_BUCKETS.delete(oldestKey);
    }
  }

  _IP_RATE_BUCKETS.set(ip, { windowStart: now, count: 1 });
  return true;
}

function verifySameOriginClientRequest(request, url, requireClientHeader = true) {
  if (!ALLOWED_API_HOSTS.has(url.hostname)) {
    return { ok: false, status: 403, reason: "Forbidden host" };
  }

  const ua = (request.headers.get("User-Agent") || "").trim();
  if (ua.length < 12 || ua.length > 512 || BOT_OR_CLI_UA_RE.test(ua)) {
    return { ok: false, status: 403, reason: "Automated clients and crawlers are not permitted" };
  }

  if (requireClientHeader && request.headers.get("X-TekkSDR-Client") !== "wasm-1") {
    return { ok: false, status: 403, reason: "Missing client attestation" };
  }

  const secSite = (request.headers.get("Sec-Fetch-Site") || "").toLowerCase();
  if (secSite && secSite !== "same-origin") {
    return { ok: false, status: 403, reason: "Cross-origin requests are forbidden" };
  }

  const secMode = (request.headers.get("Sec-Fetch-Mode") || "").toLowerCase();
  if (secMode && secMode !== "cors" && secMode !== "same-origin") {
    return { ok: false, status: 403, reason: "Direct navigation to API endpoints is forbidden" };
  }

  const secDest = (request.headers.get("Sec-Fetch-Dest") || "").toLowerCase();
  if (secDest && secDest !== "empty") {
    return { ok: false, status: 403, reason: "Invalid fetch destination" };
  }

  const originHdr = (request.headers.get("Origin") || "").trim();
  if (originHdr && originHdr !== url.origin) {
    return { ok: false, status: 403, reason: "Origin mismatch" };
  }

  const refererHdr = (request.headers.get("Referer") || "").trim();
  const hasValidReferer =
    refererHdr === url.origin || refererHdr.startsWith(`${url.origin}/`);
  if (refererHdr && !hasValidReferer) {
    return { ok: false, status: 403, reason: "Referer mismatch" };
  }

  if (secSite !== "same-origin" && !hasValidReferer) {
    return { ok: false, status: 403, reason: "Same-origin browser context required" };
  }

  return { ok: true, status: 200, reason: "" };
}

// Complete ISO-3166-1 alpha-2 -> exact ITU code used by FMLIST / maps.fmdx.org (all 181 supported codes)
const ISO2_TO_ITU = {
  AW: "ABW", AF: "AFG", AI: "AIA", AL: "ALB", DZ: "ALG", AD: "AND", AR: "ARG",
  AM: "ARM", SA: "ARS", AG: "ATG", AU: "AUS", AT: "AUT", AZ: "AZE", BR: "B",
  BS: "BAH", BE: "BEL", BM: "BER", BQ: "BES", BD: "BGD", BH: "BHR", BA: "BIH",
  BL: "BLM", BY: "BLR", BZ: "BLZ", BO: "BOL", BB: "BRB", BT: "BTN", BG: "BUL",
  CA: "CAN", CL: "CHL", CN: "CHN", CK: "CKH", CO: "CLM", LK: "CLN", CR: "CTR",
  CU: "CUB", CW: "CUW", VA: "CVA", KY: "CYM", CY: "CYP", CZ: "CZE", DE: "D",
  DM: "DMA", DK: "DNK", DO: "DOM", ES: "E", EG: "EGY", EC: "EQA", EE: "EST",
  FR: "F", FI: "FIN", FJ: "FJI", FK: "FLK", FO: "FRO", FM: "FSM", GB: "G",
  GE: "GEO", GI: "GIB", GP: "GLP", GR: "GRC", GD: "GRD", GL: "GRL", GT: "GTM",
  GF: "GUF", GU: "GUM", GY: "GUY", HK: "HKG", HN: "HND", HU: "HNG", NL: "HOL",
  HR: "HRV", HT: "HTI", IT: "I", IN: "IND", IE: "IRL", IR: "IRN", IQ: "IRQ",
  IS: "ISL", IL: "ISR", JM: "JMC", JO: "JOR", KZ: "KAZ", KG: "KGZ", KI: "KIR",
  KN: "KNA", KW: "KWT", LA: "LAO", LB: "LBN", LY: "LBY", LC: "LCA", LI: "LIE",
  LT: "LTU", LU: "LUX", LV: "LVA", MO: "MAC", MF: "MAF", MC: "MCO", MD: "MDA",
  MX: "MEX", MH: "MHL", MK: "MKD", ML: "MLI", MT: "MLT", ME: "MNE", MN: "MNG",
  MP: "MRA", MA: "MRC", MU: "MRT", MS: "MSR", MR: "MTN", MM: "MYA", NI: "NCG",
  NC: "NCL", NF: "NFK", NU: "NIU", NO: "NOR", NP: "NPL", NR: "NRU", NZ: "NZL",
  PF: "OCE", OM: "OMA", PK: "PAK", PW: "PLW", PG: "PNG", PA: "PNR", PL: "POL",
  PT: "POR", PY: "PRG", PE: "PRU", PS: "PSE", PR: "PTR", QA: "QAT", XK: "RKS",
  RO: "ROU", PH: "RP", RU: "RUS", SE: "S", SB: "SLM", SV: "SLV", SX: "SXM",
  WS: "SMO", SM: "SMR", PM: "SPM", RS: "SRB", CH: "SUI", SR: "SUR", SK: "SVK",
  SI: "SVN", SY: "SYR", TC: "TCA", TD: "TCD", TH: "THA", TJ: "TJK", TM: "TKM",
  TK: "TOK", TO: "TON", TT: "TRD", TN: "TUN", TR: "TUR", TV: "TUV", TW: "TWN",
  AE: "UAE", UA: "UKR", UY: "URG", US: "USA", UZ: "UZB", VC: "VCT", VE: "VEN",
  VI: "VIR", VG: "VRG", VN: "VTN", VU: "VUT", WF: "WAL",
};

function resolvePrimaryItu(countryCode, regionCode, lat, lon) {
  const cc = String(countryCode || "").toUpperCase();
  const reg = String(regionCode || "").toUpperCase();
  if (cc === "US") {
    if (reg === "AK" || reg === "ALASKA" || (lat >= 51.0 && lon <= -129.0)) return "ALS";
    if (reg === "HI" || reg === "HAWAII" || (lat >= 18.5 && lat <= 23.0 && lon <= -154.0)) return "HWA";
    return "USA";
  }
  if (cc === "ES" && (reg === "CN" || (lat < 30.0 && lon < -13.0))) return "CNR";
  if (cc === "PT") {
    if (lon < -20.0) return "AZR";
    if (lat < 34.0 && lon < -15.0) return "MDR";
  }
  if (cc === "CL" && lon < -105.0) return "PAQ";
  if (cc === "AU" && lon > 158.0 && lat > -32.5 && lat < -31.0) return "LHW";
  return ISO2_TO_ITU[cc] || null;
}

// Worldwide cross-border ITU neighbors for VHF FM reception near national borders
const ITU_NEIGHBORS = {
  SVK: ["AUT", "CZE", "HNG", "POL", "UKR"],
  CZE: ["SVK", "AUT", "D", "POL"],
  AUT: ["SVK", "CZE", "HNG", "SVN", "I", "SUI", "D"],
  HNG: ["SVK", "AUT", "SVN", "HRV", "SRB", "ROU", "UKR"],
  POL: ["SVK", "CZE", "D", "LTU", "BLR", "UKR"],
  D: ["AUT", "SUI", "F", "LUX", "BEL", "HOL", "DNK", "POL", "CZE"],
  SUI: ["D", "F", "I", "AUT", "LIE"],
  F: ["BEL", "LUX", "D", "SUI", "I", "E", "AND", "MCO", "G"],
  I: ["F", "SUI", "AUT", "SVN", "SMR", "CVA"],
  E: ["POR", "F", "AND", "GIB", "MRC"],
  POR: ["E"],
  HOL: ["BEL", "D"],
  BEL: ["HOL", "F", "D", "LUX"],
  LUX: ["BEL", "F", "D"],
  G: ["IRL", "F"],
  IRL: ["G"],
  DNK: ["D", "S", "NOR"],
  S: ["NOR", "FIN", "DNK"],
  NOR: ["S", "FIN", "RUS"],
  FIN: ["S", "NOR", "EST", "RUS"],
  EST: ["LVA", "FIN", "RUS"],
  LVA: ["EST", "LTU", "BLR", "RUS"],
  LTU: ["LVA", "POL", "BLR"],
  SVN: ["AUT", "I", "HRV", "HNG"],
  HRV: ["SVN", "HNG", "SRB", "BIH", "MNE"],
  BIH: ["HRV", "SRB", "MNE"],
  SRB: ["HNG", "ROU", "BUL", "MKD", "RKS", "MNE", "BIH", "HRV"],
  ROU: ["HNG", "UKR", "MDA", "BUL", "SRB"],
  BUL: ["ROU", "SRB", "MKD", "GRC", "TUR"],
  GRC: ["ALB", "MKD", "BUL", "TUR"],
  TUR: ["GRC", "BUL", "GEO", "ARM", "AZE", "SYR", "IRQ"],
  UKR: ["POL", "SVK", "HNG", "ROU", "MDA", "BLR"],
  USA: ["CAN", "MEX"],
  CAN: ["USA", "ALS"],
  ALS: ["CAN"],
  MEX: ["USA", "GTM", "BLZ"],
  GTM: ["MEX", "BLZ", "SLV", "HND"],
  CTR: ["NCG", "PNR"],
  CLM: ["VEN", "EQA", "PRU", "B", "PNR"],
  VEN: ["CLM", "B", "GUY"],
  B: ["ARG", "URG", "PRG", "BOL", "PRU", "CLM", "VEN"],
  ARG: ["CHL", "URG", "B", "PRG", "BOL"],
  CHL: ["ARG", "PRU", "BOL"],
  URG: ["ARG", "B"],
  PRU: ["EQA", "CLM", "B", "BOL", "CHL"],
  ISR: ["JOR", "LBN", "EGY", "PSE"],
  UAE: ["OMA", "ARS", "QAT"],
  IND: ["PAK", "NPL", "BGD", "BTN", "CLN"],
  THA: ["LAO", "MYA"],
  CHN: ["HKG", "MAC", "MNG", "VTN", "LAO"],
  HKG: ["CHN", "MAC"],
};

// ISO-3166-1 alpha-2 -> RepeaterBook country name
const ISO2_TO_RB_COUNTRY = {
  SK: "Slovakia", CZ: "Czech Republic", AT: "Austria", HU: "Hungary",
  PL: "Poland", DE: "Germany", CH: "Switzerland", LI: "Liechtenstein",
  FR: "France", GB: "United Kingdom", IE: "Ireland", IT: "Italy",
  ES: "Spain", PT: "Portugal", NL: "Netherlands", BE: "Belgium",
  LU: "Luxembourg", DK: "Denmark", SE: "Sweden", NO: "Norway",
  FI: "Finland", IS: "Iceland", EE: "Estonia", LV: "Latvia",
  LT: "Lithuania", SI: "Slovenia", HR: "Croatia", BA: "Bosnia and Herzegovina",
  RS: "Serbia", ME: "Montenegro", MK: "North Macedonia", AL: "Albania",
  RO: "Romania", BG: "Bulgaria", GR: "Greece", CY: "Cyprus",
  MT: "Malta", TR: "Turkey", UA: "Ukraine",
  US: "United States", CA: "Canada", MX: "Mexico", CR: "Costa Rica",
  PA: "Panama", DO: "Dominican Republic", PR: "Puerto Rico",
  BR: "Brazil", AR: "Argentina", CL: "Chile", CO: "Colombia",
  PE: "Peru", UY: "Uruguay", VE: "Venezuela", EC: "Ecuador",
  AU: "Australia", NZ: "New Zealand", JP: "Japan", KR: "South Korea",
  TW: "Taiwan", HK: "Hong Kong", SG: "Singapore", MY: "Malaysia",
  TH: "Thailand", PH: "Philippines", ID: "Indonesia", IN: "India",
  IL: "Israel", AE: "United Arab Emirates", SA: "Saudi Arabia",
  ZA: "South Africa", KE: "Kenya", NA: "Namibia", MA: "Morocco",
};

function haversineKm(lat1, lon1, lat2, lon2) {
  const toRad = (d) => (d * Math.PI) / 180.0;
  const dLat = toRad(lat2 - lat1);
  const dLon = toRad(lon2 - lon1);
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLon / 2) ** 2;
  return 12742.0 * Math.atan2(Math.sqrt(a), Math.sqrt(Math.max(0.0, 1.0 - a)));
}

async function cachedTextFetch(url, ttlSec, headers, ctx, timeoutMs = 6500) {
  const cache = caches.default;
  const cacheKey = new Request(url, { method: "GET" });
  const hit = await cache.match(cacheKey);
  if (hit) {
    return hit.text();
  }
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const resp = await fetch(url, {
      headers: { "User-Agent": USER_AGENT, ...headers },
      cf: { cacheTtl: ttlSec, cacheEverything: true },
      signal: ctrl.signal,
    });
    if (!resp.ok) return null;
    const declaredLen = parseInt(resp.headers.get("Content-Length") || "0", 10);
    if (Number.isFinite(declaredLen) && declaredLen > MAX_UPSTREAM_BYTES) {
      return null;
    }
    const text = await resp.text();
    if (text.length > MAX_UPSTREAM_BYTES) {
      return null;
    }
    const toStore = new Response(text, {
      headers: {
        "Content-Type": resp.headers.get("Content-Type") || "text/plain; charset=utf-8",
        "Cache-Control": `public, max-age=${ttlSec}`,
      },
    });
    if (ctx && typeof ctx.waitUntil === "function") {
      ctx.waitUntil(cache.put(cacheKey, toStore));
    }
    return text;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

// ---------------------------------------------------------------------------
// Global OurAirports VHF & Geolocation Index (9,593 airports, 237 countries)
// ---------------------------------------------------------------------------
let _AIRPORTS_INDEX = null;

async function loadAirportsIndex(request, env) {
  if (_AIRPORTS_INDEX) return _AIRPORTS_INDEX;
  try {
    const assetUrl = new URL("/assets/ourairports-vhf.tsv", request.url);
    const resp = await env.ASSETS.fetch(new Request(assetUrl));
    if (!resp.ok) return null;
    const txt = await resp.text();
    const rows = [];
    let pos = 0;
    while (pos < txt.length) {
      let next = txt.indexOf("\n", pos);
      if (next < 0) next = txt.length;
      const line = txt.slice(pos, next);
      pos = next + 1;
      if (!line) continue;
      const p = line.split("\t");
      if (p.length < 8) continue;
      const lat = parseFloat(p[1]);
      const lon = parseFloat(p[2]);
      if (!Number.isFinite(lat) || !Number.isFinite(lon)) continue;
      rows.push({
        icao: p[0],
        lat,
        lon,
        cc: p[3],
        cont: p[4],
        reg: p[5],
        city: p[6],
        name: p[7],
        freqsRaw: p[8] || "",
      });
    }
    if (rows.length > 0) {
      _AIRPORTS_INDEX = rows;
    }
    return _AIRPORTS_INDEX;
  } catch {
    return null;
  }
}

function reverseResolveGeoFromIndex(index, lat, lon) {
  if (!index || index.length === 0) return null;
  let best = null;
  let bestDist = Infinity;
  for (let i = 0; i < index.length; i++) {
    const r = index[i];
    if (Math.abs(r.lat - lat) > 12.0) continue;
    const d = haversineKm(lat, lon, r.lat, r.lon);
    if (d < bestDist) {
      bestDist = d;
      best = r;
    }
  }
  if (!best) {
    for (let i = 0; i < index.length; i++) {
      const r = index[i];
      const d = haversineKm(lat, lon, r.lat, r.lon);
      if (d < bestDist) {
        bestDist = d;
        best = r;
      }
    }
  }
  if (!best) return null;
  return {
    countryCode: best.cc,
    continentCode: best.cont,
    region: best.reg,
    city: bestDist <= 120.0 ? best.city || best.name : "",
    distanceKm: bestDist,
  };
}

function lookupNearbyAirportsFromIndex(index, lat, lon) {
  if (!index || index.length === 0) return [];
  const near = [];
  for (let i = 0; i < index.length; i++) {
    const r = index[i];
    if (!r.freqsRaw || Math.abs(r.lat - lat) > 1.6) continue;
    const dist = haversineKm(lat, lon, r.lat, r.lon);
    if (dist <= 160.0) {
      near.push({ r, dist: Math.round(dist * 10) / 10 });
    }
  }
  near.sort((a, b) => a.dist - b.dist);

  const rank = { TWR: 0, INFO: 1, AFIS: 1, CTAF: 1, APP: 2, RAD: 3, ATIS: 4, DEP: 5, GND: 6, CNTR: 7, FSS: 8 };
  const out = [];
  for (const { r, dist } of near.slice(0, 10)) {
    const pairs = r.freqsRaw.split(";");
    for (const pair of pairs) {
      const sep = pair.indexOf(":");
      if (sep <= 0) continue;
      const ftype = pair.slice(0, sep);
      const mhz = parseFloat(pair.slice(sep + 1));
      if (Number.isFinite(mhz) && mhz >= 118.0 && mhz <= 137.0) {
        out.push({
          icao: r.icao,
          airportName: r.name,
          freqType: ftype,
          description: `${r.name} ${ftype}`,
          frequencyMhz: Math.round(mhz * 1000) / 1000,
          distanceKm: dist,
          source: "OurAirports",
        });
      }
    }
  }
  out.sort(
    (a, b) => a.distanceKm - b.distanceKm || (rank[a.freqType] ?? 9) - (rank[b.freqType] ?? 9)
  );
  return out.slice(0, 16);
}

// ---------------------------------------------------------------------------
// 1. Verified FM Broadcast Transmitters (FMLIST/FMDX + Radio-Browser fallback)
// ---------------------------------------------------------------------------
async function fetchFmdxStations(lat, lon, countryCode, regionCode, ctx) {
  const primaryItu = resolvePrimaryItu(countryCode, regionCode, lat, lon);
  if (!primaryItu) return [];

  const itus = [primaryItu, ...(ITU_NEIGHBORS[primaryItu] || []).slice(0, 3)];
  const payloads = await Promise.all(
    itus.map(async (itu) => {
      const txt = await cachedTextFetch(
        `${FMDX_API_BASE}?itu=${encodeURIComponent(itu)}`,
        86400,
        { Accept: "application/json" },
        ctx,
        7000
      );
      if (!txt) return null;
      try {
        return JSON.parse(txt);
      } catch {
        return null;
      }
    })
  );

  const collectWithin = (highKm, medKm, lowKm) => {
    const candidates = [];
    for (const data of payloads) {
      if (!data || !data.locations) continue;
      for (const loc of Object.values(data.locations)) {
        const sLat = parseFloat(loc.lat);
        const sLon = parseFloat(loc.lon);
        if (!Number.isFinite(sLat) || !Number.isFinite(sLon)) continue;
        if (Math.abs(sLat - lat) > 1.5) continue;
        const distKm = haversineKm(lat, lon, sLat, sLon);
        if (distKm > highKm) continue;

        const siteName = String(loc.name || "").trim();
        for (const st of loc.stations || []) {
          const freqMhz = Number(st.freq);
          const stName = String(st.station || "").trim();
          if (!stName || !Number.isFinite(freqMhz) || freqMhz < 65.0 || freqMhz > 108.0) continue;
          const erpKw = Math.max(0, Number(st.erp) || 0);
          const maxRangeKm = erpKw >= 10 ? highKm : erpKw >= 1 ? medKm : lowKm;
          if (distKm > maxRangeKm) continue;

          const score = Math.max(erpKw, 0.05) / Math.pow(Math.max(distKm, 1.2), 1.55);
          candidates.push({
            name: siteName ? `${stName} (${siteName})` : stName,
            station: stName,
            site: siteName,
            frequencyMhz: Math.round(freqMhz * 1000) / 1000,
            erpKw: Math.round(erpKw * 100) / 100,
            pi: String(st.pi || "").trim().toUpperCase(),
            distanceKm: Math.round(distKm * 10) / 10,
            source: "FMLIST/FMDX",
            _score: score,
          });
        }
      }
    }
    return candidates;
  };

  let candidates = collectWithin(78.0, 52.0, 30.0);
  if (candidates.length < 5) {
    candidates = collectWithin(135.0, 95.0, 55.0);
  }

  candidates.sort((a, b) => b._score - a._score);
  const picked = [];
  for (const c of candidates) {
    if (!picked.some((p) => Math.abs(p.frequencyMhz - c.frequencyMhz) < 0.04)) {
      const { _score, ...clean } = c;
      picked.push(clean);
      if (picked.length >= 28) break;
    }
  }
  picked.sort((a, b) => a.frequencyMhz - b.frequencyMhz);
  return picked;
}

async function fetchRadioBrowserFmStations(lat, lon, countryCode, city, region, ctx) {
  const cc = String(countryCode || "").trim().toUpperCase();
  if (cc.length !== 2) return [];

  let txt = null;
  for (const base of RADIO_BROWSER_BASES) {
    const qUrl = `${base}/json/stations/search?countrycode=${encodeURIComponent(cc)}&limit=200&order=clickcount&reverse=true&hidebroken=true`;
    txt = await cachedTextFetch(qUrl, 43200, { Accept: "application/json" }, ctx, 5500);
    if (txt) break;
  }
  if (!txt) return [];

  let rows = [];
  try {
    rows = JSON.parse(txt);
    if (!Array.isArray(rows)) return [];
  } catch {
    return [];
  }

  const loMhz = cc === "JP" ? 76.0 : ["RU", "BY", "UA", "MD"].includes(cc) ? 65.8 : 87.5;
  const hiMhz = cc === "JP" ? 95.0 : 108.0;
  const cityLower = String(city || "").trim().toLowerCase();
  const regLower = String(region || "").trim().toLowerCase();
  const freqRe = /(?:^|[^\d.])(\d{2,3}\.\d{1,2})(?:\s*(?:MHz|FM))?(?![\d.])/gi;

  const candidates = [];
  for (const r of rows) {
    const name = String(r.name || "").replace(/\s+/g, " ").trim();
    const tags = String(r.tags || "").trim();
    const state = String(r.state || "").trim();
    if (!name) continue;

    const hay = `${name} ${tags}`;
    const hayLower = hay.toLowerCase();
    freqRe.lastIndex = 0;
    let matchedFreq = null;
    let m;
    while ((m = freqRe.exec(hay)) !== null) {
      const val = parseFloat(m[1]);
      if (!Number.isFinite(val) || val < loMhz || val > hiMhz) continue;
      const frac = (m[1].split(".")[1] || "");
      if (frac.length === 2 && frac[1] !== "0" && frac[1] !== "5" && !hayLower.includes("mhz") && !hayLower.includes("fm")) {
        continue;
      }
      matchedFreq = Math.round(val * 100) / 100;
      break;
    }
    if (matchedFreq === null) continue;

    let distKm = 0;
    const gLat = parseFloat(r.geo_lat);
    const gLon = parseFloat(r.geo_long);
    if (Number.isFinite(gLat) && Number.isFinite(gLon) && (Math.abs(gLat) > 0.01 || Math.abs(gLon) > 0.01)) {
      distKm = Math.round(haversineKm(lat, lon, gLat, gLon) * 10) / 10;
      if (distKm > 150.0) continue;
    }

    let score = (Number(r.clickcount) || 0) + 10;
    const locBlob = `${hayLower} ${state.toLowerCase()}`;
    if (distKm > 0 && distKm <= 65.0) {
      score += 80000 - distKm * 400;
    } else if (cityLower.length >= 2 && locBlob.includes(cityLower)) {
      score += 55000;
    } else if (regLower.length >= 3 && locBlob.includes(regLower)) {
      score += 22000;
    } else if (state && cityLower.length >= 3 && !state.toLowerCase().includes(cityLower)) {
      score -= 1500;
    }

    candidates.push({
      name: state && !name.toLowerCase().includes(state.toLowerCase()) ? `${name} (${state})` : name,
      station: name,
      site: state,
      frequencyMhz: matchedFreq,
      erpKw: 0,
      pi: "",
      distanceKm: distKm,
      source: "RadioBrowser FM",
      _score: score,
    });
  }

  candidates.sort((a, b) => b._score - a._score);
  const picked = [];
  for (const c of candidates) {
    if (!picked.some((p) => Math.abs(p.frequencyMhz - c.frequencyMhz) < 0.05)) {
      const { _score, ...clean } = c;
      picked.push(clean);
      if (picked.length >= 24) break;
    }
  }
  picked.sort((a, b) => a.frequencyMhz - b.frequencyMhz);
  return picked;
}

async function fetchVerifiedFmStations(lat, lon, countryCode, city, region, ctx) {
  const fmdx = await fetchFmdxStations(lat, lon, countryCode, region, ctx);
  if (fmdx.length > 0) {
    return { stations: fmdx, sourceTag: "FMLIST/FMDX" };
  }
  const rb = await fetchRadioBrowserFmStations(lat, lon, countryCode, city, region, ctx);
  return { stations: rb, sourceTag: rb.length > 0 ? "RadioBrowser FM" : null };
}

// ---------------------------------------------------------------------------
// 2. Verified Amateur Radio Repeaters (RepeaterBook API + SZR hamradio.sk + HearHam)
// ---------------------------------------------------------------------------
async function fetchRepeaterBook(lat, lon, countryCode, env, ctx) {
  const token = env && env.REPEATERBOOK_API_TOKEN ? String(env.REPEATERBOOK_API_TOKEN).trim() : "";
  if (!token) return { rows: [], active: false };

  const rbCountry = ISO2_TO_RB_COUNTRY[countryCode];
  if (!rbCountry) return { rows: [], active: false };

  const isNA = countryCode === "US" || countryCode === "CA" || countryCode === "MX";
  const endpoint = isNA
    ? `https://www.repeaterbook.com/api/export.php?country=${encodeURIComponent(rbCountry)}`
    : `https://www.repeaterbook.com/api/exportROW.php?country=${encodeURIComponent(rbCountry)}`;
  const ua =
    (env && env.REPEATERBOOK_USER_AGENT && String(env.REPEATERBOOK_USER_AGENT).trim()) ||
    "TekkSDR (https://sdr.om7tek.com)";

  const txt = await cachedTextFetch(
    endpoint,
    21600,
    {
      "X-RB-App-Token": token,
      "User-Agent": ua,
      Accept: "application/json",
    },
    ctx,
    7500
  );
  if (!txt) return { rows: [], active: false };

  try {
    const parsed = JSON.parse(txt);
    const results = Array.isArray(parsed.results) ? parsed.results : [];
    const all = [];
    for (const r of results) {
      const status = String(r["Operational Status"] || "On-Air");
      if (status && !status.toLowerCase().includes("on-air")) continue;
      const rLat = parseFloat(r.Lat);
      const rLon = parseFloat(r.Long);
      const freqMhz = parseFloat(r.Frequency);
      if (!Number.isFinite(rLat) || !Number.isFinite(rLon) || !Number.isFinite(freqMhz)) continue;
      const freqHz = Math.round(freqMhz * 1_000_000);
      if (freqHz < 28_000_000 || freqHz > 1_300_000_000) continue;
      const distKm = haversineKm(lat, lon, rLat, rLon);
      if (distKm > 220.0) continue;

      const modes = [];
      if (r["FM Analog"] === "Yes") modes.push("FM");
      if (r.DMR === "Yes") modes.push("DMR");
      if (r.YSF === "Yes") modes.push("C4FM");
      if (r["D-Star"] === "Yes") modes.push("D-STAR");
      const modeStr = modes.join("/") || "FM";

      all.push({
        callsign: String(r.Callsign || "").trim(),
        city: String(r["Nearest City"] || r.Landmark || "").trim(),
        mode: modeStr,
        frequencyHz: freqHz,
        distanceKm: Math.round(distKm * 10) / 10,
        source: "RepeaterBook",
      });
    }
    all.sort((a, b) => a.distanceKm - b.distanceKm);
    const near120 = all.filter((r) => r.distanceKm <= 120.0);
    const out = near120.length >= 3 ? near120 : all;
    return { rows: out, active: out.length > 0 };
  } catch {
    return { rows: [], active: false };
  }
}

async function fetchSzrSlovakRepeaters(lat, lon, countryCode, ctx) {
  const nearSlovakia =
    countryCode === "SK" || (lat >= 47.3 && lat <= 49.9 && lon >= 16.3 && lon <= 22.9);
  if (!nearSlovakia) return [];

  const html = await cachedTextFetch(SZR_REPEATERS_URL, 43200, {}, ctx, 6500);
  if (!html) return [];

  const m = html.match(/<script[^>]*class="szr-map-data"[^>]*>([\s\S]*?)<\/script>/i);
  if (!m || !m[1]) return [];

  try {
    const items = JSON.parse(m[1]);
    const out = [];
    for (const item of items) {
      const freqDesc = String(item.freq || "");
      if (freqDesc.toLowerCase().includes("plánovan")) continue;
      const fm = freqDesc.match(/(\d{2,4}\.\d{2,4})/);
      if (!fm) continue;
      const freqHz = Math.round(parseFloat(fm[1]) * 1_000_000);
      const rLat = Number(item.lat);
      const rLon = Number(item.lon);
      if (!Number.isFinite(rLat) || !Number.isFinite(rLon) || freqHz < 28_000_000) continue;
      const distKm = haversineKm(lat, lon, rLat, rLon);
      if (distKm > 125.0) continue;

      const hasFm = freqDesc.includes("FM");
      const hasDv = freqDesc.includes("DV");
      const mode = hasFm && hasDv ? "FM/DV" : hasDv ? "DV" : "FM";
      out.push({
        callsign: String(item.call || "").trim(),
        city: String(item.qth || "").trim(),
        mode,
        frequencyHz: freqHz,
        distanceKm: Math.round(distKm * 10) / 10,
        source: "SZR hamradio.sk",
      });
    }
    out.sort((a, b) => a.distanceKm - b.distanceKm);
    return out;
  } catch {
    return [];
  }
}

async function fetchHearHamRepeaters(lat, lon, ctx) {
  const txt = await cachedTextFetch(HEARHAM_URL, 3600, { Accept: "application/json" }, ctx, 5500);
  if (!txt) return [];
  try {
    const rows = JSON.parse(txt);
    if (!Array.isArray(rows)) return [];
    const all = [];
    for (const r of rows) {
      if (r.operational !== undefined && Number(r.operational) === 0) continue;
      const rlat = Number(r.latitude);
      const rlon = Number(r.longitude);
      const freq = Math.round(Number(r.frequency));
      if (!Number.isFinite(rlat) || !Number.isFinite(rlon) || !Number.isFinite(freq)) continue;
      if (Math.abs(rlat - lat) > 2.4) continue;
      if (freq < 28_000_000 || freq > 1_300_000_000) continue;
      const distKm = haversineKm(lat, lon, rlat, rlon);
      if (distKm <= 220.0) {
        all.push({
          callsign: String(r.callsign || "").trim(),
          city: String(r.city || "").trim(),
          mode: String(r.mode || "FM").trim() || "FM",
          frequencyHz: freq,
          distanceKm: Math.round(distKm * 10) / 10,
          source: "HearHam",
        });
      }
    }
    all.sort((a, b) => a.distanceKm - b.distanceKm);
    const near120 = all.filter((r) => r.distanceKm <= 120.0);
    return near120.length >= 3 ? near120 : all;
  } catch {
    return [];
  }
}

async function fetchVerifiedRepeaters(lat, lon, countryCode, env, ctx) {
  const [rb, szr, hh] = await Promise.all([
    fetchRepeaterBook(lat, lon, countryCode, env, ctx),
    fetchSzrSlovakRepeaters(lat, lon, countryCode, ctx),
    fetchHearHamRepeaters(lat, lon, ctx),
  ]);

  const combined = [...rb.rows, ...szr, ...hh];
  combined.sort((a, b) => {
    const rank = (s) => (s === "RepeaterBook" ? 0 : s === "SZR hamradio.sk" ? 1 : 2);
    if (Math.abs(a.distanceKm - b.distanceKm) > 3.0) return a.distanceKm - b.distanceKm;
    return rank(a.source) - rank(b.source);
  });

  const seenFreq = new Set();
  const seenCallBand = new Set();
  const unique = [];
  for (const m of combined) {
    if (!m.callsign) continue;
    const bandKey = `${m.callsign.toUpperCase()}_${Math.round(m.frequencyHz / 10_000_000)}`;
    const freqBucket = Math.round(m.frequencyHz / 2500);
    if (!seenFreq.has(freqBucket) && !seenCallBand.has(bandKey)) {
      seenFreq.add(freqBucket);
      seenCallBand.add(bandKey);
      unique.push(m);
      if (unique.length >= 18) break;
    }
  }
  unique.sort((a, b) => a.distanceKm - b.distanceKm);
  return { repeaters: unique, repeaterbookActive: rb.active };
}

function regulatorStandardBadge(countryCode, continentCode) {
  if (["US", "CA", "MX"].includes(countryCode) || continentCode === "NA" || continentCode === "SA") {
    return "ITU-R R2 / FCC";
  }
  if (countryCode === "JP") {
    return "ITU-R R3 / ARIB";
  }
  if (["AU", "NZ"].includes(countryCode) || continentCode === "OC") {
    return "ITU-R R3 / ACMA";
  }
  if (continentCode === "AS") {
    return "ITU-R R3";
  }
  return "ITU/CEPT";
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    try {
      // Shield internal airport VHF dataset from direct public scraping/hotlinking
      if (url.pathname === "/assets/ourairports-vhf.tsv") {
        return new Response("Not Found", {
          status: 404,
          headers: {
            "Content-Type": "text/plain; charset=utf-8",
            ...API_SECURITY_HEADERS,
          },
        });
      }

      if (url.pathname.startsWith("/api/") || url.pathname.startsWith("/demo/api/")) {
        if (url.pathname === "/api/client-log" || url.pathname === "/demo/api/client-log") {
          if (request.method !== "POST") {
            return jsonError(405, "Method not allowed", { Allow: "POST" });
          }
          const guard = verifySameOriginClientRequest(request, url, false);
          if (!guard.ok) {
            return jsonError(guard.status, guard.reason);
          }
          return new Response(null, { status: 204, headers: API_SECURITY_HEADERS });
        }

        if (url.pathname !== "/api/rf-context" && url.pathname !== "/demo/api/rf-context") {
          return jsonError(404, "Not found");
        }

        if (request.method !== "GET") {
          return jsonError(405, "Method not allowed", { Allow: "GET" });
        }

        const guard = verifySameOriginClientRequest(request, url, true);
        if (!guard.ok) {
          return jsonError(guard.status, guard.reason);
        }

        if (!checkIpRateLimit(request)) {
          return jsonError(429, "Rate limit exceeded", { "Retry-After": "60" });
        }

        if (url.search.length > 160) {
          return jsonError(400, "Query string too long");
        }
        for (const key of url.searchParams.keys()) {
          if (!ALLOWED_RF_QUERY_KEYS.has(key)) {
            return jsonError(400, "Unsupported query parameter");
          }
        }

        const rawLat = url.searchParams.get("lat");
        const rawLon = url.searchParams.get("lon");
        let hasValidQueryCoords = false;
        let qLat = NaN;
        let qLon = NaN;
        if (rawLat !== null || rawLon !== null) {
          if (rawLat === null || rawLon === null) {
            return jsonError(400, "Both lat and lon are required when specifying coordinates");
          }
          qLat = parseFloat(rawLat);
          qLon = parseFloat(rawLon);
          if (
            !Number.isFinite(qLat) ||
            !Number.isFinite(qLon) ||
            qLat < -90.0 ||
            qLat > 90.0 ||
            qLon < -180.0 ||
            qLon > 180.0
          ) {
            return jsonError(400, "Coordinates out of range");
          }
          hasValidQueryCoords = true;
        }

        const rawCc = url.searchParams.get("cc");
        if (rawCc !== null && rawCc !== "" && !/^[A-Za-z]{2}$/.test(rawCc)) {
          return jsonError(400, "Invalid country code");
        }

        const cf = request.cf || {};
        const cfLat = parseFloat(cf.latitude || "");
        const cfLon = parseFloat(cf.longitude || "");
        const hasCfCoords = Number.isFinite(cfLat) && Number.isFinite(cfLon);

        // Regional geo-fence on production: allow precise browser GPS within 1,200 km of
        // Cloudflare edge geolocation (covering nationwide carrier NAT & cross-border travel),
        // while neutralizing automated global coordinate enumeration across unrelated continents.
        const allowQueryCoords =
          hasValidQueryCoords &&
          (isLocalDevHost(url.hostname) ||
            !hasCfCoords ||
            haversineKm(qLat, qLon, cfLat, cfLon) <= 1200.0);

        const rawTargetLat = allowQueryCoords ? qLat : hasCfCoords ? cfLat : 0.0;
        const rawTargetLon = allowQueryCoords ? qLon : hasCfCoords ? cfLon : 0.0;
        // Quantize to 0.05 deg (~5.5 km grid) to protect exact GPS privacy & collapse cache-busting
        const lat = Math.round(rawTargetLat * 20) / 20;
        const lon = Math.round(rawTargetLon * 20) / 20;

        const airportsIndex = await loadAirportsIndex(request, env);

        const queryOverridesCf =
          allowQueryCoords && (!hasCfCoords || haversineKm(lat, lon, cfLat, cfLon) > 60.0);
        const revGeo =
          (queryOverridesCf || !cf.country) && (allowQueryCoords || hasCfCoords)
            ? reverseResolveGeoFromIndex(airportsIndex, lat, lon)
            : null;

        const devCc =
          isLocalDevHost(url.hostname) && rawCc ? rawCc.trim().toUpperCase() : "";

        const countryCode = (
          devCc ||
          (queryOverridesCf && revGeo ? revGeo.countryCode : "") ||
          String(cf.country || "").trim().toUpperCase() ||
          (revGeo ? revGeo.countryCode : "")
        ).toUpperCase();

        const continentCode = (
          (queryOverridesCf && revGeo ? revGeo.continentCode : "") ||
          String(cf.continent || "").trim().toUpperCase() ||
          (revGeo ? revGeo.continentCode : "")
        ).toUpperCase();

        // Never reflect arbitrary user-supplied `city` strings in production JSON responses
        const city = queryOverridesCf
          ? revGeo
            ? revGeo.city
            : ""
          : String(cf.city || "").trim() || (revGeo ? revGeo.city : "");

        const region =
          queryOverridesCf && revGeo
            ? revGeo.region
            : String(cf.regionCode || cf.region || (revGeo ? revGeo.region : "")).trim();

        const gridCacheKey = new Request(
          `https://rf-grid-cache.sdr.om7tek.internal/v2/${encodeURIComponent(countryCode || "XX")}/${lat.toFixed(2)}/${lon.toFixed(2)}/${encodeURIComponent(city || "_")}`,
          { method: "GET" }
        );
        const cachedPayloadResp = await caches.default.match(gridCacheKey);
        if (cachedPayloadResp) {
          const cachedBody = await cachedPayloadResp.text();
          return new Response(cachedBody, {
            headers: {
              "Content-Type": "application/json; charset=utf-8",
              "Cache-Control": "private, max-age=300",
              ...API_SECURITY_HEADERS,
            },
          });
        }

        const nearbyAirports = lookupNearbyAirportsFromIndex(airportsIndex, lat, lon);
        const [fmBundle, repBundle] = await Promise.all([
          fetchVerifiedFmStations(lat, lon, countryCode, city, region, ctx),
          fetchVerifiedRepeaters(lat, lon, countryCode, env, ctx),
        ]);

        const sources = [];
        if (fmBundle.sourceTag) sources.push(fmBundle.sourceTag);
        if (repBundle.repeaterbookActive) sources.push("RepeaterBook");
        if (repBundle.repeaters.some((r) => r.source === "SZR hamradio.sk")) {
          sources.push("SZR hamradio.sk");
        } else if (repBundle.repeaters.some((r) => r.source === "HearHam")) {
          sources.push("HearHam");
        }
        if (nearbyAirports.length > 0) sources.push("OurAirports");
        sources.push(regulatorStandardBadge(countryCode, continentCode));

        const payloadJson = JSON.stringify({
          city,
          region,
          countryCode,
          continentCode,
          latitude: lat,
          longitude: lon,
          fmStations: fmBundle.stations,
          nearbyRepeaters: repBundle.repeaters,
          nearbyAirports,
          verifiedSources: sources,
        });

        if (ctx && typeof ctx.waitUntil === "function") {
          ctx.waitUntil(
            caches.default.put(
              gridCacheKey,
              new Response(payloadJson, {
                headers: {
                  "Content-Type": "application/json; charset=utf-8",
                  "Cache-Control": "public, max-age=900",
                },
              })
            )
          );
        }

        return new Response(payloadJson, {
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Cache-Control": "private, max-age=300",
            ...API_SECURITY_HEADERS,
          },
        });
      }

      return env.ASSETS.fetch(request);
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      console.error(
        JSON.stringify({
          message: "tekksdr_worker_unhandled_error",
          path: url.pathname,
          error: msg,
        })
      );
      return jsonError(500, "Internal server error");
    }
  },
};
