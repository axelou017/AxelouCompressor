// Traînée de pixels derrière la souris et onde au clic (même effet que dl.axelou.dev)
(() => {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const P = 6, snap = v => Math.floor(v / P) * P;
  const cv = document.createElement('canvas');
  cv.setAttribute('aria-hidden', 'true');
  cv.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:50';
  document.body.appendChild(cv);
  const cx = cv.getContext('2d');
  const fit = () => {
    const d = devicePixelRatio || 1;
    cv.width = innerWidth * d; cv.height = innerHeight * d;
    cv.style.width = innerWidth + 'px'; cv.style.height = innerHeight + 'px';
    cx.setTransform(d, 0, 0, d, 0, 0); cx.imageSmoothingEnabled = false;
  };
  fit(); addEventListener('resize', fit);

  const trail = [], waves = [];
  let last = null, running = false;
  const kick = () => { if (!running) { running = true; requestAnimationFrame(frame); } };
  addEventListener('pointermove', e => {
    if (e.pointerType === 'touch') return;
    const x = snap(e.clientX), y = snap(e.clientY);
    if (last) {
      const dx = x - last.x, dy = y - last.y, n = Math.max(Math.abs(dx), Math.abs(dy)) / P;
      for (let i = 1; i <= n; i++) trail.push({ x: snap(last.x + dx * i / n), y: snap(last.y + dy * i / n), t: 0 });
    } else trail.push({ x, y, t: 0 });
    last = { x, y };
    if (trail.length > 90) trail.splice(0, trail.length - 90);
    kick();
  });
  document.addEventListener('pointerleave', () => last = null);
  addEventListener('pointerdown', e => { waves.push({ x: e.clientX, y: e.clientY, r: 0 }); kick(); });

  function frame() {
    cx.clearRect(0, 0, innerWidth, innerHeight);
    for (let i = trail.length - 1; i >= 0; i--) {
      const p = trail[i]; p.t++;
      if (p.t > 14) { trail.splice(i, 1); continue; }
      const s = p.t < 5 ? P : p.t < 10 ? P * 2 / 3 : P / 3, o = (P - s) / 2;
      cx.fillStyle = p.t % 2 && p.t > 9 ? '#8a8a8a' : '#111';
      cx.fillRect(p.x + o, p.y + o, s, s);
    }
    for (let i = waves.length - 1; i >= 0; i--) {
      const w = waves[i]; w.r += P * 1.5;
      if (w.r > P * 30) { waves.splice(i, 1); continue; }
      const steps = Math.max(12, Math.floor(w.r * 2 * Math.PI / P)), seen = new Set();
      cx.fillStyle = w.r > P * 20 ? '#8a8a8a' : w.r < P * 8 ? '#e61e28' : '#111';
      for (let k = 0; k < steps; k++) {
        const a = k / steps * Math.PI * 2, gx = snap(w.x + Math.cos(a) * w.r), gy = snap(w.y + Math.sin(a) * w.r), key = gx + ',' + gy;
        if (seen.has(key)) continue; seen.add(key);
        if (w.r > P * 20 && (gx / P + gy / P) % 2) continue;
        cx.fillRect(gx, gy, P, P);
      }
    }
    if (trail.length || waves.length) requestAnimationFrame(frame); else running = false;
  }
})();
