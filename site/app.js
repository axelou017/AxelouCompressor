import { FFmpeg } from "./vendor/ffmpeg/index.js";
import { toBlobURL } from "./vendor/util/index.js";

const $ = (s) => document.querySelector(s);
const $$ = (s) => [...document.querySelectorAll(s)];
const MB = 1024 * 1024;
const CORE = "https://cdn.jsdelivr.net/npm/@ffmpeg/core@0.12.10/dist/esm";

/* ---------- titre ---------- */
{
  const t = $("#t");
  const parts = [...t.childNodes];
  t.textContent = "";
  let i = 0;
  for (const n of parts) {
    const cls = n.nodeType === 1 ? n.className : "";
    for (const ch of n.textContent) {
      const s = document.createElement("span");
      s.textContent = ch;
      s.style.setProperty("--i", i++);
      if (cls) s.className = cls;
      s.addEventListener("mouseenter", () => {
        s.classList.remove("flap"); void s.offsetWidth; s.classList.add("flap");
      });
      t.appendChild(s);
    }
  }
}

/* ---------- réglages ---------- */
const store = {
  get() { try { return JSON.parse(localStorage.getItem("axc") || "{}"); } catch { return {}; } },
  set(v) { localStorage.setItem("axc", JSON.stringify(v)); },
};
const S = Object.assign({ mode: "normal", mb: "10", perso: 8, tab: "p-video" }, store.get());
const num = v => { const n = parseFloat(String(v).replace(/\s/g,"").replace(",", ".")); return n > 0 ? n : NaN; };
const fields = ["v-method","v-crf","v-size","v-res","v-fps","v-preset","v-audio","i-fmt","i-q","i-w","a-fmt","a-br","a-ch","p-q","p-px","persoMb"];
for (const id of fields) {
  const el = document.getElementById(id);
  if (S[id] !== undefined) el.value = S[id];
  el.addEventListener("input", () => { S[id] = el.value; save(); sync(); });
}
function save() { store.set(S); }

function setMode(m) {
  S.mode = m; save();
  $("#m-normal").setAttribute("aria-pressed", m === "normal");
  $("#m-adv").setAttribute("aria-pressed", m === "adv");
  $("#normal").hidden = m !== "normal";
  $("#adv").hidden = m !== "adv";
}
$("#m-normal").onclick = () => setMode("normal");
$("#m-adv").onclick = () => setMode("adv");

function setPreset(mb) {
  S.mb = mb; save();
  for (const b of $$("#presets .chip")) b.setAttribute("aria-pressed", b.dataset.mb === mb);
  $("#perso").classList.toggle("on", mb === "perso");
}
for (const b of $$("#presets .chip")) b.onclick = () => setPreset(b.dataset.mb);

function setTab(id) {
  S.tab = id; save();
  for (const b of $$(".tab")) {
    const on = b.dataset.p === id;
    b.setAttribute("aria-selected", on);
    document.getElementById(b.dataset.p).hidden = !on;
  }
}
for (const b of $$(".tab")) b.onclick = () => setTab(b.dataset.p);

function sync() {
  $("#v-crf-v").textContent = $("#v-crf").value;
  $("#i-q-v").textContent = $("#i-q").value;
  $("#p-q-v").textContent = $("#p-q").value;
  const size = $("#v-method").value === "size";
  $("#v-crf-row").hidden = size;
  $("#v-size-row").hidden = !size;
}
setMode(S.mode); setPreset(S.mb); setTab(S.tab); sync();

function targetBytes() {
  const mb = S.mb === "perso" ? num($("#persoMb").value) : parseFloat(S.mb);
  return Math.max(0.05, mb || 10) * MB;
}

/* ---------- utilitaires ---------- */
const fmt = (b) => b >= MB ? (b / MB).toFixed(b >= 100 * MB ? 0 : 1).replace(".", ",") + " Mo" : Math.max(1, Math.round(b / 1024)) + " Ko";
const ext = (n) => (n.match(/\.([^.]+)$/) || [, ""])[1].toLowerCase();
const base = (n) => n.replace(/\.[^.]+$/, "");
const kind = (f) => {
  const e = ext(f.name);
  if (["mp4","mov","mkv","webm","avi","m4v"].includes(e) || f.type.startsWith("video/")) return "video";
  if (e === "gif") return "gif";
  if (["jpg","jpeg","png","webp"].includes(e) || f.type.startsWith("image/")) return "image";
  if (["mp3","wav","m4a","flac","ogg","aac","opus"].includes(e) || f.type.startsWith("audio/")) return "audio";
  if (e === "pdf" || f.type === "application/pdf") return "pdf";
  return null;
};
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

