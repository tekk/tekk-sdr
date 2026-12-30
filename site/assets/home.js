// Home scroll-story controller (adapted from ferritefw.dev/assets/home.js).
// Updates the pinned TekkSDR console screen as each chapter crosses the viewport center,
// or when the user clicks one of the bezel chapter tabs.

const layers = [...document.querySelectorAll(".frame-stage .layer")];
const tabs = [...document.querySelectorAll(".frame-tab")];
const statusText = document.getElementById("frame-status-text");

const CAPTIONS = {
  hero: "90.100 MHz · RTL-SDR Blog v3 · 2.40 MS/s LIVE",
  webusb: "2.40 MS/s Live IQ · Source & Structured Debug Log",
  demod: "WFM Stereo PLL · IEC 62106 57 kHz RDS LIVE",
  geo: "Area: Banska Bystrica, SK · Verified Local RF",
  ism: "433.920 MHz · rtl_433 Pure-Rust ISM Decode LIVE",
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
