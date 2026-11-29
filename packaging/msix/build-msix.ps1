<#
.SYNOPSIS
  Makes Grayling's Microsoft Store package: an unsigned .msixbundle of the x64 and arm64 builds (the Store signs it).

.DESCRIPTION
  Needs `makeappx.exe` (the Windows SDK: on GitHub's Windows computers it is installed). For each architecture given it lays out a folder
  (the program, the engine host that goes with it, the tiles, the manifest with its placeholders filled), packs it as an .msix, and then
  bundles the .msix files as one .msixbundle.

  The Store's identity comes from the environment (Partner Center, "Product identity"):
    GRAYLING_STORE_NAME            the package's name, such as 12345Publisher.Grayling
    GRAYLING_STORE_PUBLISHER       the publisher's subject, such as CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX
    GRAYLING_STORE_PUBLISHER_NAME  the name the Store shows as the publisher
  Without them the package gets placeholder values, which the Store refuses: it is for trying the build only (a warning says so).

  In this package the app does not update itself and does not use the registry to start at sign-in: it finds out that it is packaged by
  itself (`GetCurrentPackageFullName`) and leaves the updater and the autostart plugin off; the manifest's startup task starts it instead.

.PARAMETER Version
  The version, such as 0.1.0; the package's version is 0.1.0.0 (the Store keeps the last number for itself).

.PARAMETER X64Dir
  A folder with the x64 build: grayling-desktop.exe and grayling.exe.

.PARAMETER Arm64Dir
  The same for arm64 (either folder may be left out).

.PARAMETER Out
  Where the .msix files and the .msixbundle go.

.EXAMPLE
  ./build-msix.ps1 -Version 0.1.0 -X64Dir ..\..\apps\desktop\src-tauri\target\x86_64-pc-windows-msvc\release -Out out
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [string]$X64Dir,
  [string]$Arm64Dir,
  [string]$Out = 'out'
)
$ErrorActionPreference = 'Stop'
$here = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Definition }

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version: not a version such as 1.2.3: $Version" }
if (-not $X64Dir -and -not $Arm64Dir) { throw 'Give -X64Dir, -Arm64Dir, or both.' }

$name = $env:GRAYLING_STORE_NAME
$publisher = $env:GRAYLING_STORE_PUBLISHER
$publisherName = $env:GRAYLING_STORE_PUBLISHER_NAME
if (-not $name -or -not $publisher -or -not $publisherName) {
  Write-Warning 'GRAYLING_STORE_NAME, GRAYLING_STORE_PUBLISHER and GRAYLING_STORE_PUBLISHER_NAME are not all set: the package gets placeholder identity values and the Store will refuse it.'
  if (-not $name) { $name = 'Grayling.Unconfigured' }
  if (-not $publisher) { $publisher = 'CN=Grayling contributors' }
  if (-not $publisherName) { $publisherName = 'Grayling contributors' }
}

function Find-MakeAppx {
  $cmd = Get-Command makeappx.exe -ErrorAction SilentlyContinue
  if ($cmd) { return $cmd.Source }
  $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
  $found = Get-ChildItem -Path $kits -Filter makeappx.exe -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1
  if (-not $found) { throw 'makeappx.exe was not found: install the Windows SDK.' }
  return $found.FullName
}
$makeappx = Find-MakeAppx

# (PowerShell's names have no case: `$out` would be the parameter `$Out`, a string.)
$outDir = (New-Item -ItemType Directory -Force -Path $Out).FullName
$work = Join-Path $outDir 'work'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force -Path $work | Out-Null
$msixDir = Join-Path $work 'msix'
New-Item -ItemType Directory -Force -Path $msixDir | Out-Null

$template = Get-Content -Raw -Encoding UTF8 (Join-Path $here 'AppxManifest.xml')
$packages = @()
foreach ($build in @(@{ Arch = 'x64'; Dir = $X64Dir }, @{ Arch = 'arm64'; Dir = $Arm64Dir })) {
  if (-not $build.Dir) { continue }
  foreach ($f in 'grayling-desktop.exe', 'grayling.exe') {
    if (-not (Test-Path (Join-Path $build.Dir $f))) { throw "$($build.Dir)\$f does not exist" }
  }
  $stage = Join-Path $work $build.Arch
  New-Item -ItemType Directory -Force -Path (Join-Path $stage 'Assets') | Out-Null
  Copy-Item (Join-Path $build.Dir 'grayling-desktop.exe') $stage
  Copy-Item (Join-Path $build.Dir 'grayling.exe') $stage
  Copy-Item (Join-Path $here 'Assets\*') (Join-Path $stage 'Assets')
  Copy-Item (Join-Path $here '..\..\LICENSE') $stage
  $manifest = $template.
    Replace('@STORE_NAME@', [Security.SecurityElement]::Escape($name)).
    Replace('@STORE_PUBLISHER@', [Security.SecurityElement]::Escape($publisher)).
    Replace('@STORE_PUBLISHER_NAME@', [Security.SecurityElement]::Escape($publisherName)).
    Replace('@VERSION@', "$Version.0").
    Replace('@ARCH@', $build.Arch)
  if ($manifest -match '@[A-Z_]+@') { throw "A placeholder is left in the manifest: $($Matches[0])" }
  [IO.File]::WriteAllText((Join-Path $stage 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding($false)))
  $msix = Join-Path $msixDir "Grayling_$($Version)_$($build.Arch).msix"
  & $makeappx pack /d $stage /p $msix /o /nv
  if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed for $($build.Arch)" }
  $packages += $msix
  Copy-Item $msix $outDir
}

$bundle = Join-Path $outDir "Grayling-$Version.msixbundle"
& $makeappx bundle /d $msixDir /bv "$Version.0" /p $bundle /o
if ($LASTEXITCODE -ne 0) { throw 'makeappx bundle failed' }
Remove-Item -Recurse -Force $work
Write-Host "Made $bundle from $($packages.Count) package(s); it is not signed (the Store signs it)."
