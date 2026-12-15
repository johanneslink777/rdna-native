use super::*;
use anyhow::{Context, bail};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;

const FOLDERS: [&str; 2] = ["shaders", "pipelines"];
const REPARSE: u32 = 0x400;
const TIME_LIMIT: Duration = Duration::from_secs(20 * 60);

pub(super) struct Job {
    child: Child,
    session: config::Session,
    settings: Settings,
    started: Instant,
    last_read: Instant,
    progress: Progress,
    after_play: bool,
}

#[derive(Default)]
struct Progress {
    stage: String,
    done: bool,
    incomplete: bool,
    failure: Option<String>,
}

impl Progress {
    fn update(&mut self, log: &str) {
        for line in log.lines() {
            if let Some((_, stats)) = line.split_once("RDNA cache progress ") {
                self.stage = stats.to_owned();
            } else if line.contains("pipelines: those of the title's creations") {
                self.stage = "Loading the known pipeline catalog".into();
            } else if line.contains("finishing preload") {
                self.stage = "Flushing cache entries".into();
                self.incomplete |= line.contains("stalled");
            }
            if line.contains("pipelines: preload done, leaving") {
                self.done = true;
            }
            if line.contains(" ERROR ") || line.contains(" shader translation failed") {
                self.failure = Some(line.chars().take(360).collect());
            }
        }
    }
}

pub(super) struct Status {
    pub message: String,
    pub size: u64,
    pub files: u64,
    pub prepared: Option<String>,
    root: PathBuf,
}

fn path(settings: &Settings) -> Result<PathBuf> {
    let path = &settings.cache;
    if !path.is_absolute() || path.parent().is_none() {
        bail!("Choose a dedicated absolute cache folder");
    }
    crate::platform::outside(path, &settings.project, "Shader cache")?;
    crate::platform::outside(path, &settings.data, "Shader cache")?;
    if let Some(game) = &settings.game {
        let root = if game.is_file() {
            game.parent().unwrap_or(game)
        } else {
            game
        };
        crate::platform::outside(path, root, "Shader cache")?;
    }
    Ok(path.clone())
}

fn measure(path: &Path) -> Result<(u64, u64)> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((0, 0)),
        Err(error) => return Err(error.into()),
    };
    if meta.file_attributes() & REPARSE != 0 {
        bail!("Cache links and junctions are excluded from this operation");
    }
    if meta.is_file() {
        return Ok((u64::from(meta.len() != 0), meta.len()));
    }
    let mut count = 0u64;
    let mut bytes = 0u64;
    for entry in fs::read_dir(path)? {
        let (files, size) = measure(&entry?.path())?;
        count += files;
        bytes += size;
    }
    Ok((count, bytes))
}

