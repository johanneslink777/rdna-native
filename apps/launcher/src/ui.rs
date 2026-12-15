use anyhow::{Context, Result};
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::bench::{self, Report};
use crate::config::{
    self, BuildVersion, Console, Display, Experiment, FrameGeneration, Session, Settings, Upscaler,
};
use crate::diagnostics::{self, Crash};
use crate::platform::{self, Hardware};
use crate::runtime::{self, Build, Sdk};

const BASE: Color32 = Color32::from_rgb(17, 18, 24);
const RAIL: Color32 = Color32::from_rgb(12, 14, 20);
const PANEL: Color32 = Color32::from_rgb(27, 29, 39);
const LINE: Color32 = Color32::from_rgb(52, 55, 74);
const TEXT: Color32 = Color32::from_rgb(239, 239, 243);
const MUTED: Color32 = Color32::from_rgb(169, 174, 185);
const RED: Color32 = Color32::from_rgb(185, 41, 73);
const BRIGHT_RED: Color32 = Color32::from_rgb(255, 108, 121);
const GREEN: Color32 = Color32::from_rgb(111, 223, 170);
const AMBER: Color32 = Color32::from_rgb(255, 194, 111);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Play,
    Graphics,
    Controls,
    Saves,
    Benchmarks,
    Settings,
}

mod library;
mod navigation;
mod preparation;

impl Page {
    const ALL: [Self; 6] = [
        Self::Play,
        Self::Graphics,
        Self::Controls,
        Self::Saves,
        Self::Benchmarks,
        Self::Settings,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Play => "Home",
            Self::Graphics => "Graphics",
            Self::Controls => "Controls",
            Self::Saves => "Saves",
            Self::Benchmarks => "Performance",
            Self::Settings => "Settings",
        }
    }
    fn detail(self) -> &'static str {
        match self {
            Self::Play => "Runtime and recent sessions",
            Self::Graphics => "Rendering, display and frame generation",
            Self::Controls => "Keyboard, mouse and controller",
            Self::Saves => "Story progress and local backups",
            Self::Benchmarks => "PresentMon history and comparisons",
            Self::Settings => "Game location, runtime components and diagnostics",
        }
    }
}

struct Inspection {
    build: Option<PathBuf>,
    hash: Option<String>,
    version: Option<String>,
    game: Option<PathBuf>,
    title: Option<String>,
    sdks: [Result<String, String>; 3],
}

