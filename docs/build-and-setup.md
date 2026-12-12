# Build and setup

## Compile on Windows x64

For a fresh Windows 11 checkout, use the [local development setup](local-development.md).

Install Visual Studio Build Tools with the C++ workload and Windows SDK, rustup, and Microsoft DXC.
The repository pins Rust in `rust-toolchain.toml` and dependency versions in `Cargo.lock`.
CI uses Microsoft DXC v1.9.2602, archive `dxc_2026_02_20.zip`, and verifies SHA-256
`a1e89031421cf3c1fca6627766ab3020ca4f962ac7e2caa7fab2b33a8436151e`. This compiler shares
the `21d28f727` revision and DXIL validator version 1.9 with the MiniXS control build.

From an x64 Developer PowerShell, with the official DXC archive extracted, run:

```powershell
$env:DXC = 'C:\Tools\dxc_2026_02_20\bin\x64\dxc.exe'
cargo xtask policy
cargo build --release --locked --target x86_64-pc-windows-msvc --bin RDNANative
cargo test --release --locked --target x86_64-pc-windows-msvc -p larp-gpu --lib host::flight_hazards::
cargo test --release --locked --target x86_64-pc-windows-msvc -p rdna-native --lib
```

The resulting executable is `target\x86_64-pc-windows-msvc\release\RDNANative.exe`.
On a tagged build, [the Windows workflow](../.github/workflows/release.yml) packages that PE32+ executable
alongside its SHA-256, license and upstream notices.

## Runtime dependencies

The pinned Microsoft Agility SDK 1.620.2 belongs in the executable’s `D3D12` directory. The explicit
`get-d3d12` and `get-fsr` commands fetch Microsoft and AMD SDK packages. Those commands never run during
ordinary launch. Use the supported official Intel XeSS SDK DLLs with the inherited `--fg-type xess`
option. No vendor DLLs are included in the release ZIP. See the SDK provider's license and installation
instructions before acquiring optional dependencies.

`RDNA_CACHE_DIR` and `RDNA_DATA_DIR` override the cache and persistent data directories. Their inherited aliases
`LARP_CACHE_DIR` and `LARP_DATA_DIR` still work. With neither alias set, the shader cache uses a new
`%LOCALAPPDATA%\rdna-native\cache` root and saves keep using the inherited data directory.
Back up saves before testing an alpha.

For a matched performance check, use one executable, seed its warm cache, and repeat the same save and route.
Compare `RDNA_SHARED_FLIGHT_HAZARDS=1` with `0` using frame generation disabled, a fixed preset and hardware RT.
Log frame-time percentiles and CPU submission preparation before interpreting an FPS difference.
