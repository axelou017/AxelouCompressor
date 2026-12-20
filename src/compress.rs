//! Moteur : file d'attente, ffmpeg (vidéo, image, son) et lopdf (PDF).

use std::io::{BufRead, BufReader, Read, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const NO_WINDOW: u32 = 0x0800_0000;
const FFMPEG_URL: &str =
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
const CANCEL: &str = "__CANCEL__";

// ---------- Types ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Video,
    Image,
    Audio,
    Pdf,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Video => "VID",
            Kind::Image => "IMG",
            Kind::Audio => "SON",
            Kind::Pdf => "PDF",
        }
    }
}

pub fn kind_of(p: &Path) -> Option<Kind> {
    let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => Kind::Video,
        "jpg" | "jpeg" | "png" | "webp" | "gif" => Kind::Image,
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" | "opus" => Kind::Audio,
        "pdf" => Kind::Pdf,
        _ => return None,
    })
}

#[derive(Clone, Debug)]
pub enum St {
    Wait,
    Run,
    Done { out: PathBuf, before: u64, after: u64, note: String },
    Fail(String),
    Cancel,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub st: St,
    pub pct: f32,
    pub info: String,
}

impl Item {
    pub fn new(path: PathBuf) -> Option<Self> {
        let kind = kind_of(&path)?;
        let size = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
        let name = path.file_name()?.to_string_lossy().to_string();
        Some(Self { id: fastrand::u64(..), path, name, kind, size, st: St::Wait, pct: 0.0, info: String::new() })
    }
}

#[derive(Default)]
pub struct Shared {
    pub items: Vec<Item>,
    pub running: bool,
    pub cancel: bool,
    pub pid: Option<u32>,
    /// Ligne d'état générale (installation de ffmpeg).
    pub label: String,
    pub info: String,
    pub pct: f32,
    pub busy_bar: bool,
}

pub type Handle = Arc<Mutex<Shared>>;

/// Niveaux de qualité du mode AVANCÉ (0 = la meilleure).
pub const LEVELS: [&str; 4] = ["HAUTE", "BONNE", "MOYENNE", "LÉGÈRE"];
pub const VCODECS: [&str; 3] = ["H.264", "H.265", "VP9"];
pub const VRES: [u32; 6] = [0, 2160, 1440, 1080, 720, 480];
pub const VFPS: [u32; 4] = [0, 60, 30, 24];
pub const VAUDIO: [u32; 4] = [128, 96, 64, 0];
pub const IFMTS: [&str; 4] = ["MÊME", "JPG", "WEBP", "PNG"];
pub const IMAX: [u32; 5] = [0, 3840, 2560, 1920, 1280];
pub const AKBPS: [u32; 5] = [320, 192, 128, 96, 64];
pub const AFMTS: [&str; 4] = ["MÊME", "MP3", "M4A", "OGG"];

#[derive(Clone, Debug)]
pub struct Opts {
    pub advanced: bool,
    pub target_mb: f64,
    pub vlevel: usize,
    pub vcodec: usize,
    pub vres: usize,
    pub vfps: usize,
    pub vaudio: usize,
    pub ilevel: usize,
    pub ifmt: usize,
    pub imax: usize,
    pub akbps: usize,
    pub afmt: usize,
    pub plevel: usize,
    /// None : à côté du fichier d'origine.
    pub out_dir: Option<PathBuf>,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            advanced: false,
            target_mb: 10.0,
            vlevel: 1,
            vcodec: 0,
            vres: 0,
            vfps: 0,
            vaudio: 0,
            ilevel: 1,
            ifmt: 0,
            imax: 0,
            akbps: 2,
            afmt: 0,
            plevel: 1,
            out_dir: None,
        }
    }
}

// ---------- Outils ----------

fn set(h: &Handle, f: impl FnOnce(&mut Shared)) {
    if let Ok(mut s) = h.lock() {
        f(&mut s);
    }
}

fn upd(h: &Handle, id: u64, f: impl FnOnce(&mut Item)) {
    if let Ok(mut s) = h.lock() {
        if let Some(it) = s.items.iter_mut().find(|i| i.id == id) {
            f(it);
        }
    }
}

fn cancelled(h: &Handle) -> bool {
    h.lock().map(|s| s.cancel).unwrap_or(false)
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("AxelouCompressor")
}

fn bin_dir() -> PathBuf {
    data_dir().join("bin")
}

fn tmp_dir() -> PathBuf {
    data_dir().join("tmp")
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(d);
    }
    dirs.push(bin_dir());
    if std::env::var_os("AXC_FORCE_SETUP").is_none() {
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
    cmd
}

