#![windows_subsystem = "windows"]

mod compress;
mod settings;
mod update;

use compress::{Handle, Item, Kind, Opts, St};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id, Key, LayerId, Order, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const BLACK: Color32 = Color32::BLACK;
pub const WHITE: Color32 = Color32::WHITE;
pub const GREY: Color32 = Color32::from_gray(150);
pub const LIGHT: Color32 = Color32::from_gray(232);
pub const RED: Color32 = Color32::from_rgb(230, 30, 40);

const TITLE: &str = "AXELOUCOMPRESSOR";
const SUB: &str = "VIDÉO · IMAGE · AUDIO · PDF  ·  PLUS LÉGER, MÊME RENDU";

// Presets du mode normal : (nom, Mo).
const PRESETS: [(&str, f64); 5] = [("DISCORD", 10.0), ("WHATSAPP", 16.0), ("EMAIL", 25.0), ("NITRO", 50.0), ("X", 512.0)];

fn main() {
    update::cleanup_old();
    compress::cleanup_tmp();

    if let Ok(out) = std::env::var("AXC_TEST_UPDATE") {
        let st = update::new_state();
        let ctx = egui::Context::default();
        let wait = |st: &update::Upd| loop {
            let s = st.lock().unwrap().clone();
            if !matches!(s, update::UpdState::Checking | update::UpdState::Downloading(_)) {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        update::check(st.clone(), ctx.clone());
        let found = wait(&st);
        if let update::UpdState::Available { url, .. } = &found {
            update::install(st.clone(), url.clone(), ctx.clone());
        }
        let s = wait(&st);
        let _ = std::fs::write(out, format!("check={found:?}\nfinal={s:?}\n"));
        return;
    }

    if let Ok(input) = std::env::var("AXC_TEST_IN") {
        let out = std::env::var("AXC_TEST_OUT").unwrap_or_else(|_| "result.txt".into());
        let h: Handle = Arc::new(Mutex::new(Default::default()));
        let mut opts = Opts::default();
        if let Ok(mb) = std::env::var("AXC_TEST_MB") {
            opts.target_mb = mb.parse().unwrap_or(10.0);
        }
        opts.advanced = std::env::var("AXC_TEST_ADV").is_ok();
        let mut files = Vec::new();
        collect(Path::new(&input), &mut files, 0);
        h.lock().unwrap().items = files.into_iter().filter_map(Item::new).collect();
        compress::start(h.clone(), opts);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if !h.lock().unwrap().running {
                break;
            }
        }
        let s = h.lock().unwrap();
        let mut txt = String::new();
        for it in &s.items {
            txt += &format!("{} [{}] {:?}\n", it.name, it.kind.tag(), it.st);
        }
        txt += &format!("label={} info={}\n", s.label, s.info);
        let _ = std::fs::write(out, txt);
        return;
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AxelouCompressor")
            .with_inner_size([980.0, 720.0])
            .with_min_inner_size([820.0, 620.0])
            .with_icon(icon()),
        ..Default::default()
    };
    let _ = eframe::run_native("AxelouCompressor", options, Box::new(move |cc| Ok(Box::new(App::new(cc)))));
}

fn icon() -> egui::IconData {
    const ICON: [&str; 16] = [
        "................",
        ".......##.......",
        ".......##.......",
        "....##.##.##....",
        ".....######.....",
        "......####......",
        ".......##.......",
        "..RRRRRRRRRRRR..",
        "..RRRRRRRRRRRR..",
        ".......##.......",
        "......####......",
        ".....######.....",
        "....##.##.##....",
        ".......##.......",
        ".......##.......",
        "................",
    ];
    let (scale, size) = (4usize, 64usize);
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let c = ICON[y / scale].as_bytes()[x / scale];
            let px = match c {
                b'#' => [255, 255, 255, 255],
                b'R' => [230, 30, 40, 255],
                _ => [0, 0, 0, 255],
            };
            rgba[(y * size + x) * 4..(y * size + x) * 4 + 4].copy_from_slice(&px);
        }
    }
    egui::IconData { rgba, width: size as u32, height: size as u32 }
}

/// Ajoute un fichier, ou le contenu d'un dossier (3 niveaux max).
fn collect(p: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if p.is_dir() {
        if depth > 3 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(p) {
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            for e in v {
                collect(&e, out, depth + 1);
            }
        }
    } else if compress::kind_of(p).is_some() {
        out.push(p.to_path_buf());
    }
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
pub fn title_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}
fn steps(t: f32, n: f32) -> f32 {
    (t.clamp(0.0, 1.0) * n).floor() / n
}

struct Particle {
    pos: Pos2,
    vel: Vec2,
    size: f32,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Video,
    Image,
    Audio,
    Pdf,
}

