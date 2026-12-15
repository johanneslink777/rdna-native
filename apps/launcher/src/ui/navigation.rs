use super::*;

fn icon(ui: &egui::Ui, page: Page, origin: egui::Pos2, color: Color32) {
    let p = ui.painter();
    let at = |x, y| origin + egui::vec2(x, y);
    let pen = egui::Stroke::new(1.65_f32, color);
    let line = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            pen,
        ));
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            egui::Rect::from_min_size(at(x, y), egui::vec2(w, h)),
            3,
            pen,
            egui::StrokeKind::Inside,
        );
    };
    match page {
        Page::Play => line(&[
            (1., 9.),
            (10., 1.),
            (19., 9.),
            (17., 9.),
            (17., 18.),
            (12., 18.),
            (12., 12.),
            (8., 12.),
            (8., 18.),
            (3., 18.),
            (3., 9.),
            (1., 9.),
        ]),
        Page::Graphics => {
            frame(0., 2., 20., 14.);
            line(&[(10., 16.), (10., 19.)]);
            line(&[(5., 19.), (15., 19.)]);
        }
        Page::Controls => {
            frame(0., 3., 20., 14.);
            for x in [4., 8., 12., 16.] {
                for y in [7., 10.] {
                    p.circle_filled(at(x, y), 0.9, color);
                }
            }
            line(&[(5., 13.), (15., 13.)]);
        }
        Page::Saves => {
            line(&[
                (1., 4.),
                (8., 4.),
                (10., 7.),
                (19., 7.),
                (19., 17.),
                (1., 17.),
                (1., 4.),
            ]);
            line(&[(1., 9.), (19., 9.)]);
        }
        Page::Benchmarks => {
            line(&[
                (0., 12.),
                (4., 12.),
                (7., 3.),
                (11., 17.),
                (14., 8.),
                (16., 12.),
                (20., 12.),
            ]);
        }
        Page::Settings => {
            for (x, y) in [(6., 4.), (14., 10.), (8., 16.)] {
                line(&[(1., y), (x - 2., y)]);
                line(&[(x + 2., y), (19., y)]);
                p.circle_stroke(at(x, y), 2., pen);
            }
        }
    }
}

impl Launcher {
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let logo = self.logo.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "monogram",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::brand::pixels(128)),
                Default::default(),
            )
        });
        ui.horizontal(|ui| {
            ui.image((logo.id(), egui::vec2(38., 38.)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.label(
                    RichText::new("RDNA Native")
                        .font(egui::FontId::new(16., heading_family()))
                        .color(TEXT),
                );
                ui.label(RichText::new("Graphics runtime").size(11.).color(MUTED));
            });
        });
        ui.add_space(24.);
        for page in Page::ALL {
            if page == Page::Settings {
                ui.add_space(7.);
                ui.separator();
                ui.add_space(7.);
            }
            let (r, response) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.), egui::Sense::click());
            let selected = self.page == page;
            let color = if selected || response.hovered() {
                TEXT
            } else {
                MUTED
            };
            let hover = ui
                .ctx()
                .animate_bool(response.id, selected || response.hovered());
            if hover > 0.0 {
                ui.painter().rect_filled(
                    r,
                    11,
                    if selected {
                        Color32::from_rgb(63, 35, 57)
                    } else {
                        PANEL.gamma_multiply(hover)
                    },
                );
            }
            if selected {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        r.left_center() - egui::vec2(0., 10.),
                        egui::vec2(3., 20.),
                    ),
                    2,
                    BRIGHT_RED,
                );
            }
            icon(
                ui,
                page,
                r.left_center() + egui::vec2(11., -10.),
                if selected { BRIGHT_RED } else { color },
            );
            ui.painter().text(
                r.left_center() + egui::vec2(40., 0.),
                egui::Align2::LEFT_CENTER,
                page.label(),
                egui::FontId::proportional(14.),
                color,
            );
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.page = page;
                self.listening = None;
                self.library = Default::default();
                if page == Page::Saves {
                    self.refresh_saves();
                }
                if page == Page::Settings {
                    self.refresh_logs();
                    if self.cache_status.is_none() {
                        self.refresh_cache_status(ui.ctx());
                    }
                }
                if page == Page::Play {
                    self.refresh_builds();
                    self.inspect(ui.ctx());
                }
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.small(format!("v{}", env!("CARGO_PKG_VERSION")));
            if self.config.developer {
                ui.colored_label(AMBER, "Developer mode");
            }
        });
    }

    pub(super) fn readiness(&self) -> Option<String> {
        if self.config.build.is_none() || self.config.game.is_none() {
            return Some("Choose the game directory and runtime in Settings.".into());
        }
        let Some(info) = self
            .inspection
            .as_ref()
            .filter(|v| v.build == self.config.build && v.game == self.config.game)
        else {
            return Some("Checking your runtime and game files…".into());
        };
        if info.hash.is_none() {
            return Some("Runtime unavailable. Select a verified build.".into());
        }
        if let Some(title) = &info.title
            && !title.starts_with("Ready")
        {
            return Some(title.clone());
        }
        let g = &self.config.graphics;
        if let Err(e) = runtime::validate_graphics(g) {
            return Some(e.to_string());
        }
        for (sdk, state) in runtime::SDK_LIST.into_iter().zip(&info.sdks) {
            let required = match sdk {
                Sdk::Agility => !self.config.use_windows_d3d12,
                Sdk::FidelityFx => {
                    g.upscaler == Upscaler::Fsr || g.generation == FrameGeneration::Fsr
                }
                Sdk::XeSS => g.generation == FrameGeneration::XeSS,
            };
            if required && let Err(e) = state {
                return Some(format!("{} · {e}", sdk.label()));
            }
        }
        if let Err(e) = self.config.controls.ini() {
            return Some(e.to_string());
        }
        config::parse_overrides(&self.config.overrides)
            .err()
            .map(|e| e.to_string())
    }

    pub(super) fn preferences(&mut self, ui: &mut egui::Ui) {
        if self.show_diag {
            if ui.button("Return to settings").clicked() {
                self.show_diag = false;
            }
            self.diagnostics_page(ui);
            return;
        }
        if ui.button("Logs & crash diagnostics").clicked() {
            self.show_diag = true;
            self.refresh_logs();
        }
        self.setup_page(ui);
        ui.collapsing("Runtime management", |ui| self.builds_page(ui));
        ui.collapsing("Storage, startup & logging", |ui| self.settings_page(ui));
        ui.collapsing("Advanced environment overrides", |ui| self.advanced(ui));
        if ui
            .checkbox(&mut self.config.developer, "Developer mode")
            .on_hover_text("Show RDNA experiment controls. Disabling restores the reference path.")
            .changed()
        {
            if !self.config.developer {
                self.config.experiment = Experiment::ShaderReference;
                self.config.build = None;
            }
            self.refresh_builds();
            self.inspect(ui.ctx());
        }
        ui.collapsing("About & credits",|ui|{
            ui.label(format!("RDNA Native   /   {}   /   GPL-3.0-or-later",env!("CARGO_PKG_VERSION")));
            ui.label("Independent compatibility runtime based on MiniXS and Larp. Input research includes VODKA, vodka-rdna and LarpCity. Built with Rust, egui and eframe.");
            ui.small("See ATTRIBUTION.md, NOTICE and LICENSE in the project for full credits and license terms.");
        });
    }
}