/// Tue ffmpeg et ses enfants.
pub fn kill_tree(pid: u32) {
    let _ = hidden(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn fmt_size(b: f64) -> String {
    let ko = b / 1024.0;
    let mo = ko / 1024.0;
    if mo >= 1024.0 {
        format!("{:.2} GO", mo / 1024.0).replace('.', ",")
    } else if mo >= 1.0 {
        format!("{mo:.1} MO").replace('.', ",")
    } else {
        format!("{} KO", ko.round().max(1.0))
    }
}

fn http_download(url: &str, dest: &Path, h: &Handle, label: &str) -> Result<(), String> {
    set(h, |s| {
        s.label = label.into();
        s.pct = 0.0;
        s.info = "PREMIER LANCEMENT, UNE SEULE FOIS".into();
        s.busy_bar = false;
    });
    let mut resp = ureq::get(url).call().map_err(|e| format!("Connexion impossible ({e})"))?;
    let total: Option<u64> = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let part = dest.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    loop {
        if cancelled(h) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err(CANCEL.into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("Téléchargement coupé ({e})"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        set(h, |s| {
            if let Some(t) = total {
                s.pct = (done as f64 / t as f64) as f32;
            }
            s.info = format!("PREMIER LANCEMENT · {}", fmt_size(done as f64));
        });
    }
    drop(file);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
    Ok(())
}

/// ffmpeg + ffprobe : déjà là, sinon téléchargés une seule fois.
fn ensure_ffmpeg(h: &Handle) -> Result<(PathBuf, PathBuf), String> {
    if let (Some(a), Some(b)) = (find_tool("ffmpeg.exe"), find_tool("ffprobe.exe")) {
        return Ok((a, b));
    }
    std::fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
    let zip_path = bin_dir().join("ffmpeg.zip");
    http_download(FFMPEG_URL, &zip_path, h, "INSTALLATION FFMPEG")?;
    set(h, |s| {
        s.label = "EXTRACTION FFMPEG".into();
        s.busy_bar = true;
    });
    {
        let f = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().map(|n| n.replace('\\', "/")).unwrap_or_default();
            let base = name.rsplit('/').next().unwrap_or("").to_string();
            if base == "ffmpeg.exe" || base == "ffprobe.exe" {
                let out = bin_dir().join(&base);
                let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
            }
        }
    }
    let _ = std::fs::remove_file(&zip_path);
    let (a, b) = (bin_dir().join("ffmpeg.exe"), bin_dir().join("ffprobe.exe"));
    if a.is_file() && b.is_file() {
        Ok((a, b))
    } else {
        Err("ffmpeg introuvable dans l'archive".into())
    }
}

#[derive(Default, Debug, Clone)]
struct Probe {
    duration: f64,
    width: u32,
    height: u32,
    fps: f64,
    has_video: bool,
    has_audio: bool,
}

fn probe(ffprobe: &Path, file: &Path) -> Option<Probe> {
    let out = hidden(
        Command::new(ffprobe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type,width,height,r_frame_rate",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(file),
    )
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .output()
    .ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut p = Probe::default();
    let mut cur = String::new();
    let mut seen_video = false;
    for line in txt.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "codec_type" => {
                cur = v.to_string();
                if v == "audio" {
                    p.has_audio = true;
                }
            }
            "width" if cur == "video" && !seen_video => p.width = v.parse().unwrap_or(0),
            "height" if cur == "video" && !seen_video => p.height = v.parse().unwrap_or(0),
            "r_frame_rate" if cur == "video" && !seen_video => {
                if let Some((a, b)) = v.split_once('/') {
                    let (a, b): (f64, f64) = (a.parse().unwrap_or(0.0), b.parse().unwrap_or(1.0));
                    if b > 0.0 {
                        p.fps = a / b;
                    }
                }
                seen_video = true;
                p.has_video = true;
            }
            "duration" => {
                if let Ok(d) = v.parse::<f64>() {
                    p.duration = d;
                }
            }
            _ => {}
        }
    }
    if p.width > 0 {
        p.has_video = true;
    }
    Some(p)
}

/// Lance ffmpeg en lisant sa progression (out_time_us) pour remplir la barre de l'élément.
fn ffrun(mut cmd: Command, dur: f64, h: &Handle, id: u64, from: f32, span: f32) -> Result<bool, String> {
    cmd.args(["-progress", "pipe:1", "-nostats"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Impossible de lancer ffmpeg ({e})"))?;
    set(h, |s| s.pid = Some(child.id()));
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) else {
                continue;
            };
            if dur <= 0.0 || us <= 0.0 {
                continue;
            }
            let frac = (us / 1e6 / dur).clamp(0.0, 1.0) as f32;
            upd(h, id, |it| it.pct = from + frac * span);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    set(h, |s| s.pid = None);
    if cancelled(h) {
        return Err(CANCEL.into());
    }
    Ok(status.success())
}

/// ffmpeg sans progression (images, pages de PDF).
fn ffquiet(mut cmd: Command, h: &Handle) -> Result<bool, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Impossible de lancer ffmpeg ({e})"))?;
    set(h, |s| s.pid = Some(child.id()));
    let status = child.wait().map_err(|e| e.to_string())?;
    set(h, |s| s.pid = None);
    if cancelled(h) {
        return Err(CANCEL.into());
    }
    Ok(status.success())
}

fn ff(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-y", "-hide_banner", "-loglevel", "error"]);
    c
}

fn fsize(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn tmp_file(ext: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(tmp_dir());
    tmp_dir().join(format!("w{:016x}.{ext}", fastrand::u64(..)))
}

fn rm(p: &Path) {
    let _ = std::fs::remove_file(p);
}

/// Nom de sortie libre : photo_compresse.jpg, puis photo_compresse (2).jpg…
fn out_path(src: &Path, dir: &Path, ext: &str) -> PathBuf {
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "fichier".into());
    let first = dir.join(format!("{stem}_compresse.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|k| dir.join(format!("{stem}_compresse ({k}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

fn src_ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

// ---------- File d'attente ----------

/// Lance le travail en arrière-plan. Les fichiers ajoutés pendant le travail passent aussi.
pub fn start(h: Handle, opts: Opts) {
    {
        let mut s = h.lock().unwrap();
        if s.running {
            return;
        }
        s.running = true;
        s.cancel = false;
        s.label.clear();
        s.info.clear();
    }
    std::thread::spawn(move || {
        let tools = ensure_ffmpeg(&h);
        set(&h, |s| {
            s.label.clear();
            s.info.clear();
            s.busy_bar = false;
        });
        let (ffmpeg, ffprobe) = match tools {
            Ok(t) => t,
            Err(e) => {
                set(&h, |s| {
                    s.running = false;
                    if e != CANCEL {
                        if let Some(it) = s.items.iter_mut().find(|i| matches!(i.st, St::Wait)) {
                            it.st = St::Fail(e);
                        }
                    }
                });
                return;
            }
        };
        loop {
            let next = {
                let mut s = h.lock().unwrap();
                if s.cancel {
                    None
                } else if let Some(it) = s.items.iter_mut().find(|i| matches!(i.st, St::Wait)) {
                    it.st = St::Run;
                    it.pct = 0.0;
                    it.info.clear();
                    Some(it.clone())
                } else {
                    None
                }
            };
            let Some(item) = next else { break };
            let res = process(&item, &opts, &ffmpeg, &ffprobe, &h);
            let cancel = cancelled(&h);
            upd(&h, item.id, |it| {
                it.pct = 1.0;
                it.st = match res {
                    Ok(d) => d,
                    Err(e) if e == CANCEL || cancel => St::Cancel,
                    Err(e) => St::Fail(e),
                };
            });
            if cancel {
                break;
            }
        }
        set(&h, |s| {
            s.running = false;
            s.cancel = false;
            s.pid = None;
        });
    });
}

pub fn cancel(h: &Handle) {
    let pid = {
        let mut s = h.lock().unwrap();
        s.cancel = true;
        s.pid
    };
    if let Some(p) = pid {
        kill_tree(p);
    }
}

fn process(item: &Item, o: &Opts, ffmpeg: &Path, ffprobe: &Path, h: &Handle) -> Result<St, String> {
    let src = &item.path;
    let before = fsize(src);
    if before == 0 {
        return Err("FICHIER INTROUVABLE OU VIDE".into());
    }
    let target = (o.target_mb * 1024.0 * 1024.0) as u64;
    if !o.advanced && before <= target {
        return Ok(St::Done { out: src.clone(), before, after: before, note: "DÉJÀ SOUS LE POIDS, RIEN À FAIRE".into() });
    }
    let dir = o.out_dir.clone().unwrap_or_else(|| src.parent().map(Path::to_path_buf).unwrap_or_default());
    let _ = std::fs::create_dir_all(&dir);
    let r = match item.kind {
        Kind::Video => video(item, o, ffmpeg, ffprobe, h)?,
        Kind::Image => image(item, o, ffmpeg, ffprobe, h)?,
        Kind::Audio => audio(item, o, ffmpeg, ffprobe, h)?,
        Kind::Pdf => pdf(item, o, ffmpeg, h)?,
    };
    let (tmp, ext, mut note) = r;
    let after = fsize(&tmp);
    if after == 0 {
        rm(&tmp);
        return Err("LA COMPRESSION A ÉCHOUÉ".into());
    }
    // Plus lourd ou presque pareil (et même format) : on garde l'original.
    let same_fmt = src_ext(src) == ext || (ext == "jpg" && src_ext(src) == "jpeg");
    if after >= before || (same_fmt && after as f64 > before as f64 * 0.98) {
        rm(&tmp);
        return Ok(St::Done { out: src.clone(), before, after: before, note: "DÉJÀ OPTIMISÉ, ORIGINAL GARDÉ".into() });
    }
    if !o.advanced && after > target && note.is_empty() {
        note = "POIDS CIBLE NON ATTEINT, AU PLUS PROCHE".into();
    }
    let out = out_path(src, &dir, &ext);
    if std::fs::rename(&tmp, &out).is_err() {
        std::fs::copy(&tmp, &out).map_err(|e| format!("Écriture impossible ({e})"))?;
        rm(&tmp);
    }
    Ok(St::Done { out, before, after, note })
}

type Res = Result<(PathBuf, String, String), String>;

// ---------- Vidéo ----------

/// Filtre de redimensionnement sur le petit côté (portrait comme paysage), jamais d'agrandissement.
fn short_side(s: u32) -> String {
    format!(
        "scale=w='if(gte(iw,ih),-2,trunc(min({s},iw)/2)*2)':h='if(gte(iw,ih),trunc(min({s},ih)/2)*2,-2)':flags=lanczos"
    )
}

fn video(item: &Item, o: &Opts, ffmpeg: &Path, ffprobe: &Path, h: &Handle) -> Res {
    let p = probe(ffprobe, &item.path).ok_or("FICHIER ILLISIBLE")?;
    if !p.has_video {
        return Err("PAS D'IMAGE DANS CETTE VIDÉO".into());
    }
    if p.duration <= 0.0 {
        return Err("DURÉE INCONNUE".into());
    }
    if o.advanced {
        video_adv(item, o, &p, ffmpeg, h)
    } else {
        video_target(item, o, &p, ffmpeg, h)
    }
}

fn video_adv(item: &Item, o: &Opts, p: &Probe, ffmpeg: &Path, h: &Handle) -> Res {
    let codec = o.vcodec.min(2);
    let lv = o.vlevel.min(3);
    let ext = if codec == 2 { "webm" } else { "mp4" };
    let tmp = tmp_file(ext);
    let mut vf: Vec<String> = Vec::new();
    let res = VRES[o.vres.min(VRES.len() - 1)];
    if res > 0 {
        vf.push(short_side(res));
    }
    let fps = VFPS[o.vfps.min(VFPS.len() - 1)];
    if fps > 0 && p.fps > fps as f64 + 0.5 {
        vf.push(format!("fps={fps}"));
    }
    vf.push("format=yuv420p".into());
    let mut c = ff(ffmpeg);
    c.arg("-i").arg(&item.path).args(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "0", "-vf", &vf.join(",")]);
    match codec {
        0 => {
            let crf = [20, 23, 26, 30][lv];
            c.args(["-c:v", "libx264", "-preset", "medium", "-crf", &crf.to_string()]);
        }
        1 => {
            let crf = [22, 26, 29, 33][lv];
            c.args(["-c:v", "libx265", "-preset", "medium", "-crf", &crf.to_string(), "-tag:v", "hvc1"]);
            c.args(["-x265-params", "log-level=error"]);
        }
        _ => {
            let crf = [28, 33, 37, 42][lv];
            c.args(["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", &crf.to_string()]);
            c.args(["-deadline", "good", "-cpu-used", "4", "-row-mt", "1"]);
        }
    }
    let ak = VAUDIO[o.vaudio.min(VAUDIO.len() - 1)];
    if ak == 0 || !p.has_audio {
        c.arg("-an");
    } else if codec == 2 {
        c.args(["-c:a", "libopus", "-b:a", &format!("{ak}k")]);
    } else {
        c.args(["-c:a", "aac", "-b:a", &format!("{ak}k"), "-ac", "2"]);
    }
    if ext == "mp4" {
        c.args(["-movflags", "+faststart"]);
    }
    c.arg(&tmp);
    if !ffrun(c, p.duration, h, item.id, 0.0, 1.0)? {
        rm(&tmp);
        return Err("ffmpeg n'a pas pu lire cette vidéo".into());
    }
    Ok((tmp, ext.into(), String::new()))
}

/// Mode NORMAL : H.264 en deux passes, le seul moyen de tomber juste sur un poids.
fn video_target(item: &Item, o: &Opts, p: &Probe, ffmpeg: &Path, h: &Handle) -> Res {
    let target = o.target_mb * 1024.0 * 1024.0;
    let log = tmp_dir().join(format!("pass{:08x}", fastrand::u32(..)));
    let _ = std::fs::create_dir_all(tmp_dir());
    let mut factor = 0.95;
    let mut best: Option<(PathBuf, u64)> = None;
    let mut note = String::new();
    for k in 0..3u32 {
        let total = target * 8.0 / 1000.0 / p.duration * factor; // kbit/s
        let ak: u32 = if !p.has_audio {
            0
        } else if total > 1500.0 {
            128
        } else if total > 400.0 {
            96
        } else {
            64
        };
        let vk = (total - ak as f64).floor();
        if vk < 60.0 {
            note = "POIDS CIBLE TROP BAS POUR CETTE DURÉE".into();
        }
        let vk = vk.max(40.0) as u32;
        let cap = match vk {
            0..=349 => 360,
            350..=799 => 480,
            800..=1799 => 720,
            1800..=4499 => 1080,
            _ => 0,
        };
        let mut vf: Vec<String> = Vec::new();
        if cap > 0 && p.width.min(p.height) > cap {
            vf.push(short_side(cap));
        }
        if p.fps > 31.0 && vk < 2500 {
            vf.push("fps=30".into());
        }
        vf.push("format=yuv420p".into());
        let vf = vf.join(",");
        let base = |c: &mut Command| {
            c.arg("-i").arg(&item.path).args(["-map", "0:v:0", "-vf", &vf, "-c:v", "libx264", "-preset", "medium"]);
            c.args(["-b:v", &format!("{vk}k"), "-passlogfile"]).arg(&log);
        };
        let (from, span) = (k as f32 / 3.0, 1.0 / 3.0);
        let mut c1 = ff(ffmpeg);
        base(&mut c1);
        c1.args(["-pass", "1", "-an", "-f", "null", "NUL"]);
        if !ffrun(c1, p.duration, h, item.id, from, span * 0.4)? {
            cleanup_pass(&log);
            return Err("ffmpeg n'a pas pu lire cette vidéo".into());
        }
        let tmp = tmp_file("mp4");
        let mut c2 = ff(ffmpeg);
        base(&mut c2);
        c2.args(["-pass", "2", "-map", "0:a:0?", "-map_metadata", "0"]);
        if ak > 0 {
            c2.args(["-c:a", "aac", "-b:a", &format!("{ak}k"), "-ac", "2"]);
        }
        c2.args(["-movflags", "+faststart"]).arg(&tmp);
        upd(h, item.id, |it| it.info = if k > 0 { format!("ESSAI {}", k + 1) } else { String::new() });
        if !ffrun(c2, p.duration, h, item.id, from + span * 0.4, span * 0.6)? {
            rm(&tmp);
            cleanup_pass(&log);
            return Err("ffmpeg n'a pas pu compresser cette vidéo".into());
        }
        let got = fsize(&tmp);
        let keep = match &best {
            Some((_, b)) => got < *b,
            None => true,
        };
        if keep {
            if let Some((old, _)) = best.take() {
                rm(&old);
            }
            best = Some((tmp, got));
        } else {
            rm(&tmp);
        }
        if (got as f64) <= target {
            break;
        }
        factor *= target / got as f64 * 0.97;
    }
    cleanup_pass(&log);
    let (out, _) = best.ok_or("LA COMPRESSION A ÉCHOUÉ")?;
    Ok((out, "mp4".into(), note))
}

fn cleanup_pass(log: &Path) {
    let name = log.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(tmp_dir()) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

// ---------- Son ----------

const ALADDER: [u32; 12] = [320, 256, 192, 160, 128, 112, 96, 80, 64, 48, 40, 32];

fn audio(item: &Item, o: &Opts, ffmpeg: &Path, ffprobe: &Path, h: &Handle) -> Res {
    let p = probe(ffprobe, &item.path).ok_or("FICHIER ILLISIBLE")?;
    if !p.has_audio {
        return Err("PAS DE SON DANS CE FICHIER".into());
    }
    let src = src_ext(&item.path);
    let mut note = String::new();
    let (kbps, fmt) = if o.advanced {
        let f = match o.afmt {
            1 => "mp3",
            2 => "m4a",
            3 => "ogg",
            _ => same_audio(&src),
        };
        (AKBPS[o.akbps.min(AKBPS.len() - 1)], f)
    } else {
        if p.duration <= 0.0 {
            return Err("DURÉE INCONNUE".into());
        }
        let budget = o.target_mb * 1024.0 * 1024.0 * 8.0 / 1000.0 / p.duration * 0.96;
        let k = ALADDER.iter().copied().find(|&k| (k as f64) <= budget).unwrap_or_else(|| {
            note = "POIDS CIBLE TROP BAS POUR CETTE DURÉE".into();
            32
        });
        (k, same_audio(&src))
    };
    let tmp = tmp_file(fmt);
    let mut c = ff(ffmpeg);
    c.arg("-i").arg(&item.path).args(["-map", "0:a:0", "-map_metadata", "0", "-vn"]);
    let b = format!("{kbps}k");
    match fmt {
        "m4a" => c.args(["-c:a", "aac", "-b:a", &b, "-movflags", "+faststart"]),
        "ogg" => c.args(["-c:a", "libvorbis", "-b:a", &b]),
        _ => c.args(["-c:a", "libmp3lame", "-b:a", &b, "-id3v2_version", "3"]),
    };
    c.arg(&tmp);
    if !ffrun(c, p.duration, h, item.id, 0.0, 1.0)? {
        rm(&tmp);
        return Err("ffmpeg n'a pas pu lire ce son".into());
    }
    Ok((tmp, fmt.into(), note))
}

/// Format de sortie quand on garde « le même » : les formats sans perte passent en MP3.
fn same_audio(src: &str) -> &'static str {
    match src {
        "m4a" | "aac" => "m4a",
        "ogg" | "opus" => "ogg",
        _ => "mp3",
    }
}

// ---------- Images ----------

#[derive(Clone, Copy, PartialEq)]
enum IFmt {
    Jpg,
    Webp,
    Png,
    Gif,
}

impl IFmt {
    fn ext(self) -> &'static str {
        match self {
            IFmt::Jpg => "jpg",
            IFmt::Webp => "webp",
            IFmt::Png => "png",
            IFmt::Gif => "gif",
        }
    }
}

/// Orientation EXIF d'une photo JPEG (1 = droite).
fn exif_orientation(path: &Path) -> u16 {
    let Ok(mut f) = std::fs::File::open(path) else { return 1 };
    let mut buf = vec![0u8; 128 * 1024];
    let n = f.read(&mut buf).unwrap_or(0);
    let b = &buf[..n];
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return 1;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return 1;
        }
        let m = b[i + 1];
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if m == 0xE1 && i + 4 + len <= b.len() + 2 && b.get(i + 4..i + 10) == Some(b"Exif\0\0") {
            let t = &b[i + 10..(i + 2 + len).min(b.len())];
            if t.len() < 8 {
                return 1;
            }
            let le = &t[0..2] == b"II";
            let r16 = |o: usize| -> u16 {
                if o + 2 > t.len() {
                    return 0;
                }
                if le { u16::from_le_bytes([t[o], t[o + 1]]) } else { u16::from_be_bytes([t[o], t[o + 1]]) }
            };
            let r32 = |o: usize| -> usize {
                if o + 4 > t.len() {
                    return 0;
                }
                let a = [t[o], t[o + 1], t[o + 2], t[o + 3]];
                (if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }) as usize
            };
            let ifd = r32(4);
            let count = r16(ifd) as usize;
            for e in 0..count {
                let off = ifd + 2 + e * 12;
                if r16(off) == 0x0112 {
                    let v = r16(off + 8);
                    return if (1..=8).contains(&v) { v } else { 1 };
                }
            }
            return 1;
        }
        if m == 0xDA || m == 0xD9 {
            return 1;
        }
        i += 2 + len;
    }
    1
}

fn orient_filter(o: u16) -> Option<&'static str> {
    match o {
        2 => Some("hflip"),
        3 => Some("hflip,vflip"),
        4 => Some("vflip"),
        5 => Some("transpose=0"),
        6 => Some("transpose=1"),
        7 => Some("transpose=3"),
        8 => Some("transpose=2"),
        _ => None,
    }
}