/* ---------- moteur ffmpeg ---------- */
let ff = null, ffLoading = null, logLines = [], onTime = null;
async function engine(setStatus) {
  if (ff) return ff;
  if (!ffLoading) ffLoading = (async () => {
    setStatus("chargement du moteur vidéo (une seule fois)...");
    const f = new FFmpeg();
    f.on("log", ({ message }) => {
      logLines.push(message);
      if (logLines.length > 400) logLines.shift();
      const m = message.match(/time=(\d+):(\d+):([\d.]+)/);
      if (m && onTime) onTime(+m[1] * 3600 + +m[2] * 60 + +m[3]);
    });
    await f.load({
      coreURL: await toBlobURL(`${CORE}/ffmpeg-core.js`, "text/javascript"),
      wasmURL: await toBlobURL(`${CORE}/ffmpeg-core.wasm`, "application/wasm"),
    });
    ff = f;
    return f;
  })().catch((e) => { ffLoading = null; throw e; });
  return ffLoading;
}

async function probe(f, name) {
  logLines = [];
  await f.exec(["-hide_banner", "-i", name]);
  const log = logLines.join("\n");
  const d = log.match(/Duration:\s*(\d+):(\d+):([\d.]+)/);
  const v = log.match(/Stream.*Video:.*?(\d{2,5})x(\d{2,5})/);
  const fps = log.match(/([\d.]+)\s*fps/);
  return {
    dur: d ? +d[1] * 3600 + +d[2] * 60 + +d[3] : 0,
    w: v ? +v[1] : 0, h: v ? +v[2] : 0,
    fps: fps ? +fps[1] : 30,
    audio: /Stream.*Audio:/.test(log),
    video: !!v,
  };
}

async function run(f, args, out, dur, prog) {
  onTime = dur ? (t) => prog(clamp(t / dur, 0, 1)) : null;
  logLines = [];
  const code = await f.exec(args);
  onTime = null;
  let data;
  try { data = await f.readFile(out); } catch { data = null; }
  try { await f.deleteFile(out); } catch {}
  if (code !== 0 || !data || !data.length) {
    const why = logLines.filter((l) => /error|invalid|not/i.test(l)).slice(-1)[0] || "erreur ffmpeg";
    throw new Error(why.slice(0, 120));
  }
  return data;
}

function scaleFilter(info, maxH) {
  if (!maxH || !info.h) return null;
  const short = Math.min(info.w, info.h);
  if (short <= maxH) return null;
  return info.w >= info.h ? `scale=-2:${maxH}` : `scale=${maxH}:-2`;
}

