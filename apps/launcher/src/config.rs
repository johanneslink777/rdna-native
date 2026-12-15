use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::platform::replace_file;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Console {
    #[default]
    SeriesX,
    SeriesS,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Upscaler {
    #[default]
    #[serde(alias = "XeSS", alias = "RuntimeDefault")]
    Fsr,
    Native,
}

pub const FSR_PRESETS: &[&str] = &[
    "native",
    "ultra-quality",
    "quality",
    "balanced",
    "performance",
    "ultra-performance",
];
pub const FRAME_LIMITS: &[u32] = &[0, 30, 40, 60, 90, 120, 144, 165, 240];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameGeneration {
    #[default]
    Off,
    Fsr,
    XeSS,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Display {
    #[default]
    Windowed,
    Borderless,
    Fullscreen,
}

impl Display {
    pub fn value(self) -> &'static str {
        match self {
            Self::Windowed => "windowed",
            Self::Borderless => "borderless",
            Self::Fullscreen => "fullscreen",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    pub console: Console,
    pub output: String,
    pub upscaler: Upscaler,
    pub fsr_quality: String,
    pub generation: FrameGeneration,
    pub hardware_rt: bool,
    pub fps_cap: u32,
    pub display: Display,
    pub hdr: bool,
    pub overlay: bool,
    pub stream_budget: u32,
    pub sharpening: Option<f32>,
    pub fsr_scale: Option<f32>,
    pub anisotropy: Option<u8>,
    pub mip_bias: Option<f32>,
    pub mip_compensation: bool,
    pub texture_detail: Option<u8>,
    pub native_scale: Option<u8>,
    pub motion_blur: Option<bool>,
}

impl Graphics {
    pub fn limit_label(&self) -> String {
        if self.fps_cap == 0 {
            "Uncapped".into()
        } else {
            format!("{} FPS", self.fps_cap)
        }
    }

    pub fn generation_label(&self) -> &'static str {
        match self.generation {
            FrameGeneration::Off => "Off",
            FrameGeneration::XeSS => "XeSS 2x",
            FrameGeneration::Fsr => "FSR 2x",
        }
    }

    pub fn upscaler_label(&self) -> String {
        match self.upscaler {
            Upscaler::Fsr => match self.fsr_scale {
                Some(scale) => format!("FSR {:.0}% scale", 100.0 * scale),
                None => format!("FSR {}", self.fsr_quality),
            },
            Upscaler::Native => "Native / Off".into(),
        }
    }
}

impl Default for Graphics {
    fn default() -> Self {
        Self {
            console: Console::SeriesX,
            output: "3840x2160".into(),
            upscaler: Upscaler::Fsr,
            fsr_quality: "quality".into(),
            generation: FrameGeneration::Off,
            hardware_rt: true,
            fps_cap: 0,
            display: Display::Windowed,
            hdr: false,
            overlay: false,
            stream_budget: 0,
            sharpening: None,
            fsr_scale: None,
            anisotropy: None,
            mip_bias: None,
            mip_compensation: false,
            texture_detail: None,
            native_scale: None,
            motion_blur: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Experiment {
    #[default]
    RuntimeDefaults,
    CopyFallback,
    HazardIndex,
    ShaderReference,
    VBufferWithoutCounters,
    NativeIntegerLowering,
}

impl Experiment {
    pub fn label(self) -> &'static str {
        match self {
            Self::RuntimeDefaults => "Runtime defaults",
            Self::CopyFallback => "Hazard index A · Copy fallback",
            Self::HazardIndex => "Hazard index B · RDNA2 index",
            Self::ShaderReference => "Reference · Shader A",
            Self::VBufferWithoutCounters => "Shader B · VBuffer without counters",
            Self::NativeIntegerLowering => "Shader C · Native integer lowering",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub console_log: PathBuf,
    pub live_file: PathBuf,
    pub build: PathBuf,
    pub experiment: Experiment,
    pub generation: FrameGeneration,
    #[serde(default)]
    pub graphics: Option<Graphics>,
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub exit_unix: Option<u64>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub launch_manifest: Option<PathBuf>,
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildVersion {
    pub sha256: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub graphics: Graphics,
    pub experiment: Experiment,
    pub overrides: String,
    pub dred: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub project: PathBuf,
    pub lab: PathBuf,
    pub game: Option<PathBuf>,
    pub build: Option<PathBuf>,
    pub versions: BTreeMap<PathBuf, BuildVersion>,
    pub sdk_store: PathBuf,
    pub agility: Option<PathBuf>,
    pub fsr: Option<PathBuf>,
    pub xess: Option<PathBuf>,
    pub use_windows_d3d12: bool,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub presentmon: Option<PathBuf>,
    pub capture_key: u8,
    pub capture_seconds: u32,
    pub prepare_if_empty: bool,
    pub graphics: Graphics,
    pub controls: crate::controls::Controls,
    pub developer: bool,
    pub profiles: BTreeMap<String, Profile>,
    pub experiment: Experiment,
    pub overrides: String,
    pub log_filter: String,
    pub dred: bool,
    pub skip_title_intro: bool,
    pub session: Option<Session>,
}

const SETTINGS_FILE: &str = "settings-v5.json";
const V4: &str = "settings-v4.json";
const V3: &str = "settings-v3.json";
const V2: &str = "settings-v2.json";
const LEGACY_SETTINGS_FILE: &str = "settings.json";

pub fn settings_path() -> Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|path| {
            path.join("RDNA-Native")
                .join("Launcher")
                .join(SETTINGS_FILE)
        })
        .context("Windows did not provide LOCALAPPDATA")
}

fn project_directory() -> Option<PathBuf> {
    let exe = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_owned));
    let cwd = env::current_dir().ok();
    exe.iter()
        .chain(cwd.iter())
        .flat_map(|path| path.ancestors())
        .find(|path| {
            path.join("apps/larp/Cargo.toml").is_file() && path.join("Cargo.toml").is_file()
        })
        .map(Path::to_owned)
}

impl Default for Settings {
    fn default() -> Self {
        let home = settings_path()
            .ok()
            .and_then(|path| path.parent().map(Path::to_owned))
            .unwrap_or_else(env::temp_dir);
        let project = project_directory().unwrap_or_default();
        let lab = env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.ancestors()
                    .find(|p| p.join("stable/RDNANative.exe").is_file())
                    .map(Path::to_owned)
            })
            .or_else(|| {
                project
                    .parent()
                    .map(|path| path.join("RDNA-Native-Lab"))
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| home.join("Lab"));
        let amd_capture = PathBuf::from(r"C:\Program Files\AMD\CNext\CNext\PresentMon-x64.exe");
        Self {
            game: env::var_os("LARP_GAME_DIR")
                .map(PathBuf::from)
                .filter(|path| path.exists()),
            build: None,
            versions: BTreeMap::new(),
            sdk_store: home.join("SDKs"),
            agility: None,
            fsr: None,
            xess: None,
            use_windows_d3d12: false,
            data: lab.join("data"),
            cache: lab.join("cache"),
            capture_key: 9,
            capture_seconds: 120,
            prepare_if_empty: false,
            presentmon: amd_capture.is_file().then_some(amd_capture),
            graphics: Graphics::default(),
            controls: Default::default(),
            developer: false,
            profiles: BTreeMap::new(),
            experiment: Experiment::ShaderReference,
            overrides: String::new(),
            log_filter: "info".into(),
            dred: false,
            skip_title_intro: true,
            session: None,
            project,
            lab,
        }
    }
}

pub fn load(path: &Path) -> Result<Settings> {
    match fs::read(path) {
        Ok(data) => {
            serde_json::from_slice(&data).with_context(|| format!("Reading {}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if path.file_name().is_some_and(|name| name == SETTINGS_FILE) {
                let v4 = path.with_file_name(V4);
                if v4.try_exists()? {
                    return load(&v4);
                }
                let v3 = path.with_file_name(V3);
                if v3.try_exists()? {
                    return load(&v3);
                }
                let previous = path.with_file_name(V2);
                let mut settings = if previous.try_exists()? {
                    load(&previous)?
                } else {
                    load(&path.with_file_name(LEGACY_SETTINGS_FILE))?
                };
                settings.experiment = Experiment::ShaderReference;
                settings.developer = false;
                if settings.lab.join("stable/RDNANative.exe").is_file() {
                    settings.build = None;
                }
                Ok(settings)
            } else {
                Ok(Settings::default())
            }
        }
        Err(error) => Err(error).with_context(|| format!("Opening {}", path.display())),
    }
}

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path
        .parent()
        .context("Settings file has no parent directory")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".rdna-{}.tmp", crate::platform::unique_id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        serde_json::to_writer_pretty(&mut file, value)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("Saving {}", path.display()))
}

const ADVANCED: &[&str] = &[
    "LARP_BYTE_VIEWS",
    "LARP_COPY_ENHANCED_BARRIER",
    "LARP_D3D12_DEBUG",
    "LARP_D3D12_GBV",
    "LARP_DISPLAY_REFRESH",
    "LARP_DRIVER_CACHE_TRIM",
    "LARP_DSTORAGE_WORKERS",
    "LARP_EMPTY_TLAS_FALLBACK",
    "LARP_FILLED_LEVELS",
    "LARP_FG_HUDLESS",
    "LARP_FSR_FG_VERSION",
    "LARP_FSR_VERSION",
    "LARP_HDR_MAX_NITS",
    "LARP_HDR_PAPER_WHITE",
    "LARP_HOST_MAX_WAVE",
    "LARP_OPT_COPY_BATCH",
    "LARP_OPT_LIST_REUSE",
    "LARP_OPT_RELEASE_HELD",
    "LARP_OPT_SKIP_UNTOUCHED_LISTS",
    "LARP_OPT_VIEW_MIRROR",
    "LARP_PRESENT_WAIT",
    "LARP_TIGHT_ALIGNMENT",
    "LARP_WAIT_SPIN_US",
    "LARP_WARM_MANIFEST",
];

fn validate_override(key: &str, value: &str) -> Option<&'static str> {
    let value = value.to_ascii_lowercase();
    let range = |min, max| {
        value
            .parse::<u64>()
            .is_ok_and(|number| (min..=max).contains(&number))
    };
    let boolean = || {
        matches!(
            value.as_str(),
            "0" | "1" | "off" | "on" | "false" | "true" | "no" | "yes"
        )
    };
    let (valid, expected) = match key {
        "LARP_HOST_MAX_WAVE" => (matches!(value.as_str(), "32" | "64"), "32 or 64"),
        "LARP_DISPLAY_REFRESH" => (range(24, 500), "24–500 Hz"),
        "LARP_HDR_MAX_NITS" => (range(200, 10_000), "200–10000 nits"),
        "LARP_HDR_PAPER_WHITE" => (range(80, 500), "80–500 nits"),
        "LARP_DSTORAGE_WORKERS" => (range(1, 64), "1–64 workers"),
        "LARP_WAIT_SPIN_US" => (range(0, 200), "0–200 microseconds"),
        "LARP_DRIVER_CACHE_TRIM" => (
            value.parse::<u64>().is_ok(),
            "a nonnegative number of seconds",
        ),
        "LARP_PRESENT_WAIT" => (
            matches!(value.as_str(), "0" | "1" | "3" | "off"),
            "0, 1, 3 or off",
        ),
        "LARP_WARM_MANIFEST" => (boolean() || value == "verify", "a switch value or verify"),
        "LARP_FSR_VERSION" | "LARP_FSR_FG_VERSION" => (
            value == "default"
                || (value.len() <= 24 && value.split('.').all(|part| part.parse::<u16>().is_ok())),
            "default or a dot-separated version prefix",
        ),
        _ => (boolean(), "0, 1, off, on, false, true, no or yes"),
    };
    (!valid).then_some(expected)
}