/// Encode une image. scale = part de la taille d'origine, q = qualité propre au format.
fn encode_image(
    ffmpeg: &Path,
    src: &Path,
    fmt: IFmt,
    w: u32,
    flatten: bool,
    orient: Option<&str>,
    q: u32,
    gif_fps: u32,
    h: &Handle,
) -> Result<Option<PathBuf>, String> {
    let tmp = tmp_file(fmt.ext());
    let mut pre: Vec<String> = Vec::new();
    if let Some(f) = orient {
        pre.push(f.to_string());
    }
    if w > 0 {
        pre.push(format!("scale={w}:-1:flags=lanczos"));
    }
    if fmt == IFmt::Gif && gif_fps > 0 {
        pre.push(format!("fps={gif_fps}"));
    }
    let pre = if pre.is_empty() { "null".to_string() } else { pre.join(",") };
    let mut c = ff(ffmpeg);
    c.arg("-i").arg(src).args(["-map_metadata", "-1"]);
    match fmt {
        IFmt::Jpg => {
            let g = if flatten {
                format!("[0:v]{pre},format=rgba,split[a][b];[a]drawbox=c=white:replace=1:t=fill[bg];[bg][b]overlay=format=auto,format=yuvj444p[o]")
            } else {
                format!("[0:v]{pre},format=yuvj444p[o]")
            };
            c.args(["-filter_complex", &g, "-map", "[o]", "-frames:v", "1", "-c:v", "mjpeg", "-q:v", &q.to_string()]);
        }
        IFmt::Webp => {
            c.args(["-vf", &pre, "-frames:v", "1", "-c:v", "libwebp", "-quality", &q.to_string()]);
            c.args(["-compression_level", "6"]);
        }
        IFmt::Png => {
            if q >= 256 {
                c.args(["-vf", &pre, "-frames:v", "1", "-c:v", "png", "-pred", "mixed", "-compression_level", "9"]);
            } else {
                let g = format!(
                    "[0:v]{pre},split[a][b];[a]palettegen=max_colors={q}:reserve_transparent=1[p];[b][p]paletteuse=dither=sierra2_4a[o]"
                );
                c.args(["-filter_complex", &g, "-map", "[o]", "-frames:v", "1", "-c:v", "png", "-compression_level", "9"]);
            }
        }
        IFmt::Gif => {
            let g = format!(
                "[0:v]{pre},split[a][b];[a]palettegen=max_colors={q}:stats_mode=diff:reserve_transparent=1[p];[b][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle[o]"
            );
            c.args(["-filter_complex", &g, "-map", "[o]", "-loop", "0"]);
        }
    }
    if fmt != IFmt::Gif {
        c.args(["-update", "1"]);
    }
    c.arg(&tmp);
    if ffquiet(c, h)? && fsize(&tmp) > 0 {
        Ok(Some(tmp))
    } else {
        rm(&tmp);
        Ok(None)
    }
}