/* ---------- vidéo ---------- */
async function doVideo(file, job) {
  const f = await engine(job.status);
  const inName = "in." + (ext(file.name) || "mp4");
  await f.writeFile(inName, new Uint8Array(await file.arrayBuffer()));
  try {
    const info = await probe(f, inName);
    if (!info.video) throw new Error("pas de piste vidéo trouvée");
    const adv = S.mode === "adv";
    let target = adv ? (S["v-method"] === "size" ? num($("#v-size").value) * MB : 0) : targetBytes();
    if (target && file.size <= target && !adv) return { same: true };
    const aK = adv ? +$("#v-audio").value : 96;
    const preset = adv ? $("#v-preset").value : "veryfast";
    const tries = target ? 3 : 1;
    let factor = 0.94, best = null;
    for (let i = 0; i < tries; i++) {
      const vf = [];
      let aKbps = info.audio ? aK : 0, vKbps = 0, maxH = adv ? +$("#v-res").value : 0;
      if (target) {
        if (!info.dur) throw new Error("durée introuvable");
        const total = (target * 8 * factor) / info.dur / 1000;
        if (aKbps && total < 300) aKbps = Math.max(32, Math.min(aKbps, Math.round(total * 0.2)));
        vKbps = Math.max(40, Math.floor(total - aKbps));
        if (!adv) maxH = vKbps < 350 ? 360 : vKbps < 700 ? 480 : vKbps < 1600 ? 720 : vKbps < 4000 ? 1080 : 0;
      }
      const sf = scaleFilter(info, maxH);
      const fps = adv ? +$("#v-fps").value : (vKbps && vKbps < 500 && info.fps > 30 ? 30 : 0);
      if (fps && fps < info.fps) vf.push(`fps=${fps}`);
      if (sf) vf.push(sf);
      const args = ["-hide_banner", "-i", inName, "-map", "0:v:0", "-c:v", "libx264", "-preset", preset, "-pix_fmt", "yuv420p"];
      if (vf.length) args.push("-vf", vf.join(","));
      if (target) args.push("-b:v", vKbps + "k", "-maxrate", Math.round(vKbps * 1.4) + "k", "-bufsize", vKbps * 2 + "k");
      else args.push("-crf", $("#v-crf").value);
      if (aKbps) args.push("-map", "0:a:0?", "-c:a", "aac", "-b:a", aKbps + "k");
      args.push("-movflags", "+faststart", "out.mp4");
      job.status(target && i ? `nouvel essai ${i + 1}/${tries}...` : "compression...");
      const data = await run(f, args, "out.mp4", info.dur, job.progress);
      if (!best || data.length < best.length) best = data;
      if (!target || data.length <= target) break;
      factor *= (target / data.length) * 0.95;
    }
    return { data: best, name: base(file.name) + "-compresse.mp4", type: "video/mp4" };
  } finally {
    try { await f.deleteFile(inName); } catch {}
  }
}

/* ---------- audio ---------- */
async function doAudio(file, job) {
  const f = await engine(job.status);
  const inName = "in." + (ext(file.name) || "wav");
  await f.writeFile(inName, new Uint8Array(await file.arrayBuffer()));
  try {
    const info = await probe(f, inName);
    const adv = S.mode === "adv";
    let fmtOut = "mp3", kbps, mono = false;
    if (adv) {
      fmtOut = $("#a-fmt").value; kbps = +$("#a-br").value; mono = $("#a-ch").value === "1";
    } else {
      const target = targetBytes();
      if (file.size <= target) return { same: true };
      if (!info.dur) throw new Error("durée introuvable");
      kbps = Math.floor((target * 8 * 0.95) / info.dur / 1000);
      if (kbps < 24) throw new Error("trop long pour cette taille, même en qualité minimum");
      kbps = clamp(kbps, 24, 320);
      mono = kbps < 64;
    }
    const codec = { mp3: ["libmp3lame"], m4a: ["aac"], ogg: ["libvorbis"] }[fmtOut];
    const out = "out." + fmtOut;
    const args = ["-hide_banner", "-i", inName, "-vn", "-map", "0:a:0", "-c:a", ...codec, "-b:a", kbps + "k"];
    if (mono) args.push("-ac", "1");
    args.push(out);
    job.status("compression...");
    const data = await run(f, args, out, info.dur, job.progress);
    const type = { mp3: "audio/mpeg", m4a: "audio/mp4", ogg: "audio/ogg" }[fmtOut];
    return { data, name: base(file.name) + "-compresse." + fmtOut, type };
  } finally {
    try { await f.deleteFile(inName); } catch {}
  }
}

/* ---------- GIF ---------- */
async function doGif(file, job) {
  const f = await engine(job.status);
  await f.writeFile("in.gif", new Uint8Array(await file.arrayBuffer()));
  try {
    const info = await probe(f, "in.gif");
    const adv = S.mode === "adv";
    const target = adv ? 0 : targetBytes();
    if (target && file.size <= target) return { same: true };
    const W = info.w || 480;
    const plans = adv
      ? [[+$("#i-w").value || W, 0, Math.round(clamp(+$("#i-q").value, 30, 100) * 2.56) - 1]]
      : [[W, 0, 255], [W, 0, 128], [Math.min(W, 640), 15, 128], [Math.min(W, 480), 12, 96], [Math.min(W, 360), 10, 64], [Math.min(W, 240), 10, 48], [Math.min(W, 160), 8, 32]];
    let best = null;
    for (let i = 0; i < plans.length; i++) {
      const [w, fps, colors] = plans[i];
      const chain = [];
      if (fps && fps < info.fps) chain.push(`fps=${fps}`);
      if (w < W) chain.push(`scale=${w}:-1:flags=lanczos`);
      const pre = chain.length ? chain.join(",") + "," : "";
      const vf = `${pre}split[a][b];[a]palettegen=max_colors=${clamp(colors, 2, 256)}:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4`;
      job.status(i ? `on réduit encore (${i + 1})...` : "compression...");
      const data = await run(f, ["-hide_banner", "-i", "in.gif", "-filter_complex", vf, "-loop", "0", "out.gif"], "out.gif", info.dur, job.progress);
      if (!best || data.length < best.length) best = data;
      if (!target || data.length <= target) break;
    }
    if (best.length >= file.size) return { same: true };
    return { data: best, name: base(file.name) + "-compresse.gif", type: "image/gif" };
  } finally {
    try { await f.deleteFile("in.gif"); } catch {}
  }
}