pub struct App {
    pub h: Handle,
    pub opts: Opts,
    perso: String,
    tab: Tab,
    pub upd: update::Upd,
    pub auto_update: bool,
    pub settings_open: bool,
    pub settings_t: f64,
    upd_checked: bool,
    relaunched: bool,
    particles: Vec<Particle>,
    shown_pct: f32,
    was_running: bool,
    done_at: Option<f64>,
    shake_at: Option<f64>,
    status: String,
    status_at: f64,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "title".into(),
            Arc::new(FontData::from_static(include_bytes!("../assets/Silkscreen-Bold.ttf"))),
        );
        fonts.font_data.insert(
            "mono".into(),
            Arc::new(FontData::from_static(include_bytes!("../assets/DepartureMono-Regular.otf"))),
        );
        fonts.families.insert(FontFamily::Name("title".into()), vec!["title".into(), "mono".into()]);
        for f in [FontFamily::Monospace, FontFamily::Proportional] {
            fonts.families.entry(f).or_default().insert(0, "mono".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_theme(egui::ThemePreference::Light);
        let mut v = egui::Visuals::light();
        v.panel_fill = WHITE;
        v.window_fill = WHITE;
        v.extreme_bg_color = WHITE;
        v.override_text_color = Some(BLACK);
        v.selection.bg_fill = BLACK;
        v.selection.stroke = Stroke::new(1.0, WHITE);
        v.text_cursor.stroke = Stroke::new(2.0, BLACK);
        cc.egui_ctx.all_styles_mut(|st| st.visuals = v.clone());

        let mut app = App {
            h: Arc::new(Mutex::new(Default::default())),
            opts: Opts::default(),
            perso: String::new(),
            tab: Tab::Video,
            upd: update::new_state(),
            auto_update: true,
            settings_open: false,
            settings_t: 0.0,
            upd_checked: false,
            relaunched: false,
            particles: Vec::new(),
            shown_pct: 0.0,
            was_running: false,
            done_at: None,
            shake_at: None,
            status: String::new(),
            status_at: 0.0,
        };
        app.load_config();
        app
    }

    fn config_path() -> PathBuf {
        compress::data_dir().join("config.txt")
    }

    fn load_config(&mut self) {
        let Ok(txt) = std::fs::read_to_string(Self::config_path()) else { return };
        for line in txt.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let n = v.parse::<usize>().unwrap_or(0);
            let o = &mut self.opts;
            match k {
                "out_dir" if !v.is_empty() => o.out_dir = Some(PathBuf::from(v)),
                "auto_update" => self.auto_update = v != "0",
                "target_mb" => o.target_mb = v.parse::<f64>().unwrap_or(10.0).max(0.1),
                "perso" => self.perso = v.to_string(),
                "advanced" => o.advanced = v == "1",
                "vlevel" => o.vlevel = n.min(3),
                "vcodec" => o.vcodec = n.min(2),
                "vres" => o.vres = n.min(5),
                "vfps" => o.vfps = n.min(3),
                "vaudio" => o.vaudio = n.min(3),
                "ilevel" => o.ilevel = n.min(3),
                "ifmt" => o.ifmt = n.min(3),
                "imax" => o.imax = n.min(4),
                "akbps" => o.akbps = n.min(4),
                "afmt" => o.afmt = n.min(3),
                "plevel" => o.plevel = n.min(3),
                _ => {}
            }
        }
    }

    pub fn save_config(&self) {
        let o = &self.opts;
        let txt = format!(
            "out_dir={}\nauto_update={}\ntarget_mb={}\nperso={}\nadvanced={}\nvlevel={}\nvcodec={}\nvres={}\nvfps={}\nvaudio={}\nilevel={}\nifmt={}\nimax={}\nakbps={}\nafmt={}\nplevel={}\n",
            o.out_dir.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            self.auto_update as u8,
            o.target_mb,
            self.perso,
            o.advanced as u8,
            o.vlevel, o.vcodec, o.vres, o.vfps, o.vaudio, o.ilevel, o.ifmt, o.imax, o.akbps, o.afmt, o.plevel
        );
        let _ = std::fs::create_dir_all(compress::data_dir());
        let _ = std::fs::write(Self::config_path(), txt);
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, now: f64) {
        let mut files = Vec::new();
        for p in &paths {
            collect(p, &mut files, 0);
        }
        let mut s = self.h.lock().unwrap();
        let before = s.items.len();
        for f in files {
            if s.items.iter().any(|i| i.path == f && matches!(i.st, St::Wait)) {
                continue;
            }
            if let Some(it) = Item::new(f) {
                s.items.push(it);
            }
        }
        let added = s.items.len() - before;
        drop(s);
        if added == 0 && !paths.is_empty() {
            self.flash("FORMAT NON PRIS EN CHARGE", now);
            self.shake_at = Some(now);
        }
    }

    fn flash(&mut self, msg: &str, now: f64) {
        self.status = msg.into();
        self.status_at = now;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(WHITE)).show(ui, |ui| self.draw(ui));
    }
}

// ---------- petits dessins ----------

pub fn dither(p: &egui::Painter, r: Rect, s: f32) {
    let mut y = r.min.y;
    let mut row = 0;
    while y < r.max.y {
        let mut x = r.min.x + if row % 2 == 0 { 0.0 } else { s };
        while x < r.max.x {
            p.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::splat(s)).intersect(r), 0.0, BLACK);
            x += s * 2.0;
        }
        y += s;
        row += 1;
    }
}