fn image(item: &Item, o: &Opts, ffmpeg: &Path, ffprobe: &Path, h: &Handle) -> Res {
    let p = probe(ffprobe, &item.path).ok_or("IMAGE ILLISIBLE")?;
    if p.width == 0 {
        return Err("IMAGE ILLISIBLE".into());
    }
    let src = src_ext(&item.path);
    let src_fmt = match src.as_str() {
        "png" => IFmt::Png,
        "webp" => IFmt::Webp,
        "gif" => IFmt::Gif,
        _ => IFmt::Jpg,
    };
    let mut fmt = src_fmt;
    if o.advanced && src_fmt != IFmt::Gif {
        fmt = match o.ifmt {
            1 => IFmt::Jpg,
            2 => IFmt::Webp,
            3 => IFmt::Png,
            _ => src_fmt,
        };
    }
    let flatten = fmt == IFmt::Jpg && src_fmt != IFmt::Jpg;
    let ori = if src_fmt == IFmt::Jpg { orient_filter(exif_orientation(&item.path)) } else { None };
    // largeur de l'image après rotation éventuelle
    let swap = matches!(ori, Some("transpose=0" | "transpose=1" | "transpose=2" | "transpose=3"));
    let (iw, ih) = if swap { (p.height, p.width) } else { (p.width, p.height) };
    let width_for = |s: f32| -> u32 {
        if s >= 0.999 {
            0
        } else {
            ((iw as f32 * s).round() as u32).max(16)
        }
    };

    if o.advanced {
        let lv = o.ilevel.min(3);
        let max = IMAX[o.imax.min(IMAX.len() - 1)];
        let w = if max > 0 && iw.max(ih) > max {
            ((iw as f64 * max as f64 / iw.max(ih) as f64).round() as u32).max(16)
        } else {
            0
        };
        let (q, fps) = match fmt {
            IFmt::Jpg => ([2, 4, 7, 12][lv], 0),
            IFmt::Webp => ([90, 80, 68, 50][lv], 0),
            IFmt::Png => ([256, 256, 128, 64][lv], 0),
            IFmt::Gif => ([256, 192, 128, 64][lv], [0, 0, 15, 12][lv]),
        };
        // PNG sans perte au niveau HAUTE, palette dès BONNE
        let q = if fmt == IFmt::Png && lv == 1 { 255 } else { q };
        let out = encode_image(ffmpeg, &item.path, fmt, w, flatten, ori, q, fps, h)?.ok_or("ffmpeg n'a pas pu lire cette image")?;
        return Ok((out, fmt.ext().into(), String::new()));
    }

    // Mode NORMAL : échelle de tentatives, de la plus belle à la plus légère.
    let target = (o.target_mb * 1024.0 * 1024.0) as u64;
    let ladder: Vec<(f32, u32, u32)> = match fmt {
        IFmt::Jpg => vec![
            (1.0, 3, 0), (1.0, 6, 0), (1.0, 10, 0), (0.85, 10, 0), (1.0, 16, 0), (0.7, 10, 0), (0.85, 16, 0),
            (0.6, 12, 0), (0.5, 14, 0), (0.4, 16, 0), (0.3, 18, 0), (0.2, 20, 0), (0.12, 24, 0), (0.08, 28, 0),
        ],
        IFmt::Webp => vec![
            (1.0, 90, 0), (1.0, 80, 0), (1.0, 70, 0), (0.85, 70, 0), (1.0, 55, 0), (0.7, 65, 0), (0.85, 55, 0),
            (0.6, 60, 0), (0.5, 55, 0), (0.4, 50, 0), (0.3, 50, 0), (0.2, 45, 0), (0.12, 40, 0), (0.08, 35, 0),
        ],
        IFmt::Png => vec![
            (1.0, 256, 0), (1.0, 255, 0), (1.0, 128, 0), (0.85, 255, 0), (0.7, 255, 0), (0.85, 128, 0), (0.6, 128, 0),
            (0.5, 128, 0), (0.4, 64, 0), (0.3, 64, 0), (0.2, 64, 0), (0.12, 48, 0), (0.08, 32, 0),
        ],
        IFmt::Gif => vec![
            (1.0, 256, 0), (1.0, 128, 0), (0.8, 128, 15), (0.65, 96, 12), (0.5, 64, 12), (0.4, 64, 10),
            (0.3, 48, 10), (0.2, 32, 8), (0.12, 24, 6),
        ],
    };
    let n = ladder.len() as f32;
    let mut best: Option<(PathBuf, u64)> = None;
    for (k, &(s, q, fps)) in ladder.iter().enumerate() {
        upd(h, item.id, |it| it.pct = k as f32 / n);
        let w = width_for(s);
        // Le PNG sans perte (256) ne sert que si l'image n'est pas réduite.
        let Some(t) = encode_image(ffmpeg, &item.path, fmt, w, flatten, ori, q, fps, h)? else { continue };
        let got = fsize(&t);
        let better = best.as_ref().map(|(_, b)| got < *b).unwrap_or(true);
        if better {
            if let Some((old, _)) = best.take() {
                rm(&old);
            }
            best = Some((t, got));
        } else {
            rm(&t);
        }
        if got <= target {
            break;
        }
    }
    let (out, _) = best.ok_or("ffmpeg n'a pas pu lire cette image")?;
    Ok((out, fmt.ext().into(), String::new()))
}

