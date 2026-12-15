use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::config::{
    self, BuildVersion, Console, Experiment, FrameGeneration, Session, Settings, Upscaler,
};
use crate::platform::{outside, quiet_command, resolved_path, unique_id};

pub const EXECUTABLE: &str = "RDNANative.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sdk {
    Agility,
    FidelityFx,
    XeSS,
}

impl Sdk {
    pub fn label(self) -> &'static str {
        match self {
            Self::Agility => "Agility SDK 1.620.2",
            Self::FidelityFx => "FidelityFX SDK 2.4.0",
            Self::XeSS => "Intel XeSS Frame Generation 3.0.2",
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Self::Agility => "D3D12",
            Self::FidelityFx => "fsr",
            Self::XeSS => "xess",
        }
    }

    fn store(self) -> &'static str {
        match self {
            Self::Agility => "Agility-1.620.2",
            Self::FidelityFx => "FidelityFX-2.4.0",
            Self::XeSS => "XeSS-3.0.2",
        }
    }

    fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Agility => &[
                (
                    "D3D12Core.dll",
                    "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0",
                ),
                (
                    "d3d12SDKLayers.dll",
                    "3140822f550003d322b0a0681e0c40af7364c561296a1d7eeb96b3258c9cd32d",
                ),
            ],
            Self::FidelityFx => &[
                (
                    "amd_fidelityfx_loader_dx12.dll",
                    "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb",
                ),
                (
                    "amd_fidelityfx_upscaler_dx12.dll",
                    "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace",
                ),
                (
                    "amd_fidelityfx_framegeneration_dx12.dll",
                    "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6",
                ),
            ],
            Self::XeSS => &[
                (
                    "libxess_fg.dll",
                    "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27",
                ),
                (
                    "libxell.dll",
                    "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7",
                ),
            ],
        }
    }

    pub fn explicit(self, settings: &Settings) -> Option<&Path> {
        match self {
            Self::Agility => &settings.agility,
            Self::FidelityFx => &settings.fsr,
            Self::XeSS => &settings.xess,
        }
        .as_deref()
    }

    pub fn set(self, settings: &mut Settings, path: Option<PathBuf>) {
        match self {
            Self::Agility => settings.agility = path,
            Self::FidelityFx => settings.fsr = path,
            Self::XeSS => settings.xess = path,
        }
    }
}

pub const SDK_LIST: [Sdk; 3] = [Sdk::Agility, Sdk::FidelityFx, Sdk::XeSS];

pub fn sha256(path: &Path) -> Result<String> {
    let mut file =
        BufReader::new(File::open(path).with_context(|| format!("Opening {}", path.display()))?);
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn embedded_version(bytes: &[u8]) -> Option<String> {
    for (open, pair) in bytes.windows(2).enumerate() {
        if pair != b" (" || open < 5 {
            continue;
        }
        let word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+');
        let start = bytes[open.saturating_sub(48)..open]
            .iter()
            .rposition(|&b| !word(b))
            .map_or(open.saturating_sub(48), |index| {
                open.saturating_sub(48) + index + 1
            });
        let Ok(version) = std::str::from_utf8(&bytes[start..open]) else {
            continue;
        };
        let core = version.split(['-', '+']).next().unwrap_or_default();
        if core.split('.').count() != 3 || !core.split('.').all(|part| part.parse::<u32>().is_ok())
        {
            continue;
        }
        let tail = &bytes[open + 2..bytes.len().min(open + 54)];
        let Some(close) = tail.iter().position(|&b| b == b')') else {
            continue;
        };
        let Ok(commit) = std::str::from_utf8(&tail[..close]) else {
            continue;
        };
        let digest = commit.strip_suffix("-dirty").unwrap_or(commit);
        if matches!(digest.len(), 7 | 40) && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(format!("RDNANative {version} ({commit})"));
        }
    }
    None
}

pub fn inspect_runtime(path: &Path) -> Result<(String, Option<String>)> {
    let path = validate_runtime(path)?;
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut version = None;
    let mut buffer = vec![0; 64 * 1024 + 128];
    let mut carry = 0;
    loop {
        let count = file.read(&mut buffer[carry..])?;
        if count == 0 {
            break;
        }
        let end = carry + count;
        hash.update(&buffer[carry..end]);
        if version.is_none() {
            version = embedded_version(&buffer[..end]);
            carry = 128.min(end);
            buffer.copy_within(end - carry..end, 0);
        }
    }
    Ok((format!("{:x}", hash.finalize()), version))
}

fn validate_pe(path: &Path) -> Result<()> {
    let mut file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        bail!("Expected a Windows executable: {}", path.display());
    }
    let pe = u32::from_le_bytes(dos[60..64].try_into()?) as u64;
    let mut header = [0; 26];
    file.seek(SeekFrom::Start(pe))?;
    file.read_exact(&mut header)?;
    if &header[..4] != b"PE\0\0"
        || header[4..6] != [0x64, 0x86]
        || header[24..26] != [0x0b, 0x02]
        || header[23] & 0x20 != 0
    {
        bail!("Expected a Windows x64 executable: {}", path.display());
    }
    Ok(())
}

