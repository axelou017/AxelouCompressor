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

/* la presse : un fichier tombe, se fait écraser en trois coups, ressort plus petit et file */
const press = $("#press");
if (press) {
  const pct = $("#pct"), mo = $("#mo");
  const CYCLE = 4200;
  const q = (v) => Math.round(v / 2) * 2;
  const cl = (t) => Math.min(1, Math.max(0, t));
  const lerp = (a, b, t) => a + (b - a) * cl(t);
  const inQ = (t) => cl(t) * cl(t);
  const outQ = (t) => 1 - (1 - cl(t)) * (1 - cl(t));
  const outBack = (t) => { t = cl(t) - 1; return 1 + 2.7 * t * t * t + 1.7 * t * t; };
  const set = (k, v) => press.style.setProperty(k, v);
  let H = 100, W = 78, LOW = 34, lastCh = 0, wasHit = false;
  const BIG = 48, SMALL = 4.8;
  const moTxt = (k) => { const v = BIG + (SMALL - BIG) * k; return (v >= 10 ? Math.round(v) : v.toFixed(1).replace(".", ",")) + " Mo"; };

  const frame = (now) => {
    requestAnimationFrame(frame);
    if (!press.offsetParent) return;
    const ch = press.clientHeight, cw = press.clientWidth;
    if (ch !== lastCh) {
      lastCh = ch;
      H = q(Math.min(190, Math.max(60, ch * 0.5)));
      W = q(H * 0.78);
      LOW = q(H * 0.3);
      set("--rw", W + "px");
    }
    const REST = 14, top = (hh) => ch - 8 - hh - 14;
    const p = (now % CYCLE) / CYCLE;
    let h = H, w = W, fy = 0, x = 0, y = REST, k = 0, hit = false, sx = 0, sy = 0;

    if (p < 0.12) { fy = -(ch + 20) * (1 - inQ(p / 0.12)); }                 // chute
    else if (p < 0.2) { const t = (p - 0.12) / 0.08, s = Math.sin(t * Math.PI) * (1 - t);   // atterrissage
      h = H * (1 - 0.16 * s); w = W * (1 + 0.14 * s); }
    else if (p < 0.27) { y = lerp(REST, 2, outQ((p - 0.2) / 0.07)); }       // la presse prend son élan
    else if (p < 0.32) { y = lerp(2, top(H), inQ((p - 0.27) / 0.05)); }      // elle tombe
    else if (p < 0.6) {                                                       // trois coups
      const t = (p - 0.32) / 0.28, n = Math.min(2, Math.floor(t * 3)), u = t * 3 - n;
      const a = n / 3, b = (n + 1) / 3, step = a + (b - a) * outQ(u / 0.35);
      k = step; h = lerp(H, LOW, k); w = W * (1 + 0.3 * k); y = top(h);
      const shake = u < 0.3 ? (1 - u / 0.3) * 4 : 0;
      sx = shake * (n % 2 ? 1 : -1); sy = shake * 0.6;
    }
    else if (p < 0.72) { k = 1; h = LOW; w = W * 1.3; y = top(h); hit = true; }   // tenu
    else if (p < 0.8) { const t = (p - 0.72) / 0.08; k = 1;                    // la presse remonte, le fichier ressort petit
      y = lerp(top(LOW), REST, outQ(t));
      const s = outBack(t); h = LOW + (H * 0.5 - LOW) * s; w = W * 1.3 + (W * 0.62 - W * 1.3) * s; }
    else { const t = (p - 0.8) / 0.12; k = 1; h = H * 0.5; w = W * 0.62;       // il file à droite
      x = (cw / 2 + w) * inQ(t); }

    set("--h", q(h) + "px"); set("--w", q(w) + "px"); set("--y", q(y) + "px");
    set("--fy", q(fy) + "px"); set("--x", q(x) + "px");
    set("--sx", Math.round(sx) + "px"); set("--sy", Math.round(sy) + "px");
    pct.textContent = "-" + Math.round(k * 90 / 5) * 5 + "%";
    mo.textContent = moTxt(k);
    if (hit !== wasHit) { press.classList.toggle("hit", hit); wasHit = hit; }
  };
  if (calm) {
    set("--h", "34px"); set("--w", "100px"); set("--y", "20px");
    pct.textContent = "-90%"; mo.textContent = moTxt(1);
  } else requestAnimationFrame(frame);
}
