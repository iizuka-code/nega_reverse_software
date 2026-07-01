<#
Build RAW-capable SilverTurn Windows artifacts with the GNU Rust toolchain.

Why this exists:
- rsraw-sys does not support the MSVC Rust target.
- libraw_rs_vendor passes Unix-style flags that MSVC cl.exe rejects.
- GNU builds are sensitive to non-ASCII workspace / target paths, so this script copies
  the source tree to an ASCII work root and keeps Cargo artifacts there.

Examples:
  pwsh -File scripts/build_raw_windows_gnu.ps1 -Package Cli -Release
  pwsh -File scripts/build_raw_windows_gnu.ps1 -Package CliAndUi -Feature raw -Release
  pwsh -File scripts/build_raw_windows_gnu.ps1 -Package Tauri -Release
#>

[CmdletBinding()]
param(
    [ValidateSet('Cli', 'Ui', 'CliAndUi', 'Tauri')]
    [string]$Package = 'Cli',

    [ValidateSet('raw', 'libraw_vendor')]
    [string]$Feature = 'raw',

    [string]$WorkRoot = (Join-Path $env:LOCALAPPDATA 'SilverTurnRawBuild'),

    [string]$OutputDir = (Get-Location).Path,

    [switch]$Release,

    [switch]$SkipCopy,

    [switch]$PlanOnly
)

$ErrorActionPreference = 'Stop'

function Assert-AsciiPath {
    param([Parameter(Mandatory = $true)][string]$Path, [Parameter(Mandatory = $true)][string]$Label)
    if ($Path.ToCharArray() | Where-Object { [int][char]$_ -gt 127 }) {
        throw "$Label must be ASCII-only for the GNU RAW build path: $Path"
    }
}

function Invoke-Logged {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [Parameter(Mandatory = $true)][string]$WorkingDirectory
    )
    Write-Host "> $FilePath $($Arguments -join ' ')"
    Push-Location $WorkingDirectory
    try {
        & $FilePath @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "Command failed with exit code ${LASTEXITCODE}: $FilePath $($Arguments -join ' ')"
        }
    } finally {
        Pop-Location
    }
}

function Invoke-RobocopyChecked {
    param(
        [Parameter(Mandatory = $true)][string]$Source,
        [Parameter(Mandatory = $true)][string]$Destination
    )

    $excludeDirs = @(
        '.git', '.vs', 'target', 'node_modules', 'tmp', 'diagnostics',
        'target-debug-raw-local', 'target-slice11', 'target-slice12', 'target-slice13',
        'target-slice16', 'target-slice17-test', 'target-slice18-test', 'target-tauri-gnu-check',
        'docs\_tmp_render', 'docs\render_tmp_20260608'
    )
    $excludeFiles = @('*.exe', '*.tif', '*.tiff', '*.rw2', '*.fff', '*.dng', '*.arw', '*.cr2', '*.cr3', '*.nef', '*.raf', '*.orf', '*.pef')
    $args = @($Source, $Destination, '/MIR', '/R:1', '/W:1', '/NFL', '/NDL', '/NJH', '/NJS', '/NP', '/XD') + $excludeDirs + @('/XF') + $excludeFiles
    Write-Host "> robocopy $($args -join ' ')"
    & robocopy @args | Out-Host
    if ($LASTEXITCODE -ge 8) {
        throw "robocopy failed with exit code $LASTEXITCODE"
    }
}

function Build-WorkspacePackage {
    param(
        [Parameter(Mandatory = $true)][string]$PackageName,
        [Parameter(Mandatory = $true)][string]$FeatureName,
        [Parameter(Mandatory = $true)][string]$SourceRoot,
        [Parameter(Mandatory = $true)][string]$TargetDir,
        [Parameter(Mandatory = $true)][bool]$UseRelease
    )

    $args = @('+stable-x86_64-pc-windows-gnu', 'build', '-p', $PackageName, '--features', $FeatureName, '--target-dir', $TargetDir)
    if ($UseRelease) { $args += '--release' }
    Invoke-Logged -FilePath 'cargo' -Arguments $args -WorkingDirectory $SourceRoot
}

