// Animations de la page : titre, sous-titre tapé, presse, compteur.
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const $ = (s) => document.querySelector(s);

/* sous-titre tapé lettre par lettre */
const sub = $("#sub");
if (sub && !calm) {
  const txt = sub.textContent;
  sub.textContent = "";
  let n = 0;
  setTimeout(function type() {
    sub.textContent = txt.slice(0, ++n);
    if (n < txt.length) setTimeout(type, 22);
  }, 700);
}

/* une lettre du titre bat de temps en temps */
if (!calm) {
  setInterval(() => {
    if (document.hidden) return;
    const l = document.querySelectorAll("#t span");
    const s = l[Math.floor(Math.random() * l.length)];
    if (!s) return;
    s.classList.remove("flap"); void s.offsetWidth; s.classList.add("flap");
  }, 1300);
}

/* le total gagné saute quand il change */
const total = $("#total");
if (total) {
  new MutationObserver(() => {
    total.classList.remove("bump"); void total.offsetWidth; total.classList.add("bump");
  }).observe(total, { childList: true, characterData: true, subtree: true });
}

/* la presse : un bloc écrasé en boucle, avec le pourcentage */
const press = $("#press");
if (press) {
  const pct = $("#pct");
  const CYCLE = 3200;
  let H = 70, LOW = 14, lastCh = 0;
  const q = (v) => Math.round(v / 4) * 4;
  const lerp = (a, b, t) => a + (b - a) * Math.min(1, Math.max(0, t));
  let wasHit = false;
  const frame = (now) => {
    requestAnimationFrame(frame);
    if (!press.offsetParent) return;
    const ch = press.clientHeight;
    if (ch !== lastCh) {
      lastCh = ch;
      H = Math.round(Math.min(200, Math.max(70, ch * 0.42)) / 4) * 4;
      LOW = Math.round(H * 0.2 / 4) * 4;
      press.style.setProperty("--w", Math.round(H * 1.55) + "px");
    }
    const p = (now % CYCLE) / CYCLE;
    let h = H, y, hit = false;
    const top = (hh) => ch - 8 - hh - 12;
    if (p < 0.2) y = lerp(-14, top(H), p / 0.2);
    else if (p < 0.5) { h = lerp(H, LOW, (p - 0.2) / 0.3); y = top(h); }
    else if (p < 0.75) { h = LOW; y = top(h); hit = true; }
    else if (p < 0.85) { h = lerp(LOW, H + 12, (p - 0.75) / 0.1); y = lerp(top(LOW), -14, (p - 0.75) / 0.1); }
    else { h = lerp(H + 12, H, (p - 0.85) / 0.1); y = -14; }
    const raw = Math.min(H, Math.max(h, LOW));
    h = q(h); y = q(y);
    press.style.setProperty("--h", h + "px");
    press.style.setProperty("--y", y + "px");
    const v = p >= 0.75 ? 0 : Math.round((90 * (H - raw)) / (H - LOW) / 5) * 5;
    pct.textContent = "-" + v + "%";
    if (hit !== wasHit) { press.classList.toggle("hit", hit); wasHit = hit; }
  };
  if (calm) {
    press.style.setProperty("--h", LOW + "px");
    pct.textContent = "-90%";
  } else requestAnimationFrame(frame);
}
