use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::config::{self, FrameGeneration, Session, Settings};
use crate::platform::{outside, quiet_command, unique_id};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cadence {
    pub fps: f64,
    pub low_1: f64,
    pub low_01: f64,
    pub p95: f64,
    pub p99: f64,
    pub frames: usize,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub max_ms: f64,
    #[serde(default)]
    pub spikes_50: usize,
    #[serde(default)]
    pub spikes_100: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub label: String,
    pub source: PathBuf,
    pub context: String,
    pub cadence: Cadence,
    pub displayed: Option<Cadence>,
    pub mean_gpu_busy: Option<f64>,
    pub types: BTreeMap<String, usize>,
    pub samples: Vec<f32>,
    #[serde(default)]
    pub rates: Vec<f32>,
    #[serde(default)]
    pub metadata: Option<CaptureMetadata>,
    #[serde(default)]
    pub application: Option<Cadence>,
    #[serde(default)]
    pub generated_shown: Option<usize>,
}

fn cadence(values: &[f64]) -> Option<Cadence> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let len = sorted.len();
    let mean = |items: &[f64]| items.iter().sum::<f64>() / items.len() as f64;
    let low = |ratio: f64| 1000.0 / mean(&sorted[len - (len as f64 * ratio).ceil() as usize..]);
    let quantile = |value: f64| sorted[((len - 1) as f64 * value).ceil() as usize];
    Some(Cadence {
        fps: 1000.0 / mean(values),
        low_1: low(0.01),
        low_01: low(0.001),
        p95: quantile(0.95),
        p99: quantile(0.99),
        frames: len,
        seconds: values.iter().sum::<f64>() / 1000.0,
        max_ms: sorted[len - 1],
        spikes_50: sorted.iter().filter(|&&ms| ms > 50.0).count(),
        spikes_100: sorted.iter().filter(|&&ms| ms > 100.0).count(),
    })
}

#[derive(Default)]
struct Stream {
    frames: Vec<f64>,
    display: Vec<f64>,
    gpu: Vec<f64>,
    types: BTreeMap<String, usize>,
    application: Vec<f64>,
    generated_shown: usize,
    qualified_kinds: bool,
    unsupported_frame_type: bool,
}

pub fn summarize(file: &Path, label: String, session: Option<&Session>) -> Result<Report> {
    let mut csv =
        csv::Reader::from_path(file).with_context(|| format!("Opening {}", file.display()))?;
    let fields = csv.headers()?.clone();
    let column = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| fields.iter().position(|field| field == *name))
    };
    let frame = column(&["MsBetweenPresents", "FrameTime", "CPUFrameTime"])
        .context("PresentMon frame interval column missing")?;
    let display = column(&["DisplayedTime", "MsBetweenDisplayChange"]);
    let gpu = column(&["GPUBusy", "MsGPUBusy"]);
    let chain = column(&["SwapChainAddress"]);
    let pid = column(&["ProcessID"]);
    let kind = column(&["FrameType"]);
    let target_pid = session.and_then(|s| s.pid).map(|id| id.to_string());
    let mut streams = HashMap::<(String, String), Stream>::new();
    for row in csv.records() {
        let row = row?;
        if let (Some(expected), Some(pid)) = (target_pid.as_deref(), pid)
            && row.get(pid) != Some(expected)
        {
            continue;
        }
        let number = |index: usize| {
            row.get(index)?
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.0)
        };
        let id = (
            pid.and_then(|i| row.get(i)).unwrap_or_default().into(),
            chain.and_then(|i| row.get(i)).unwrap_or_default().into(),
        );
        let stream = streams.entry(id).or_default();
        let tag = kind.and_then(|i| row.get(i)).unwrap_or_default();
        let generated = matches!(
            tag,
            "Intel XeSS-FG"
                | "Intel XeFG"
                | "Intel_XEFG"
                | "AMD AFMF"
                | "AMD_AFMF"
                | "AMD FSR FG"
                | "AMD_FSR_FG"
                | "NVIDIA DLSS-FG"
                | "Generated"
        );
        if let Some(value) = number(frame) {
            stream.frames.push(value);
            if tag.eq_ignore_ascii_case("application") {
                stream.application.push(value);
            } else if !generated {
                stream.unsupported_frame_type = true;
            }
        }
        stream.qualified_kinds |= generated;
        if generated && display.and_then(number).is_some() {
            stream.generated_shown += 1;
        }
        if let Some(value) = display.and_then(number) {
            stream.display.push(value);
        }
        if let Some(value) = gpu.and_then(number) {
            stream.gpu.push(value);
        }
        if let Some(value) = kind
            .and_then(|i| row.get(i))
            .filter(|value| !value.is_empty() && *value != "NA")
        {
            *stream.types.entry(value.to_owned()).or_default() += 1;
        }
    }
    let stream = streams
        .into_values()
        .max_by_key(|stream| (stream.display.len(), stream.frames.len()))
        .context("No PresentMon streams found")?;
    let timing =
        cadence(&stream.frames).context("No positive frame intervals on the primary swap chain")?;
    let step = stream.frames.len().div_ceil(480).max(1);
    let samples = stream
        .frames
        .chunks(step)
        .map(|values| values.iter().copied().fold(0.0f64, f64::max) as f32)
        .collect();
    let context = match session.map(|value| value.generation) {
        Some(FrameGeneration::Off) => "Native presents · frame generation off",
        Some(FrameGeneration::Fsr) => "Present stream · FSR frame generation selected",
        Some(FrameGeneration::XeSS) => "Present stream · XeSS frame generation selected",
        None => "Imported present stream · frame generation setting unknown",
    };
    Ok(Report {
        label,
        source: file.to_owned(),
        context: session.and_then(|s| s.graphics.as_ref()).map_or_else(
            || context.into(),
            |g| format!("{} · {} · {context}", g.output, g.upscaler_label()),
        ),
        cadence: timing,
        displayed: cadence(&stream.display),
        mean_gpu_busy: (!stream.gpu.is_empty())
            .then(|| stream.gpu.iter().sum::<f64>() / stream.gpu.len() as f64),
        types: stream.types,
        samples,
        metadata: None,
        // Application is the CSV's explicit tag for these CPU intervals.
        // Untyped display-only rows contribute only to display cadence.
        application: (!stream.unsupported_frame_type)
            .then(|| cadence(&stream.application))
            .flatten(),
        generated_shown: stream.qualified_kinds.then_some(stream.generated_shown),
        rates: stream
            .frames
            .chunks(step)
            .map(|v| (1000. * v.len() as f64 / v.iter().sum::<f64>()) as f32)
            .collect(),
    })
}