pub fn text_w(p: &egui::Painter, t: &str, f: FontId) -> f32 {
    p.layout_no_wrap(t.to_string(), f, BLACK).size().x
}

pub fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n.saturating_sub(1)).collect::<String>() + "…"
    }
}

/// Petite case cliquable : pleine (rouge) si active, contour noir sinon.
pub fn chip(ui: &egui::Ui, id: Id, pos: Pos2, txt: &str, on: bool) -> (Rect, bool) {
    let p = ui.painter();
    let w = text_w(p, txt, mono(13.0)) + 20.0;
    let r = Rect::from_min_size(pos, Vec2::new(w, 24.0));
    let resp = ui.interact(r, id, Sense::click());
    let hov = resp.hovered();
    if on {
        p.rect_filled(r, 0.0, RED);
        p.text(r.center(), Align2::CENTER_CENTER, txt, mono(13.0), WHITE);
    } else {
        p.rect_filled(r, 0.0, if hov { BLACK } else { WHITE });
        p.rect_stroke(r, 0.0, Stroke::new(2.0, BLACK), StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, txt, mono(13.0), if hov { WHITE } else { BLACK });
    }
    if hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (r, resp.clicked())
}

/// Rangée de cases ; renvoie l'index cliqué.
pub fn chip_row(ui: &egui::Ui, key: &str, pos: Pos2, max_w: f32, items: &[String], sel: Option<usize>) -> (Option<usize>, f32) {
    let (mut x, mut y) = (pos.x, pos.y);
    let mut hit = None;
    for (i, t) in items.iter().enumerate() {
        let w = text_w(ui.painter(), t, mono(13.0)) + 20.0;
        if x + w > pos.x + max_w && x > pos.x {
            x = pos.x;
            y += 30.0;
        }
        let (r, c) = chip(ui, Id::new((key, i)), Pos2::new(x, y), t, sel == Some(i));
        if c {
            hit = Some(i);
        }
        x = r.max.x + 6.0;
    }
    (hit, y + 24.0 - pos.y)
}

/// Lien texte entre crochets, inversé au survol.
pub fn bracket(ui: &egui::Ui, id: Id, pos: Pos2, align: Align2, txt: &str, size: f32) -> (Rect, bool) {
    let p = ui.painter();
    let t = format!("[{txt}]");
    let g = p.layout_no_wrap(t.clone(), mono(size), BLACK);
    let r = align.anchor_size(pos, g.size()).expand2(Vec2::new(3.0, 1.0));
    let resp = ui.interact(r, id, Sense::click());
    if resp.hovered() {
        p.rect_filled(r, 0.0, BLACK);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    p.text(r.center(), Align2::CENTER_CENTER, t, mono(size), if resp.hovered() { WHITE } else { BLACK });
    (r, resp.clicked())
}

pub fn header(p: &egui::Painter, pos: Pos2, t: &str) {
    p.text(pos, Align2::LEFT_TOP, t, mono(11.0), GREY);
}

pub fn open_folder(file: Option<&PathBuf>, dir: &Path) {
    let mut c = std::process::Command::new("explorer");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        match file {
            Some(f) if f.exists() => {
                c.raw_arg(format!("/select,\"{}\"", f.display()));
            }
            _ => {
                c.arg(dir);
            }
        }
    }
    let _ = c.spawn();
}

fn fmt_mb(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}").replace('.', ",") }
}

// ---------- écran principal ----------

impl App {
    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let screen = ui.max_rect();
        let p = ui.painter().clone();

        if self.auto_update && !self.upd_checked {
            self.upd_checked = true;
            update::check(self.upd.clone(), ctx.clone());
        }

        // Fichiers glissés sur la fenêtre.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let running = self.h.lock().unwrap().running;
        if !dropped.is_empty() && !running {
            self.add_paths(dropped, now);
        }

        // Cadre 6 px.
        p.rect_stroke(screen.shrink(8.0), 0.0, Stroke::new(6.0, BLACK), StrokeKind::Inside);

        let shake = self.shake_at.map(|t| now - t).filter(|t| *t < 0.42).map(|t| ((t * 40.0).sin() * 6.0 * (1.0 - t / 0.42)) as f32).unwrap_or(0.0);
        let left = screen.min.x + 40.0 + shake;
        let width = screen.width() - 80.0;

        // Titre tapé lettre par lettre.
        let n = TITLE.chars().count() as f32;
        let ink = |sz: f32| p.layout_no_wrap("A".into(), title_font(sz), BLACK).size().x;
        let mut size = ((width * 0.7) / (ink(100.0) / 100.0 * n)).min(56.0);
        size = (size / 8.0).floor() * 8.0;
        let title_y = screen.min.y + 34.0;
        let (t_start, per) = (0.25, 0.045);
        let typed = (((now - t_start) / per).max(0.0) as usize).min(TITLE.len());
        let shown: String = TITLE.chars().take(typed).collect();
        let g = p.layout_no_wrap(shown.clone(), title_font(size), BLACK);
        p.galley(Pos2::new(left, title_y), g.clone(), BLACK);
        let type_end = t_start + per * n as f64;
        if now < type_end + 0.9 && ((now * 2.5) as i64) % 2 == 0 {
            let cx = left + g.size().x + 4.0;
            p.rect_filled(Rect::from_min_size(Pos2::new(cx, title_y + 4.0), Vec2::new(size * 0.5, size * 0.8)), 0.0, RED);
        }
        let sub_a = steps(((now - type_end) / 0.4) as f32, 4.0);
        let sub_y = title_y + size + 6.0;
        p.text(Pos2::new(left, sub_y), Align2::LEFT_TOP, SUB, mono(14.0), GREY.gamma_multiply(sub_a));