impl Inspection {
    fn new(settings: &Settings) -> Self {
        let (hash, version) = settings
            .build
            .as_deref()
            .and_then(|path| runtime::inspect_runtime(path).ok())
            .map_or((None, None), |(hash, version)| (Some(hash), version));
        Self {
            build: settings.build.clone(),
            hash,
            version,
            game: settings.game.clone(),
            title: settings
                .game
                .as_deref()
                .map(|path| match runtime::game_executable(path) {
                    Ok(path) => format!(
                        "Ready · {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    Err(error) => format!("{error:#}"),
                }),
            sdks: runtime::SDK_LIST.map(|sdk| {
                if sdk == Sdk::Agility && settings.use_windows_d3d12 {
                    return Ok("Windows D3D12 selected".into());
                }
                runtime::sdk_source(sdk, settings)
                    .map(|path| path.display().to_string())
                    .map_err(|error| format!("{error:#}"))
            }),
        }
    }
}

enum JobResult {
    Inspect(Inspection),
    Version(PathBuf, BuildVersion),
    Setup(Sdk, PathBuf),
    Play(Child, Session),
    Bench(Report),
    Imported(Vec<Report>),
    Preparation(preparation::Job),
    Cache(preparation::Status),
    Message(String),
}

pub struct Launcher {
    path: Option<PathBuf>,
    config: Settings,
    saved: Settings,
    can_overwrite_config: bool,
    page: Page,
    hardware: Hardware,
    builds: Vec<Build>,
    inspection: Option<Inspection>,
    pending: Option<Receiver<Result<JobResult>>>,
    queued_inspection: bool,
    task: String,
    notice: Option<(String, bool)>,
    child: Option<Child>,
    logs: Vec<PathBuf>,
    log: Option<PathBuf>,
    log_text: String,
    crash: Option<Crash>,
    last_poll: Instant,
    preview: String,
    reports: Vec<Report>,
    benchmark: usize,
    comparison: Option<usize>,
    capture_custom: bool,
    preparation: Option<preparation::Job>,
    cache_status: Option<preparation::Status>,
    clear_cache: bool,
    import_poll: Instant,
    profile_name: String,
    logo: Option<egui::TextureHandle>,
    listening: Option<&'static str>,
    reset_controls: bool,
    recent: Option<String>,
    last_scan: Instant,
    library: library::Library,
    show_diag: bool,
    build_stamp: Option<SystemTime>,
}

impl Launcher {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme(&cc.egui_ctx);
        let path = config::settings_path().ok();
        let loaded = path
            .as_deref()
            .context("Settings path is unavailable")
            .and_then(config::load);
        let can_overwrite_config = loaded.is_ok();
        let mut seed = loaded.as_ref().ok().cloned().unwrap_or_default();
        let hardware = platform::hardware();
        if path.as_ref().is_some_and(|p| {
            !p.exists()
                && !p.with_file_name("settings-v4.json").exists()
                && !p.with_file_name("settings-v3.json").exists()
                && !p.with_file_name("settings-v2.json").exists()
                && !p.with_file_name("settings.json").exists()
        }) {
            seed.graphics = hardware_defaults(&hardware);
        }
        let mut state = Self::model(seed, hardware);
        state.path = path;
        state.can_overwrite_config = can_overwrite_config;
        state.notice = loaded.err().map(|error| {
            (
                format!("{error:#}. Existing settings were preserved."),
                true,
            )
        });
        state.refresh_builds();
        state.refresh_logs();
        state.refresh_crash();
        state.reports = bench::history(&state.config);
        state.inspect(&cc.egui_ctx);
        state
    }

    fn model(seed: Settings, hardware: Hardware) -> Self {
        Self {
            path: None,
            config: seed.clone(),
            saved: seed,
            can_overwrite_config: false,
            page: Page::Play,
            hardware,
            builds: Vec::new(),
            inspection: None,
            pending: None,
            queued_inspection: false,
            task: String::new(),
            notice: None,
            child: None,
            logs: Vec::new(),
            log: None,
            log_text: String::new(),
            crash: None,
            last_poll: Instant::now(),
            preview: String::new(),
            reports: Vec::new(),
            benchmark: 0,
            comparison: None,
            capture_custom: false,
            preparation: None,
            cache_status: None,
            clear_cache: false,
            import_poll: Instant::now() - Duration::from_secs(5),
            profile_name: String::new(),
            logo: None,
            listening: None,
            reset_controls: false,
            recent: None,
            last_scan: Instant::now(),
            library: Default::default(),
            show_diag: false,
            build_stamp: None,
        }
    }

    fn message(&mut self, message: impl Into<String>) {
        self.notice = Some((message.into(), false));
    }
    fn error(&mut self, error: anyhow::Error) {
        self.notice = Some((format!("{error:#}"), true));
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        work: impl FnOnce() -> Result<JobResult> + Send + 'static,
    ) {
        if self.pending.is_some() || self.preparation.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let wake = ctx.clone();
        let name = name.to_owned();
        match std::thread::Builder::new()
            .name("rdna-launcher-worker".into())
            .spawn(move || {
                let _ = sender.send(work());
                wake.request_repaint();
            }) {
            Ok(_) => {
                self.pending = Some(receiver);
                self.task = name;
            }
            Err(error) => self.error(error.into()),
        }
    }

    fn inspect(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() || self.preparation.is_some() {
            self.queued_inspection = true;
            return;
        }
        self.queued_inspection = false;
        let settings = self.config.clone();
        self.run(ctx, "Checking setup", move || {
            Ok(JobResult::Inspect(Inspection::new(&settings)))
        });
    }

    fn save(&mut self) -> Result<()> {
        if !self.can_overwrite_config {
            anyhow::bail!("The existing settings file could not be loaded and was preserved");
        }
        let path = self
            .path
            .as_deref()
            .context("Settings path is unavailable")?;
        config::save(path, &self.config)?;
        self.saved = self.config.clone();
        Ok(())
    }

    fn refresh_builds(&mut self) {
        self.builds = runtime::discover(&self.config);
        let selected = self
            .config
            .build
            .as_deref()
            .and_then(|path| runtime::validate_runtime(path).ok());
        self.config.build = selected
            .filter(|path| self.builds.iter().any(|build| &build.path == path))
            .or_else(|| self.builds.first().map(|build| build.path.clone()));
    }

    fn refresh_logs(&mut self) {
        self.recent = self
            .config
            .session
            .as_ref()
            .and_then(|session| runtime::read_log(&runtime::session_log(session)).ok())
            .and_then(|text| bench::recent(&text));
        self.logs = runtime::log_files(&self.config);
        if self.log.is_none() {
            self.log = self
                .config
                .session
                .as_ref()
                .map(runtime::session_log)
                .or_else(|| self.logs.first().cloned());
        }
        if let Some(log) = &self.log {
            self.log_text = runtime::read_log(log)
                .unwrap_or_else(|error| format!("Could not read log. {error:#}"));
        }
    }

    fn refresh_crash(&mut self) {
        self.crash = self
            .config
            .session
            .as_ref()
            .and_then(|session| diagnostics::for_session(&self.config, session));
    }

    fn tick(&mut self, ctx: &egui::Context) {
        self.poll_preparation(ctx);
        if self.path.is_some() {
            let period = Duration::from_secs(if self.child.is_some() { 2 } else { 15 });
            ctx.request_repaint_after(period);
            if self.pending.is_none()
                && self.preparation.is_none()
                && self.import_poll.elapsed() >= period
            {
                self.import_poll = Instant::now();
                if bench::pending(&self.config) {
                    let settings = self.config.clone();
                    self.run(ctx, "Importing PresentMon capture", move || {
                        Ok(JobResult::Imported(bench::import_ready(&settings)?))
                    });
                }
            }
        }
        if self.path.is_some() && self.child.is_none() {
            ctx.request_repaint_after(Duration::from_secs(15));
            if self.last_scan.elapsed() >= Duration::from_secs(15) {
                self.last_scan = Instant::now();
                self.refresh_builds();
                let stamp = self
                    .config
                    .build
                    .as_ref()
                    .and_then(|p| p.metadata().ok()?.modified().ok());
                if stamp != self.build_stamp {
                    self.build_stamp = stamp;
                    self.inspect(ctx);
                }
            }
        }
        let work = self.pending.as_ref().map(Receiver::try_recv);
        match work {
            Some(Ok(Ok(result))) => {
                self.pending = None;
                match result {
                    JobResult::Inspect(details) => self.inspection = Some(details),
                    JobResult::Version(path, version) => {
                        self.config.versions.insert(path, version);
                        self.message("Runtime identity verified");
                        self.inspect(ctx);
                    }
                    JobResult::Setup(sdk, path) => {
                        self.message(format!("{} verified at {}", sdk.label(), path.display()));
                        self.inspect(ctx);
                    }
                    JobResult::Play(child, session) => {
                        self.log = Some(session.console_log.clone());
                        self.crash = None;
                        self.child = Some(child);
                        self.config.session = Some(session);
                        self.message("RDNA Native started");
                        if let Err(error) = self.save() {
                            self.error(error);
                        }
                        self.refresh_logs();
                    }
                    JobResult::Imported(reports) => {
                        if !reports.is_empty() {
                            self.reports.splice(0..0, reports.into_iter().rev());
                            self.benchmark = 0;
                            self.comparison = None;
                            self.message("PresentMon capture imported");
                        }
                    }
                    JobResult::Preparation(job) => self.preparation = Some(job),
                    JobResult::Cache(status) => {
                        self.message(status.message.clone());
                        self.cache_status = Some(status);
                    }
                    JobResult::Bench(report) => {
                        self.reports.insert(0, report);
                        self.benchmark = 0;
                        self.comparison = None;
                        self.message("Capture saved to benchmark history");
                    }
                    JobResult::Message(message) => self.message(message),
                }
            }
            Some(Ok(Err(error))) => {
                self.pending = None;
                self.error(error);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.pending = None;
                self.notice = Some(("The background operation ended unexpectedly".into(), true));
            }
            _ => {}
        }
        if self.queued_inspection && self.pending.is_none() {
            self.inspect(ctx);
        }
        if self.child.is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        if self.last_poll.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_poll = Instant::now();
        match self.child.as_mut().expect("active process").try_wait() {
            Ok(None) => {
                if let Some(session) = &self.config.session
                    && let Some(message) = diagnostics::compatibility_error(session)
                {
                    self.notice = Some((message, true));
                }
            }
            Ok(Some(exit)) => {
                self.child = None;
                if let Some(session) = self.config.session.as_mut() {
                    session.exit_code = exit.code();
                    session.exit_unix = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|time| time.as_secs());
                }
                self.refresh_crash();
                let message = self.crash.as_ref().map_or_else(
                    || format!("Runtime exited with {exit}"),
                    |crash| crash.headline.clone(),
                );
                self.notice = Some((message, !exit.success()));
                if let Err(error) = self.save() {
                    self.error(error);
                }
            }
            Err(error) => self.error(error.into()),
        }
        if let Some(session) = &self.config.session
            && self.log.as_ref() == Some(&session.console_log)
        {
            self.log = Some(runtime::session_log(session));
        }
        if matches!(self.page, Page::Play | Page::Settings) {
            self.refresh_logs();
        }
    }

    fn build_label(&self) -> String {
        let Some(path) = self.config.build.as_ref() else {
            return "No runtime selected".into();
        };
        self.builds
            .iter()
            .find(|build| &build.path == path)
            .map(|build| build.label.clone())
            .unwrap_or_else(|| "Selected executable".into())
    }

