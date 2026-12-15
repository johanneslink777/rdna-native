use super::*;
use crate::{
    controls::{self, Action, Center, Device},
    saves::{self, Change, Slot},
};

#[derive(Default)]
pub(super) struct Library {
    root: Option<PathBuf>,
    slots: Vec<Slot>,
    backups: Vec<PathBuf>,
    name: String,
    confirm: Option<Change>,
    failure: Option<String>,
}

impl Launcher {
    pub(super) fn controls_page(&mut self, ui: &mut egui::Ui) {
        let controls = &mut self.config.controls;
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(if controls.bindings.is_empty() {
                    "GTA V · PC"
                } else {
                    "Custom · PC"
                });
                if ui.button("Reset to defaults").clicked() {
                    self.reset_controls = true;
                }
            });
            if self.reset_controls {
                ui.colored_label(AMBER, "Replace all input settings and bindings?");
                ui.horizontal(|ui| {
                    if ui.button("Reset controls").clicked() {
                        *controls = Default::default();
                        self.listening = None;
                        self.reset_controls = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.reset_controls = false;
                    }
                });
            }
            ui.label(
                "Use the title’s Default controller scheme. Changes apply on the next launch.",
            );
            field(ui, "Input device", |ui| {
                choice(
                    ui,
                    "input",
                    &mut controls.device,
                    &[
                        (Device::Auto, "Automatic · keyboard and pad"),
                        (Device::Keyboard, "Keyboard and mouse"),
                        (Device::Controller, "Controller"),
                    ],
                )
            });
            ui.small("Automatic switches prompts with the last input. XInput works directly. PlayStation support requires a trusted SDL3 installation.");
        });
        ui.add_space(8.);
        card(ui, |ui| {
            ui.heading("Camera & driving");
            ui.checkbox(&mut controls.direct, "Direct mouse look")
                .on_hover_text("Use raw mouse motion instead of simulating a right stick.");
            ui.add(
                egui::Slider::new(&mut controls.sensitivity, 0.05..=5.)
                    .logarithmic(true)
                    .text("Mouse sensitivity"),
            );
            ui.add(egui::Slider::new(&mut controls.ads, 0.1..=2.).text("Aim multiplier"));
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut controls.invert, "Invert Y");
                ui.checkbox(&mut controls.reverse, "Reverse wheel");
                ui.checkbox(&mut controls.scope, "Wheel zooms scopes");
            });
            field(ui, "Vehicle camera centering", |ui| {
                choice(
                    ui,
                    "center",
                    &mut controls.center,
                    &[
                        (Center::Auto, "After mouse inactivity"),
                        (Center::Off, "Off"),
                        (Center::Stock, "Title default"),
                    ],
                )
            });
            ui.small("Movement keys drive automatically. Shift and Ctrl lean. Use the wheel to cycle and scroll inside a weapon slot. In the driver seat, aim adjusts camera speed and fire sends RB.");
        });
        ui.add_space(8.);
        card(ui, |ui| {
            ui.heading("Key bindings");
            ui.small("Select a binding and press a key. Aim and fire also accept mouse buttons. F5 temporarily restores on-foot controls.");
            if let Some(name) = self.listening {
                let cancel = ui.button("Cancel rebinding");
                if cancel.clicked()
                    || cancel.is_pointer_button_down_on()
                    || !ui.input(|i| i.focused)
                {
                    self.listening = None;
                } else if let Some(key) =
                    controls::captured(ui, matches!(name, "aim_key" | "shoot_key"))
                {
                    let mut candidate = controls.clone();
                    candidate.bindings.insert(name.into(), key.clone());
                    if candidate
                        .conflicts()
                        .iter()
                        .any(|e| e.contains("unavailable"))
                    {
                        self.notice = Some((
                            format!("{key} is reserved or unsupported for that action."),
                            true,
                        ));
                    } else {
                        *controls = candidate;
                        self.notice = None;
                    }
                    self.listening = None;
                }
            }
            for error in controls.conflicts() {
                ui.colored_label(AMBER, error);
            }
            let columns = if ui.available_width() >= 740. { 2 } else { 1 };
            ui.columns(columns, |cols| {
                for (i, &Action(name, label, _)) in controls::ACTIONS.iter().enumerate() {
                    let col = &mut cols[i % columns];
                    col.push_id(name, |ui| {
                        ui.horizontal(|ui| {
                            let listening = self.listening == Some(name);
                            let bind = if listening {
                                "Press key…"
                            } else {
                                controls.key(name)
                            };
                            if ui
                                .add_sized([100., 28.], egui::Button::selectable(listening, bind))
                                .clicked()
                            {
                                self.listening = Some(name);
                            }
                            ui.label(label);
                            if controls.bindings.contains_key(name)
                                && ui.small_button("Reset").clicked()
                            {
                                controls.bindings.remove(name);
                            }
                        });
                    });
                }
            });
        });
    }

    pub(super) fn refresh_saves(&mut self) {
        self.library.confirm = None;
        self.library.slots.clear();
        self.library.root = None;
        self.library.failure = None;
        match saves::active(&self.config).and_then(|path| {
            self.library.root = Some(path.clone());
            saves::scan(&path)
        }) {
            Ok(slots) => self.library.slots = slots,
            Err(e) => self.library.failure = Some(format!("{e:#}")),
        }
        let mut files = std::fs::read_dir(saves::backup_dir(&self.config))
            .into_iter()
            .flatten()
            .flatten()
            .map(|d| d.path())
            .filter(|p| {
                p.extension().is_some_and(|s| s == "rdnasave")
                    || (p.is_dir()
                        && p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .starts_with("saves-"))
            })
            .collect::<Vec<_>>();
        files.sort_by_cached_key(|f| {
            std::cmp::Reverse(f.metadata().and_then(|v| v.modified()).ok())
        });
        self.library.backups = files;
    }

    pub(super) fn saves_page(&mut self, ui: &mut egui::Ui) {
        let available = self.pending.is_none() && self.child.is_none();
        let mut refresh = false;
        let mut import = None;
        let mut export = None;
        let mut manual = false;
        let mut open = None;
        let mut apply = false;
        let lib = &mut self.library;
        let enabled =
            available && lib.failure.is_none() && lib.root.is_some() && lib.confirm.is_none();
        card(ui, |ui| {
            ui.heading("Local profile");
            path_text(ui, lib.root.as_deref());
            ui.horizontal_wrapped(|ui| {
                refresh = ui.button("Refresh").clicked();
                if ui.button("Open saves").clicked() {
                    open = lib.root.clone();
                }
                if ui.button("Open backups").clicked() {
                    open = Some(saves::backup_dir(&self.config));
                }
            });
            if let Some(err) = &lib.failure {
                ui.colored_label(BRIGHT_RED, err);
            }
            if !available {
                ui.colored_label(
                    AMBER,
                    "Close the runtime and wait for pending operations to finish to manage saves.",
                );
            }
            if let Some(change) = &lib.confirm {
                ui.separator();
                ui.colored_label(AMBER, change.description());
                ui.label("This changes the active profile. A verified backup of any current saves will be made first.");
                ui.label(
                    "Only restore trusted files. A checksum cannot verify who created a save.",
                );
                ui.horizontal_wrapped(|ui| {
                    apply = ui
                        .add_enabled(available, egui::Button::new("Confirm change").fill(RED))
                        .clicked();
                    if ui.button("Cancel").clicked() {
                        lib.confirm = None;
                    }
                });
            }
        });
        ui.add_space(8.);
        ui.add_enabled_ui(enabled,|ui|{
            card(ui,|ui|{
                ui.heading("Story saves");
                if !lib.slots.iter().any(Slot::story){ui.label("No story saves found.");}
                for slot in lib.slots.iter().filter(|s|s.story()){
                    ui.separator();
                    ui.push_id(&slot.name,|ui|{
                        ui.label(RichText::new(&slot.label).strong().size(17.));
                        ui.horizontal_wrapped(|ui|{
                            ui.colored_label(MUTED,format!("{}   ·   {}   ·   {} bytes",slot.name,saves::timestamp(slot.stamp),slot.size()));
                            if ui.button("Export").clicked(){export=Some(slot.clone());}
                            if ui.button("Delete…").clicked(){lib.confirm=Some(Change::Delete(slot.name.clone()));}
                        });
                    });
                }
                ui.separator();
                if ui.button("Import save or profile…").clicked(){
                    import=rfd::FileDialog::new().add_filter("RDNA Native save",&["rdnasave"]).pick_file();
                }
            });
            ui.add_space(8.);
            card(ui,|ui|{
                ui.heading("Profile backups");
                ui.small("A profile includes all story slots, player data and settings. Backups are portable .rdnasave files.");
                ui.horizontal_wrapped(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut lib.name).hint_text("Backup name").desired_width(200.));
                    manual=ui.add_enabled(!lib.slots.is_empty(),egui::Button::new("Back up profile")).clicked();
                    if ui.add_enabled(!lib.slots.is_empty(),egui::Button::new("Export profile")).clicked(){export=None;manual=false;
                        if let Some(path)=choose_export("Profile"){
                            self.notice=Some(result(saves::export(&self.config,&lib.slots,&path).map(|_|format!("Exported {}",path.display()))));
                        }
                    }
                });
                for path in &lib.backups {
                    ui.push_id(path,|ui|{ui.horizontal_wrapped(|ui|{
                        if ui.button("Restore…").clicked(){import=Some(path.clone());}
                        ui.label(path.file_stem().unwrap_or_default().to_string_lossy().as_ref());
                        if let Ok(t)=path.metadata().and_then(|m|m.modified()) && let Ok(t)=t.duration_since(UNIX_EPOCH){ui.small(saves::timestamp(t.as_secs()));}
                    });});
                }
            });
        });
        if let Some(path) = open
            && let Err(e) = saves::open_directory(&self.config, &path)
        {
            self.error(e);
        }
        if let Some(path) = import {
            match saves::read_backup(&self.config, &path) {
                Ok(items) => {
                    self.library.confirm = Some(if items.iter().all(Slot::story) {
                        Change::Merge(items)
                    } else {
                        Change::Restore(items)
                    })
                }
                Err(e) => self.error(e),
            }
        }
        if let Some(slot) = export
            && let Some(path) = choose_export(&slot.name)
        {
            self.notice = Some(result(
                saves::export(&self.config, &[slot], &path)
                    .map(|_| format!("Exported {}", path.display())),
            ));
        }
        if manual {
            self.notice = Some(result(
                saves::backup(
                    &self.config,
                    &self.library.slots,
                    if self.library.name.trim().is_empty() {
                        "Manual"
                    } else {
                        &self.library.name
                    },
                )
                .map(|path| format!("Verified backup · {}", path.display())),
            ));
            refresh = true;
        }
        if apply && let Some(action) = self.library.confirm.take() {
            self.notice = Some(result(saves::apply(
                &self.config,
                &self.library.slots,
                action,
            )));
            refresh = true;
        }
        if refresh {
            self.refresh_saves();
        }
    }
}

fn choose_export(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("RDNA Native save", &["rdnasave"])
        .set_file_name(format!("{name}.rdnasave"))
        .save_file()
}
fn result(r: Result<String>) -> (String, bool) {
    match r {
        Ok(s) => (s, false),
        Err(e) => (format!("{e:#}"), true),
    }
}