/* ---------- image ---------- */
function hasAlpha(ctx, w, h) {
  const d = ctx.getImageData(0, 0, w, h).data;
  for (let i = 3; i < d.length; i += 4 * 7) if (d[i] < 255) return true;
  return false;
}
const toBlob = (c, type, q) => new Promise((r) => c.toBlob(r, type, q));

async function doImage(file, job) {
  const bmp = await createImageBitmap(file);
  const W = bmp.width, H = bmp.height;
  const draw = (scale) => {
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(W * scale));
    c.height = Math.max(1, Math.round(H * scale));
    const ctx = c.getContext("2d");
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(bmp, 0, 0, c.width, c.height);
    return [c, ctx];
  };
  const e = ext(file.name);
  const adv = S.mode === "adv";
  job.status("compression...");
  if (adv) {
    const maxW = +$("#i-w").value;
    const [c, ctx] = draw(maxW && W > maxW ? maxW / W : 1);
    let f = $("#i-fmt").value;
    if (f === "keep") f = e === "jpeg" ? "jpg" : e;
    if (!["jpg","png","webp"].includes(f)) f = "jpg";
    const type = { jpg: "image/jpeg", png: "image/png", webp: "image/webp" }[f];
    if (f === "jpg") { ctx.globalCompositeOperation = "destination-over"; ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, c.width, c.height); }
    const blob = await toBlob(c, type, +$("#i-q").value / 100);
    job.progress(1);
    return { data: blob, name: base(file.name) + "-compresse." + f, type };
  }
  const target = targetBytes();
  if (file.size <= target) return { same: true };
  const [c0, ctx0] = draw(1);
  const alpha = (e === "png" || e === "webp") && hasAlpha(ctx0, c0.width, c0.height);
  const type = alpha || e === "webp" ? "image/webp" : "image/jpeg";
  const outExt = type === "image/webp" ? "webp" : "jpg";
  let best = null;
  const scales = [1, 0.85, 0.7, 0.55, 0.42, 0.32, 0.24, 0.16, 0.1];
  for (let si = 0; si < scales.length; si++) {
    job.progress(si / scales.length);
    const [c, ctx] = si ? draw(scales[si]) : [c0, ctx0];
    if (type === "image/jpeg") { ctx.globalCompositeOperation = "destination-over"; ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, c.width, c.height); }
    let lo = 0.45, hi = 0.92, fit = null;
    const top = await toBlob(c, type, hi);
    if (top.size <= target) fit = top;
    else {
      for (let k = 0; k < 6; k++) {
        const mid = (lo + hi) / 2;
        const b = await toBlob(c, type, mid);
        if (b.size <= target) { fit = b; lo = mid; } else hi = mid;
      }
      if (!fit) { const b = await toBlob(c, type, 0.45); if (b.size <= target) fit = b; else if (!best || b.size < best.size) best = b; }
    }
    if (fit) { best = fit; break; }
  }
  job.progress(1);
  if (best.size >= file.size) return { same: true };
  return { data: best, name: base(file.name) + "-compresse." + outExt, type };
}

/* ---------- PDF ---------- */
let PL = null;
async function pdfLib() { return PL || (PL = await import("./vendor/pdf-lib.esm.min.js")); }

async function inflate(bytes) {
  const s = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate"));
  return new Uint8Array(await new Response(s).arrayBuffer());
}

