// Cloudflare Pages Advanced Mode Worker for TekkSDR
// Endpoints:
//   - /api/rf-context & /demo/api/rf-context: Unified edge-cached verified RF directory
//     * FM Broadcast: FMLIST / FM-DX national regulator database (maps.fmdx.org/api/?itu=...)
//     * Amateur Repeaters: Official RepeaterBook API (when REPEATERBOOK_API_TOKEN is set),
//       Official Slovak Amateur Radio Union SZR (hamradio.sk), and HearHam global directory
//     * Aviation: OpenStreetMap ICAO aerodromes + OurAirports verified airport-frequencies.csv
//   - /api/repeaters & /demo/api/repeaters: Backward-compatible nearby repeater endpoint

const USER_AGENT = "TekkSDR/0.2.6 (+https://sdr.om7tek.com)";
const HEARHAM_URL = "https://hearham.com/api/repeaters/v1";
const SZR_REPEATERS_URL = "https://hamradio.sk/prevadzka/om-prevadzace/";
const OURAIRPORTS_FREQ_URL = "https://davidmegginson.github.io/ourairports-data/airport-frequencies.csv";
const FMDX_API_BASE = "https://maps.fmdx.org/api/";

// ISO-3166-1 alpha-2 -> ITU country code used by FMLIST / maps.fmdx.org
const ISO2_TO_ITU = {
  SK: "SVK", CZ: "CZE", AT: "AUT", HU: "HNG", PL: "POL", UA: "UKR",
  DE: "D", CH: "SUI", LI: "LIE", FR: "F", MC: "MCO", GB: "G", IE: "IRL",
  IT: "I", SM: "SMR", VA: "CVA", ES: "E", PT: "POR", AD: "AND",
  NL: "HOL", BE: "BEL", LU: "LUX", DK: "DNK", SE: "S", NO: "NOR",
  FI: "FIN", IS: "ISL", EE: "EST", LV: "LVA", LT: "LTU",
  SI: "SVN", HR: "HRV", BA: "BIH", RS: "SRB", ME: "MNE", MK: "MKD",
  AL: "ALB", GR: "GRC", BG: "BUL", RO: "ROU", MD: "MDA", CY: "CYP",
  MT: "MLT", TR: "TUR",
  US: "USA", CA: "CAN", MX: "MEX", BR: "B", AR: "ARG", CL: "CHL",
  CO: "CLM", PE: "PRU", UY: "URG", VE: "VEN",
  AU: "AUS", NZ: "NZL", CN: "CHN", TW: "TWN", HK: "HKG",
  TH: "THA", VN: "VTN", PH: "RP", IN: "IND", AE: "UAE", IL: "ISR",
  EG: "EGY", ZA: "AFS", MA: "MRC", TN: "TUN", DZ: "ALG",
};

// Cross-border ITU neighbors for accurate VHF FM reception near national borders
const ITU_NEIGHBORS = {
  SVK: ["AUT", "CZE", "HNG", "POL"],
  CZE: ["SVK", "AUT", "D", "POL"],
  AUT: ["SVK", "CZE", "HNG", "SVN", "I", "SUI", "D"],
  HNG: ["SVK", "AUT", "SVN", "HRV", "SRB", "ROU"],
  POL: ["SVK", "CZE", "D", "LTU"],
  SUI: ["D", "F", "I", "AUT"],
  HOL: ["BEL", "D"],
  BEL: ["HOL", "F", "D", "LUX"],
};