    fn version(&self) -> Option<&str> {
        let path = self.config.build.as_ref()?;
        let inspection = self.inspection.as_ref()?;
        if inspection.build.as_ref() != Some(path) {
            return None;
        }
        self.config
            .versions
            .get(path)
            .filter(|known| inspection.hash.as_ref() == Some(&known.sha256))
            .map(|known| known.version.as_str())
            .or(inspection.version.as_deref())
    }

    fn play_page(&mut self, ui: &mut egui::Ui) {
        let warning = self.readiness();
        let ready = warning.is_none();
        hero(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    if ready { GREEN } else { AMBER },
                    if ready {
                        "●   READY"
                    } else {
                        "●   CHECK SETUP"
                    },
                );
                ui.label(RichText::new(self.version().unwrap_or("Checking runtime")).color(MUTED));
            });
            ui.add_space(14.);
            ui.label(
                RichText::new("Launch RDNA Native").font(egui::FontId::new(25.0, heading_family())),
            );
            ui.add_space(6.);
            let mut selected = None;
            egui::ComboBox::from_id_salt("runtime-channel")
                .width(300.)
                .selected_text(self.build_label())
                .show_ui(ui, |ui| {
                    for build in &self.builds {
                        if ui
                            .selectable_label(
                                Some(&build.path) == self.config.build.as_ref(),
                                &build.label,
                            )
                            .clicked()
                        {
                            selected = Some(build.path.clone());
                        }
                    }
                });
            if let Some(path) = selected {
                self.config.build = Some(path);
                self.inspect(ui.ctx());
            }
            if self.config.experiment != Experiment::ShaderReference
                || self.config.dred
                || !self.config.overrides.trim().is_empty()
            {
                ui.colored_label(
                    AMBER,
                    format!(
                        "Advanced settings · {} · DRED {} · {} overrides",
                        self.config.experiment.label(),
                        self.config.dred,
                        self.config.overrides.lines().count()
                    ),
                );
            }
            ui.add_space(12.0);
            let run_text = if self.child.is_some() {
                "Running"
            } else {
                "Play"
            };
            let play = egui::Button::new(
                RichText::new(run_text)
                    .size(18.0)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(RED)
            .min_size(egui::vec2(150.0, 44.0));
            if ui
                .add_enabled(
                    ready
                        && self.child.is_none()
                        && self.pending.is_none()
                        && self.preparation.is_none(),
                    play,
                )
                .clicked()
            {
                if let Err(error) = self.save() {
                    self.error(error);
                    return;
                }
                let settings = self.config.clone();
                self.run(ui.ctx(), "Starting runtime", move || {
                    if settings.prepare_if_empty && preparation::empty(&settings)? {
                        return Ok(JobResult::Preparation(preparation::start(
                            settings, false, true,
                        )?));
                    }
                    let (child, session) = runtime::play(&settings)?;
                    Ok(JobResult::Play(child, session))
                });
            }
            if let Some(message) = warning {
                ui.colored_label(AMBER, message);
                if ui.button("Review settings").clicked() {
                    self.page = Page::Settings;
                }
            }
        });
        ui.add_space(11.0);
        let stack = ui.available_width() < 685.0;
        if stack {
            self.hardware_card(ui);
            ui.add_space(11.0);
            self.profile_card(ui);
        } else {
            ui.columns(2, |cols| {
                self.hardware_card(&mut cols[0]);
                self.profile_card(&mut cols[1]);
            });
        }
        ui.add_space(11.0);
        card(ui, |ui| {
            ui.heading("Recent activity");
            match &self.config.session {
                Some(session) => {
                    let status = if self.child.is_some() {
                        "Running".into()
                    } else if let Some(crash) = &self.crash {
                        crash.headline.clone()
                    } else if session.exit_code == Some(0) {
                        "Exited normally".into()
                    } else {
                        "Last recorded session".into()
                    };
                    ui.label(format!("{status} · {}", session.experiment.label()));
                    if let Some(summary) = &self.recent {
                        ui.colored_label(MUTED, summary);
                    }
                }
                None => {
                    ui.label(RichText::new("No launcher session yet").color(MUTED));
                }
            }
            if let Some(report) = self.reports.first() {
                ui.separator();
                ui.label(format!(
                    "{} · {:.2} FPS · {:.2} ms p99",
                    report.label, report.cadence.fps, report.cadence.p99
                ));
            }
            if self.crash.is_some() && ui.button("View crash diagnostics").clicked() {
                self.show_diag = true;
                self.page = Page::Settings;
            }
        });
    }

    fn hardware_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.heading("Hardware");
            if let Some(adapter) = self.hardware.adapters.first() {
                ui.label(RichText::new(&adapter.name).strong());
                ui.label(
                    RichText::new(format!(
                        "{} dedicated VRAM · {}",
                        platform::gib(adapter.dedicated),
                        adapter.pci
                    ))
                    .color(MUTED),
                );
            } else {
                ui.label("DXGI adapter information unavailable");
            }
            ui.label(&self.hardware.cpu);
            ui.label(format!("{} physical RAM", platform::gib(self.hardware.ram)));
        });
    }

    fn profile_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let running = self
                .config
                .session
                .as_ref()
                .filter(|_| self.child.is_some());
            let g = running
                .and_then(|session| session.graphics.as_ref())
                .unwrap_or(&self.config.graphics);
            ui.heading(if running.is_some() {
                "Current session"
            } else {
                "Launch settings"
            });
            ui.label(format!("{:?} · {}", g.console, g.output).replace("Series", "Series "));
            ui.label(format!(
                "{}  ·  RT {}  ·  FG {}  ·  {}",
                g.upscaler_label(),
                if g.hardware_rt { "on" } else { "off" },
                g.generation_label(),
                g.limit_label()
            ));
            let experiment = running.map_or(&self.config.experiment, |session| &session.experiment);
            ui.colored_label(MUTED, experiment.label());
        });
    }

    fn graphics_page(&mut self, ui: &mut egui::Ui) {
        if ui.button("Restore graphics defaults").clicked() {
            self.config.graphics = hardware_defaults(&self.hardware);
        }
        let g = &mut self.config.graphics;
        card(ui, |ui| {
            ui.heading("Rendering");
            field(ui, "Console profile", |ui| {
                choice(
                    ui,
                    "console",
                    &mut g.console,
                    &[
                        (Console::SeriesX, "Series X"),
                        (Console::SeriesS, "Series S"),
                    ],
                )
            });
            field(ui, "Output resolution", |ui| {
                ui.text_edit_singleline(&mut g.output);
                ui.horizontal_wrapped(|ui| {
                    for size in ["1920x1080", "2560x1440", "3840x2160", "native"] {
                        if ui.small_button(size).clicked() {
                            g.output = size.into();
                        }
                    }
                });
            });
            field(ui, "Upscaler", |ui| {
                choice(
                    ui,
                    "upscaler",
                    &mut g.upscaler,
                    &[
                        (Upscaler::Native, "Native / Off"),
                        (Upscaler::Fsr, "AMD FidelityFX Super Resolution (FSR)"),
                    ],
                )
            });
            if g.upscaler == Upscaler::Fsr {
                field(ui, "FSR internal resolution", |ui| {
                    egui::ComboBox::from_id_salt("fsr-quality")
                        .selected_text(&g.fsr_quality)
                        .show_ui(ui, |ui| {
                            for &mode in config::FSR_PRESETS {
                                ui.selectable_value(&mut g.fsr_quality, mode.to_owned(), mode);
                            }
                        });
                });
            }
            if g.upscaler == Upscaler::Native {
                ui.small("The title controls internal scaling. For full resolution with FG, use the FSR native preset.");
            }
            if let Err(e) = runtime::validate_graphics(g) {
                ui.colored_label(AMBER, e.to_string());
            }
            if g.upscaler == Upscaler::Fsr {
                ui.horizontal(|ui| {
                    let mut custom_scale = g.fsr_scale.is_some();
                    if ui
                        .checkbox(&mut custom_scale, "Custom FSR render scale")
                        .changed()
                    {
                        g.fsr_scale = custom_scale.then_some(0.77);
                    }
                    if let Some(scale) = &mut g.fsr_scale {
                        ui.add(egui::Slider::new(scale, 0.5..=1.0).fixed_decimals(2));
                    }
                });
                ui.horizontal(|ui| {
                    let mut enabled = g.sharpening.is_some();
                    if ui
                        .checkbox(&mut enabled, "Override FSR sharpening")
                        .changed()
                    {
                        g.sharpening = enabled.then_some(0.0);
                    }
                    if let Some(value) = &mut g.sharpening {
                        ui.add(egui::Slider::new(value, 0.0..=0.6).fixed_decimals(2));
                    }
                });
            } else {
                field(ui, "Native render scale", |ui| {
                    choice(
                        ui,
                        "native-scale",
                        &mut g.native_scale,
                        &[
                            (None, "Title setting"),
                            (Some(0), "100%"),
                            (Some(1), "75%"),
                            (Some(2), "67%"),
                        ],
                    );
                });
            }
            field(ui, "Texture quality", |ui| {
                choice(
                    ui,
                    "textures",
                    &mut g.texture_detail,
                    &[
                        (None, "Title setting"),
                        (Some(0), "Full detail"),
                        (Some(1), "One mip coarser"),
                        (Some(2), "Two mips coarser"),
                    ],
                );
            });
            field(ui, "Motion blur", |ui| {
                choice(
                    ui,
                    "motion-blur",
                    &mut g.motion_blur,
                    &[
                        (None, "Title setting"),
                        (Some(false), "Off"),
                        (Some(true), "On"),
                    ],
                );
            });
            ui.checkbox(&mut g.hardware_rt, "Hardware ray tracing")
                .on_hover_text("Use hardware ray queries for the reference rendering path.");
            ui.collapsing("Advanced graphics", |ui| {
                field(ui, "Anisotropic filtering", |ui| {
                    choice(ui, "aniso", &mut g.anisotropy, &[
                        (None, "Title setting"), (Some(4), "At least 4×"), (Some(8), "At least 8×"),
                        (Some(16), "16×"),
                    ]);
                });
                ui.small("Applies to anisotropic texture samplers created by the title. Higher values can raise GPU cost.");
                if g.upscaler == Upscaler::Fsr {
                    ui.checkbox(&mut g.mip_compensation, "Apply title mip compensation (limited)")
                        .on_hover_text("Use the title’s secondary mip bias on eligible anisotropic samplers. The total adjustment is capped at half a mip level.");
                }
                ui.horizontal(|ui| {
                    let mut enabled = g.mip_bias.is_some();
                    if ui.checkbox(&mut enabled, "Override texture mip bias").changed() {
                        g.mip_bias = enabled.then_some(0.0);
                    }
                    if let Some(value) = &mut g.mip_bias {
                        ui.add(egui::Slider::new(value, -0.5..=0.5).fixed_decimals(2));
                    }
                });
                ui.small("Adds bias to the title’s anisotropic texture samplers. Negative values can increase shimmering.");
                ui.add(
                    egui::DragValue::new(&mut g.stream_budget)
                        .range(0..=65536)
                        .suffix(" MiB"),
                )
                .on_hover_text("Set the streaming memory budget. Zero uses automatic allocation.");
                ui.small("Streaming budget · 0 uses automatic allocation");
            });
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Presentation");
            field(ui, "Display mode", |ui| {
                choice(
                    ui,
                    "display",
                    &mut g.display,
                    &[
                        (Display::Windowed, "Windowed"),
                        (Display::Borderless, "Borderless"),
                        (Display::Fullscreen, "Fullscreen"),
                    ],
                )
            });
            field(ui, "Frame generation", |ui| {
                choice(
                    ui,
                    "generation",
                    &mut g.generation,
                    &[
                        (FrameGeneration::Off, "Off"),
                        (
                            FrameGeneration::XeSS,
                            "Intel XeSS 2× · Recommended for RDNA2",
                        ),
                        (FrameGeneration::Fsr, "AMD FSR 2×"),
                    ],
                )
            });
            field(ui, "Rendered FPS limit", |ui| {
                let key = ui.id().with("custom-cap");
                let mut custom = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false)
                    || !config::FRAME_LIMITS.contains(&g.fps_cap);
                if g.fps_cap == 0 {
                    custom = false;
                }
                egui::ComboBox::from_id_salt("render-fps-limit")
                    .selected_text(if custom {
                        "Custom".to_owned()
                    } else {
                        g.limit_label()
                    })
                    .show_ui(ui, |ui| {
                        for &fps in config::FRAME_LIMITS {
                            let name = if fps == 0 {
                                "Uncapped".into()
                            } else {
                                format!("{fps} FPS")
                            };
                            if ui
                                .selectable_label(!custom && g.fps_cap == fps, name)
                                .clicked()
                            {
                                g.fps_cap = fps;
                                custom = false;
                            }
                        }
                        if ui.selectable_label(custom, "Custom").clicked() {
                            custom = true;
                            if g.fps_cap == 0 {
                                g.fps_cap = 75;
                            }
                        }
                    });
                if custom {
                    ui.add(
                        egui::DragValue::new(&mut g.fps_cap)
                            .range(1..=500)
                            .suffix(" FPS"),
                    );
                }
                ui.data_mut(|d| d.insert_temp(key, custom));
            });
            ui.small("The limit applies before frame generation. Both backends support 2× on the RX 6900 XT.");
            ui.checkbox(&mut g.hdr, "HDR when enabled in Windows");
            ui.checkbox(&mut g.overlay, "Show runtime performance overlay");
        });
    }

    fn lab_page(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.heading("Benchmark profiles");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_name).hint_text("Profile name"),
                );
                let name = self.profile_name.trim();
                if ui
                    .add_enabled(
                        !name.is_empty() && name.len() <= 64 && !name.chars().any(char::is_control),
                        egui::Button::new(if self.config.profiles.contains_key(name) {
                            "Update profile"
                        } else {
                            "Save profile"
                        }),
                    )
                    .clicked()
                {
                    match config::parse_overrides(&self.config.overrides) {
                        Ok(_) => {
                            self.config.profiles.insert(
                                name.to_owned(),
                                config::Profile {
                                    graphics: self.config.graphics.clone(),
                                    experiment: self.config.experiment,
                                    overrides: self.config.overrides.clone(),
                                    dred: self.config.dred,
                                },
                            );
                            if let Err(error) = self.save() {
                                self.error(error);
                            } else {
                                self.message("Benchmark profile saved");
                            }
                        }
                        Err(error) => self.error(error),
                    }
                }
                let mut selected = None;
                egui::ComboBox::from_id_salt("saved-profiles")
                    .selected_text("Load profile")
                    .show_ui(ui, |ui| {
                        for name in self.config.profiles.keys() {
                            if ui.selectable_label(false, name).clicked() {
                                selected = Some(name.clone());
                            }
                        }
                    });
                if let Some(name) = selected
                    && let Some(profile) = self.config.profiles.get(&name)
                {
                    self.config.graphics = profile.graphics.clone();
                    self.config.experiment = profile.experiment;
                    self.config.overrides = profile.overrides.clone();
                    self.config.dred = profile.dred;
                    self.profile_name = name;
                }
            });
            ui.separator();
            for mode in [
                Experiment::ShaderReference,
                Experiment::HazardIndex,
                Experiment::VBufferWithoutCounters,
                Experiment::NativeIntegerLowering,
            ] {
                ui.radio_value(&mut self.config.experiment, mode, mode.label());
            }
            ui.small("Shader C uses a separate shader cache. Initial compilation may take several minutes.");
            ui.label(
                RichText::new(
                    "For an A/B, use the same build, warmed save, route and graphics settings.",
                )
                .color(MUTED),
            );
        });
    }

    fn advanced(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label("Advanced runtime variables");
            ui.add_sized(
                [ui.available_width(), 145.0],
                egui::TextEdit::multiline(&mut self.config.overrides)
                    .code_editor()
                    .hint_text("LARP_HOST_MAX_WAVE=32"),
            );
            if let Err(error) = config::parse_overrides(&self.config.overrides) {
                ui.colored_label(AMBER, error.to_string());
            }
            ui.label(RichText::new("Supported variables include wave width, copy barriers, heap options and shader cache diagnostics.").color(MUTED));
        });
    }

    fn builds_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh builds").clicked() {
                self.refresh_builds();
                self.inspect(ui.ctx());
            }
        });
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.heading("Available runtimes");
            let mut selected = None;
            if self.builds.is_empty() {
                ui.label("No local runtimes detected");
            }
            for build in &self.builds {
                if ui
                    .selectable_label(
                        self.config.build.as_ref() == Some(&build.path),
                        &build.label,
                    )
                    .clicked()
                {
                    selected = Some(build.path.clone());
                }
                ui.label(
                    RichText::new(build.path.display().to_string())
                        .small()
                        .color(MUTED),
                );
                ui.add_space(5.0);
            }
            if let Some(path) = selected {
                self.config.build = Some(path);
                self.inspect(ui.ctx());
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Selected executable");
            if let Some(version) = self.version() {
                ui.label(version);
            }
            if let Some(details) = &self.inspection
                && details.build == self.config.build
                && let Some(hash) = &details.hash
            {
                ui.label(RichText::new(hash).monospace().size(11.5).color(MUTED));
                if ui.small_button("Copy SHA-256").clicked() {
                    ui.ctx().copy_text(hash.clone());
                }
            }
            if ui
                .add_enabled(
                    self.pending.is_none() && self.config.build.is_some(),
                    egui::Button::new("Read runtime version"),
                )
                .clicked()
                && let Some(path) = self.config.build.clone()
            {
                self.run(ui.ctx(), "Reading runtime version", move || {
                    let version = runtime::read_version(&path)?;
                    Ok(JobResult::Version(path, version))
                });
            }
        });
    }

    fn setup_page(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.heading("Game directory");
            path_text(ui, self.config.game.as_deref());
            ui.horizontal_wrapped(|ui| {
                let folder = ui.button("Choose game folder").clicked();
                let file = ui.button("Choose game executable").clicked();
                if folder || file {
                    let dialog = rfd::FileDialog::new();
                    let chosen = if folder {
                        dialog.pick_folder()
                    } else {
                        dialog
                            .add_filter("Windows executable", &["exe"])
                            .pick_file()
                    };
                    if let Some(path) = chosen {
                        match runtime::game_executable(&path) {
                            Ok(_) => {
                                self.config.game = Some(path);
                                self.inspect(ui.ctx());
                            }
                            Err(error) => self.error(error),
                        }
                    }
                }
            });
            if let Some(status) = self
                .inspection
                .as_ref()
                .filter(|status| status.game == self.config.game)
                .and_then(|status| status.title.as_ref())
            {
                ui.label(RichText::new(status).color(MUTED));
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Runtime components");
            if ui
                .checkbox(
                    &mut self.config.use_windows_d3d12,
                    "Use Windows D3D12 compatibility mode",
                )
                .changed()
            {
                self.inspect(ui.ctx());
            }
            ui.label(RichText::new("Play prepares the pinned Agility SDK beside the selected runtime when needed. SDK downloads only start here.").color(MUTED));
            ui.add_space(4.0);
            for (index, sdk) in runtime::SDK_LIST.into_iter().enumerate() {
                ui.separator();
                ui.label(RichText::new(sdk.label()).strong());
                if let Some(inspection) = &self.inspection {
                    match &inspection.sdks[index] {
                        Ok(path) => {
                            ui.label(RichText::new(path).small().color(GREEN));
                        }
                        Err(error) => {
                            ui.label(RichText::new(error).small().color(AMBER));
                        }
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Choose verified folder").clicked() && let Some(path) = rfd::FileDialog::new().pick_folder() {
                        match runtime::verify_sdk(sdk, &path) {
                            Ok(()) => { sdk.set(&mut self.config, Some(path)); self.inspect(ui.ctx()); }
                            Err(error) => self.error(error),
                        }
                    }
                    if sdk.explicit(&self.config).is_some() && ui.small_button("Use automatic detection").clicked() {
                        sdk.set(&mut self.config, None);
                        self.inspect(ui.ctx());
                    }
                    if sdk!=Sdk::XeSS {
                        let label = if sdk == Sdk::Agility { "Download from Microsoft" } else { "Download from AMD" };
                        if ui.add_enabled(self.pending.is_none() && self.config.build.is_some(), egui::Button::new(label))
                            .on_hover_text("Runs the selected runtime's checksum-verified installer into the configured SDK store").clicked() {
                            let settings = self.config.clone();
                            self.run(ui.ctx(), "Installing a verified SDK", move || Ok(JobResult::Setup(sdk, runtime::install(sdk, &settings)?)));
                        }
                    }
                });
                if sdk == Sdk::XeSS {
                    ui.label(RichText::new("Choose bin from Intel XeSS SDK 3.0.2. Frame generation requires verified libxess_fg.dll and libxell.dll.").color(MUTED));
                }
            }
            if ui.button("Recheck components").clicked() {
                self.inspect(ui.ctx());
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("System memory and cache");
            ui.label(format!(
                "Commit limit {} · {} available",
                platform::gib(self.hardware.commit_limit),
                platform::gib(self.hardware.commit_available)
            ));
            ui.label(format!(
                "Physical RAM available {}",
                platform::gib(self.hardware.ram_available)
            ));
            ui.label(format!(
                "Shader cache folder {}",
                if self.config.cache.is_dir() {
                    "exists"
                } else {
                    "will be created on launch"
                }
            ));
            if ui.button("Refresh hardware information").clicked() {
                self.hardware = platform::hardware();
            }
            if ui
                .add_enabled(
                    self.pending.is_none(),
                    egui::Button::new("Check Windows D3D12 capabilities"),
                )
                .clicked()
            {
                self.run(ui.ctx(), "Checking hardware capabilities", || {
                    Ok(JobResult::Message(platform::gpu_capabilities()?))
                });
            }
        });
    }

    fn benchmarks_page(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.heading("PresentMon");
            ui.label("Use the configured key in the game to start or stop recording. Options take effect on the next launch.");
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Label::new("In-game hotkey"));
                choice(
                    ui,
                    "capture-key",
                    &mut self.config.capture_key,
                    &[(9, "F9"), (11, "F11"), (13, "F13"), (14, "F14")],
                );
                let seconds = &mut self.config.capture_seconds;
                let durations = [
                    (0, "Manual"),
                    (30, "30 s"),
                    (60, "60 s"),
                    (90, "90 s"),
                    (120, "120 s"),
                    (180, "180 s"),
                    (300, "300 s"),
                ];
                self.capture_custom |= !durations.iter().any(|(n, _)| n == seconds);
                egui::ComboBox::from_id_salt("capture-duration")
                    .selected_text(if self.capture_custom {
                        "Custom".into()
                    } else if *seconds == 0 {
                        "Manual".into()
                    } else {
                        format!("{seconds} s")
                    })
                    .show_ui(ui, |ui| {
                        for (value, label) in durations {
                            if ui
                                .selectable_label(!self.capture_custom && *seconds == value, label)
                                .clicked()
                            {
                                *seconds = value;
                                self.capture_custom = false;
                            }
                        }
                        if ui.selectable_label(self.capture_custom, "Custom").clicked() {
                            self.capture_custom = true;
                            if *seconds == 0 {
                                *seconds = 120;
                            }
                        }
                    });
                if self.capture_custom {
                    ui.add(egui::DragValue::new(seconds).range(5..=3600).suffix(" s"));
                }
                let can_capture = self.child.is_some()
                    && self.config.session.is_some()
                    && self.pending.is_none()
                    && self.config.capture_seconds != 0;
                if ui
                    .add_enabled(can_capture, egui::Button::new("Capture current session"))
                    .clicked()
                    && let (Some(child), Some(session)) = (&self.child, &self.config.session)
                {
                    let (settings, pid, seconds, session) = (
                        self.config.clone(),
                        child.id(),
                        self.config.capture_seconds.clamp(5, 3600),
                        session.clone(),
                    );
                    self.run(ui.ctx(), "Recording PresentMon", move || {
                        Ok(JobResult::Bench(bench::capture(
                            &settings, pid, seconds, &session,
                        )?))
                    });
                }
                if ui
                    .add_enabled(
                        self.pending.is_none(),
                        egui::Button::new("Import PresentMon CSV"),
                    )
                    .clicked()
                    && let Some(file) = rfd::FileDialog::new()
                        .add_filter("PresentMon CSV", &["csv"])
                        .pick_file()
                {
                    let settings = self.config.clone();
                    self.run(ui.ctx(), "Analyzing capture", move || {
                        let title = file
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let report = bench::summarize(&file, title, None)?;
                        bench::store(&settings, &report)?;
                        Ok(JobResult::Bench(report))
                    });
                }
            });
            if self.child.is_none() {
                ui.label(
                    RichText::new("Start a session through Play to enable PID-targeted capture.")
                        .color(MUTED),
                );
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("History and comparison");
            if self.reports.is_empty() {
                ui.label("No captures recorded or imported yet");
                return;
            }
            egui::ComboBox::from_id_salt("bench-select")
                .selected_text(&self.reports[self.benchmark].label)
                .show_ui(ui, |ui| {
                    for (index, report) in self.reports.iter().enumerate() {
                        ui.selectable_value(&mut self.benchmark, index, &report.label);
                    }
                });
            let selected = &self.reports[self.benchmark];
            if ui.button("Export selected report").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("JSON report", &["json"])
                    .add_filter("CSV summary", &["csv"])
                    .set_file_name("RDNA-benchmark.json")
                    .save_file()
            {
                match bench::export(selected, &path, &self.config) {
                    Ok(()) => self.notice = Some((format!("Exported {}", path.display()), false)),
                    Err(error) => self.notice = Some((format!("{error:#}"), true)),
                }
            }
            report(ui, selected);
            plot(ui, &selected.samples, "Peak frame time", "ms");
            if !selected.rates.is_empty() {
                plot(ui, &selected.rates, "Average FPS", "FPS");
            }
            egui::ComboBox::from_id_salt("bench-compare")
                .selected_text(
                    self.comparison
                        .and_then(|i| self.reports.get(i))
                        .map_or("Compare with another capture", |r| r.label.as_str()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.comparison, None, "No comparison");
                    for (index, report) in self.reports.iter().enumerate() {
                        if index != self.benchmark {
                            ui.selectable_value(&mut self.comparison, Some(index), &report.label);
                        }
                    }
                });
            if let Some(other) = self
                .comparison
                .filter(|i| *i != self.benchmark)
                .and_then(|i| self.reports.get(i))
            {
                report(ui, other);
                if selected.context == other.context {
                    ui.label(format!(
                        "Selected minus comparison · {:+.2} FPS · {:+.2} ms p99",
                        selected.cadence.fps - other.cadence.fps,
                        selected.cadence.p99 - other.cadence.p99
                    ));
                } else {
                    ui.colored_label(
                        AMBER,
                        "These captures describe different presentation modes.",
                    );
                }
            }
        });
    }

    fn diagnostics_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh logs").clicked() {
                self.refresh_logs();
                self.refresh_crash();
            }
            if ui.button("Open log folder").clicked() {
                if let Err(error) = platform::open_folder(&self.config.lab.join("logs")) {
                    self.error(error);
                }
            }
            if ui.button("Open capture folder").clicked() {
                if let Err(error) = platform::open_folder(&self.config.lab.join("captures")) {
                    self.error(error);
                }
            }
            if ui
                .add_enabled(
                    self.pending.is_none() && self.config.build.is_some(),
                    egui::Button::new("Export diagnostics locally"),
                )
                .clicked()
            {
                let settings = self.config.clone();
                self.run(ui.ctx(), "Exporting diagnostics", move || {
                    Ok(JobResult::Message(runtime::export_diagnostics(&settings)?))
                });
            }
        });
        if let (Some(crash), Some(session)) = (&self.crash, &self.config.session) {
            let mut selected_log = None;
            card(ui, |ui| {
                ui.heading(&crash.headline);
                ui.label(crash.action);
                for frame in &crash.stack {
                    ui.monospace(frame);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Show session log").clicked() {
                        selected_log = Some(runtime::session_log(session));
                    }
                    if let Some(report) = &crash.report
                        && ui.button("Show crash report").clicked()
                    {
                        selected_log = Some(report.clone());
                    }
                    if let Some(manifest) = &session.launch_manifest
                        && ui.button("Show recorded launch").clicked()
                    {
                        selected_log = Some(manifest.clone());
                    }
                });
            });
            if let Some(log) = selected_log {
                self.log = Some(log);
                self.refresh_logs();
            }
        }
        ui.add_space(10.0);
        card(ui, |ui| {
            ui.heading("Launch preview");
            if ui.button("Build command preview").clicked() {
                match runtime::prepared_plan(&self.config).and_then(|plan| plan.describe()) {
                    Ok(preview) => self.preview = preview,
                    Err(error) => self.error(error),
                }
            }
            if !self.preview.is_empty() {
                ui.add(
                    egui::TextEdit::multiline(&mut self.preview.as_str())
                        .code_editor()
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
            }
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Runtime and crash logs");
            let current = self
                .log
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Select a log".into());
            let mut active = self.log.clone();
            egui::ComboBox::from_id_salt("log-select")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for log in &self.logs {
                        ui.selectable_value(
                            &mut active,
                            Some(log.clone()),
                            log.file_name().unwrap_or_default().to_string_lossy(),
                        );
                    }
                });
            if active != self.log {
                self.log = active;
                self.refresh_logs();
            }
            if self.log.is_some() {
                if ui.button("Copy shown text").clicked() {
                    ui.ctx().copy_text(self.log_text.clone());
                }
                egui::ScrollArea::both()
                    .id_salt("log-output")
                    .max_height(380.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.log_text.as_str())
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(16),
                        );
                    });
            } else {
                ui.label("No local session or crash logs found");
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        self.cache_section(ui);
        ui.add_space(16.0);
        card(ui, |ui| {
            ui.heading("Workspace paths");
            folder_row(ui, "Project", &mut self.config.project);
            folder_row(ui, "Lab", &mut self.config.lab);
            folder_row(ui, "Runtime data", &mut self.config.data);
            folder_row(ui, "Shader cache", &mut self.config.cache);
            folder_row(ui, "SDK store", &mut self.config.sdk_store);
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Title startup");
            ui.checkbox(&mut self.config.skip_title_intro, "Skip the title intro");
        });
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.heading("Diagnostics and benchmarking");
            field(ui, "Logging filter", |ui| {
                ui.text_edit_singleline(&mut self.config.log_filter);
            });
            ui.checkbox(&mut self.config.dred, "Enable DRED for the next launch");
            path_text(ui, self.config.presentmon.as_deref());
            if ui.button("Choose trusted PresentMon executable").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Windows executable", &["exe"])
                    .pick_file()
            {
                self.config.presentmon = Some(path);
            }
        });
    }
}