// ---------- PDF ----------

/// Dimensions et nombre de couleurs d'un JPEG (marqueur SOF).
fn jpeg_info(b: &[u8]) -> Option<(u32, u32, u8)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if (0xD0..=0xD9).contains(&m) || m == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let hh = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let ww = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((ww, hh, b[i + 9]));
        }
        i += 2 + len;
    }
    None
}

/// Une image du PDF prête à recompresser.
enum PdfImg {
    Jpeg { data: Vec<u8>, comps: u8 },
    Raw { data: Vec<u8>, w: u32, h: u32, comps: u8 },
}

fn pdf_name(o: &lopdf::Object) -> Option<Vec<u8>> {
    match o {
        lopdf::Object::Name(n) => Some(n.clone()),
        lopdf::Object::Array(a) if a.len() == 1 => pdf_name(&a[0]),
        _ => None,
    }
}

fn pdf_int(d: &lopdf::Dictionary, k: &[u8]) -> Option<i64> {
    match d.get(k).ok()? {
        lopdf::Object::Integer(i) => Some(*i),
        lopdf::Object::Real(r) => Some(*r as i64),
        _ => None,
    }
}

fn pdf_candidate(s: &lopdf::Stream) -> Option<PdfImg> {
    let d = &s.dict;
    if d.get(b"Subtype").ok().and_then(pdf_name).as_deref() != Some(b"Image".as_slice()) {
        return None;
    }
    if d.has(b"Decode") || d.has(b"Mask") {
        return None;
    }
    if let Ok(lopdf::Object::Boolean(true)) = d.get(b"ImageMask") {
        return None;
    }
    let w = pdf_int(d, b"Width")? as u32;
    let h = pdf_int(d, b"Height")? as u32;
    if w * h < 96 * 96 {
        return None;
    }
    let filter = d.get(b"Filter").ok().and_then(pdf_name)?;
    match filter.as_slice() {
        b"DCTDecode" => {
            let (_, _, comps) = jpeg_info(&s.content)?;
            if comps != 1 && comps != 3 {
                return None;
            }
            Some(PdfImg::Jpeg { data: s.content.clone(), comps })
        }
        b"FlateDecode" => {
            if d.has(b"DecodeParms") || pdf_int(d, b"BitsPerComponent") != Some(8) {
                return None;
            }
            let cs = d.get(b"ColorSpace").ok().and_then(pdf_name)?;
            let comps = match cs.as_slice() {
                b"DeviceRGB" => 3,
                b"DeviceGray" => 1,
                _ => return None,
            };
            let data = s.decompressed_content().ok()?;
            if data.len() != (w * h * comps as u32) as usize {
                return None;
            }
            Some(PdfImg::Raw { data, w, h, comps })
        }
        _ => None,
    }
}