async function collectImages(doc, L) {
  const { PDFName, PDFRawStream, PDFArray, PDFRef } = L;
  const N = (s) => PDFName.of(s);
  const look = (o) => (o instanceof PDFRef ? doc.context.lookup(o) : o);
  const list = [];
  for (const [ref, obj] of doc.context.enumerateIndirectObjects()) {
    if (!(obj instanceof PDFRawStream)) continue;
    const d = obj.dict;
    if (look(d.get(N("Subtype"))) !== N("Image")) continue;
    if (d.get(N("ImageMask")) || d.get(N("Mask")) instanceof PDFArray || d.get(N("Decode"))) continue;
    let filter = look(d.get(N("Filter")));
    if (filter instanceof PDFArray) { if (filter.size() !== 1) continue; filter = look(filter.get(0)); }
    const w = look(d.get(N("Width")))?.asNumber?.(), h = look(d.get(N("Height")))?.asNumber?.();
    if (!w || !h || w * h < 4096) continue;
    let cs = look(d.get(N("ColorSpace")));
    const bpc = look(d.get(N("BitsPerComponent")))?.asNumber?.();
    if (filter === N("DCTDecode")) {
      if (cs === N("DeviceCMYK")) continue;
      list.push({ ref, obj, w, h, jpeg: true });
    } else if (filter === N("FlateDecode") && bpc === 8 && !d.get(N("DecodeParms")) && (cs === N("DeviceRGB") || cs === N("DeviceGray"))) {
      list.push({ ref, obj, w, h, jpeg: false, gray: cs === N("DeviceGray") });
    }
  }
  return list;
}

async function decodeImg(im) {
  if (im.jpeg) return createImageBitmap(new Blob([im.obj.contents], { type: "image/jpeg" }));
  const raw = await inflate(im.obj.contents);
  const n = im.gray ? 1 : 3;
  if (raw.length < im.w * im.h * n) throw new Error("image incomplète");
  const rgba = new Uint8ClampedArray(im.w * im.h * 4);
  for (let p = 0, q = 0; p < im.w * im.h; p++, q += n) {
    const o = p * 4;
    rgba[o] = raw[q]; rgba[o + 1] = raw[q + (n > 1 ? 1 : 0)]; rgba[o + 2] = raw[q + (n > 1 ? 2 : 0)]; rgba[o + 3] = 255;
  }
  return createImageBitmap(new ImageData(rgba, im.w, im.h));
}

async function pdfPass(src, L, quality, maxPx, prog) {
  const doc = await L.PDFDocument.load(src, { updateMetadata: false });
  const imgs = await collectImages(doc, L);
  const { PDFName, PDFRawStream, PDFNumber } = L;
  for (let i = 0; i < imgs.length; i++) {
    prog(i / Math.max(1, imgs.length));
    const im = imgs[i];
    let bmp;
    try { bmp = await decodeImg(im); } catch { continue; }
    const s = Math.min(1, maxPx / Math.max(im.w, im.h));
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(im.w * s)); c.height = Math.max(1, Math.round(im.h * s));
    const ctx = c.getContext("2d");
    ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, c.width, c.height);
    ctx.drawImage(bmp, 0, 0, c.width, c.height);
    bmp.close?.();
    const blob = await toBlob(c, "image/jpeg", quality);
    const bytes = new Uint8Array(await blob.arrayBuffer());
    if (bytes.length >= im.obj.contents.length) continue;
    const d = im.obj.dict.clone(doc.context);
    d.set(PDFName.of("Filter"), PDFName.of("DCTDecode"));
    d.set(PDFName.of("ColorSpace"), PDFName.of("DeviceRGB"));
    d.set(PDFName.of("Width"), PDFNumber.of(c.width));
    d.set(PDFName.of("Height"), PDFNumber.of(c.height));
    d.set(PDFName.of("BitsPerComponent"), PDFNumber.of(8));
    d.delete(PDFName.of("DecodeParms"));
    d.delete(PDFName.of("Length"));
    doc.context.assign(im.ref, PDFRawStream.of(d, bytes));
  }
  return { bytes: await doc.save({ useObjectStreams: true }), count: imgs.length };
}