impl Launcher {
    fn draw(&mut self, ui: &mut egui::Ui) {
        self.tick(ui.ctx());
        let compact = ui.available_width() < 950.0;
        let rail_width = if compact { 156.0 } else { 196.0 };
        let inset = if compact { 18 } else { 28 };
        egui::Panel::left("navigation")
            .exact_size(rail_width)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(RAIL)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show_inside(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BASE)
                    .inner_margin(egui::Margin::same(inset)),
            )
            .show_inside(ui, |ui| {
                if ui.input(|input| input.viewport().close_requested())
                    && (self.pending.is_some() || self.preparation.is_some())
                {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.notice = Some((
                        "Wait for the current launcher operation to finish.".into(),
                        false,
                    ));
                }
                ui.horizontal(|ui| {
                    ui.heading(self.page.label());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                self.saved != self.config && self.can_overwrite_config,
                                egui::Button::new("Save settings"),
                            )
                            .clicked()
                        {
                            match self.save() {
                                Ok(()) => self.message("Settings saved"),
                                Err(error) => self.error(error),
                            }
                        }
                    });
                });
                ui.label(RichText::new(self.page.detail()).color(MUTED));
                if self.pending.is_some() {
                    ui.label(RichText::new(&self.task).color(AMBER));
                }
                if let Some((notice, error)) = &self.notice {
                    ui.colored_label(if *error { BRIGHT_RED } else { GREEN }, notice);
                }
                ui.add_space(15.0);
                egui::ScrollArea::vertical()
                    .id_salt(self.page.label())
                    .show(ui, |ui| match self.page {
                        Page::Play => self.play_page(ui),
                        Page::Graphics => self.graphics_page(ui),
                        Page::Controls => self.controls_page(ui),
                        Page::Benchmarks => {
                            self.benchmarks_page(ui);
                            if self.config.developer {
                                ui.collapsing(
                                    "Developer · RDNA experiments and A/B profiles",
                                    |ui| self.lab_page(ui),
                                );
                            }
                        }
                        Page::Saves => self.saves_page(ui),
                        Page::Settings => self.preferences(ui),
                    });
            });
    }
}

