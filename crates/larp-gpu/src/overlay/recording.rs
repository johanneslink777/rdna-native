//! Player-initiated PresentMon capture. The worker owns the trace session
//! and all process and file I/O. The window callback only sends a toggle.
use super::{Band, Panel, Row, Span, Tone};
use std::fs::{File, OpenOptions};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RED_RGB: [u8; 3] = [255, 91, 113];
const RED: Tone = Tone::Rgb(RED_RGB);
const TICK: Duration = Duration::from_millis(200);
static WORKER: OnceLock<Option<Worker>> = OnceLock::new();
static CONFIG: OnceLock<Option<(usize, Settings)>> = OnceLock::new();

enum Request {
    Toggle,
    Finish(mpsc::SyncSender<()>),
}

struct Worker {
    requests: mpsc::SyncSender<Request>,
}

#[derive(Clone)]
struct Settings {
    executable: PathBuf,
    output: PathBuf,
    session: String,
    seconds: u32,
}

fn settings() -> Option<(usize, Settings)> {
    let executable = PathBuf::from(std::env::var_os("LARP_CAPTURE_PRESENTMON")?);
    let output = PathBuf::from(std::env::var_os("LARP_CAPTURE_OUTPUT")?);
    let session = std::env::var("LARP_CAPTURE_SESSION").ok()?;
    if !executable.is_absolute()
        || !output.is_absolute()
        || session.is_empty()
        || session.len() > 80
        || !session.bytes().all(|c| c.is_ascii_digit() || c == b'-')
    {
        return None;
    }
    let key = std::env::var("LARP_CAPTURE_KEY").ok()?.parse().ok()?;
    if !matches!(key, 0x78 | 0x7a | 0x7c | 0x7d) {
        return None;
    }
    let seconds: u32 = std::env::var("LARP_CAPTURE_SECONDS").ok()?.parse().ok()?;
    if seconds > 3600 {
        return None;
    }
    Some((
        key,
        Settings {
            executable,
            output,
            session,
            seconds,
        },
    ))
}

pub fn key_down(key: usize) -> bool {
    let Some((_, settings)) = CONFIG
        .get_or_init(settings)
        .as_ref()
        .filter(|(configured, _)| *configured == key)
    else {
        return false;
    };
    let worker = WORKER.get_or_init(|| {
        let (send, receive) = mpsc::sync_channel(2);
        let settings = settings.clone();
        std::thread::Builder::new()
            .name("PresentMon control".into())
            .spawn(move || supervise(settings, receive))
            .ok()?;
        Some(Worker { requests: send })
    });
    if let Some(worker) = worker {
        let _ = worker.requests.try_send(Request::Toggle);
    } else {
        notice(
            "PRESENTMON",
            "Could not start recording worker".into(),
            RED,
            None,
        );
    }
    true
}

/// Flush a final capture on orderly title exit. A stuck recorder cannot hold
/// the game's shutdown indefinitely.
pub fn finish_on_exit() {
    let Some(Some(worker)) = WORKER.get() else {
        return;
    };
    let (ready, done) = mpsc::sync_channel(1);
    if worker.requests.try_send(Request::Finish(ready)).is_ok() {
        let _ = done.recv_timeout(Duration::from_secs(2));
    }
}

struct Capture {
    child: Child,
    trace: String,
    csv: PathBuf,
    log: PathBuf,
    start: Instant,
    stop: Option<Instant>,
    stop_process: Option<Child>,
    shown: u64,
}

fn command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command.creation_flags(0x0800_0000).stdin(Stdio::null());
    command
}

fn start(settings: &Settings) -> std::io::Result<Capture> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let stem = format!(
        "rdna-hotkey-{}-{}-{stamp}",
        settings.session,
        std::process::id()
    );
    let trace = format!("RDNA-{}-{stamp}", std::process::id());
    let csv = settings.output.join(format!("{stem}.csv"));
    let log = csv.with_extension("capture.log");
    let writer = OpenOptions::new().write(true).create_new(true).open(&log)?;
    let mut process = command(&settings.executable);
    process
        .args([
            "--process_id",
            &std::process::id().to_string(),
            "--terminate_on_proc_exit",
            "--no_track_input",
            "--no_console_stats",
            "--track_frame_type",
            "--session_name",
            &trace,
            "--output_file",
        ])
        .arg(&csv)
        .stdout(writer.try_clone()?)
        .stderr(writer);
    if settings.seconds != 0 {
        process.args([
            "--timed",
            &settings.seconds.to_string(),
            "--terminate_after_timed",
        ]);
    }
    let child = process.spawn()?;
    tracing::info!(path = %csv.display(), seconds = settings.seconds, "PresentMon started");
    Ok(Capture {
        child,
        trace,
        csv,
        log,
        start: Instant::now(),
        stop: None,
        stop_process: None,
        shown: u64::MAX,
    })
}

fn notice(title: &str, message: String, color: Tone, progress: Option<u16>) {
    let row = |text, tone| Row {
        band: Band::Plain,
        spans: vec![Span {
            column: 0,
            text,
            tone,
        }],
    };
    let mut rows = vec![row(title.into(), color), row(message, Tone::Text)];
    if let Some(value) = progress {
        rows.push(Row {
            band: Band::Meter {
                thick: 3,
                parts: vec![(value, RED_RGB)],
                mark: None,
            },
            spans: Vec::new(),
        });
    }
    super::put(super::Place::Recording, Panel { columns: 32, rows });
}