// ISO-3166-1 alpha-2 -> RepeaterBook country name
const ISO2_TO_RB_COUNTRY = {
  SK: "Slovakia", CZ: "Czech Republic", AT: "Austria", HU: "Hungary",
  PL: "Poland", DE: "Germany", CH: "Switzerland", FR: "France",
  GB: "United Kingdom", IE: "Ireland", IT: "Italy", ES: "Spain",
  PT: "Portugal", NL: "Netherlands", BE: "Belgium", LU: "Luxembourg",
  DK: "Denmark", SE: "Sweden", NO: "Norway", FI: "Finland",
  SI: "Slovenia", HR: "Croatia", RO: "Romania", BG: "Bulgaria",
  GR: "Greece", UA: "Ukraine", US: "United States", CA: "Canada",
  MX: "Mexico", AU: "Australia", NZ: "New Zealand", JP: "Japan",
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
    const text = await resp.text();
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
// 1. Verified FM Broadcast Transmitters (FMLIST / FM-DX national regulator DB)
// ---------------------------------------------------------------------------
async function fetchVerifiedFmStations(lat, lon, countryCode, ctx) {
  const primaryItu = ISO2_TO_ITU[countryCode];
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

  const candidates = [];
  for (const data of payloads) {
    if (!data || !data.locations) continue;
    for (const loc of Object.values(data.locations)) {
      const sLat = parseFloat(loc.lat);
      const sLon = parseFloat(loc.lon);
      if (!Number.isFinite(sLat) || !Number.isFinite(sLon)) continue;
      const distKm = haversineKm(lat, lon, sLat, sLon);
      if (distKm > 75.0) continue;

      const siteName = String(loc.name || "").trim();
      for (const st of loc.stations || []) {
        const freqMhz = Number(st.freq);
        const stName = String(st.station || "").trim();
        if (!stName || !Number.isFinite(freqMhz) || freqMhz < 65.0 || freqMhz > 108.0) continue;
        const erpKw = Math.max(0, Number(st.erp) || 0);
        // Realistic reception range filter: low-power city fillers (<0.3 kW) within 28 km, high-power (10+ kW) up to 75 km
        const maxRangeKm = erpKw >= 10 ? 75.0 : erpKw >= 1 ? 50.0 : 28.0;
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
    const out = [];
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
      if (distKm > 120.0) continue;

      const modes = [];
      if (r["FM Analog"] === "Yes") modes.push("FM");
      if (r.DMR === "Yes") modes.push("DMR");
      if (r.YSF === "Yes") modes.push("C4FM");
      if (r["D-Star"] === "Yes") modes.push("D-STAR");
      const modeStr = modes.join("/") || "FM";

      out.push({
        callsign: String(r.Callsign || "").trim(),
        city: String(r["Nearest City"] || r.Landmark || "").trim(),
        mode: modeStr,
        frequencyHz: freqHz,
        distanceKm: Math.round(distKm * 10) / 10,
        source: "RepeaterBook",
      });
    }
    out.sort((a, b) => a.distanceKm - b.distanceKm);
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
    const out = [];
    for (const r of rows) {
      if (r.operational !== undefined && Number(r.operational) === 0) continue;
      const rlat = Number(r.latitude);
      const rlon = Number(r.longitude);
      const freq = Math.round(Number(r.frequency));
      if (!Number.isFinite(rlat) || !Number.isFinite(rlon) || !Number.isFinite(freq)) continue;
      if (freq < 28_000_000 || freq > 1_300_000_000) continue;
      const distKm = haversineKm(lat, lon, rlat, rlon);
      if (distKm <= 120.0) {
        out.push({
          callsign: String(r.callsign || "").trim(),
          city: String(r.city || "").trim(),
          mode: String(r.mode || "FM").trim() || "FM",
          frequencyHz: freq,
          distanceKm: Math.round(distKm * 10) / 10,
          source: "HearHam",
        });
      }
    }
    out.sort((a, b) => a.distanceKm - b.distanceKm);
    return out;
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

  // Authoritative merge order: RepeaterBook -> National Union (SZR) -> HearHam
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

// ---------------------------------------------------------------------------
// 3. Verified Nearby Airport Frequencies (Overpass ICAO + OurAirports CSV at Edge)
// ---------------------------------------------------------------------------
function splitCsvSimple(line) {
  const out = [];
  let cur = "";
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      inQuotes = !inQuotes;
    } else if (ch === "," && !inQuotes) {
      out.push(cur.trim());
      cur = "";
    } else if (ch !== "\r") {
      cur += ch;
    }
  }
  out.push(cur.trim());
  return out;
}

async function fetchVerifiedAirports(lat, lon, ctx) {
  const q = `[out:json][timeout:5];nwr["aeroway"="aerodrome"]["icao"](around:125000,${lat.toFixed(3)},${lon.toFixed(3)});out tags center 45;`;
  const overpassUrl = `https://overpass-api.de/api/interpreter?data=${encodeURIComponent(q)}`;

  const [ovTxt, csvTxt] = await Promise.all([
    cachedTextFetch(overpassUrl, 43200, { Accept: "application/json" }, ctx, 5500),
    cachedTextFetch(OURAIRPORTS_FREQ_URL, 86400, {}, ctx, 6500),
  ]);
  if (!ovTxt || !csvTxt) return [];

  let elements = [];
  try {
    elements = JSON.parse(ovTxt).elements || [];
  } catch {
    return [];
  }

  const aerodromes = [];
  const seenIcao = new Set();
  for (const el of elements) {
    const tags = el.tags || {};
    const icao = String(tags.icao || "").trim().toUpperCase();
    const elLat = el.lat ?? el.center?.lat;
    const elLon = el.lon ?? el.center?.lon;
    if (!/^[A-Z0-9]{4}$/.test(icao) || seenIcao.has(icao)) continue;
    if (!Number.isFinite(elLat) || !Number.isFinite(elLon)) continue;
    seenIcao.add(icao);
    aerodromes.push({
      icao,
      name: String(tags["name:en"] || tags.name || icao).trim(),
      dist: Math.round(haversineKm(lat, lon, elLat, elLon) * 10) / 10,
    });
  }
  aerodromes.sort((a, b) => a.dist - b.dist);
  const topIcao = new Map(aerodromes.slice(0, 10).map((a) => [a.icao, a]));
  if (topIcao.size === 0) return [];

  const wanted = new Set([
    "TWR", "APP", "DEP", "ATIS", "INFO", "AFIS", "CTAF", "GND", "RAD", "CNTR", "FSS",
  ]);
  const airports = [];
  let pos = csvTxt.indexOf("\n") + 1;
  while (pos > 0 && pos < csvTxt.length) {
    let next = csvTxt.indexOf("\n", pos);
    if (next < 0) next = csvTxt.length;
    const line = csvTxt.slice(pos, next);
    pos = next + 1;

    const q1 = line.indexOf('"');
    if (q1 < 0) continue;
    const q2 = line.indexOf('"', q1 + 1);
    if (q2 < 0) continue;
    const ident = line.slice(q1 + 1, q2);
    const meta = topIcao.get(ident);
    if (!meta) continue;

    const cols = splitCsvSimple(line);
    if (cols.length < 6) continue;
    const ftype = cols[3].toUpperCase();
    const mhz = parseFloat(cols[5]);
    if (wanted.has(ftype) && mhz >= 118.0 && mhz <= 137.0) {
      airports.push({
        icao: ident,
        airportName: meta.name,
        freqType: ftype,
        description: cols[4],
        frequencyMhz: Math.round(mhz * 1000) / 1000,
        distanceKm: meta.dist,
        source: "OurAirports",
      });
    }
  }

  const rank = { TWR: 0, INFO: 1, AFIS: 1, CTAF: 1, APP: 2, RAD: 3, ATIS: 4, GND: 5 };
  airports.sort(
    (a, b) => a.distanceKm - b.distanceKm || (rank[a.freqType] ?? 9) - (rank[b.freqType] ?? 9)
  );
  return airports.slice(0, 16);
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);

    if (url.pathname === "/api/client-log" || url.pathname === "/demo/api/client-log") {
      return new Response(null, { status: 204 });
    }

    if (url.pathname === "/api/rf-context" || url.pathname === "/demo/api/rf-context") {
      const cf = request.cf || {};
      const qLat = parseFloat(url.searchParams.get("lat") || "");
      const qLon = parseFloat(url.searchParams.get("lon") || "");
      const cfLat = parseFloat(cf.latitude || "");
      const cfLon = parseFloat(cf.longitude || "");

      const lat = Number.isFinite(qLat) ? qLat : Number.isFinite(cfLat) ? cfLat : 48.7386;
      const lon = Number.isFinite(qLon) ? qLon : Number.isFinite(cfLon) ? cfLon : 19.1477;
      const countryCode = String(
        url.searchParams.get("cc") || cf.country || "SK"
      )
        .trim()
        .toUpperCase();
      const continentCode = String(cf.continent || "EU").trim().toUpperCase();
      const city = String(url.searchParams.get("city") || cf.city || "").trim();
      const region = String(cf.region || "").trim();

      const [fmStations, repBundle, nearbyAirports] = await Promise.all([
        fetchVerifiedFmStations(lat, lon, countryCode, ctx),
        fetchVerifiedRepeaters(lat, lon, countryCode, env, ctx),
        fetchVerifiedAirports(lat, lon, ctx),
      ]);

      const sources = [];
      if (fmStations.length > 0) sources.push("FMLIST/FMDX");
      if (repBundle.repeaterbookActive) sources.push("RepeaterBook");
      if (repBundle.repeaters.some((r) => r.source === "SZR hamradio.sk")) {
        sources.push("SZR hamradio.sk");
      } else if (repBundle.repeaters.some((r) => r.source === "HearHam")) {
        sources.push("HearHam");
      }
      if (nearbyAirports.length > 0) sources.push("OurAirports");
      sources.push("ITU/CEPT");

      const payload = {
        city,
        region,
        countryCode,
        continentCode,
        latitude: lat,
        longitude: lon,
        fmStations,
        nearbyRepeaters: repBundle.repeaters,
        nearbyAirports,
        verifiedSources: sources,
        repeaterbookConfigured: Boolean(env && env.REPEATERBOOK_API_TOKEN),
      };

      return new Response(JSON.stringify(payload), {
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "private, max-age=600",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }

    if (url.pathname === "/api/repeaters" || url.pathname === "/demo/api/repeaters") {
      const cf = request.cf || {};
      const lat = parseFloat(url.searchParams.get("lat") || cf.latitude || "48.7386");
      const lon = parseFloat(url.searchParams.get("lon") || cf.longitude || "19.1477");
      const cc = String(url.searchParams.get("cc") || cf.country || "SK").toUpperCase();
      if (!Number.isFinite(lat) || !Number.isFinite(lon)) {
        return new Response("[]", {
          headers: { "Content-Type": "application/json; charset=utf-8" },
        });
      }
      const repBundle = await fetchVerifiedRepeaters(lat, lon, cc, env, ctx);
      return new Response(JSON.stringify(repBundle.repeaters), {
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "public, max-age=900",
          "Access-Control-Allow-Origin": "*",
        },
      });
    }

    return env.ASSETS.fetch(request);
  },
};