pub(super) fn empty(settings: &Settings) -> Result<bool> {
    // Checking for either cache is enough for the opt-in cold-start action.
    let root = path(settings)?;
    for folder in FOLDERS {
        match fs::read_dir(root.join(folder)) {
            Ok(mut entries) => {
                if entries.next().transpose()?.is_some() {
                    return Ok(false);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(true)
}

fn inspect(settings: &Settings) -> Result<Status> {
    let root = path(settings)?;
    let mut files = 0;
    let mut size = 0;
    for folder in FOLDERS {
        let (n, bytes) = measure(&root.join(folder))?;
        files += n;
        size += bytes;
    }
    let prepared = fs::read_to_string(root.join("rdna-last-preparation.txt")).ok();
    let message = if files == 0 { "Cache is empty" } else {
        "Cache found. The runtime checks translation keys, adapter and driver when it opens entries."
    }.into();
    Ok(Status {
        message,
        size,
        files,
        prepared,
        root,
    })
}

fn clear(settings: &Settings) -> Result<Status> {
    crate::saves::require_runtime_idle("clearing the cache")?;
    let root = path(settings)?;
    if !root.exists() {
        return inspect(settings);
    }
    // Move only owned cache folders within their parent. Keeping the old
    // folder allows recovery after a mistaken clear and avoids partial deletes.
    let archived = root.join(format!("previous-shader-cache-{}", platform::unique_id()));
    let mut move_items = Vec::new();
    for name in FOLDERS.into_iter().chain(["rdna-last-preparation.txt"]) {
        let from = root.join(name);
        match fs::symlink_metadata(&from) {
            Ok(meta) if meta.file_attributes() & REPARSE == 0 => {
                move_items.push((from, archived.join(name)))
            }
            Ok(_) => bail!("A cache folder is a link or junction"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    if move_items.is_empty() {
        return inspect(settings);
    }
    fs::create_dir(&archived)?;
    for (index, (from, to)) in move_items.iter().enumerate() {
        if let Err(error) = fs::rename(from, to) {
            for (original, moved) in move_items[..index].iter().rev() {
                if let Err(restore) = fs::rename(moved, original) {
                    bail!(
                        "Cache move failed ({error}). Some entries remain in {} ({restore})",
                        archived.display()
                    );
                }
            }
            return Err(error).context("Could not move the active cache");
        }
    }
    let mut status = inspect(settings)?;
    status.message = format!(
        "Active cache cleared. Previous files are at {}",
        archived.display()
    );
    Ok(status)
}

pub(super) fn start(settings: Settings, verify: bool, after_play: bool) -> Result<Job> {
    path(&settings)?;
    crate::saves::require_runtime_idle("preparing the cache")?;
    let (child, session) = runtime::launch(&settings, Some(verify))?;
    Ok(Job {
        child,
        session,
        settings,
        started: Instant::now(),
        last_read: Instant::now() - Duration::from_secs(1),
        progress: Progress::default(),
        after_play,
    })
}

fn update(job: &mut Job) {
    let read = || -> Result<String> {
        let mut file = fs::File::open(&job.session.console_log)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(65536)))?;
        let mut buffer = Vec::new();
        file.take(65536).read_to_end(&mut buffer)?;
        Ok(String::from_utf8_lossy(&buffer).into_owned())
    };
    if let Ok(log) = read() {
        job.progress.update(&log);
    }
}

impl Launcher {
    pub(super) fn refresh_cache_status(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() || self.preparation.is_some() {
            return;
        }
        let settings = self.config.clone();
        self.run(ctx, "Reading cache", move || {
            Ok(JobResult::Cache(inspect(&settings)?))
        });
    }

    pub(super) fn poll_preparation(&mut self, ctx: &egui::Context) {
        let Some(job) = self.preparation.as_mut() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_secs(1));
        if job.last_read.elapsed() < Duration::from_secs(1) {
            return;
        }
        job.last_read = Instant::now();
        update(job);
        match job.child.try_wait() {
            Ok(Some(exit)) => {
                let job = self.preparation.take().unwrap();
                self.log = Some(job.session.console_log.clone());
                if !exit.success()
                    || !job.progress.done
                    || job.progress.incomplete
                    || job.progress.failure.is_some()
                {
                    self.error(anyhow::anyhow!(
                        "Preparation did not finish. {}",
                        job.progress.failure.unwrap_or_else(|| format!(
                            "{exit} · {}",
                            job.session.console_log.display()
                        ))
                    ));
                    return;
                }
                let seconds = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let stamp = format!("{seconds}");
                if let Err(error) =
                    fs::write(job.settings.cache.join("rdna-last-preparation.txt"), stamp)
                {
                    self.error(error.into());
                    return;
                }
                self.message("Preparation completed and the cache was flushed");
                self.run(
                    ctx,
                    if job.after_play {
                        "Starting runtime"
                    } else {
                        "Reading cache"
                    },
                    move || {
                        if job.after_play {
                            let (child, session) = runtime::play(&job.settings)?;
                            Ok(JobResult::Play(child, session))
                        } else {
                            let mut status = inspect(&job.settings)?;
                            status.message = "Known pipeline preparation completed".into();
                            Ok(JobResult::Cache(status))
                        }
                    },
                );
            }
            Ok(None) if job.started.elapsed() >= TIME_LIMIT => {
                if let Err(error) = job.child.kill().and_then(|_| job.child.wait().map(|_| ())) {
                    self.error(error.into());
                    return;
                }
                self.preparation = None;
                self.error(anyhow::anyhow!(
                    "Shader preparation timed out after 20 minutes"
                ));
            }
            Ok(None) => {}
            Err(error) => self.error(error.into()),
        }
    }

    pub(super) fn cache_section(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.heading("Shader & Pipeline Cache");
            path_text(ui, Some(&self.config.cache));
            if let Some(status) = self
                .cache_status
                .as_ref()
                .filter(|s| s.root == self.config.cache)
            {
                ui.label(format!(
                    "{:.2} GiB  ·  {} files",
                    status.size as f64 / (1u64 << 30) as f64,
                    status.files
                ));
                ui.small(&status.message);
                if let Some(date) = &status.prepared {
                    ui.small(format!(
                        "Last completed preparation · {}",
                        crate::platform::local_time(date)
                    ));
                }
            }
            ui.small("Preparation initializes the title to warm known pipelines, then exits. New scenes can still require compilation.");
            ui.checkbox(
                &mut self.config.prepare_if_empty,
                "Prepare automatically before Play when the cache is empty",
            );
            if let Some(job) = &self.preparation {
                ui.label(format!(
                    "{}  ·  {} s elapsed",
                    if job.progress.stage.is_empty() {
                        "Initializing the title"
                    } else {
                        &job.progress.stage
                    },
                    job.started.elapsed().as_secs()
                ));
                if let Some(error) = &job.progress.failure {
                    ui.colored_label(AMBER, error);
                }
                if ui.button("Cancel preparation").clicked() {
                    let result = self
                        .preparation
                        .as_mut()
                        .unwrap()
                        .child
                        .kill()
                        .and_then(|_| self.preparation.as_mut().unwrap().child.wait());
                    match result {
                        Ok(_) => {
                            self.preparation = None;
                            self.message(
                                "Preparation cancelled. Completed cache entries were kept.",
                            );
                        }
                        Err(error) => self.error(error.into()),
                    }
                }
                return;
            }
            let idle = self.child.is_none() && self.pending.is_none();
            ui.horizontal_wrapped(|ui| {
                for (title, verify) in [
                    ("Prepare shaders and pipelines", false),
                    ("Verify existing cache", true),
                ] {
                    if ui.add_enabled(idle, egui::Button::new(title)).clicked() {
                        let settings = self.config.clone();
                        self.run(ui.ctx(), "Starting preparation mode", move || {
                            Ok(JobResult::Preparation(start(settings, verify, false)?))
                        });
                    }
                }
                if ui
                    .add_enabled(
                        self.pending.is_none(),
                        egui::Button::new("Check cache size"),
                    )
                    .clicked()
                {
                    self.refresh_cache_status(ui.ctx());
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Clear cache…"))
                    .clicked()
                {
                    self.clear_cache = true;
                }
            });
            if self.clear_cache {
                ui.label("The active cache will move to a recovery folder on the same drive.");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(idle, egui::Button::new("Confirm clear"))
                        .clicked()
                    {
                        self.clear_cache = false;
                        let settings = self.config.clone();
                        self.run(ui.ctx(), "Clearing active cache", move || {
                            Ok(JobResult::Cache(clear(&settings)?))
                        });
                    }
                    if ui.button("Cancel").clicked() {
                        self.clear_cache = false;
                    }
                });
            }
        });
    }
}