/// Recompresse une image en JPEG. Renvoie (octets, largeur, hauteur) seulement si c'est plus léger.
fn pdf_reencode(ffmpeg: &Path, img: &PdfImg, q: u32, max_dim: u32, h: &Handle) -> Result<Option<(Vec<u8>, u32, u32)>, String> {
    let out = tmp_file("jpg");
    let (inp, comps, orig_len) = match img {
        PdfImg::Jpeg { data, comps } => {
            let t = tmp_file("jpg");
            std::fs::write(&t, data).map_err(|e| e.to_string())?;
            (t, *comps, data.len())
        }
        PdfImg::Raw { data, comps, .. } => {
            let t = tmp_file("raw");
            std::fs::write(&t, data).map_err(|e| e.to_string())?;
            (t, *comps, usize::MAX)
        }
    };
    let pix = if comps == 1 { "gray" } else { "yuvj420p" };
    let scale = format!(
        "scale='if(gt(iw,ih),min({max_dim},iw),-2)':'if(gt(iw,ih),-2,min({max_dim},ih))':flags=lanczos,format={pix}"
    );
    let mut c = ff(ffmpeg);
    if let PdfImg::Raw { w, h: hh, .. } = img {
        let pf = if comps == 1 { "gray" } else { "rgb24" };
        c.args(["-f", "rawvideo", "-pix_fmt", pf, "-s", &format!("{w}x{hh}")]);
    }
    c.arg("-i").arg(&inp).args(["-vf", &scale, "-frames:v", "1", "-c:v", "mjpeg", "-q:v", &q.to_string(), "-update", "1"]);
    c.arg(&out);
    let ok = ffquiet(c, h);
    rm(&inp);
    let ok = ok?;
    let bytes = if ok { std::fs::read(&out).unwrap_or_default() } else { Vec::new() };
    rm(&out);
    if bytes.is_empty() || bytes.len() >= orig_len {
        return Ok(None);
    }
    let Some((w, hh, c2)) = jpeg_info(&bytes) else { return Ok(None) };
    if c2 != comps {
        return Ok(None);
    }
    Ok(Some((bytes, w, hh)))
}