pub fn validate_runtime(path: &Path) -> Result<PathBuf> {
    if !path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(EXECUTABLE))
    {
        bail!("Select {EXECUTABLE}");
    }
    let path = resolved_path(path)?;
    validate_pe(&path)?;
    Ok(path)
}

fn manifest_target(contents: &str) -> Option<&str> {
    for suffix in contents.split("<Executable").skip(1) {
        if !suffix.starts_with(char::is_whitespace) {
            continue;
        }
        let head = suffix.split('>').next()?;
        for (index, _) in head.match_indices("Name") {
            if index > 0 && !head[..index].ends_with(char::is_whitespace) {
                continue;
            }
            let Some(value) = head[index + 4..].trim_start().strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let quote = value.chars().next()?;
            if quote != '"' && quote != '\'' {
                continue;
            }
            return value[1..].split_once(quote).map(|(value, _)| value);
        }
    }
    None
}

pub fn game_executable(path: &Path) -> Result<PathBuf> {
    let path = resolved_path(path)?;
    if path.is_file() {
        validate_pe(&path)?;
        return Ok(path);
    }
    let manifest = path.join("MicrosoftGame.config");
    let file = File::open(&manifest)
        .context("Choose the folder with MicrosoftGame.config, or select the game executable")?;
    let mut contents = String::new();
    file.take(1024 * 1024).read_to_string(&mut contents)?;
    let relative = Path::new(
        manifest_target(&contents).context("No executable entry in MicrosoftGame.config")?,
    );
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        bail!("The game manifest executable must be inside its install folder");
    }
    let executable = resolved_path(&path.join(relative))?;
    if !executable.starts_with(&path) {
        bail!("The game manifest points outside its install folder");
    }
    validate_pe(&executable)?;
    Ok(executable)
}

#[derive(Clone, Debug)]
pub struct Build {
    pub path: PathBuf,
    pub label: String,
}

pub fn retired(path: &Path) -> bool {
    path.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("xess-sr-")
    })
}

pub fn discover(settings: &Settings) -> Vec<Build> {
    [
        ("development", "Development · RDNA Native"),
        ("stable", "Stable · RDNA Native"),
    ]
    .into_iter()
    .filter_map(|(channel, label)| {
        let path = validate_runtime(&settings.lab.join(channel).join(EXECUTABLE)).ok()?;
        Some(Build {
            path,
            label: label.into(),
        })
    })
    .collect()
}

pub fn read_version(path: &Path) -> Result<BuildVersion> {
    let executable = validate_runtime(path)?;
    let sha256 = sha256(&executable)?;
    let output = quiet_command(&executable).arg("--version").output()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success()
        || !version.starts_with("RDNANative ")
        || version.len() > 160
        || version.chars().any(char::is_control)
    {
        bail!("The selected executable did not identify itself as RDNA Native");
    }
    Ok(BuildVersion { sha256, version })
}

pub fn verify_sdk(sdk: Sdk, dir: &Path) -> Result<()> {
    for (name, expected) in sdk.files() {
        let path = dir.join(name);
        if sha256(&path)? != *expected {
            bail!(
                "{} has a different SHA-256 from the pinned SDK file",
                path.display()
            );
        }
    }
    Ok(())
}

pub fn sdk_source(sdk: Sdk, settings: &Settings) -> Result<PathBuf> {
    if let Some(dir) = sdk.explicit(settings) {
        let dir = resolved_path(dir)?;
        verify_sdk(sdk, &dir)?;
        return Ok(dir);
    }
    let mut sources = Vec::new();
    if let Some(parent) = settings.build.as_deref().and_then(Path::parent) {
        sources.push(parent.join(sdk.folder()));
    }
    sources.push(settings.sdk_store.join(sdk.store()));
    sources.push(settings.lab.join("runtime").join(sdk.folder()));
    sources
        .into_iter()
        .find(|dir| dir.is_dir() && verify_sdk(sdk, dir).is_ok())
        .with_context(|| format!("{} missing or not checksum verified", sdk.label()))
}

fn game_root(settings: &Settings, title: &Path) -> Result<PathBuf> {
    if let Some(game) = settings.game.as_deref().filter(|game| game.is_dir()) {
        resolved_path(game)
    } else {
        Ok(title
            .parent()
            .context("Game executable has no parent")?
            .to_owned())
    }
}

