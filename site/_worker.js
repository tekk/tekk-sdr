// Cloudflare Pages Advanced Mode Worker for TekkSDR (/api/repeaters & /demo/api/repeaters)
// Caches the global HearHam repeater directory at the Cloudflare edge for 1 hour.

const HEARHAM_URL = "https://hearham.com/api/repeaters/v1";
const CACHE_TTL_SECONDS = 3600;

function haversineKm(lat1, lon1, lat2, lon2) {
  const toRad = (d) => (d * Math.PI) / 180.0;
  const dLat = toRad(lat2 - lat1);
  const dLon = toRad(lon2 - lon1);
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLon / 2) ** 2;
  return 12742.0 * Math.atan2(Math.sqrt(a), Math.sqrt(Math.max(0.0, 1.0 - a)));
}

async function getRepeatersDataset(ctx) {
  const cache = caches.default;
  const cacheKey = new Request(HEARHAM_URL, { method: "GET" });
  let resp = await cache.match(cacheKey);
  if (!resp) {
    const upstream = await fetch(HEARHAM_URL, {
      headers: { "User-Agent": "TekkSDR-Pages/1.0 (https://sdr.om7tek.com)" },
      cf: { cacheTtl: CACHE_TTL_SECONDS, cacheEverything: true },
    });
    if (!upstream.ok) {
      return [];
    }
    const bodyText = await upstream.text();
    resp = new Response(bodyText, {
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": `public, max-age=${CACHE_TTL_SECONDS}`,
      },
    });
    if (ctx && typeof ctx.waitUntil === "function") {
      ctx.waitUntil(cache.put(cacheKey, resp.clone()));
    }
  }
  try {
    const rows = await resp.json();
    return Array.isArray(rows) ? rows : [];
  } catch {
    return [];
  }
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    if (url.pathname === "/api/repeaters" || url.pathname === "/demo/api/repeaters") {
      const lat = parseFloat(url.searchParams.get("lat") || "0");
      const lon = parseFloat(url.searchParams.get("lon") || "0");
      if (Number.isNaN(lat) || Number.isNaN(lon)) {
        return new Response("[]", {
          headers: { "Content-Type": "application/json; charset=utf-8" },
        });
      }

      const rows = await getRepeatersDataset(ctx);
      const matches = [];
      for (const r of rows) {
        const rlat = Number(r.latitude);
        const rlon = Number(r.longitude);
        const freq = Number(r.frequency);
        if (!Number.isFinite(rlat) || !Number.isFinite(rlon) || !Number.isFinite(freq)) continue;
        if (freq < 28000000 || freq > 1300000000) continue;
        const distKm = haversineKm(lat, lon, rlat, rlon);
        if (distKm <= 125.0) {
          matches.push({
            callsign: String(r.callsign || "").trim(),
            city: String(r.city || "").trim(),
            mode: String(r.mode || "FM").trim() || "FM",
            frequencyHz: Math.round(freq),
            distanceKm: Math.round(distKm * 10) / 10,
          });
        }
      }

      matches.sort((a, b) => a.distanceKm - b.distanceKm);
      const seenFreq = new Set();
      const unique = [];
      for (const m of matches) {
        if (m.callsign && !seenFreq.has(m.frequencyHz)) {
          seenFreq.add(m.frequencyHz);
          unique.push(m);
          if (unique.length >= 16) break;
        }
      }

      console.log(
        JSON.stringify({
          event: "repeaters_lookup",
          lat: Math.round(lat * 100) / 100,
          lon: Math.round(lon * 100) / 100,
          returned: unique.length,
        })
      );

      return new Response(JSON.stringify(unique), {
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