pub fn capture_dir(settings: &Settings) -> Result<PathBuf> {
    let dir = settings.lab.join("captures");
    outside(&dir, &settings.project, "Benchmark folder")?;
    if let Some(game) = &settings.game {
        let root = if game.is_file() {
            game.parent().unwrap_or(game)
        } else {
            game.as_path()
        };
        outside(&dir, root, "Benchmark folder")?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureMetadata {
    pub session: Option<Session>,
    pub version: String,
    pub cpu: String,
    pub adapters: Vec<String>,
    pub requested_seconds: u32,
    pub recorded_seconds: Option<f64>,
}

pub fn configure_hotkey(
    settings: &Settings,
    plan: &mut crate::runtime::LaunchPlan,
    id: &str,
) -> Result<Option<CaptureMetadata>> {
    let Some(executable) = settings
        .presentmon
        .as_ref()
        .and_then(|path| path.canonicalize().ok())
        .filter(|path| path.is_file())
    else {
        return Ok(None);
    };
    let dir = capture_dir(settings)?.canonicalize()?;
    let key = if matches!(settings.capture_key, 9 | 11 | 13 | 14) {
        settings.capture_key
    } else {
        9
    };
    let seconds = settings.capture_seconds.min(3600);
    for (name, value) in [
        ("LARP_CAPTURE_PRESENTMON", executable.into_os_string()),
        ("LARP_CAPTURE_OUTPUT", dir.into_os_string()),
        ("LARP_CAPTURE_SESSION", id.into()),
        ("LARP_CAPTURE_KEY", (0x6f + key).to_string().into()),
        ("LARP_CAPTURE_SECONDS", seconds.to_string().into()),
    ] {
        plan.env.insert(name.into(), value);
    }
    Ok(Some(capture_metadata(&plan.executable, seconds)))
}

fn capture_metadata(executable: &Path, seconds: u32) -> CaptureMetadata {
    let hw = crate::platform::hardware();
    let version = match crate::runtime::inspect_runtime(executable) {
        Ok((_, Some(version))) => version,
        Ok((sha256, None)) => crate::runtime::read_version(executable)
            .map_or_else(|_| format!("SHA-256 {sha256}"), |info| info.version),
        Err(_) => String::new(),
    };
    CaptureMetadata {
        version,
        cpu: hw.cpu,
        adapters: hw.adapters.into_iter().map(|a| a.name).collect(),
        requested_seconds: seconds,
        ..Default::default()
    }
}

pub fn save_launch(settings: &Settings, id: &str, info: &CaptureMetadata) -> Result<()> {
    config::save(
        &capture_dir(settings)?.join(format!("rdna-session-{id}.json")),
        info,
    )
}

pub fn pending(settings: &Settings) -> bool {
    markers(&settings.lab.join("captures")).next().is_some()
}

fn markers(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_stem()
                .and_then(|name| name.to_str())
                .is_some_and(|s| s.starts_with("rdna-hotkey-"))
                && path.extension().is_some_and(|ext| ext == "ready")
        })
}