pub fn install(sdk: Sdk, settings: &Settings) -> Result<PathBuf> {
    let runtime = validate_runtime(
        settings
            .build
            .as_deref()
            .context("Select a trusted runtime first")?,
    )?;
    let subcommand = match sdk {
        Sdk::Agility => "get-d3d12",
        Sdk::FidelityFx => "get-fsr",
        Sdk::XeSS => bail!("Choose a folder extracted from Intel's official XeSS 3.0.2 SDK"),
    };
    let dir = resolved_path(&settings.sdk_store.join(sdk.store()))?;
    outside(&dir, &settings.project, "SDK store")?;
    if let Some(game) = &settings.game {
        let root = if game.is_file() {
            game.parent().unwrap_or(game)
        } else {
            game.as_path()
        };
        outside(&dir, root, "SDK store")?;
    }
    for (name, expected) in sdk.files() {
        let file = dir.join(name);
        if file.exists() && sha256(&file)? != *expected {
            bail!("The SDK store already has a different {name}. Choose a fresh SDK store.");
        }
    }
    let output = quiet_command(&runtime)
        .arg(subcommand)
        .arg("--dir")
        .arg(&dir)
        .output()?;
    if !output.status.success() {
        let details = format!(
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        bail!(
            "{} setup failed. {}",
            sdk.label(),
            details.chars().take(2400).collect::<String>().trim()
        );
    }
    verify_sdk(sdk, &dir)?;
    Ok(dir)
}

fn prepare_agility(settings: &Settings, runtime: &Path, game: &Path) -> Result<()> {
    if settings.use_windows_d3d12 {
        return Ok(());
    }
    let folder = runtime
        .parent()
        .context("Runtime directory unavailable")?
        .join("D3D12");
    outside(&folder, game, "Agility SDK destination")?;
    if verify_sdk(Sdk::Agility, &folder).is_ok() {
        return Ok(());
    }
    let source = sdk_source(Sdk::Agility, settings)?;
    for (name, expected) in Sdk::Agility.files() {
        let target = folder.join(name);
        if target.exists() && sha256(&target)? != *expected {
            bail!(
                "{} contains a different Agility SDK. Select another build or explicitly use Windows D3D12.",
                folder.display()
            );
        }
    }
    fs::create_dir_all(&folder)?;
    for (name, expected) in Sdk::Agility.files() {
        let target = folder.join(name);
        if target.is_file() {
            continue;
        }
        let temporary = folder.join(format!(".rdna-{}.tmp", unique_id()));
        let copied = (|| -> Result<()> {
            let mut input = File::open(source.join(name))?;
            let mut output = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
            std::io::copy(&mut input, &mut output)?;
            drop(output);
            if sha256(&temporary)? != *expected {
                bail!("Verified source changed while copying {name}");
            }
            crate::platform::move_new_file(&temporary, &target)
        })();
        if copied.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        copied.with_context(|| format!("Preparing {}", target.display()))?;
    }
    verify_sdk(Sdk::Agility, &folder)
}

pub struct LaunchPlan {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub env: BTreeMap<String, OsString>,
    pub directory: PathBuf,
    pub game_root: PathBuf,
    pub agility: Option<PathBuf>,
}

impl LaunchPlan {
    pub fn describe(&self) -> Result<String> {
        let args: Vec<_> = self
            .args
            .iter()
            .map(|value| value.to_string_lossy())
            .collect();
        let env: BTreeMap<_, _> = self
            .env
            .iter()
            .map(|(key, value)| (key, value.to_string_lossy()))
            .collect();
        Ok(serde_json::to_string_pretty(&serde_json::json!({
            "executable": self.executable,
            "arguments": args,
            "working_directory": self.directory,
            "environment_overrides": env,
            "agility_directory": self.agility,
        }))?)
    }
}

fn validate_output(value: &str) -> Result<()> {
    if matches!(value, "native" | "720p" | "900p" | "1080p" | "1440p" | "4k") {
        return Ok(());
    }
    let (width, height) = value
        .split_once('x')
        .context("Output must be a supported preset or WIDTHxHEIGHT")?;
    if [width, height]
        .iter()
        .all(|n| n.parse::<u32>().is_ok_and(|n| (1..=16_384).contains(&n)))
    {
        return Ok(());
    }
    bail!("Output dimensions must be positive integers up to 16384");
}

pub fn validate_graphics(g: &config::Graphics) -> Result<()> {
    if g.upscaler == Upscaler::Native && g.generation != FrameGeneration::Off {
        bail!(
            "Native / Off bypasses frame-generation inputs. Choose FSR with the native preset for 1:1 rendering and FG, or turn FG off."
        )
    }
    if g.upscaler == Upscaler::Fsr && !config::FSR_PRESETS.contains(&g.fsr_quality.as_str()) {
        bail!("Select a supported FSR quality mode")
    }
    if g.fps_cap > 500 {
        bail!("Choose Uncapped or a custom limit of 1–500 FPS")
    }
    Ok(())
}

pub fn launch_plan(settings: &Settings) -> Result<LaunchPlan> {
    let executable = validate_runtime(
        settings
            .build
            .as_deref()
            .context("Select a runtime on Home")?,
    )?;
    let title = game_executable(
        settings
            .game
            .as_deref()
            .context("Select the game in Settings")?,
    )?;
    let game_root = game_root(settings, &title)?;
    outside(&executable, &game_root, "Runtime executable")?;
    for (path, label) in [
        (&settings.lab, "Lab"),
        (&settings.data, "Data folder"),
        (&settings.cache, "Cache folder"),
        (&settings.lab.join("logs"), "Log folder"),
        (&settings.lab.join("screenshots"), "Screenshot folder"),
    ] {
        outside(path, &game_root, label)?;
        outside(path, &settings.project, label)?;
    }
    let g = &settings.graphics;
    if retired(&executable) {
        bail!("Select the current Development build on Home.")
    }
    validate_graphics(g)?;
    validate_output(&g.output)?;
    if g.stream_budget > 65_536 {
        bail!("FPS cap or streaming budget is out of range");
    }
    let mut args = vec![OsString::from("play"), title.into_os_string()];
    if g.console == Console::SeriesS {
        args.push("--series-s".into());
    }
    args.extend(["--res".into(), g.output.clone().into()]);
    let mut variables: BTreeMap<String, OsString> = config::parse_overrides(&settings.overrides)?
        .into_iter()
        .map(|(key, value)| (key, value.into()))
        .collect();
    let mut set = |key: &str, value: &str| {
        variables.insert(key.into(), value.into());
    };
    let switch = |enabled| if enabled { "1" } else { "0" };
    settings.controls.ini()?;
    set("LARP_CONTROLS", settings.controls.device.mode());
    set("LARP_PROMPTS", "auto");
    set("LARP_HW_RT", switch(g.hardware_rt));
    set("LARP_HDR", switch(g.hdr));
    set("LARP_PERF_OVERLAY", switch(g.overlay));
    set("LARP_DISPLAY_MODE", g.display.value());
    let filter = settings.log_filter.trim();
    if filter.len() > 256 || filter.chars().any(char::is_control) {
        bail!("Logging filter is invalid");
    }
    set("LARP_LOG", if filter.is_empty() { "info" } else { filter });
    if settings.dred {
        set("LARP_D3D12_DRED", "1");
    }
    if settings.use_windows_d3d12 {
        set("LARP_AGILITY", "0");
    }
    if settings.experiment != Experiment::RuntimeDefaults {
        set("RDNA_SHARED_FLIGHT_HAZARDS", "0");
        set(
            "RDNA2_HAZARD_INDEX",
            switch(settings.experiment == Experiment::HazardIndex),
        );
    }
    if matches!(
        settings.experiment,
        Experiment::ShaderReference
            | Experiment::VBufferWithoutCounters
            | Experiment::NativeIntegerLowering
    ) {
        set(
            "RDNA_VBUFFER_NO_COUNTERS",
            switch(settings.experiment == Experiment::VBufferWithoutCounters),
        );
        set(
            "RDNA_NATIVE_INTEGER_LOWERING",
            switch(settings.experiment == Experiment::NativeIntegerLowering),
        );
    }
    if g.upscaler == Upscaler::Fsr {
        set("LARP_UPSCALER", "fsr");
        args.extend(["--dlss".into(), g.fsr_quality.clone().into()]);
    } else {
        set("LARP_UPSCALER", "off");
    }
    // Even an uncapped launch must override the saved console rate.
    // 1000 is the runtime's no-wait sentinel and a valid legacy title value.
    set(
        "LARP_FRAME_RATE",
        &if g.fps_cap == 0 { 1000 } else { g.fps_cap }.to_string(),
    );
    if let Some(value) = g.sharpening.filter(|_| g.upscaler == Upscaler::Fsr) {
        set("LARP_SHARPENING", &format!("{:.2}", value.clamp(0.0, 0.6)));
    }
    if let Some(value) = g.fsr_scale.filter(|_| g.upscaler == Upscaler::Fsr) {
        set(
            "LARP_UPSCALER_SCALE",
            &format!("{:.3}", value.clamp(0.5, 1.0)),
        );
    }
    if let Some(value) = g.anisotropy.filter(|value| matches!(value, 4 | 8 | 16)) {
        set("LARP_TEXTURE_ANISOTROPY", &value.to_string());
    }
    if g.mip_compensation && g.upscaler == Upscaler::Fsr {
        set("LARP_TEXTURE_MIP_COMPENSATION", "1");
    }
    if let Some(value) = g.mip_bias {
        set(
            "LARP_TEXTURE_MIP_BIAS",
            &format!("{:.2}", value.clamp(-0.5, 0.5)),
        );
    }
    if let Some(value) = g.texture_detail {
        set("LARP_TEXTURE_DETAIL", &value.min(2).to_string());
    }
    if let Some(value) = g.native_scale.filter(|_| g.upscaler == Upscaler::Native) {
        const SCALES: &[&str] = &["1/1", "3/4", "2/3"];
        if let Some(scale) = SCALES.get(value as usize) {
            set("LARP_SET_SCALING_MODE", scale);
        }
    }
    if let Some(value) = g.motion_blur {
        set("LARP_SET_MOTION_BLUR", if value { "on" } else { "off" });
    }
    if g.generation == FrameGeneration::XeSS {
        // Only the proxy generates. A saved internal generator must stay off.
        set("LARP_FRAME_GENERATION", "off");
    }
    match g.generation {
        FrameGeneration::Off => args.extend(["--framegen".into(), "off".into()]),
        FrameGeneration::Fsr => args.extend([
            "--fg-type".into(),
            "fsr".into(),
            "--framegen".into(),
            "2".into(),
        ]),
        FrameGeneration::XeSS => args.extend([
            "--fg-type".into(),
            "xess".into(),
            "--framegen".into(),
            "2".into(),
        ]),
    }
    if g.fps_cap > 0 {
        args.extend(["--fps".into(), g.fps_cap.to_string().into()]);
    }
    if g.stream_budget > 0 {
        args.extend(["--stream-budget".into(), g.stream_budget.to_string().into()]);
    }
    if settings.skip_title_intro {
        args.extend(["--".into(), "-skipToIIS".into()]);
    }
    for (key, path) in [
        ("VICTORY_HOME", &settings.lab),
        ("RDNA_DATA_DIR", &settings.data),
        ("RDNA_CACHE_DIR", &settings.cache),
    ] {
        variables.insert(key.into(), path.as_os_str().to_owned());
    }
    let digest = Sha256::digest(settings.controls.ini()?.as_bytes());
    variables.insert(
        "LARP_CONTROLS_INI".into(),
        settings
            .data
            .join("launcher-controls")
            .join(format!("{digest:x}.ini"))
            .into_os_string(),
    );
    variables.insert(
        "LARP_DATA_DIR".into(),
        settings.data.clone().into_os_string(),
    );
    variables.insert(
        "LARP_CACHE_DIR".into(),
        settings.cache.clone().into_os_string(),
    );
    variables.insert(
        "LARP_SCREENSHOT_DIR".into(),
        settings.lab.join("screenshots").into_os_string(),
    );
    let agility = if settings.use_windows_d3d12 {
        None
    } else {
        Some(
            executable
                .parent()
                .context("Runtime directory unavailable")?
                .join("D3D12"),
        )
    };
    Ok(LaunchPlan {
        executable,
        args,
        env: variables,
        directory: settings.lab.clone(),
        game_root,
        agility,
    })
}

pub fn prepared_plan(settings: &Settings) -> Result<LaunchPlan> {
    let mut plan = launch_plan(settings)?;
    let graphics = &settings.graphics;
    if graphics.upscaler == Upscaler::Fsr || graphics.generation == FrameGeneration::Fsr {
        plan.env.insert(
            "LARP_FSR_PATH".into(),
            sdk_source(Sdk::FidelityFx, settings)?.into_os_string(),
        );
    }
    if graphics.generation == FrameGeneration::XeSS {
        plan.env.insert(
            "LARP_XESS_PATH".into(),
            sdk_source(Sdk::XeSS, settings)?.into_os_string(),
        );
    }
    Ok(plan)
}

fn runtime_command(executable: &Path, variables: &BTreeMap<String, OsString>) -> Command {
    let mut command = quiet_command(executable);
    for (key, _) in env::vars_os() {
        let upper = key.to_string_lossy().to_ascii_uppercase();
        if ["LARP_", "VICTORY_", "RDNA_", "VKD3D_"]
            .iter()
            .any(|prefix| upper.starts_with(prefix))
        {
            command.env_remove(key);
        }
    }
    command.envs(variables);
    command
}

pub fn play(settings: &Settings) -> Result<(Child, Session)> {
    launch(settings, None)
}

pub fn launch(settings: &Settings, preparation: Option<bool>) -> Result<(Child, Session)> {
    let mut plan = prepared_plan(settings)?;
    if let Some(verify) = preparation {
        // Keep the pipeline identity and profile used by normal gameplay.
        plan.env.insert("LARP_PRELOAD".into(), "1".into());
        plan.env.insert("LARP_PRELOAD_THREADS".into(), "2".into());
        if verify {
            plan.env
                .insert("LARP_WARM_MANIFEST".into(), "verify".into());
        }
    }
    prepare_agility(settings, &plan.executable, &plan.game_root)?;
    for directory in [&settings.lab.join("logs"), &settings.data, &settings.cache] {
        fs::create_dir_all(directory)?;
    }
    let id = unique_id();
    let mut controls = PathBuf::from(&plan.env["LARP_CONTROLS_INI"]);
    outside(&controls, &plan.game_root, "Controls")?;
    outside(&controls, &settings.project, "Controls")?;
    let text = settings.controls.ini()?;
    // An F10 edit belongs to that session. Never overwrite it or block the next launch.
    if controls.try_exists()?
        && (controls.metadata()?.len() != text.len() as u64
            || fs::read(&controls)? != text.as_bytes())
    {
        controls.set_file_name(format!("session-{id}.ini"));
        plan.env.insert(
            "LARP_CONTROLS_INI".into(),
            controls.clone().into_os_string(),
        );
    }
    if !controls.try_exists()? {
        fs::create_dir_all(controls.parent().unwrap())?;
        let temp = controls.with_file_name(format!(".{id}.tmp"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        crate::platform::move_new_file(&temp, &controls)?;
    }
    let log_dir = plan.directory.join("logs");
    let console = log_dir.join(format!("launcher-{id}.log"));
    let live = log_dir.join(format!("launcher-{id}.live"));
    let launch_manifest = log_dir.join(format!("launcher-{id}.launch.json"));
    let session_info = if preparation.is_none() {
        crate::bench::configure_hotkey(settings, &mut plan, &id)?
    } else {
        None
    };
    plan.env
        .insert("LARP_LIVE_FILE".into(), live.clone().into_os_string());
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&launch_manifest)?
        .write_all(plan.describe()?.as_bytes())?;
    let writer = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&console)?;
    let child = runtime_command(&plan.executable, &plan.env)
        .current_dir(&plan.directory)
        .args(&plan.args)
        .stdout(Stdio::from(writer.try_clone()?))
        .stderr(Stdio::from(writer))
        .spawn()
        .with_context(|| {
            format!(
                "Could not start RDNA Native. Launch details at {}",
                launch_manifest.display()
            )
        })?;
    let session = Session {
        id,
        console_log: console,
        live_file: live,
        build: plan.executable,
        experiment: settings.experiment,
        generation: settings.graphics.generation,
        graphics: Some(settings.graphics.clone()),
        exit_code: None,
        exit_unix: None,
        pid: Some(child.id()),
        launch_manifest: Some(launch_manifest),
        data_dir: Some(settings.data.clone()),
    };
    if let Some(mut info) = session_info {
        info.session = Some(session.clone());
        if let Err(error) = crate::bench::save_launch(settings, &session.id, &info) {
            // The game is already running. A metadata write failure must not
            // discard its child handle or make the launcher lose track of it.
            eprintln!("Could not save capture metadata: {error:#}");
        }
    }
    Ok((child, session))
}

pub fn session_log(session: &Session) -> PathBuf {
    if let Ok(info) = fs::read_to_string(&session.live_file) {
        if let Some(path) = info
            .lines()
            .find_map(|line| line.strip_prefix("log="))
            .map(PathBuf::from)
        {
            if path.is_file() {
                return path;
            }
        }
    }
    session.console_log.clone()
}

pub fn log_files(settings: &Settings) -> Vec<PathBuf> {
    let mut logs = Vec::new();
    for dir in [settings.lab.join("logs"), settings.data.clone()] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if (path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
                    || path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.ends_with(".launch.json")))
                    && path.is_file()
                {
                    logs.push(path);
                } else if path.is_dir() {
                    let crash = path.join("crashes.log");
                    if crash.is_file() {
                        logs.push(crash);
                    }
                }
            }
        }
    }
    if let Some(session) = &settings.session {
        logs.push(session_log(session));
    }
    logs.sort();
    logs.dedup();
    logs.sort_by_cached_key(|path| {
        std::cmp::Reverse(path.metadata().and_then(|meta| meta.modified()).ok())
    });
    logs
}

