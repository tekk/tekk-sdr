// Home scroll-story controller (adapted from ferritefw.dev/assets/home.js).
// Updates the pinned TekkSDR console screen as each chapter crosses the viewport center,
// or when the user clicks one of the bezel chapter tabs.

const layers = [...document.querySelectorAll(".frame-stage .layer")];
const tabs = [...document.querySelectorAll(".frame-tab")];
const statusText = document.getElementById("frame-status-text");

const CAPTIONS = {
  hero: "98.200 MHz · RTL-SDR Blog v3 · 2.40 MS/s LIVE",
  webusb: "0bda:2838 WebUSB Bulk · 60 fps FFT & Waterfall",
  demod: "98.700 MHz WFM Stereo · 50 us De-emphasis",
  geo: "Area: Banska Bystrica, SK · 6 Local RF Groups",
  sat: "403.000 MHz NFM · Radiosondes & Satellites",
};

let current = "hero";

function show(id) {
  if (!id) return;
  current = id;
  for (const l of layers) {
    l.classList.toggle("on", l.dataset.ch === id);
  }
  for (const t of tabs) {
    const active = t.dataset.ch === id;
    t.classList.toggle("on", active);
    t.setAttribute("aria-pressed", active ? "true" : "false");
  }
  if (statusText && CAPTIONS[id]) {
    statusText.textContent = CAPTIONS[id];
  }
}

for (const t of tabs) {
  t.addEventListener("click", () => {
    const target = document.querySelector(`.story-text .chapter[data-ch="${t.dataset.ch}"]`);
    show(t.dataset.ch);
    if (target) {
      target.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  });
}

const seen = new IntersectionObserver(
  (entries) => {
    for (const e of entries) {
      if (e.isIntersecting) {
        show(e.target.dataset.ch);
      }
    }
  },
  { rootMargin: "-42% 0px -42% 0px" }
);

for (const c of document.querySelectorAll(".story-text .chapter")) {
  seen.observe(c);
}