impl eframe::App for Launcher {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.config != self.saved && self.can_overwrite_config {
            let _ = self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_pages_render_at_minimum_and_wide_dimensions_without_a_desktop() {
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut launcher = Launcher::model(Settings::default(), Hardware::default());
        for (width, upscaler) in [
            (760.0, Upscaler::Fsr),
            (1160.0, Upscaler::Fsr),
            (1160.0, Upscaler::Native),
            (760.0, Upscaler::Native),
        ] {
            launcher.config.graphics.upscaler = upscaler;
            for page in Page::ALL {
                launcher.page = page;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.0),
                    )),
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| launcher.draw(ui));
                assert!(
                    !output.shapes.is_empty(),
                    "{} at width {width}",
                    page.label()
                );
            }
        }
    }
}

fn heading_family() -> egui::FontFamily {
    egui::FontFamily::Name("Inter Semibold".into())
}

fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/inter/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter Semibold".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/inter/Inter-SemiBold.ttf"
        ))),
    );
    let proportional = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    proportional.insert(0, "Inter".into());
    let mut heading = proportional.clone();
    heading.insert(0, "Inter Semibold".into());
    fonts.families.insert(heading_family(), heading);
    ctx.set_fonts(fonts);
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BASE;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = BASE;
    visuals.selection.bg_fill = Color32::from_rgb(125, 31, 49);
    visuals.selection.stroke.color = Color32::WHITE;
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(34, 37, 45);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(34, 37, 45);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(64, 42, 52);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(64, 42, 52);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(100, 91, 128));
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = 8.into();
    }
    visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    visuals.window_corner_radius = 16.into();
    visuals.menu_corner_radius = 10.into();
    visuals.widgets.active.bg_fill = RED;
    visuals.widgets.active.weak_bg_fill = RED;
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        style.animation_time = 0.13;
        style.spacing.button_padding = egui::vec2(13., 7.);
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(27.0, heading_family()),
        );
        style.spacing.interact_size.y = 30.;
        style.spacing.combo_width = 210.;
        style.spacing.slider_width = 185.;
        style.spacing.item_spacing = egui::vec2(9.0, 8.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    });
}

fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(PANEL)
        .corner_radius(16)
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        });
}

fn hero(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let layer = ui.painter().add(egui::Shape::Noop);
    let response = egui::Frame::new()
        .inner_margin(egui::Margin::same(22))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        })
        .response;
    let rect = response.rect;
    ui.painter().set(
        layer,
        egui::Shape::rect_filled(rect, 20, Color32::from_rgb(37, 30, 48)),
    );
    // A restrained horizontal highlight within the rounded surface.
    let inset = rect.shrink2(egui::vec2(20.0, 0.0));
    if inset.is_positive() {
        let mut mesh = egui::Mesh::default();
        for (pos, color) in [
            (inset.left_top(), Color32::TRANSPARENT),
            (
                inset.right_top(),
                Color32::from_rgba_unmultiplied(134, 83, 167, 47),
            ),
            (inset.right_bottom(), Color32::TRANSPARENT),
            (inset.left_bottom(), Color32::TRANSPARENT),
        ] {
            mesh.colored_vertex(pos, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        // Insert behind the content, above the base surface.
        let shapes = vec![
            egui::Shape::rect_filled(rect, 20, Color32::from_rgb(37, 30, 48)),
            egui::Shape::mesh(mesh),
        ];
        ui.painter().set(layer, egui::Shape::Vec(shapes));
    }
}

fn choice<T: Copy + PartialEq>(ui: &mut egui::Ui, id: &str, value: &mut T, options: &[(T, &str)]) {
    let label = options
        .iter()
        .find(|(option, _)| option == value)
        .map_or("", |(_, label)| *label);
    egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .show_ui(ui, |ui| {
            for &(option, label) in options {
                ui.selectable_value(value, option, label);
            }
        });
}

fn field(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(label).strong());
    control(ui);
}

