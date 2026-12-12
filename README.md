# RDNA Native

RDNA Native is an open-source experimental graphics translation and compatibility runtime for AMD Radeon. The alpha targets Windows 11 and RDNA2, with the RX 6900 XT as the reference adapter. It uses a Direct3D 12 backend and keeps the inherited compatibility path for loading, system APIs, audio, input and save handling.

The initial release reduces copies of CPU-side GPU dependency metadata. It preserves the renderer, hardware RT and XeSS frame generation. Performance and stability on the reference system remain to be measured.

## Run the alpha

1. Download the Windows x64 ZIP from [Releases](https://github.com/johanneslink777/rdna-native/releases) and verify the included SHA-256.
2. Install the supported vendor SDKs as described in [Build and setup](docs/build-and-setup.md). Provide a compatible title installation that you own.
3. Launch the title from PowerShell.

```powershell
.\RDNANative.exe play "D:\Title\application.exe" --res 1440 --framegen off
```

The reference preset is Series X, 2560×1440 output, FSR, and hardware RT on. Use XeSS frame generation for gameplay where the required runtime is installed. Keep it off for base-rendering benchmarks.

## Develop

The [local development guide](docs/local-development.md) covers Windows setup, incremental builds, and regression tests. Start a new development session with [AGENTS.md](AGENTS.md) and the [performance history](docs/performance-history.md). See the [architecture](docs/architecture.md), [roadmap](docs/roadmap.md), [changelog](CHANGELOG.md), and [security policy](SECURITY.md).

## Attribution and license

RDNA Native derives from [Androtim’s MiniXS](https://github.com/Androtim/MiniXS) and its contributors, including the [larp](https://github.com/larpcity/larp) and [larp-amd](https://github.com/iceboerg00/larp-amd) projects. The imported source history and original notices are preserved. See [Upstream attribution](ATTRIBUTION.md) and [NOTICE](NOTICE).

GPL-3.0-or-later, with the third-party terms in [LICENSE](LICENSE) and [NOTICE](NOTICE). RDNA Native is an independent community project without affiliation with or endorsement by AMD, Microsoft, Rockstar Games, or the upstream developers.