pub fn import_ready(settings: &Settings) -> Result<Vec<Report>> {
    let dir = capture_dir(settings)?;
    let mut reports = Vec::new();
    for marker in markers(&dir) {
        let name = marker
            .file_stem()
            .and_then(|s| s.to_str())
            .context("Invalid capture filename")?;
        let (session_and_pid, _) = name
            .strip_prefix("rdna-hotkey-")
            .unwrap()
            .rsplit_once('-')
            .context("Capture timestamp missing")?;
        let (session_id, _) = session_and_pid
            .rsplit_once('-')
            .context("Capture PID missing")?;
        let metadata_path = dir.join(format!("rdna-session-{session_id}.json"));
        let mut info: CaptureMetadata = fs::read(&metadata_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let marker_text = fs::read_to_string(&marker)?;
        let mut lines = marker_text.lines();
        info.requested_seconds = lines
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or_default();
        info.recorded_seconds = lines.next().and_then(|v| v.parse().ok());
        let label = format!(
            "PresentMon · {} · {:.0}s",
            info.session
                .as_ref()
                .map_or("Unlinked session", |s| s.experiment.label()),
            info.recorded_seconds.unwrap_or_default()
        );
        let result = summarize(&marker.with_extension("csv"), label, info.session.as_ref());
        match result {
            Ok(mut report) => {
                report.metadata = Some(info);
                config::save(
                    &dir.join(format!("launcher-benchmark-{name}.json")),
                    &report,
                )?;
                fs::rename(&marker, marker.with_extension("imported"))?;
                reports.push(report);
            }
            Err(error) => {
                fs::rename(&marker, marker.with_extension("import-error"))?;
                return Err(error.context(format!("Could not import {name}")));
            }
        }
    }
    Ok(reports)
}

pub fn store(settings: &Settings, report: &Report) -> Result<()> {
    config::save(
        &capture_dir(settings)?.join(format!("launcher-benchmark-{}.json", unique_id())),
        report,
    )
}

pub fn history(settings: &Settings) -> Vec<Report> {
    let Ok(entries) = fs::read_dir(settings.lab.join("captures")) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("launcher-benchmark-") && name.ends_with(".json")
                })
        })
        .collect();
    paths.sort_unstable();
    paths
        .into_iter()
        .rev()
        .take(100)
        .filter_map(|path| fs::read(path).ok())
        .filter_map(|data| serde_json::from_slice(&data).ok())
        .collect()
}