pub fn read_log(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(256 * 1024);
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    file.take(256 * 1024).read_to_end(&mut data)?;
    let text = String::from_utf8_lossy(&data);
    Ok(if start > 0 {
        text.split_once('\n')
            .map_or(text.as_ref(), |(_, rest)| rest)
            .to_owned()
    } else {
        text.into_owned()
    })
}

pub fn export_diagnostics(settings: &Settings) -> Result<String> {
    let runtime = validate_runtime(settings.build.as_deref().context("Select a runtime")?)?;
    let directory = resolved_path(&settings.lab)?;
    outside(&directory, &settings.project, "Diagnostic destination")?;
    if let Some(game) = &settings.game {
        outside(
            &directory,
            &game_root(settings, &game_executable(game)?)?,
            "Diagnostic destination",
        )?;
    }
    fs::create_dir_all(&directory)?;
    let variables = BTreeMap::from([
        ("VICTORY_HOME".into(), settings.lab.clone().into_os_string()),
        (
            "LARP_DATA_DIR".into(),
            settings.data.clone().into_os_string(),
        ),
        (
            "RDNA_DATA_DIR".into(),
            settings.data.clone().into_os_string(),
        ),
    ]);
    let output = runtime_command(&runtime, &variables)
        .current_dir(&directory)
        .arg("zip-logs")
        .output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_package_preflight_when_configured() {
        let Some(path) = std::env::var_os("RDNA_TEST_LAUNCHER_CONFIG") else {
            return;
        };
        let mut settings = config::load(Path::new(&path)).unwrap();
        let normal = discover(&settings);
        assert_eq!(normal.len(), 2);
        assert!(normal[0].label.starts_with("Development"));
        assert!(normal[1].label.starts_with("Stable"));
        assert!(normal.iter().all(|b| !retired(&b.path)));
        settings.build = Some(normal[0].path.clone());
        settings.graphics.upscaler = Upscaler::Fsr;
        settings.graphics.generation = FrameGeneration::Off;
        assert_eq!(settings.experiment, Experiment::ShaderReference);
        let plan = prepared_plan(&settings).unwrap();
        assert_eq!(plan.env["RDNA_SHARED_FLIGHT_HAZARDS"], "0");
        assert_eq!(plan.env["RDNA_NATIVE_INTEGER_LOWERING"], "0");
        assert_eq!(plan.env["RDNA_VBUFFER_NO_COUNTERS"], "0");
        for sdk in SDK_LIST {
            verify_sdk(sdk, &sdk_source(sdk, &settings).unwrap()).unwrap();
        }
        settings.graphics.generation = FrameGeneration::XeSS;
        let fg = prepared_plan(&settings).unwrap();
        assert!(fg.env.contains_key("LARP_XESS_PATH"));
        assert!(fg.env.contains_key("LARP_FSR_PATH"));
        assert_eq!(fg.env["LARP_FRAME_GENERATION"], "off");
        assert!(
            fg.args
                .windows(2)
                .any(|p| p[0] == "--fg-type" && p[1] == "xess")
        );
        assert!(
            fg.args
                .windows(2)
                .any(|p| p[0] == "--framegen" && p[1] == "2")
        );
        settings.graphics.generation = FrameGeneration::Fsr;
        let alternative = prepared_plan(&settings).unwrap();
        assert!(!alternative.env.contains_key("LARP_XESS_PATH"));
        assert!(
            alternative
                .args
                .windows(2)
                .any(|p| p[0] == "--fg-type" && p[1] == "fsr")
        );
        assert_eq!(plan.env["LARP_DATA_DIR"], fg.env["LARP_DATA_DIR"]);

        settings.graphics.generation = FrameGeneration::Off;
        settings.graphics.fsr_scale = Some(0.77);
        settings.graphics.sharpening = Some(0.25);
        settings.graphics.texture_detail = Some(0);
        settings.graphics.anisotropy = Some(8);
        settings.graphics.mip_bias = Some(-0.25);
        settings.graphics.mip_compensation = true;
        settings.graphics.motion_blur = Some(false);
        let quality = prepared_plan(&settings).unwrap();
        assert_eq!(quality.env["LARP_UPSCALER_SCALE"], "0.770");
        assert_eq!(quality.env["LARP_SHARPENING"], "0.25");
        assert_eq!(quality.env["LARP_TEXTURE_DETAIL"], "0");
        assert_eq!(quality.env["LARP_TEXTURE_ANISOTROPY"], "8");
        assert_eq!(quality.env["LARP_TEXTURE_MIP_BIAS"], "-0.25");
        assert_eq!(quality.env["LARP_TEXTURE_MIP_COMPENSATION"], "1");
        assert_eq!(quality.env["LARP_SET_MOTION_BLUR"], "off");
        settings.graphics.upscaler = Upscaler::Native;
        settings.graphics.native_scale = Some(1);
        let native = prepared_plan(&settings).unwrap();
        assert!(!native.env.contains_key("LARP_UPSCALER_SCALE"));
        assert!(!native.env.contains_key("LARP_SHARPENING"));
        assert!(!native.env.contains_key("LARP_TEXTURE_MIP_COMPENSATION"));
        assert_eq!(native.env["LARP_SET_SCALING_MODE"], "3/4");

        settings.developer = true;
        assert_eq!(
            discover(&settings)
                .iter()
                .map(|b| &b.path)
                .collect::<Vec<_>>(),
            normal.iter().map(|b| &b.path).collect::<Vec<_>>()
        );
    }

    #[test]
    fn finds_manifest_executable_element_only() {
        assert_eq!(
            manifest_target("<Executables><Executable   Name = 'test.exe'/></Executables>"),
            Some("test.exe")
        );
        assert_eq!(
            manifest_target("<ExecutableList FakeName=\"test.exe\" />"),
            None
        );
    }

    #[test]
    fn output_is_validated() {
        assert!(validate_output("2560x1440").is_ok());
        assert!(validate_output("native").is_ok());
        assert!(validate_output("2560x0").is_err());
        assert!(validate_output("1440 --fps 3").is_err());
    }

    #[test]
    fn reads_clap_build_stamp_from_bytes_without_running_the_file() {
        assert_eq!(
            embedded_version(b"\0other text\0 0.1.0-alpha (0123456-dirty)\0").as_deref(),
            Some("RDNANative 0.1.0-alpha (0123456-dirty)")
        );
        assert!(embedded_version(b"version (experimental)").is_none());
    }

    #[test]
    fn manual_ab_uses_the_same_command_and_changes_only_the_index_switch() {
        let parent = std::env::temp_dir().join(format!("rdna-plan-{}", unique_id()));
        let game = parent.join("Game Folder");
        let bin = parent.join("Build Folder");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&bin).unwrap();
        let fixture = |path: &Path| {
            let mut image = [0; 90];
            image[..2].copy_from_slice(b"MZ");
            image[60] = 64;
            image[64..68].copy_from_slice(b"PE\0\0");
            image[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
            image[88..90].copy_from_slice(&0x020bu16.to_le_bytes());
            fs::write(path, image).unwrap();
        };
        let game_file = game.join("application.exe");
        let exe = bin.join(EXECUTABLE);
        fixture(&game_file);
        fixture(&exe);
        let lab = parent.join("Local Lab");
        let mut settings = Settings {
            project: PathBuf::new(),
            game: Some(game_file.clone()),
            build: Some(exe.clone()),
            lab: lab.clone(),
            cache: lab.join("cache"),
            data: lab.join("data"),
            experiment: Experiment::CopyFallback,
            ..Settings::default()
        };
        let off = launch_plan(&settings).unwrap();
        settings.experiment = Experiment::HazardIndex;
        let on = launch_plan(&settings).unwrap();
        assert_eq!(off.args, on.args);
        assert_eq!(off.env["LARP_CONTROLS"], "auto");
        assert_eq!(off.env["LARP_CONTROLS_INI"], on.env["LARP_CONTROLS_INI"]);
        assert!(Path::new(&off.env["LARP_CONTROLS_INI"]).starts_with(&settings.data));
        assert_eq!(
            off.args[1],
            fs::canonicalize(&game_file).unwrap().as_os_str()
        );
        assert_eq!(off.env["RDNA_SHARED_FLIGHT_HAZARDS"], "0");
        assert_eq!(off.env["RDNA2_HAZARD_INDEX"], "0");
        assert_eq!(on.env["RDNA2_HAZARD_INDEX"], "1");
        assert_eq!(&on.args[on.args.len() - 2..], ["--", "-skipToIIS"]);
        let report: serde_json::Value = serde_json::from_str(&on.describe().unwrap()).unwrap();
        assert_eq!(report["working_directory"], lab.to_str().unwrap());
        assert_eq!(report["environment_overrides"]["RDNA2_HAZARD_INDEX"], "1");
        assert_eq!(
            report["arguments"].as_array().unwrap().last().unwrap(),
            "-skipToIIS"
        );
        settings.skip_title_intro = false;
        let full_intro = launch_plan(&settings).unwrap();
        assert_eq!(full_intro.args, on.args[..on.args.len() - 2]);
        settings.experiment = Experiment::ShaderReference;
        let shader_a = launch_plan(&settings).unwrap();
        for (mode, key) in [
            (
                Experiment::VBufferWithoutCounters,
                "RDNA_VBUFFER_NO_COUNTERS",
            ),
            (
                Experiment::NativeIntegerLowering,
                "RDNA_NATIVE_INTEGER_LOWERING",
            ),
        ] {
            settings.experiment = mode;
            let shader_candidate = launch_plan(&settings).unwrap();
            let different: Vec<_> = shader_a
                .env
                .iter()
                .filter(|(key, value)| shader_candidate.env.get(*key) != Some(*value))
                .map(|(key, _)| key.as_str())
                .collect();
            assert_eq!(different, [key]);
            assert_eq!(shader_a.args, shader_candidate.args);
            assert_eq!(shader_a.env.len(), shader_candidate.env.len());
        }
        assert!(
            on.args
                .windows(2)
                .any(|pair| pair[0] == "--framegen" && pair[1] == "off")
        );
        for &fps in config::FRAME_LIMITS.iter().chain([&73]) {
            settings.graphics.fps_cap = fps;
            let plan = launch_plan(&settings).unwrap();
            assert_eq!(
                plan.env["LARP_FRAME_RATE"].to_str().unwrap(),
                if fps == 0 { 1000 } else { fps }.to_string()
            );
            assert_eq!(plan.args.iter().any(|a| a == "--fps"), fps != 0);
        }
        settings.graphics.upscaler = Upscaler::Native;
        assert_eq!(launch_plan(&settings).unwrap().env["LARP_UPSCALER"], "off");
        settings.graphics.generation = FrameGeneration::XeSS;
        assert!(launch_plan(&settings).is_err());
        settings.graphics.generation = FrameGeneration::Off;
        settings.data = game.join("should-not-write");
        assert!(launch_plan(&settings).is_err());
        for path in [game_file, exe] {
            fs::remove_file(path).unwrap();
        }
        for path in [game, bin, parent] {
            fs::remove_dir(path).unwrap();
        }
    }
}
