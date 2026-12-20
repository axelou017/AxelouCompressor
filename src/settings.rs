use super::*;
use update::UpdState;

pub fn open_settings(app: &mut App, ctx: &egui::Context) {
    app.settings_open = true;
    app.settings_t = ctx.input(|i| i.time);
}

pub fn draw_settings(app: &mut App, ctx: &egui::Context, now: f64, screen: Rect) {
    let t = steps(((now - app.settings_t) / 0.18) as f32, 6.0);
    let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
    egui::Area::new(Id::new("settings"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0.0, Color32::from_white_alpha((225.0 * t) as u8));
            let w = (screen.width() - 120.0).min(760.0);
            let h = 330.0 * t.max(0.2);
            let card = Rect::from_center_size(screen.center(), Vec2::new(w, h));
            let bg = ui.interact(screen, Id::new("veil"), Sense::click());
            if bg.clicked() && !ui.rect_contains_pointer(card) {
                close = true;
            }
            dither(&p, card.translate(Vec2::splat(6.0)), 2.0);
            p.rect_filled(card, 0.0, WHITE);
            p.rect_stroke(card, 0.0, Stroke::new(6.0, BLACK), StrokeKind::Inside);
            ui.interact(card, Id::new("card"), Sense::click());
            if t < 1.0 {
                ctx.request_repaint();
                return;
            }
            let pad = 28.0;
            let (l, mut y) = (card.min.x + pad, card.min.y + pad);
            p.text(Pos2::new(l, y), Align2::LEFT_TOP, "PARAMÈTRES", title_font(24.0), BLACK);
            if bracket(ui, Id::new("close"), Pos2::new(card.max.x - pad, y + 12.0), Align2::RIGHT_CENTER, "FERMER", 13.0).1 {
                close = true;
            }
            y += 54.0;

            header(&p, Pos2::new(l, y), "OÙ RANGER LES FICHIERS COMPRESSÉS");
            let labels = vec!["À CÔTÉ DE L'ORIGINAL".to_string(), "DANS UN DOSSIER".to_string()];
            let sel = if app.opts.out_dir.is_some() { 1 } else { 0 };
            let (hit, _) = chip_row(ui, "outdir", Pos2::new(l, y + 18.0), w, &labels, Some(sel));
            match hit {
                Some(0) => {
                    app.opts.out_dir = None;
                    app.save_config();
                }
                Some(1) => {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        app.opts.out_dir = Some(d);
                        app.save_config();
                    }
                }
                _ => {}
            }
            if let Some(d) = &app.opts.out_dir {
                p.text(Pos2::new(l, y + 50.0), Align2::LEFT_TOP, clip(&d.to_string_lossy(), 70), mono(12.0), GREY);
            }
            p.text(Pos2::new(l, y + 66.0), Align2::LEFT_TOP, "LE FICHIER D'ORIGINE N'EST JAMAIS MODIFIÉ · NOM : FICHIER_COMPRESSE", mono(12.0), GREY);
            y += 104.0;

            header(&p, Pos2::new(l, y), "MISES À JOUR");
            let labels = vec!["AUTOMATIQUES".to_string(), "MANUELLES".to_string()];
            let (hit, _) = chip_row(ui, "auto", Pos2::new(l, y + 18.0), w, &labels, Some(if app.auto_update { 0 } else { 1 }));
            if let Some(i) = hit {
                app.auto_update = i == 0;
                app.save_config();
            }
            let st = app.upd.lock().unwrap().clone();
            let msg = match &st {
                UpdState::Idle => "PAS ENCORE VÉRIFIÉ".to_string(),
                UpdState::Checking => "VÉRIFICATION…".into(),
                UpdState::UpToDate => format!("À JOUR · V{}", update::current()),
                UpdState::Available { ver, .. } => format!("VERSION {ver} DISPONIBLE"),
                UpdState::Downloading(f) => format!("TÉLÉCHARGEMENT {:.0}%", f * 100.0),
                UpdState::Ready => "PRÊTE · REDÉMARRAGE".into(),
                UpdState::Failed(e) | UpdState::CheckFailed(e) => clip(&format!("ÉCHEC : {e}"), 60),
            };
            p.text(Pos2::new(l, y + 58.0), Align2::LEFT_TOP, msg, mono(13.0), BLACK);
            let by = y + 64.0;
            let (r, c) = bracket(ui, Id::new("chk"), Pos2::new(card.max.x - pad, by), Align2::RIGHT_CENTER, "VÉRIFIER", 13.0);
            if c {
                update::check(app.upd.clone(), ctx.clone());
            }
            if let UpdState::Available { url, .. } = &st {
                if bracket(ui, Id::new("inst"), Pos2::new(r.min.x - 8.0, by), Align2::RIGHT_CENTER, "INSTALLER", 13.0).1 {
                    update::install(app.upd.clone(), url.clone(), ctx.clone());
                }
            } else if bracket(ui, Id::new("page"), Pos2::new(r.min.x - 8.0, by), Align2::RIGHT_CENTER, "PAGE DES VERSIONS", 13.0).1 {
                update::open_page();
            }
        });
    if close {
        app.settings_open = false;
    }
}

/// Bandeau noir en haut quand une mise à jour est là.
pub fn draw_update_banner(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context, screen: Rect) {
    let st = app.upd.lock().unwrap().clone();
    let (txt, gauge) = match &st {
        UpdState::Available { ver, .. } => (format!("NOUVELLE VERSION {ver}"), None),
        UpdState::Downloading(f) => ("TÉLÉCHARGEMENT DE LA MISE À JOUR".to_string(), Some(*f)),
        UpdState::Ready => ("REDÉMARRAGE…".to_string(), Some(1.0)),
        UpdState::Failed(e) => (clip(&format!("MISE À JOUR RATÉE : {e}"), 70), None),
        _ => return,
    };
    let bar = Rect::from_min_size(screen.min, Vec2::new(screen.width(), 34.0));
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("banner")));
    p.rect_filled(bar, 0.0, BLACK);
    p.text(Pos2::new(bar.min.x + 20.0, bar.center().y), Align2::LEFT_CENTER, txt, mono(13.0), WHITE);
    if let Some(f) = gauge {
        for i in 0..20 {
            let r = Rect::from_min_size(Pos2::new(bar.max.x - 20.0 - (20 - i) as f32 * 10.0, bar.center().y - 4.0), Vec2::splat(8.0));
            p.rect_filled(r, 0.0, if (i as f32) < f * 20.0 { RED } else { Color32::from_gray(60) });
        }
        ctx.request_repaint();
    }
    match &st {
        UpdState::Available { url, .. } => {
            let r = Rect::from_min_size(Pos2::new(bar.max.x - 150.0, bar.min.y + 5.0), Vec2::new(130.0, 24.0));
            let resp = ui.interact(r, Id::new("upd_go"), Sense::click());
            p.rect_filled(r, 0.0, if resp.hovered() { WHITE } else { RED });
            p.text(r.center(), Align2::CENTER_CENTER, "INSTALLER", mono(13.0), if resp.hovered() { BLACK } else { WHITE });
            if resp.clicked() {
                update::install(app.upd.clone(), url.clone(), ctx.clone());
            }
        }
        UpdState::Ready if !app.relaunched => {
            app.relaunched = true;
            if update::relaunch() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        _ => {}
    }
}