function Copy-Artifact {
    param(
        [Parameter(Mandatory = $true)][string]$TargetDir,
        [Parameter(Mandatory = $true)][string]$Profile,
        [Parameter(Mandatory = $true)][string]$ArtifactName,
        [Parameter(Mandatory = $true)][string]$DestinationName,
        [Parameter(Mandatory = $true)][string]$DestinationDir
    )
    $source = Join-Path $TargetDir "$Profile\$ArtifactName"
    if (!(Test-Path -LiteralPath $source)) {
        throw "Expected build artifact was not found: $source"
    }
    New-Item -ItemType Directory -Force -Path $DestinationDir | Out-Null
    $destination = Join-Path $DestinationDir $DestinationName
    Copy-Item -LiteralPath $source -Destination $destination -Force
    Write-Host "Copied $destination"
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$workRootFull = [System.IO.Path]::GetFullPath($WorkRoot)
$sourceCopy = Join-Path $workRootFull 'src'
$targetDir = Join-Path $workRootFull 'target'
$outputDirFull = [System.IO.Path]::GetFullPath($OutputDir)
$profile = if ($Release) { 'release' } else { 'debug' }

$repoRootWithSlash = $repoRoot.TrimEnd([System.IO.Path]::DirectorySeparatorChar, [System.IO.Path]::AltDirectorySeparatorChar) + [System.IO.Path]::DirectorySeparatorChar
if ($sourceCopy.StartsWith($repoRootWithSlash, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw 'WorkRoot must be outside the repository because the script mirrors the repository into the source copy.'
}

Assert-AsciiPath -Path $workRootFull -Label 'WorkRoot'
Assert-AsciiPath -Path $sourceCopy -Label 'Source copy path'
Assert-AsciiPath -Path $targetDir -Label 'Target dir'

Write-Host "SilverTurn RAW GNU build"
Write-Host "  package : $Package"
Write-Host "  feature : $Feature"
Write-Host "  release : $($Release.IsPresent)"
Write-Host "  source  : $sourceCopy"
Write-Host "  target  : $targetDir"
Write-Host "  output  : $outputDirFull"

if ($PlanOnly) {
    Write-Host 'PlanOnly set; no copy or build was run.'
    exit 0
}

rustup toolchain list | Out-Host
rustup target add x86_64-pc-windows-gnu | Out-Host

if (!$SkipCopy) {
    New-Item -ItemType Directory -Force -Path $workRootFull | Out-Null
    Invoke-RobocopyChecked -Source $repoRoot -Destination $sourceCopy
}

$env:CARGO_BUILD_JOBS = '1'

switch ($Package) {
    'Cli' {
        Build-WorkspacePackage -PackageName 'silverturn-cli' -FeatureName $Feature -SourceRoot $sourceCopy -TargetDir $targetDir -UseRelease $Release.IsPresent
        Copy-Artifact -TargetDir $targetDir -Profile $profile -ArtifactName 'silverturn.exe' -DestinationName 'silverturn-raw-current.exe' -DestinationDir $outputDirFull
    }
    'Ui' {
        Build-WorkspacePackage -PackageName 'silverturn-ui' -FeatureName $Feature -SourceRoot $sourceCopy -TargetDir $targetDir -UseRelease $Release.IsPresent
        Copy-Artifact -TargetDir $targetDir -Profile $profile -ArtifactName 'silverturn-ui.exe' -DestinationName 'silverturn-ui-raw-current.exe' -DestinationDir $outputDirFull
    }
    'CliAndUi' {
        Build-WorkspacePackage -PackageName 'silverturn-cli' -FeatureName $Feature -SourceRoot $sourceCopy -TargetDir $targetDir -UseRelease $Release.IsPresent
        Build-WorkspacePackage -PackageName 'silverturn-ui' -FeatureName $Feature -SourceRoot $sourceCopy -TargetDir $targetDir -UseRelease $Release.IsPresent
        Copy-Artifact -TargetDir $targetDir -Profile $profile -ArtifactName 'silverturn.exe' -DestinationName 'silverturn-raw-current.exe' -DestinationDir $outputDirFull
        Copy-Artifact -TargetDir $targetDir -Profile $profile -ArtifactName 'silverturn-ui.exe' -DestinationName 'silverturn-ui-raw-current.exe' -DestinationDir $outputDirFull
    }
    'Tauri' {
        $tauriRoot = Join-Path $sourceCopy 'apps\silverturn-tauri'
        if (!(Test-Path -LiteralPath (Join-Path $tauriRoot 'dist'))) {
            Write-Host 'Tauri dist folder was not found in the source copy; running npm build in the copied app.'
            Invoke-Logged -FilePath 'npm.cmd' -Arguments @('install') -WorkingDirectory $tauriRoot
            Invoke-Logged -FilePath 'npm.cmd' -Arguments @('run', 'build') -WorkingDirectory $tauriRoot
        }
        $tauriCargoRoot = Join-Path $tauriRoot 'src-tauri'
        $args = @('+stable-x86_64-pc-windows-gnu', 'build', '--target-dir', $targetDir)
        if ($Release) { $args += '--release' }
        Invoke-Logged -FilePath 'cargo' -Arguments $args -WorkingDirectory $tauriCargoRoot
        Copy-Artifact -TargetDir $targetDir -Profile $profile -ArtifactName 'silverturn-tauri.exe' -DestinationName 'silverturn-tauri-raw-current.exe' -DestinationDir $outputDirFull
    }
}