        // Onglets NORMAL / AVANCÉ.
        let mut y = sub_y + 40.0;
        let (r1, c1) = chip(ui, Id::new("mode_n"), Pos2::new(left, y), "NORMAL", !self.opts.advanced);
        let (_, c2) = chip(ui, Id::new("mode_a"), Pos2::new(r1.max.x + 6.0, y), "AVANCÉ", self.opts.advanced);
        if c1 || c2 {
            self.opts.advanced = c2;
            self.save_config();
        }
        p.text(
            Pos2::new(left + width, y + 12.0),
            Align2::RIGHT_CENTER,
            if self.opts.advanced { "TU RÈGLES CHAQUE TYPE DE FICHIER" } else { "CHOISIS UN POIDS MAX, LE RESTE EST AUTO" },
            mono(12.0),
            GREY,
        );
        y += 40.0;
        p.hline(left..=left + width, y - 8.0, Stroke::new(2.0, BLACK));
        y += 8.0;
        y += if self.opts.advanced { self.draw_advanced(ui, left, y, width) } else { self.draw_normal(ui, left, y, width, now) };
        y += 18.0;

        // Zone de dépôt / file d'attente.
        let fy = screen.max.y - 34.0;
        let bar_h = 96.0;
        let zone = Rect::from_min_max(Pos2::new(left, y), Pos2::new(left + width, fy - bar_h - 12.0));
        self.draw_queue(ui, zone, hovering, running, now);

        // Barre d'action.
        let bar = Rect::from_min_max(Pos2::new(left, zone.max.y + 14.0), Pos2::new(left + width, fy - 14.0));
        self.draw_bar(ui, &ctx, bar, running, now, dt);

        // Pied de page.
        self.draw_footer(ui, screen, left, width, fy);