/// Une passe sur tout le PDF avec un réglage (qualité JPEG, taille max des images).
fn pdf_pass(src: &Path, ffmpeg: &Path, q: u32, max_dim: u32, h: &Handle, id: u64, from: f32, span: f32) -> Result<PathBuf, String> {
    let mut doc = lopdf::Document::load(src).map_err(|_| "PDF ILLISIBLE OU PROTÉGÉ".to_string())?;
    if doc.is_encrypted() {
        return Err("PDF PROTÉGÉ PAR MOT DE PASSE".into());
    }
    // Espace couleur rangé ailleurs dans le fichier : on le recopie en clair s'il est simple.
    let fixes: Vec<(lopdf::ObjectId, Vec<u8>)> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| {
            let lopdf::Object::Stream(s) = o else { return None };
            let lopdf::Object::Reference(r) = s.dict.get(b"ColorSpace").ok()? else { return None };
            let name = pdf_name(doc.objects.get(r)?)?;
            Some((*id, name))
        })
        .collect();
    for (id, name) in fixes {
        if let Some(lopdf::Object::Stream(s)) = doc.objects.get_mut(&id) {
            s.dict.set("ColorSpace", lopdf::Object::Name(name));
        }
    }
    let ids: Vec<lopdf::ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| match o {
            lopdf::Object::Stream(s) if pdf_candidate(s).is_some() => Some(*id),
            _ => None,
        })
        .collect();
    let n = ids.len().max(1) as f32;
    for (k, oid) in ids.iter().enumerate() {
        upd(h, id, |it| it.pct = from + span * k as f32 / n);
        let Some(img) = (match doc.objects.get(oid) {
            Some(lopdf::Object::Stream(s)) => pdf_candidate(s),
            _ => None,
        }) else {
            continue;
        };
        let Some((bytes, w, hh)) = pdf_reencode(ffmpeg, &img, q, max_dim, h)? else { continue };
        if let Some(lopdf::Object::Stream(s)) = doc.objects.get_mut(oid) {
            s.dict.set("Filter", lopdf::Object::Name(b"DCTDecode".to_vec()));
            s.dict.remove(b"DecodeParms");
            s.dict.set("Width", lopdf::Object::Integer(w as i64));
            s.dict.set("Height", lopdf::Object::Integer(hh as i64));
            s.dict.set("BitsPerComponent", lopdf::Object::Integer(8));
            s.allows_compression = false;
            s.set_content(bytes);
        }
    }
    doc.prune_objects();
    doc.compress();
    let tmp = tmp_file("pdf");
    doc.save(&tmp).map_err(|e| format!("Écriture du PDF impossible ({e})"))?;
    Ok(tmp)
}