pub fn parse_overrides(input: &str) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (number, line) in input.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .with_context(|| format!("Line {} needs NAME=value", number + 1))?;
        let key = key.trim().to_ascii_uppercase();
        let value = value.trim();
        if matches!(
            key.as_str(),
            "LARP_CONTROLS" | "LARP_CONTROLS_INI" | "LARP_PROMPTS"
        ) {
            bail!("Choose the device and bindings in Controls. The launcher manages {key}.");
        }
        if !ADVANCED.contains(&key.as_str()) {
            bail!(
                "Line {} uses an unsupported or launcher-managed variable: {key}",
                number + 1
            );
        }
        if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
            bail!(
                "Line {} has an empty, too long, or invalid value",
                number + 1
            );
        }
        if let Some(expected) = validate_override(&key, value) {
            bail!("Line {} expects {expected} for {key}", number + 1);
        }
        let value = match value.to_ascii_lowercase().as_str() {
            "false" | "no" | "off" => "0".into(),
            "true" | "yes" | "on" => "1".into(),
            other => other.to_owned(),
        };
        if result.insert(key.clone(), value).is_some() {
            bail!("Line {} repeats {key}", number + 1);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #[test]
    fn retired_upscalers_migrate_without_changing_generation() {
        for old in ["XeSS", "RuntimeDefault", "Fsr"] {
            let g: Graphics=serde_json::from_value(serde_json::json!({"upscaler":old,"generation":"XeSS","fsr_quality":"balanced","fps_cap":0})).unwrap();
            assert_eq!(g.upscaler, Upscaler::Fsr);
            assert_eq!(g.generation, FrameGeneration::XeSS);
            assert_eq!(g.fsr_quality, "balanced");
            assert_eq!(g.limit_label(), "Uncapped");
        }
    }
    use super::*;

    #[test]
    fn overrides_reject_launcher_owned_and_repeated_values() {
        assert_eq!(
            parse_overrides("larp_host_max_wave=32").unwrap()["LARP_HOST_MAX_WAVE"],
            "32"
        );
        for text in [
            "PATH=anything",
            "LARP_CONTROLS=mnk",
            "LARP_CONTROLS_INI=foo",
            "LARP_INPUT_SCRIPT=a",
            "LARP_BYTE_VIEWS=0\nlarp_byte_views=1",
            "LARP_HOST_MAX_WAVE=",
            "LARP_HOST_MAX_WAVE=16",
            "LARP_DSTORAGE_WORKERS=80",
            "LARP_PRESENT_WAIT=2",
            "ABC",
        ] {
            assert!(parse_overrides(text).is_err(), "{text}");
        }
    }

    #[test]
    fn settings_can_be_saved_and_atomically_replaced() {
        let directory =
            env::temp_dir().join(format!("rdna-settings-{}", crate::platform::unique_id()));
        let path = directory.join("settings.json");
        let mut initial = Settings::default();
        save(&path, &initial).unwrap();
        assert_eq!(load(&path).unwrap(), initial);
        initial.experiment = Experiment::HazardIndex;
        initial.graphics.output = "1920x1080".into();
        save(&path, &initial).unwrap();
        assert_eq!(load(&path).unwrap(), initial);
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn existing_failed_session_loads_with_the_legacy_startup_default() {
        let settings: Settings = serde_json::from_str(
            r#"{"session":{"id":"1000-1-0","console_log":"session.log","live_file":"session.live",
                "build":"RDNANative.exe","experiment":"CopyFallback","generation":"Off",
                "exit_code":-2147483645}}"#,
        )
        .unwrap();
        assert!(settings.skip_title_intro);
        let session = settings.session.unwrap();
        assert_eq!(session.exit_code, Some(-2147483645));
        assert!(session.pid.is_none());
        assert!(session.launch_manifest.is_none());
    }

    #[test]
    fn new_shader_profiles_leave_the_rollback_launcher_settings_readable() {
        let directory =
            env::temp_dir().join(format!("rdna-settings-{}", crate::platform::unique_id()));
        let legacy = directory.join(LEGACY_SETTINGS_FILE);
        let current = directory.join(SETTINGS_FILE);
        let initial = Settings {
            experiment: Experiment::CopyFallback,
            ..Settings::default()
        };
        save(&legacy, &initial).unwrap();
        let mut imported = load(&current).unwrap();
        assert_eq!(imported.experiment, Experiment::ShaderReference);
        let v2 = directory.join(V2);
        let mut saved_v2 = initial.clone();
        saved_v2.experiment = Experiment::NativeIntegerLowering;
        saved_v2.graphics.overlay = true;
        save(&v2, &saved_v2).unwrap();
        let upgraded = load(&current).unwrap();
        assert_eq!(upgraded.experiment, Experiment::ShaderReference);
        assert!(upgraded.graphics.overlay && !upgraded.developer);
        assert_eq!(load(&v2).unwrap(), saved_v2);
        fs::remove_file(v2).unwrap();
        imported.experiment = Experiment::NativeIntegerLowering;
        save(&current, &imported).unwrap();
        assert_eq!(load(&current).unwrap(), imported);
        assert_eq!(load(&legacy).unwrap(), initial);
        fs::remove_file(current).unwrap();
        fs::remove_file(legacy).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