        // Particules.
        if !self.particles.is_empty() {
            let fx = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("fx")));
            for pa in &mut self.particles {
                pa.vel.y += 1100.0 * dt;
                pa.pos += pa.vel * dt;
                let snap = Pos2::new((pa.pos.x / 2.0).round() * 2.0, (pa.pos.y / 2.0).round() * 2.0);
                fx.rect_filled(Rect::from_min_size(snap, Vec2::splat(pa.size)), 0.0, RED);
            }
            self.particles.retain(|pa| pa.pos.y < screen.max.y + 20.0);
        }

        settings::draw_update_banner(self, ui, &ctx, screen);
        if self.settings_open {
            settings::draw_settings(self, &ctx, now, screen);
        }

        let anim = now < type_end + 1.5 || running || !self.particles.is_empty() || self.shake_at.is_some_and(|t| now - t < 0.5) || self.done_at.is_some_and(|t| now - t < 1.0) || hovering || (now - self.status_at) < 2.0;
        if anim {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn draw_normal(&mut self, ui: &mut egui::Ui, left: f32, y: f32, width: f32, now: f64) -> f32 {
        let p = ui.painter().clone();
        header(&p, Pos2::new(left, y), "POIDS MAXIMUM PAR FICHIER");
        let labels: Vec<String> = PRESETS.iter().map(|(n, mb)| format!("{n} {} MO", fmt_mb(*mb))).collect();
        let sel = PRESETS.iter().position(|(_, mb)| (*mb - self.opts.target_mb).abs() < 1e-6 && self.perso.is_empty());
        let (hit, h) = chip_row(ui, "preset", Pos2::new(left, y + 18.0), width * 0.66, &labels, sel);
        if let Some(i) = hit {
            self.opts.target_mb = PRESETS[i].1;
            self.perso.clear();
            self.save_config();
        }
        // Champ PERSO.
        let fx = left + width * 0.70;
        header(&p, Pos2::new(fx, y), "PERSO (MO)");
        let fr = Rect::from_min_size(Pos2::new(fx, y + 18.0), Vec2::new(width * 0.30, 24.0));
        let active = !self.perso.is_empty();
        p.rect_stroke(fr, 0.0, Stroke::new(2.0, if active { RED } else { BLACK }), StrokeKind::Inside);
        let te = egui::TextEdit::singleline(&mut self.perso)
            .id(Id::new("perso"))
            .frame(egui::Frame::NONE)
            .font(mono(14.0))
            .text_color(BLACK)
            .hint_text(egui::RichText::new("EX : 8").color(GREY));
        let r = ui.put(fr.shrink2(Vec2::new(8.0, 3.0)), te);
        if r.changed() {
            self.perso.retain(|c| c.is_ascii_digit() || c == ',' || c == '.');
            if let Ok(v) = self.perso.replace(',', ".").parse::<f64>() {
                if v >= 0.1 {
                    self.opts.target_mb = v;
                }
            }
            self.save_config();
        }
        let _ = now;
        let note_y = y + 18.0 + h.max(24.0) + 10.0;
        p.text(
            Pos2::new(left, note_y),
            Align2::LEFT_TOP,
            format!("CIBLE : {} MO  ·  LES IMAGES, AUDIOS ET PDF SONT AUSSI RÉDUITS AU MIEUX", fmt_mb(self.opts.target_mb)),
            mono(12.0),
            GREY,
        );
        note_y + 16.0 - y
    }

    fn draw_advanced(&mut self, ui: &mut egui::Ui, left: f32, y: f32, width: f32) -> f32 {
        let tabs = [(Tab::Video, "VIDÉO"), (Tab::Image, "IMAGE"), (Tab::Audio, "AUDIO"), (Tab::Pdf, "PDF")];
        let mut x = left;
        for (t, name) in tabs {
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(text_w(ui.painter(), name, mono(14.0)) + 24.0, 26.0));
            let resp = ui.interact(r, Id::new(("tab", name)), Sense::click());
            let on = self.tab == t;
            let p = ui.painter();
            if on {
                p.rect_filled(r, 0.0, BLACK);
                p.rect_filled(Rect::from_min_size(Pos2::new(r.min.x, r.max.y - 4.0), Vec2::new(r.width(), 4.0)), 0.0, RED);
            } else if resp.hovered() {
                p.rect_filled(r, 0.0, LIGHT);
            }
            p.text(r.center(), Align2::CENTER_CENTER, name, mono(14.0), if on { WHITE } else { BLACK });
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.tab = t;
            }
            x = r.max.x + 4.0;
        }
        let mut cy = y + 38.0;
        let colw = (width - 24.0) / 2.0;
        let s = |v: &[&str]| v.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let px = |v: &[u32], zero: &str, unit: &str| v.iter().map(|n| if *n == 0 { zero.to_string() } else { format!("{n}{unit}") }).collect::<Vec<_>>();
        let o = &mut self.opts;
        // (titre, libellés, valeur) par ligne, sur deux colonnes.
        let rows: Vec<(&str, Vec<String>, &mut usize)> = match self.tab {
            Tab::Video => vec![
                ("QUALITÉ", s(&compress::LEVELS), &mut o.vlevel),
                ("FORMAT D'ENCODAGE", s(&compress::VCODECS), &mut o.vcodec),
                ("DÉFINITION MAX", px(&compress::VRES, "ORIGINE", "P"), &mut o.vres),
                ("IMAGES / SECONDE", px(&compress::VFPS, "ORIGINE", ""), &mut o.vfps),
                ("SON", compress::VAUDIO.iter().map(|n| if *n == 0 { "SANS SON".into() } else { format!("{n} KB/S") }).collect(), &mut o.vaudio),
            ],
            Tab::Image => vec![
                ("QUALITÉ", s(&compress::LEVELS), &mut o.ilevel),
                ("FORMAT DE SORTIE", s(&compress::IFMTS), &mut o.ifmt),
                ("TAILLE MAX (CÔTÉ LONG)", px(&compress::IMAX, "ORIGINE", " PX"), &mut o.imax),
            ],
            Tab::Audio => vec![
                ("DÉBIT", compress::AKBPS.iter().map(|n| format!("{n} KB/S")).collect(), &mut o.akbps),
                ("FORMAT DE SORTIE", s(&compress::AFMTS), &mut o.afmt),
            ],
            Tab::Pdf => vec![("COMPRESSION", s(&["LÉGÈRE", "NORMALE", "FORTE", "MAX"]), &mut o.plevel)],
        };
        let mut changed = false;
        let mut col_h = [0.0f32; 2];
        for (i, (title, labels, val)) in rows.into_iter().enumerate() {
            let col = i % 2;
            let x = left + col as f32 * (colw + 24.0);
            let ry = cy + col_h[col];
            header(ui.painter(), Pos2::new(x, ry), title);
            let (hit, h) = chip_row(ui, title, Pos2::new(x, ry + 16.0), colw, &labels, Some(*val));
            if let Some(k) = hit {
                *val = k;
                changed = true;
            }
            col_h[col] += 16.0 + h + 14.0;
        }
        if changed {
            self.save_config();
        }
        let note = match self.tab {
            Tab::Video => "HAUTE = PRESQUE AUCUNE PERTE · H.265 PLUS LÉGER MAIS PLUS LENT",
            Tab::Image => "LES PNG RESTENT TRANSPARENTS · LES GIF SONT OPTIMISÉS EN GIF",
            Tab::Audio => "128 KB/S SUFFIT POUR LA VOIX ET LA PLUPART DES MUSIQUES",
            Tab::Pdf => "LE TEXTE RESTE NET · LES PDF PROTÉGÉS SONT LAISSÉS TELS QUELS",
        };
        cy += col_h[0].max(col_h[1]);
        ui.painter().text(Pos2::new(left, cy - 4.0), Align2::LEFT_TOP, note, mono(12.0), GREY);
        cy + 14.0 - y
    }

    fn draw_queue(&mut self, ui: &mut egui::Ui, zone: Rect, hovering: bool, running: bool, now: f64) {
        let p = ui.painter().clone();
        let items: Vec<Item> = self.h.lock().unwrap().items.clone();
        p.rect_stroke(zone, 0.0, Stroke::new(3.0, BLACK), StrokeKind::Inside);
        if hovering {
            p.rect_filled(zone.shrink(3.0), 0.0, Color32::from_rgba_unmultiplied(230, 30, 40, 26));
        }
        if items.is_empty() {
            let c = zone.center();
            // Grosse flèche pixel.
            let s = 6.0;
            for (dx, dy) in [(0, -4), (0, -3), (0, -2), (0, -1), (0, 0), (-1, -1), (1, -1), (-2, -2), (2, -2)] {
                p.rect_filled(Rect::from_min_size(Pos2::new(c.x + dx as f32 * s - s / 2.0, c.y - 30.0 + dy as f32 * s), Vec2::splat(s)), 0.0, if hovering { RED } else { BLACK });
            }
            p.rect_filled(Rect::from_min_size(Pos2::new(c.x - 4.0 * s, c.y - 20.0), Vec2::new(8.0 * s, s)), 0.0, RED);
            p.text(Pos2::new(c.x, c.y + 6.0), Align2::CENTER_TOP, if hovering { "LÂCHE ICI" } else { "GLISSE TES FICHIERS OU UN DOSSIER ICI" }, mono(16.0), BLACK);
            p.text(Pos2::new(c.x, c.y + 30.0), Align2::CENTER_TOP, "MP4 MOV MKV WEBM AVI · JPG PNG WEBP GIF · MP3 WAV M4A FLAC OGG · PDF", mono(11.0), GREY);
            let (_, clicked) = bracket(ui, Id::new("pick"), Pos2::new(c.x, c.y + 58.0), Align2::CENTER_TOP, "CHOISIR DES FICHIERS", 14.0);
            if clicked {
                if let Some(v) = rfd::FileDialog::new().pick_files() {
                    self.add_paths(v, now);
                }
            }
            return;
        }
        let inner = zone.shrink(10.0);
        let mut remove: Option<u64> = None;
        let mut open: Option<PathBuf> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for it in &items {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(inner.width() - 12.0, 34.0), Sense::hover());
                    let p = ui.painter();
                    let row_hover = ui.rect_contains_pointer(r);
                    if row_hover {
                        p.rect_filled(r, 0.0, LIGHT);
                    }
                    // Étiquette du type.
                    let tag = Rect::from_min_size(Pos2::new(r.min.x + 4.0, r.center().y - 10.0), Vec2::new(52.0, 20.0));
                    let tag_col = match it.kind { Kind::Video => BLACK, Kind::Image => BLACK, Kind::Audio => BLACK, Kind::Pdf => BLACK };
                    p.rect_filled(tag, 0.0, tag_col);
                    p.text(tag.center(), Align2::CENTER_CENTER, it.kind.tag(), mono(11.0), WHITE);
                    let name_w = (r.width() * 0.38 / 8.0) as usize;
                    p.text(Pos2::new(tag.max.x + 10.0, r.center().y), Align2::LEFT_CENTER, clip(&it.name, name_w.max(10)), mono(14.0), BLACK);
                    let sx = r.min.x + r.width() * 0.48;
                    let (size_txt, state, col) = match &it.st {
                        St::Wait => (compress::fmt_size(it.size as f64), "EN ATTENTE".to_string(), GREY),
                        St::Run => (compress::fmt_size(it.size as f64), if it.info.is_empty() { format!("{:.0}%", it.pct * 100.0) } else { clip(&it.info, 22) }, BLACK),
                        St::Done { before, after, note, .. } => {
                            let gain = if *before > 0 { 100.0 - *after as f64 * 100.0 / *before as f64 } else { 0.0 };
                            (
                                format!("{} → {}", compress::fmt_size(*before as f64), compress::fmt_size(*after as f64)),
                                if note.is_empty() { format!("-{gain:.0}%") } else { note.clone() },
                                RED,
                            )
                        }
                        St::Fail(e) => (compress::fmt_size(it.size as f64), clip(&format!("ERREUR : {e}"), 30), RED),
                        St::Cancel => (compress::fmt_size(it.size as f64), "ANNULÉ".into(), GREY),
                    };
                    p.text(Pos2::new(sx, r.center().y), Align2::LEFT_CENTER, size_txt, mono(13.0), BLACK);
                    let stx = r.min.x + r.width() * 0.74;
                    if matches!(it.st, St::Run) {
                        // Petites cases de progression.
                        let cells = 10;
                        for i in 0..cells {
                            let on = (i as f32) < it.pct * cells as f32;
                            let c = Rect::from_min_size(Pos2::new(stx + i as f32 * 9.0, r.center().y - 6.0), Vec2::new(6.0, 12.0));
                            if on { p.rect_filled(c, 0.0, RED); } else { p.rect_stroke(c, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside); }
                        }
                        p.text(Pos2::new(stx + 96.0, r.center().y), Align2::LEFT_CENTER, state, mono(12.0), col);
                    } else {
                        p.text(Pos2::new(stx, r.center().y), Align2::LEFT_CENTER, state, mono(13.0), col);
                    }
                    // Action à droite : ouvrir (fini) ou retirer (en attente).
                    let ax = Pos2::new(r.max.x - 4.0, r.center().y);
                    match &it.st {
                        St::Done { out, .. } if row_hover => {
                            if bracket(ui, Id::new(("open", it.id)), ax, Align2::RIGHT_CENTER, "VOIR", 12.0).1 {
                                open = Some(out.clone());
                            }
                        }
                        St::Wait | St::Fail(_) | St::Cancel if row_hover && !running => {
                            if bracket(ui, Id::new(("rm", it.id)), ax, Align2::RIGHT_CENTER, "X", 12.0).1 {
                                remove = Some(it.id);
                            }
                        }
                        _ => {}
                    }
                    ui.painter().hline(r.min.x..=r.max.x, r.max.y, Stroke::new(1.0, LIGHT));
                }
            });
        });
        if let Some(id) = remove {
            self.h.lock().unwrap().items.retain(|i| i.id != id);
        }
        if let Some(out) = open {
            let dir = out.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            open_folder(Some(&out), &dir);
        }
    }

    fn draw_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, bar: Rect, running: bool, now: f64, dt: f32) {
        let p = ui.painter().clone();
        let (items_n, waiting, done_n, total_before, total_after, label, info, gpct, busy) = {
            let s = self.h.lock().unwrap();
            let waiting = s.items.iter().filter(|i| matches!(i.st, St::Wait)).count();
            let mut tb = 0u64;
            let mut ta = 0u64;
            let mut dn = 0;
            let mut sum = 0.0f32;
            for i in &s.items {
                match &i.st {
                    St::Done { before, after, .. } => {
                        tb += before;
                        ta += after;
                        dn += 1;
                        sum += 1.0;
                    }
                    St::Fail(_) | St::Cancel => sum += 1.0,
                    St::Run => sum += i.pct,
                    St::Wait => {}
                }
            }
            let pct = if s.items.is_empty() { 0.0 } else { sum / s.items.len() as f32 };
            (s.items.len(), waiting, dn, tb, ta, s.label.clone(), s.info.clone(), if s.label.is_empty() { pct } else { s.pct }, s.busy_bar)
        };

        // Fin de file : particules.
        if self.was_running && !running {
            self.done_at = Some(now);
            if done_n > 0 {
                let cells = 30;
                let cw = (bar.width() - 230.0) / cells as f32;
                for i in 0..cells {
                    for _ in 0..2 {
                        self.particles.push(Particle {
                            pos: Pos2::new(bar.min.x + i as f32 * cw, bar.max.y - 16.0),
                            vel: Vec2::new(fastrand::f32() * 280.0 - 140.0, -160.0 - fastrand::f32() * 340.0),
                            size: if fastrand::bool() { 4.0 } else { 6.0 },
                        });
                    }
                }
            }
        }
        self.was_running = running;

        // Bouton principal COMPRESSER / ANNULER.
        let btn_r = Rect::from_min_size(Pos2::new(bar.max.x - 210.0, bar.min.y + 12.0), Vec2::new(210.0, 52.0));
        let id = Id::new("btn");
        let resp = ui.interact(btn_r, id, Sense::click());
        let can = running || waiting > 0;
        let pressed = resp.is_pointer_button_down_on();
        let lift = ctx.animate_value_with_time(id, if resp.hovered() && can && !pressed { 4.0 } else { 0.0 }, 0.08).round();
        if lift > 0.0 {
            dither(&p, btn_r, 2.0);
        }
        let face = btn_r.translate(Vec2::splat(-lift));
        let txt = if running { "ANNULER" } else { "COMPRESSER" };
        p.rect_filled(face, 0.0, if !can { GREY } else if running { BLACK } else { RED });
        p.text(face.center(), Align2::CENTER_CENTER, txt, title_font(16.0), WHITE);
        if resp.hovered() && can {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        let enter = ctx.input(|i| i.key_pressed(Key::Enter)) && !ctx.memory(|m| m.focused().is_some());
        if (resp.clicked() || enter) && can {
            if running {
                compress::cancel(&self.h);
            } else {
                self.save_config();
                self.done_at = None;
                compress::start(self.h.clone(), self.opts.clone());
            }
        } else if resp.clicked() && !can {
            self.shake_at = Some(now);
            self.flash(if items_n == 0 { "AJOUTE D'ABORD DES FICHIERS" } else { "RIEN À COMPRESSER" }, now);
        }

        // Barre de progression en cases.
        let gauge_w = bar.width() - 240.0;
        let target = if running { gpct } else if items_n > 0 && waiting == 0 { 1.0 } else { 0.0 };
        self.shown_pct += (target - self.shown_pct) * (1.0 - (-dt * 8.0).exp());
        let cells = ((gauge_w + 4.0) / 14.0) as usize;
        let cy = bar.min.y + 34.0;
        let flash_on = self.done_at.map(|t| now - t).filter(|t| *t < 0.42).map(|t| ((t / 0.07) as i64) % 2 == 0);
        for i in 0..cells {
            let r = Rect::from_min_size(Pos2::new(bar.min.x + i as f32 * 14.0, cy), Vec2::new(10.0, 14.0));
            let filled = (i as f32) < self.shown_pct * cells as f32;
            let on = if running && busy {
                let k = ((now * 22.0) as usize) % (cells + 6);
                !(i + 4 >= k && i < k)
            } else if let Some(f) = flash_on {
                f
            } else {
                filled
            };
            let head = running && !busy && (i as f32 - self.shown_pct * cells as f32).abs() < 1.0 && ((now * 6.0) as i64) % 2 == 0;
            if on || head {
                p.rect_filled(r, 0.0, RED);
            } else {
                p.rect_filled(r, 0.0, LIGHT);
            }
        }
        // Textes autour de la jauge.
        let top_txt = if !label.is_empty() {
            label.clone()
        } else if running {
            format!("COMPRESSION · {} / {}", done_n.min(items_n), items_n)
        } else if total_before > 0 && waiting == 0 {
            format!("TERMINÉ · {} → {}", compress::fmt_size(total_before as f64), compress::fmt_size(total_after as f64))
        } else if items_n > 0 {
            format!("{items_n} FICHIER{} DANS LA FILE", if items_n > 1 { "S" } else { "" })
        } else {
            "PRÊT".into()
        };
        p.text(Pos2::new(bar.min.x, cy - 8.0), Align2::LEFT_BOTTOM, top_txt, mono(14.0), BLACK);
        p.text(Pos2::new(bar.min.x + gauge_w, cy - 8.0), Align2::RIGHT_BOTTOM, format!("{:03}%", (self.shown_pct * 100.0).round() as i32), mono(14.0), BLACK);
        let below = if !self.status.is_empty() && now - self.status_at < 2.0 {
            (self.status.clone(), RED)
        } else if !info.is_empty() {
            (info, GREY)
        } else {
            (String::new(), GREY)
        };
        p.text(Pos2::new(bar.min.x, cy + 22.0), Align2::LEFT_TOP, below.0, mono(12.0), below.1);

        // Liens sous la jauge, à droite.
        let mut lx = bar.min.x + gauge_w;
        if !running && items_n > 0 {
            let (r, c) = bracket(ui, Id::new("clear"), Pos2::new(lx, cy + 30.0), Align2::RIGHT_CENTER, "VIDER", 12.0);
            if c {
                self.h.lock().unwrap().items.clear();
                self.shown_pct = 0.0;
                self.done_at = None;
            }
            lx = r.min.x - 8.0;
            let (r, c) = bracket(ui, Id::new("add"), Pos2::new(lx, cy + 30.0), Align2::RIGHT_CENTER, "AJOUTER", 12.0);
            if c {
                if let Some(v) = rfd::FileDialog::new().pick_files() {
                    self.add_paths(v, now);
                }
            }
            lx = r.min.x - 8.0;
            if done_n > 0 {
                let last = self.h.lock().unwrap().items.iter().rev().find_map(|i| if let St::Done { out, .. } = &i.st { Some(out.clone()) } else { None });
                if let Some(out) = last {
                    if bracket(ui, Id::new("openf"), Pos2::new(lx, cy + 30.0), Align2::RIGHT_CENTER, "OUVRIR LE DOSSIER", 12.0).1 {
                        let dir = out.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                        open_folder(Some(&out), &dir);
                    }
                }
            }
        }
    }

    fn draw_footer(&mut self, ui: &mut egui::Ui, screen: Rect, left: f32, width: f32, fy: f32) {
        let p = ui.painter().clone();
        let dir = match &self.opts.out_dir {
            Some(d) => clip(&d.to_string_lossy(), 46),
            None => "À CÔTÉ DE CHAQUE FICHIER".into(),
        };
        let t = format!("SORTIE  {dir}");
        p.text(Pos2::new(left, fy), Align2::LEFT_CENTER, &t, mono(13.0), GREY);
        let x = left + text_w(&p, &t, mono(13.0)) + 12.0;
        if bracket(ui, Id::new("chg"), Pos2::new(x, fy), Align2::LEFT_CENTER, "CHANGER", 13.0).1 {
            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                self.opts.out_dir = Some(d);
                self.save_config();
            }
        }
        let ver = format!("AXELOU · V{}", update::current());
        p.text(Pos2::new(left + width, fy), Align2::RIGHT_CENTER, &ver, mono(13.0), GREY);
        let vx = left + width - text_w(&p, &ver, mono(13.0)) - 18.0;
        if bracket(ui, Id::new("open_settings"), Pos2::new(vx, fy), Align2::RIGHT_CENTER, "PARAMÈTRES", 13.0).1 {
            settings::open_settings(self, ui.ctx());
        }
        let _ = screen;
    }
}