fn path_text(ui: &mut egui::Ui, path: Option<&Path>) {
    ui.label(
        RichText::new(
            path.map(|p| p.display().to_string())
                .unwrap_or_else(|| "Not selected".into()),
        )
        .color(MUTED),
    );
}

fn folder_row(ui: &mut egui::Ui, label: &str, path: &mut PathBuf) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).strong());
        if ui.small_button(format!("Choose {label}")).clicked()
            && let Some(value) = rfd::FileDialog::new().set_title(label).pick_folder()
        {
            *path = value;
        }
    });
    path_text(ui, Some(path));
}

fn report(ui: &mut egui::Ui, report: &Report) {
    ui.label(RichText::new(&report.context).color(MUTED));
    ui.label(
        RichText::new(format!(
            "{:.2} FPS  ·  1% {:.2}  ·  0.1% {:.2}",
            report.cadence.fps, report.cadence.low_1, report.cadence.low_01
        ))
        .strong(),
    );
    ui.label(format!(
        "p95 {:.2} ms  ·  p99 {:.2} ms  ·  {} intervals",
        report.cadence.p95, report.cadence.p99, report.cadence.frames
    ));
    if let Some(display) = &report.displayed {
        ui.label(format!(
            "Display cadence  ·  {:.2} FPS  ·  1% low {:.2}  ·  0.1% low {:.2}",
            display.fps, display.low_1, display.low_01
        ));
    }
    if let Some(native) = &report.application {
        ui.label(format!(
            "Application cadence  ·  {:.2} FPS  ·  1% low {:.2}  ·  0.1% low {:.2}",
            native.fps, native.low_1, native.low_01
        ));
    }
    if let Some(generated) = report.generated_shown {
        ui.label(format!("{generated} display events marked as generated"));
    }
    if report.cadence.seconds > 0.0 {
        ui.label(format!(
            "{:.1} s of measured intervals  ·  {:.1} ms peak  ·  {} over 50 ms  ·  {} over 100 ms",
            report.cadence.seconds,
            report.cadence.max_ms,
            report.cadence.spikes_50,
            report.cadence.spikes_100
        ));
    }
    if let Some(info) = &report.metadata {
        ui.collapsing("Capture details", |ui| {
            if let Some(seconds) = info.recorded_seconds {
                ui.label(format!("{seconds:.1} s recorded"));
            }
            ui.label(&info.version);
            ui.label(&info.cpu);
            ui.label(info.adapters.join(" · "));
            if let Some(session) = &info.session {
                ui.label(session.experiment.label());
                ui.label(session.console_log.display().to_string());
                if let Some(path) = &session.launch_manifest {
                    ui.label(path.display().to_string());
                }
            }
        });
    }
    if let Some(gpu) = report.mean_gpu_busy {
        ui.label(format!("Mean GPU busy · {gpu:.2} ms"));
    }
    if !report.types.is_empty() {
        ui.label(
            report
                .types
                .iter()
                .map(|(name, count)| format!("{name} {count}"))
                .collect::<Vec<_>>()
                .join(" · "),
        );
    }
}