async function doPdf(file, job) {
  const L = await pdfLib();
  const src = new Uint8Array(await file.arrayBuffer());
  job.status("compression...");
  let out;
  try {
    if (S.mode === "adv") {
      out = (await pdfPass(src, L, +$("#p-q").value / 100, +$("#p-px").value, job.progress)).bytes;
    } else {
      const target = targetBytes();
      if (file.size <= target) return { same: true };
      const plans = [[0.75, 2200], [0.6, 1600], [0.5, 1200], [0.4, 1000], [0.3, 800], [0.22, 600]];
      for (let i = 0; i < plans.length; i++) {
        if (i) job.status(`on réduit encore (${i + 1})...`);
        const r = await pdfPass(src, L, plans[i][0], plans[i][1], job.progress);
        if (!out || r.bytes.length < out.length) out = r.bytes;
        if (r.bytes.length <= target || !r.count) break;
      }
    }
  } catch (e) {
    if (/encrypt/i.test(e.message)) throw new Error("PDF protégé par mot de passe");
    throw e;
  }
  if (out.length >= file.size) return { same: true, note: "déjà optimisé" };
  return { data: out, name: base(file.name) + "-compresse.pdf", type: "application/pdf" };
}

/* ---------- file d'attente ---------- */
const queue = [];
let busy = false, saved = 0;

function addFiles(files) {
  for (const file of files) {
    const k = kind(file);
    const li = document.createElement("li");
    li.innerHTML = `<span class="n"></span><span class="s"></span><span class="bar"><i></i></span><span class="act"></span>`;
    li.querySelector(".n").textContent = file.name;
    $("#q").appendChild(li);
    const job = {
      file, k, li,
      status: (t) => (li.querySelector(".s").textContent = fmt(file.size) + " · " + t),
      progress: (p) => (li.querySelector("i").style.width = Math.round(p * 100) + "%"),
    };
    if (!k) { li.className = "err"; job.status("format pas pris en charge"); continue; }
    job.status("en attente");
    queue.push(job);
  }
  $("#qtools").classList.add("on");
  pump();
}

async function pump() {
  if (busy) return;
  busy = true;
  while (queue.length) {
    const job = queue.shift();
    const { file, li } = job;
    try {
      const fn = { video: doVideo, audio: doAudio, image: doImage, gif: doGif, pdf: doPdf }[job.k];
      const r = await fn(file, job);
      li.className = "done";
      const act = li.querySelector(".act");
      if (r.same) {
        job.status(r.note || "déjà sous la taille, gardé tel quel");
      } else {
        const blob = r.data instanceof Blob ? r.data : new Blob([r.data], { type: r.type });
        const pct = Math.round((1 - blob.size / file.size) * 100);
        saved += Math.max(0, file.size - blob.size);
        const s = li.querySelector(".s");
        s.innerHTML = "";
        s.append(fmt(file.size) + " → " + fmt(blob.size) + " ");
        const em = document.createElement("em");
        em.textContent = pct > 0 ? `-${pct}%` : `+${-pct}%`;
        s.append(em);
        if (S.mode === "normal" && blob.size > targetBytes()) s.append(" · au plus bas possible, reste au-dessus");
        const a = document.createElement("a");
        a.className = "mini"; a.textContent = "ENREGISTRER";
        a.href = URL.createObjectURL(blob); a.download = r.name;
        act.appendChild(a);
      }
    } catch (e) {
      li.className = "err";
      const msg = /memory|OOM|out of bounds/i.test(e?.message || "") ? "trop lourd pour le navigateur, prends le logiciel Windows" : (e?.message || "erreur");
      job.status("ÉCHEC · " + msg);
      console.error(e);
    }
    $("#total").textContent = saved ? fmt(saved) + " gagnés au total" : "";
  }
  busy = false;
}

const drop = $("#drop"), pick = $("#pick");
drop.onclick = () => pick.click();
drop.onkeydown = (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick.click(); } };
pick.onchange = () => { addFiles([...pick.files]); pick.value = ""; };
for (const ev of ["dragenter", "dragover"]) document.addEventListener(ev, (e) => { e.preventDefault(); drop.classList.add("over"); });
document.addEventListener("dragleave", (e) => { if (!e.relatedTarget) drop.classList.remove("over"); });
document.addEventListener("drop", (e) => { e.preventDefault(); drop.classList.remove("over"); addFiles([...e.dataTransfer.files]); });
$("#clear").onclick = () => {
  for (const li of $$("#q li")) if (li.classList.contains("done") || li.classList.contains("err")) {
    li.querySelector("a")?.href && URL.revokeObjectURL(li.querySelector("a").href);
    li.remove();
  }
  if (!busy) { saved = 0; $("#total").textContent = ""; $("#qtools").classList.toggle("on", !!$("#q li")); }
};
