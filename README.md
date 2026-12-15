# RDNA Native

RDNA Native is an open-source Direct3D 12 graphics translation and compatibility runtime for Windows x64, with a focus on AMD Radeon. The alpha includes a standalone launcher for setup, graphics, controls, save management and performance capture.

## Get started

1. Download `RDNA-Native-Windows-x64.zip` from [GitHub Releases](https://github.com/johanneslink777/rdna-native/releases) and compare its SHA-256 with the published checksum.
2. Extract the complete ZIP to a writable folder and open `RDNANativeLauncher.exe`. Keep the `stable` folder next to it.
3. In **Settings**, choose a compatible title installation you own and configure the required runtime components. Select **Stable · RDNA Native** on **Home** to launch.

See the [launcher guide](docs/launcher.md) for graphics, controls, saves, and PresentMon. For dependencies and source builds, see [Build and setup](docs/build-and-setup.md). This is an alpha and compatibility can vary by hardware, driver and title version.

## Project information

- [Changelog](CHANGELOG.md)
- [Architecture](docs/architecture.md)
- [Troubleshooting](docs/troubleshooting-and-crashes.md)
- [Security policy](SECURITY.md)

RDNA Native is an independent community project derived from [MiniXS](https://github.com/Androtim/MiniXS) and [larp](https://github.com/larpcity/larp). Source code is distributed under [GPL-3.0-or-later](LICENSE), with [upstream attribution](ATTRIBUTION.md) and [third-party notices](NOTICE). Releases contain no title files, saved games, or vendor SDK DLLs.