fn finish(capture: &Capture, seconds: u32) -> std::io::Result<()> {
    use std::io::Write;
    if capture.csv.metadata()?.len() == 0 {
        return Err(std::io::Error::other("empty CSV"));
    }
    // A marker is published only after PresentMon flushed and closed the CSV.
    let marker = capture.csv.with_extension("ready");
    let temp = capture.csv.with_extension("ready.tmp");
    let mut file = File::create(&temp)?;
    writeln!(
        file,
        "{seconds}\n{:.3}",
        capture.start.elapsed().as_secs_f64()
    )?;
    drop(file);
    std::fs::rename(temp, marker)
}

fn supervise(settings: Settings, requests: mpsc::Receiver<Request>) {
    let mut active: Option<Capture> = None;
    let mut hide = None;
    let mut finishing = None;
    loop {
        let event = requests.recv_timeout(if active.is_some() || hide.is_some() {
            TICK
        } else {
            Duration::from_secs(60)
        });
        let toggle = match event {
            Ok(Request::Toggle) if finishing.is_none() => true,
            Ok(Request::Finish(done)) => {
                finishing = Some(done);
                false
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => false,
        };
        if toggle || finishing.is_some() {
            if let Some(capture) = active.as_mut() {
                if capture.stop.is_none() {
                    // The trace name belongs only to this capture. This asks PresentMon to flush its CSV.
                    match command(&settings.executable)
                        .args([
                            "--session_name",
                            &capture.trace,
                            "--terminate_existing_session",
                        ])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        Ok(child) => {
                            capture.stop = Some(Instant::now());
                            capture.stop_process = Some(child);
                            notice(
                                "PRESENTMON",
                                "Finishing capture...".into(),
                                Tone::Value,
                                None,
                            );
                        }
                        Err(error) => {
                            tracing::warn!(%error, "PresentMon: stop request failed");
                            notice(
                                "PRESENTMON",
                                "Stop failed. See capture log.".into(),
                                RED,
                                None,
                            );
                            capture.shown = capture.start.elapsed().as_secs();
                        }
                    }
                }
            } else if toggle {
                match start(&settings) {
                    Ok(capture) => {
                        active = Some(capture);
                        hide = None;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "PresentMon capture failed");
                        notice("PRESENTMON", "Could not start recording".into(), RED, None);
                        hide = Some(Instant::now() + Duration::from_secs(5));
                    }
                }
            }
        }
        if let Some(capture) = active.as_mut() {
            if let Some(child) = capture.stop_process.as_mut() {
                match child.try_wait() {
                    Ok(Some(exit)) => {
                        capture.stop_process = None;
                        if !exit.success() {
                            capture.stop = None;
                            tracing::warn!(%exit, "PresentMon could not stop the named session");
                            notice(
                                "PRESENTMON",
                                "Stop failed. Press key to retry.".into(),
                                RED,
                                None,
                            );
                        }
                    }
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "PresentMon stop status unavailable"),
                }
            }
            match capture.child.try_wait() {
                Ok(Some(exit)) => {
                    let result = if exit.success() {
                        finish(capture, settings.seconds)
                    } else {
                        Err(std::io::Error::other(format!(
                            "PresentMon exited with {exit}"
                        )))
                    };
                    if let Err(error) = result {
                        tracing::warn!(%error, log = %capture.log.display(), "PresentMon capture failed");
                        notice(
                            "PRESENTMON",
                            "Capture failed. See capture log.".into(),
                            RED,
                            None,
                        );
                    } else {
                        tracing::info!(path = %capture.csv.display(), "PresentMon capture saved");
                        notice("PRESENTMON", "Recording saved".into(), Tone::Value, None);
                    }
                    active = None;
                    hide = Some(Instant::now() + Duration::from_secs(5));
                }
                Ok(None) => {
                    let elapsed = capture.start.elapsed().as_secs();
                    if capture
                        .stop
                        .is_some_and(|stop| stop.elapsed() > Duration::from_secs(8))
                    {
                        capture.stop = None;
                        notice(
                            "PRESENTMON",
                            "Still recording. Press key to retry.".into(),
                            RED,
                            None,
                        );
                        capture.shown = elapsed;
                    }
                    if elapsed != capture.shown && capture.stop.is_none() {
                        capture.shown = elapsed;
                        let remaining = u64::from(settings.seconds).saturating_sub(elapsed);
                        let time = if settings.seconds == 0 {
                            elapsed
                        } else {
                            remaining
                        };
                        let suffix = if settings.seconds == 0 {
                            "elapsed"
                        } else {
                            "remaining"
                        };
                        let progress = (settings.seconds > 0).then(|| {
                            ((u64::from(settings.seconds) - remaining) * u64::from(u16::MAX)
                                / u64::from(settings.seconds)) as u16
                        });
                        notice(
                            "● PRESENTMON RECORDING",
                            format!("{:02}:{:02} {suffix}", time / 60, time % 60),
                            RED,
                            progress,
                        );
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "PresentMon status unavailable");
                    notice(
                        "PRESENTMON",
                        "Could not read capture status".into(),
                        RED,
                        None,
                    );
                    active = None;
                    hide = Some(Instant::now() + Duration::from_secs(5));
                }
            }
        }
        if active.is_none()
            && let Some(done) = finishing.take()
        {
            let _ = done.send(());
            break;
        }
        if hide.is_some_and(|time| Instant::now() >= time) {
            super::take_away(super::Place::Recording);
            hide = None;
        }
    }
}
