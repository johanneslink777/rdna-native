#requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('InstallDxc', 'Build', 'Test')]
    [string] $Action,

    [switch] $Release,

    [string] $DxcPath
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') {
    throw 'Run this script on Windows 11 with the x64 MSVC toolchain.'
}

$repo = Split-Path -Parent $PSScriptRoot
$dxcVersion = '1.9.2602'
$dxcAsset = 'dxc_2026_02_20.zip'
$dxcHash = 'a1e89031421cf3c1fca6627766ab3020ca4f962ac7e2caa7fab2b33a8436151e'
$toolRoot = Join-Path $env:LOCALAPPDATA 'RDNA-Native\tools'
$dxcRoot = Join-Path $toolRoot "dxc-$dxcVersion"
$pinnedDxc = Join-Path $dxcRoot 'bin\x64\dxc.exe'

if ($Action -eq 'InstallDxc') {
    if (Test-Path -LiteralPath $pinnedDxc -PathType Leaf) {
        Write-Host "DXC $dxcVersion is already installed at $pinnedDxc"
        return
    }
    if (Test-Path -LiteralPath $dxcRoot) {
        throw "The DXC directory exists without dxc.exe. Move it aside and retry: $dxcRoot"
    }
    [void] (New-Item -ItemType Directory -Force -Path $toolRoot)
    $staging = Join-Path $toolRoot ('dxc-install-' + [Guid]::NewGuid().ToString('N'))
    [void] (New-Item -ItemType Directory -Path $staging)
    try {
        $zip = Join-Path $staging $dxcAsset
        $unpacked = Join-Path $staging 'unpacked'
        $url = "https://github.com/microsoft/DirectXShaderCompiler/releases/download/v$dxcVersion/$dxcAsset"
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $dxcHash) {
            throw 'DXC checksum mismatch.'
        }
        Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
        foreach ($file in 'dxc.exe', 'dxcompiler.dll', 'dxil.dll') {
            if (!(Test-Path -LiteralPath (Join-Path $unpacked "bin\x64\$file") -PathType Leaf)) {
                throw "The DXC archive is missing bin\x64\$file."
            }
        }
        [IO.Directory]::Move($unpacked, $dxcRoot)
        Write-Host "Installed DXC $dxcVersion at $pinnedDxc"
    } finally {
        Remove-Item -LiteralPath $staging -Recurse -Force
    }
    return
}

if (!$DxcPath) { $DxcPath = $pinnedDxc }
if (!(Test-Path -LiteralPath $DxcPath -PathType Leaf)) {
    throw "DXC was not found at $DxcPath. Run .\scripts\Dev.ps1 InstallDxc."
}
$DxcPath = (Resolve-Path -LiteralPath $DxcPath).Path

if ($env:VSCMD_ARG_TGT_ARCH -notin @('x64', 'amd64') -or !(Get-Command cl.exe -ErrorAction SilentlyContinue)) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (!(Test-Path -LiteralPath $vswhere -PathType Leaf)) {
        throw 'Visual Studio Build Tools were not found. See docs/local-development.md.'
    }
    $vsRoot = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($LASTEXITCODE -ne 0 -or !$vsRoot) {
        throw 'Install the Visual Studio x64/x86 C++ Build Tools and Windows SDK.'
    }
    & (Join-Path $vsRoot 'Common7\Tools\Launch-VsDevShell.ps1') -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
}
if (!(Get-Command cl.exe -ErrorAction SilentlyContinue) -or !$env:WindowsSdkDir) {
    throw 'The developer shell is missing the MSVC compiler or Windows SDK. Check the Visual Studio Installer components.'
}
if (!(Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
    throw 'Install Rust with rustup and reopen PowerShell. See docs/local-development.md.'
}

function Invoke-Checked {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program failed with exit code $LASTEXITCODE."
    }
}

$previousDxc = $env:DXC
$previousSha = $env:RDNA_GIT_SHA
Push-Location -LiteralPath $repo
try {
    $env:DXC = $DxcPath
    if (!$env:RDNA_GIT_SHA) {
        $revision = Invoke-Checked git.exe @('rev-parse', '--short=7', 'HEAD')
        $changes = Invoke-Checked git.exe @('status', '--porcelain')
        if ($changes) { $revision += '-dirty' }
        $env:RDNA_GIT_SHA = $revision
    }
    $target = 'x86_64-pc-windows-msvc'
    $targetDir = Join-Path $repo 'target'
    $cargoArgs = @('--locked', '--target', $target, '--target-dir', $targetDir)
    $profileDir = 'debug'
    if ($Release) {
        $cargoArgs += '--release'
        $profileDir = 'release'
    }

    if ($Action -eq 'Build') {
        Invoke-Checked cargo.exe (@('build') + $cargoArgs + @('--bin', 'RDNANative'))
        $exe = Join-Path $targetDir "$target\$profileDir\RDNANative.exe"
        Invoke-Checked $exe @('--version')
        Write-Host "Executable: $exe"
    } else {
        Invoke-Checked cargo.exe (@('test') + $cargoArgs + @('-p', 'larp-gpu', '--lib', 'host::flight_hazards::'))
        Invoke-Checked cargo.exe (@('test') + $cargoArgs + @('-p', 'rdna-native', '--lib'))
    }
} finally {
    $env:DXC = $previousDxc
    $env:RDNA_GIT_SHA = $previousSha
    Pop-Location
}
