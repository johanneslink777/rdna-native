# Releases

Download Windows x64 alpha releases from [GitHub Releases](https://github.com/johanneslink777/rdna-native/releases).

The ZIP contains the launcher in its root and the runtime in the `stable` subfolder. It includes license and attribution files, the Inter font license and per-executable checksums. Extract both programs together and use the launcher’s **Settings** page to configure vendor components and a compatible title installation.

In PowerShell, compare the ZIP hash against the published `.sha256` file.

```powershell
Get-FileHash .\RDNA-Native-Windows-x64.zip -Algorithm SHA256
```

See [Build and setup](build-and-setup.md) for independent builds and [Changelog](../CHANGELOG.md) for release changes.
