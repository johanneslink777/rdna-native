use anyhow::{Context, Result, bail};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::{
    D3D_SHADER_MODEL_6_6, D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_D3D12_OPTIONS7,
    D3D12_FEATURE_DATA_D3D12_OPTIONS5, D3D12_FEATURE_DATA_D3D12_OPTIONS7,
    D3D12_FEATURE_DATA_SHADER_MODEL, D3D12_FEATURE_SHADER_MODEL, D3D12CreateDevice, ID3D12Device,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::w;
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn quiet_command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

pub fn unique_id() -> String {
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{}-{}-{}",
        now.as_millis(),
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn replace_file(source: &Path, target: &Path) -> Result<()> {
    move_file(
        source,
        target,
        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
    )
}

pub fn move_new_file(source: &Path, target: &Path) -> Result<()> {
    move_file(source, target, MOVEFILE_WRITE_THROUGH)
}

fn move_file(source: &Path, target: &Path, flags: u32) -> Result<()> {
    let source: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
    let target: Vec<_> = target.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: Both paths are backed by NUL-terminated UTF-16 for the call.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), flags) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

pub fn resolved_path(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        bail!(
            "Choose an absolute path without parent traversal: {}",
            path.display()
        );
    }
    let ancestor = path
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .context("Path has no existing ancestor")?;
    let suffix = path.strip_prefix(ancestor)?;
    let resolved = fs::canonicalize(ancestor)?;
    if suffix.as_os_str().is_empty() {
        return Ok(resolved);
    }
    Ok(resolved.join(suffix))
}

pub fn outside(path: &Path, root: &Path, description: &str) -> Result<()> {
    if !root.as_os_str().is_empty() && resolved_path(path)?.starts_with(resolved_path(root)?) {
        bail!("{description} must be outside {}", root.display());
    }
    Ok(())
}

pub fn open_folder(path: &Path) -> Result<()> {
    if !path.is_dir() {
        bail!("Folder does not exist: {}", path.display());
    }
    let explorer = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .context("Windows did not provide SystemRoot")?
        .join("explorer.exe");
    Command::new(explorer)
        .arg(path)
        .spawn()
        .with_context(|| format!("Opening {}", path.display()))?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub name: String,
    pub dedicated: u64,
    pub pci: String,
}

#[derive(Clone, Debug, Default)]
pub struct Hardware {
    pub cpu: String,
    pub ram: u64,
    pub ram_available: u64,
    pub commit_limit: u64,
    pub commit_available: u64,
    pub adapters: Vec<Adapter>,
}

fn read_cpu() -> String {
    let mut value = [0u16; 256];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: The pointers address writable buffers for the documented byte count.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result.0 == 0 {
        let length = value
            .iter()
            .position(|&word| word == 0)
            .unwrap_or(value.len());
        return String::from_utf16_lossy(&value[..length]).trim().to_owned();
    }
    std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "Unavailable".into())
}

pub fn hardware() -> Hardware {
    let mut result = Hardware {
        cpu: read_cpu(),
        ..Default::default()
    };
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: memory is initialized with its size and remains valid for the call.
    if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
        result.ram = memory.ullTotalPhys;
        result.ram_available = memory.ullAvailPhys;
        result.commit_limit = memory.ullTotalPageFile;
        result.commit_available = memory.ullAvailPageFile;
    }
    // SAFETY: DXGI returns owned COM interfaces and fills value descriptors.
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            for index in 0..32 {
                let Ok(adapter) = factory.EnumAdapters1(index) else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let length = desc
                    .Description
                    .iter()
                    .position(|&word| word == 0)
                    .unwrap_or(desc.Description.len());
                result.adapters.push(Adapter {
                    name: String::from_utf16_lossy(&desc.Description[..length]),
                    dedicated: desc.DedicatedVideoMemory as u64,
                    pci: format!("{:04X}:{:04X}", desc.VendorId, desc.DeviceId),
                });
            }
        }
    }
    result
        .adapters
        .sort_by_key(|adapter| std::cmp::Reverse(adapter.dedicated));
    result
}

pub fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

pub fn gpu_capabilities() -> Result<String> {
    // SAFETY: DXGI returns owned interfaces. Feature queries receive initialized, correctly sized structures.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut results = Vec::new();
        for index in 0..32 {
            let Ok(adapter) = factory.EnumAdapters1(index) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let length = desc
                .Description
                .iter()
                .position(|&word| word == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..length]);
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).is_err() {
                results.push(format!("{name} · Windows D3D12 device unavailable"));
                continue;
            }
            let Some(device) = device else { continue };
            let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL {
                HighestShaderModel: D3D_SHADER_MODEL_6_6,
            };
            let mut dxr = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
            let mut mesh = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            let shader_ok = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_SHADER_MODEL,
                    (&mut sm as *mut D3D12_FEATURE_DATA_SHADER_MODEL).cast(),
                    std::mem::size_of_val(&sm) as u32,
                )
                .is_ok()
                && sm.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
            let dxr_ok = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS5,
                    (&mut dxr as *mut D3D12_FEATURE_DATA_D3D12_OPTIONS5).cast(),
                    std::mem::size_of_val(&dxr) as u32,
                )
                .is_ok();
            let mesh_ok = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS7,
                    (&mut mesh as *mut D3D12_FEATURE_DATA_D3D12_OPTIONS7).cast(),
                    std::mem::size_of_val(&mesh) as u32,
                )
                .is_ok();
            let reported = |available: bool| if available { "yes" } else { "unavailable" };
            results.push(format!(
                "{name} · shader model 6.6 {} · DXR 1.1 {} · mesh shaders {}",
                reported(shader_ok),
                reported(dxr_ok && dxr.RaytracingTier.0 >= 11),
                reported(mesh_ok && mesh.MeshShaderTier.0 >= 10)
            ));
        }
        if results.is_empty() {
            bail!("No hardware adapter was available for this Windows D3D12 probe");
        }
        Ok(results.join("\n"))
    }
}

pub fn local_time(seconds: &str) -> String {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let Some(ticks) = seconds
        .trim()
        .parse::<u64>()
        .ok()
        .and_then(|s| s.checked_add(11_644_473_600))
        .and_then(|s| s.checked_mul(10_000_000))
    else {
        return "Unknown date".into();
    };
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: all inputs and outputs are initialized and have the expected types.
    let ok = unsafe {
        FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
    };
    if !ok {
        return "Unknown date".into();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
    )
}