pub fn capture(settings: &Settings, pid: u32, seconds: u32, session: &Session) -> Result<Report> {
    let presentmon = settings
        .presentmon
        .as_ref()
        .filter(|path| path.is_file())
        .context("Configure your trusted PresentMon executable in Settings")?;
    let id = unique_id();
    let csv = capture_dir(settings)?.join(format!("launcher-presentmon-{id}.csv"));
    let mut command = quiet_command(presentmon);
    command
        .args([
            "--process_id",
            &pid.to_string(),
            "--timed",
            &seconds.to_string(),
            "--terminate_after_timed",
            "--no_track_input",
            "--no_console_stats",
            "--session_name",
            &format!("RDNA-{id}"),
        ])
        .arg("--output_file")
        .arg(&csv)
        .stdin(Stdio::null());
    if session.generation != FrameGeneration::Off {
        command.arg("--track_frame_type");
    }
    let mut info =
        fs::read(capture_dir(settings)?.join(format!("rdna-session-{}.json", session.id)))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CaptureMetadata>(&bytes).ok())
            .unwrap_or_else(|| capture_metadata(&session.build, seconds));
    info.session = Some(session.clone());
    info.requested_seconds = seconds;
    let started = std::time::Instant::now();
    let output = command.output()?;
    if !output.status.success() {
        bail!(
            "PresentMon exited with {}. {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    info.recorded_seconds = Some(started.elapsed().as_secs_f64());
    let mut report = summarize(
        &csv,
        format!("{} · {seconds}s", session.experiment.label()),
        Some(session),
    )?;
    report.metadata = Some(info);
    store(settings, &report)?;
    Ok(report)
}

pub fn export(report: &Report, path: &Path, settings: &Settings) -> Result<()> {
    outside(path, &settings.project, "Benchmark export")?;
    if let Some(game) = &settings.game {
        let root = if game.is_file() {
            game.parent().unwrap_or(game)
        } else {
            game.as_path()
        };
        outside(path, root, "Benchmark export")?;
    }
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
    {
        let mut writer = csv::Writer::from_path(path)?;
        writer.write_record([
            "stream",
            "frames",
            "average_fps",
            "1%_low_fps",
            "0.1%_low_fps",
            "p95_ms",
            "p99_ms",
        ])?;
        for (label, metric) in [
            (report.context.as_str(), Some(&report.cadence)),
            ("Display cadence", report.displayed.as_ref()),
        ] {
            if let Some(metric) = metric {
                writer.serialize((
                    label,
                    metric.frames,
                    metric.fps,
                    metric.low_1,
                    metric.low_01,
                    metric.p95,
                    metric.p99,
                ))?;
            }
        }
        writer.flush()?;
    } else {
        config::save(path, report)?;
    }
    Ok(())
}

pub fn recent(log: &str) -> Option<String> {
    let windows = log
        .lines()
        .filter_map(|line| {
            let (prefix, _) = line.split_once(" fps, ")?;
            let fps = prefix.split_whitespace().last()?.parse::<f64>().ok()?;
            let draws = line
                .split_once(" draws/frame")?
                .0
                .split_whitespace()
                .last()?
                .parse::<u32>()
                .ok()?;
            (draws >= 4000 && fps.is_finite()).then_some(fps)
        })
        .collect::<Vec<_>>();
    (!windows.is_empty()).then(|| {
        format!(
            "Recent busy windows · {:.1} FPS average across {} reports",
            windows.iter().sum::<f64>() / windows.len() as f64,
            windows.len()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_ignores_loading_and_reports_window_means() {
        let log = "t: 80.0 fps, ... 10 draws/frame\nt: 28.0 fps, ... 6300 draws/frame\nt: 26.0 fps, ... 8100 draws/frame";
        assert!(recent(log).unwrap().contains("27.0 FPS"));
    }

    #[test]
    fn slow_tail_and_present_rates_are_separate() {
        let metrics = cadence(&[10.0, 10.0, 20.0, 40.0]).unwrap();
        assert_eq!(metrics.fps, 50.0);
        assert_eq!(metrics.low_1, 25.0);
        assert_eq!(metrics.low_01, 25.0);
        assert_eq!(metrics.p99, 40.0);
    }
    #[test]
    fn imports_finished_capture_once_and_keeps_untyped_display_rows_separate() {
        let root = std::env::temp_dir().join(format!("rdna-bench-test-{}", unique_id()));
        let settings = Settings {
            lab: root.clone(),
            project: root.join("source"),
            game: None,
            ..Default::default()
        };
        let dir = capture_dir(&settings).unwrap();
        let marker = dir.join("rdna-hotkey-1-2-3-99-42.ready");
        fs::write(&marker, "120\n4.0\n").unwrap();
        fs::write(
            marker.with_extension("csv"),
            concat!(
                "ProcessID,SwapChainAddress,FrameTime,DisplayedTime,FrameType\n",
                "99,primary,32,16,Application\n",
                "99,primary,NA,16,Unknown\n",
                "99,primary,40,20,Application\n",
                "99,primary,NA,20,Unknown\n",
                "99,other,1,1,Application\n",
            ),
        )
        .unwrap();
        save_launch(
            &settings,
            "1-2-3",
            &CaptureMetadata {
                version: "test build".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let report = import_ready(&settings).unwrap().pop().unwrap();
        assert_eq!(report.application.unwrap().frames, 2);
        assert_eq!(report.displayed.unwrap().frames, 4);
        assert_eq!(report.generated_shown, None);
        let info = report.metadata.unwrap();
        assert_eq!(info.version, "test build");
        assert_eq!(info.recorded_seconds, Some(4.0));
        assert!(import_ready(&settings).unwrap().is_empty());
        assert_eq!(history(&settings).len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