const PDF_LADDER: [(u32, u32); 6] = [(5, 2400), (8, 2000), (12, 1600), (16, 1200), (22, 1000), (28, 800)];

fn pdf(item: &Item, o: &Opts, ffmpeg: &Path, h: &Handle) -> Res {
    if o.advanced {
        let (q, m) = [(4, 2600), (8, 2000), (14, 1500), (22, 1000)][o.plevel.min(3)];
        let t = pdf_pass(&item.path, ffmpeg, q, m, h, item.id, 0.0, 1.0)?;
        return Ok((t, "pdf".into(), String::new()));
    }
    let target = (o.target_mb * 1024.0 * 1024.0) as u64;
    let n = PDF_LADDER.len() as f32;
    let mut best: Option<(PathBuf, u64)> = None;
    for (k, &(q, m)) in PDF_LADDER.iter().enumerate() {
        let t = pdf_pass(&item.path, ffmpeg, q, m, h, item.id, k as f32 / n, 1.0 / n)?;
        let got = fsize(&t);
        let better = best.as_ref().map(|(_, b)| got < *b).unwrap_or(true);
        if better {
            if let Some((old, _)) = best.take() {
                rm(&old);
            }
            best = Some((t, got));
        } else {
            rm(&t);
            // plus rien ne baisse : pas la peine d'insister
            if k >= 2 {
                break;
            }
        }
        if got <= target {
            break;
        }
    }
    let (out, got) = best.ok_or("PDF ILLISIBLE")?;
    let note = if got > target { "PDF SURTOUT FAIT DE TEXTE, POIDS CIBLE NON ATTEINT".to_string() } else { String::new() };
    Ok((out, "pdf".into(), note))
}

/// Vide les restes d'une session précédente.
pub fn cleanup_tmp() {
    let _ = std::fs::remove_dir_all(tmp_dir());
}