fn plot(ui: &mut egui::Ui, data: &[f32], label: &str, unit: &str) {
    if data.len() < 2 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 126.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6, BASE);
    let bounds = rect.shrink(8.0);
    let maximum = data.iter().copied().fold(0.0, f32::max).max(16.7);
    for fraction in [0.25, 0.5, 0.75] {
        let y = bounds.bottom() - fraction * bounds.height();
        painter.hline(bounds.x_range(), y, egui::Stroke::new(1.0_f32, LINE));
    }
    let points = data
        .iter()
        .enumerate()
        .map(|(index, value)| {
            egui::pos2(
                bounds.left() + bounds.width() * index as f32 / (data.len() - 1) as f32,
                bounds.bottom() - bounds.height() * value / maximum,
            )
        })
        .collect::<Vec<_>>();
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(1.5_f32, BRIGHT_RED),
    ));
    ui.small(format!(
        "{label} by sample group · scale 0–{maximum:.1} {unit}"
    ));
}

fn hardware_defaults(hw: &Hardware) -> config::Graphics {
    let mut g = config::Graphics::default();
    let vram = hw.adapters.iter().map(|a| a.dedicated).max().unwrap_or(0);
    if vram > 0 && vram < 12 * 1024 * 1024 * 1024 {
        g.output = "1920x1080".into();
        if vram <= 8 * 1024 * 1024 * 1024 {
            g.console = Console::SeriesS;
        }
    }
    g
}
