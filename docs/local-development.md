# Local development on Windows 11

## Install the build tools

Use PowerShell with Windows Package Manager available. Run these once if the tools are missing.

```powershell
winget install --id Git.Git --exact --source winget
winget install --id Rustlang.Rustup --exact --source winget
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --source winget --override '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.Windows11SDK.26100 --includeRecommended'
```

Visual Studio Build Tools may prompt for elevation to install its system components. Builds, tests, and the DXC install below run as your normal user. If you already have Visual Studio, use its Installer to check for x64/x86 MSVC tools and the Windows 11 SDK. The selected SDK component is 10.0.26100. [Visual Studio Build Tools components](https://learn.microsoft.com/en-us/visualstudio/install/workload-component-id-vs-build-tools?view=visualstudio)

Rustup supplies Cargo and the toolchain selected by `rust-toolchain.toml`, currently Rust `1.98.1` with `x86_64-pc-windows-msvc`. The `larp-gpu` build script compiles the vendored D3D12 Memory Allocator and shim as C++17. MSVC supplies the compiler, linker and delay-load support. The Windows SDK supplies D3D12 headers and import libraries. The application build script compiles the embedded HLSL using DXC at shader model 6.6. `Cargo.lock` pins the Rust dependencies. Python 3 is optional for the release PE verification script. Git for Windows also provides Git Credential Manager for pushes.

## Clone, build, and test

Open a new PowerShell after installation. These commands start from a fresh clone in the requested directory.

```powershell
New-Item -ItemType Directory -Force C:\Development | Out-Null
git clone https://github.com/johanneslink777/rdna-native.git C:\Development\RDNA-Native
Set-Location C:\Development\RDNA-Native
git config --local pull.ff only
git status --short --branch
git rev-parse v0.1.0-alpha
rustup toolchain install
rustup show active-toolchain
.\scripts\Dev.ps1 InstallDxc
.\scripts\Dev.ps1 Build -Release
.\scripts\Dev.ps1 Test -Release
cargo xtask policy
```

The alpha tag resolves to `5527a5c1efd7d269aab9bc801ab685754f681ad8`. The handoff changes only development tooling and documentation, so building its `main` commit builds the alpha runtime. The first release build should produce `target\x86_64-pc-windows-msvc\release\RDNANative.exe` and print its version. The local `Test` action runs the flight-hazard and runtime library tests used for the published alpha. The first build and test may take several minutes while Rust dependencies and the replacement shaders compile.

`InstallDxc` downloads Microsoft's DXC v1.9.2602, checks the archive SHA-256, and extracts it to `%LOCALAPPDATA%\RDNA-Native\tools\dxc-1.9.2602`. `Build` and `Test` locate the installed Visual Studio developer shell and use the pinned DXC. To use a previously verified copy, pass `-DxcPath 'C:\Tools\dxc_2026_02_20\bin\x64\dxc.exe'`. The build wrapper stamps the Git revision and adds `-dirty` for uncommitted changes. [Official DXC release](https://github.com/microsoft/DirectXShaderCompiler/releases/tag/v1.9.2602)

For routine code edits, omit `-Release` to use Cargo's incremental development profile. Keep `target` between builds. Use the optimized release profile for gameplay benchmarks. The alpha inherits a thin-LTO release profile, so release linking remains more expensive than an incremental dev build.

```powershell
.\scripts\Dev.ps1 Build
.\scripts\Dev.ps1 Test
```

For PowerShell environments that restrict scripts, open **x64 Native Tools Command Prompt** for your Visual Studio installation and run `powershell` there. Enter the following commands directly. They preserve your existing execution policy.

```powershell
Set-Location C:\Development\RDNA-Native
$dxc = Join-Path $env:LOCALAPPDATA 'RDNA-Native\tools\dxc-1.9.2602'
$zip = Join-Path ([IO.Path]::GetTempPath()) 'dxc_2026_02_20.zip'
Invoke-WebRequest -UseBasicParsing 'https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.9.2602/dxc_2026_02_20.zip' -OutFile $zip
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne 'a1e89031421cf3c1fca6627766ab3020ca4f962ac7e2caa7fab2b33a8436151e') { throw 'DXC checksum mismatch.' }
Expand-Archive -LiteralPath $zip -DestinationPath $dxc
$env:DXC = Join-Path $dxc 'bin\x64\dxc.exe'
cargo build --release --locked --target x86_64-pc-windows-msvc --bin RDNANative
.\target\x86_64-pc-windows-msvc\release\RDNANative.exe --version
cargo test --release --locked --target x86_64-pc-windows-msvc -p larp-gpu --lib host::flight_hazards::
cargo test --release --locked --target x86_64-pc-windows-msvc -p rdna-native --lib
cargo xtask policy
```

If the DXC directory already contains the verified release, start at `$env:DXC`. If you change DXC versions in an existing checkout, move the generated `target\shader-replace` folder aside before rebuilding so the build script recompiles the embedded shaders. Use [Build and setup](build-and-setup.md) for runtime SDK setup and the optional `python scripts/verify_windows.py` check.

For GitHub pushes, use the browser sign-in that Git Credential Manager opens when needed. If Git asks for a commit identity, set it for this checkout.

```powershell
git config --local user.name 'Your name'
git config --local user.email 'Your GitHub commit email'
```

To inspect the previous MiniXS experiments in a separate checkout, clone `https://github.com/johanneslink777/MiniXS_AMD.git` outside the RDNA Native tree.

## Run and profile on the RX 6900 XT

The build and unit tests need no title files, private assets, GPU profiler, or vendor runtime DLLs. For gameplay, use your existing title install and the runtime DLL versions used in the control. Microsoft's Agility SDK 1.620.2 belongs in `D3D12` beside the executable. `get-d3d12` and `get-fsr` are the runtime's explicit install commands. XeSS frame generation uses Intel's `libxess_fg.dll` and `libxell.dll` in the existing XeSS folder, selectable through `LARP_XESS_PATH`. Keep the old alpha and rollback executables and their SDK folders available. [Runtime setup](build-and-setup.md)

Install or extract the Radeon Developer Tool Suite to a user-writable directory and open Radeon Developer Panel and Radeon GPU Profiler. Use Radeon GPU Analyzer for shader disassembly and resource usage. These tools are separate from the build. [Radeon GPU Profiler](https://gpuopen.com/rgp/) · [Radeon Developer Tool Suite](https://gpuopen.com/tools/) · [Radeon GPU Analyzer](https://gpuopen.com/rga/)

Keep captures and logs in `C:\Development\RDNA-Native-Lab` or your existing benchmark folder. `play` prints the actual session log path on startup. The usual locations are `VICTORY_HOME\logs`, `LARP_DATA_DIR\logs`, or `logs` under the launch directory. Open captures by their local path. Start with **Overview → System activity** and **Events → Wavefront occupancy**, then use **Pipeline state** to correlate exact PSOs. Save a sanitized summary with the commit, driver, runtime SDK versions, launcher settings, and route. [Performance history and measurement priorities](performance-history.md)

## Continue in Codex

In the Windows Codex desktop app, open `C:\Development\RDNA-Native` as a project and start a task with **Local** execution. The existing Cloud conversation can remain open as a reference. Use the installed app's available project/execution controls for the new task. Work Cloud's optional local-computer access is a separate capability for eligible workspaces. [Codex app](https://developers.openai.com/codex/app/) · [Work Cloud local access](https://developers.openai.com/codex/enterprise/cloud-local-access)

Use this prompt to resume with the committed context.

> Read `AGENTS.md`, `docs/local-development.md`, and `docs/performance-history.md`. Work locally in this checkout. Finish the current alpha build, version smoke check, and regression tests on this Windows PC. Report the Git revision and results. Pause before starting a new optimization experiment.
