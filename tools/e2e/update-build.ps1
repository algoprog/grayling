<#
.SYNOPSIS
  One build of the app for the update test on Windows (tools/e2e/update-build.sh is the Linux and macOS one): the version set in the Cargo.toml files, the engine host and
  the app built unsigned with the real pages, an overlay for the updater (the test's key, this computer's server), the setup program copied out as <Out>\Grayling-setup.exe.

.EXAMPLE
  tools/e2e/update-build.ps1 -Version 0.1.0 -Out v1 -Overlay overlay.json
#>
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string]$Out,
  [Parameter(Mandatory = $true)][string]$Overlay
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location $root
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$target = (rustc -vV | Select-String '^host: ').ToString().Substring(6).Trim()
node tools/e2e/set-version.mjs $Version
if ($LASTEXITCODE -ne 0) { throw 'set-version' }
# A quick release profile: nothing here is for people.
$env:CARGO_PROFILE_RELEASE_LTO = 'off'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16'
$env:CARGO_PROFILE_RELEASE_STRIP = 'none'
node apps/desktop/scripts/stage-program.mjs --target $target
if ($LASTEXITCODE -ne 0) { throw 'stage-program' }
Push-Location apps/desktop/src-tauri
try {
  $cli = if ($env:TAURI_CLI) { $env:TAURI_CLI } else { '2.13.0' }
  npx --yes "@tauri-apps/cli@$cli" build --ci --target $target --bundles nsis --config (Resolve-Path $Overlay).Path
  if ($LASTEXITCODE -ne 0) { throw 'tauri build' }
} finally { Pop-Location }
$b = Join-Path $root "apps/desktop/src-tauri/target/$target/release/bundle/nsis"
if ($env:CARGO_TARGET_DIR) { $b = Join-Path $env:CARGO_TARGET_DIR "$target/release/bundle/nsis" }
# (The folder keeps the setup program of the build before: this version's is the one to take.)
$setup = Get-ChildItem $b -Filter "*_${Version}_*-setup.exe" | Select-Object -First 1
if (-not $setup) { throw "no setup program for $Version in $b" }
Copy-Item $setup.FullName (Join-Path $Out 'Grayling-setup.exe')
Get-ChildItem $Out
