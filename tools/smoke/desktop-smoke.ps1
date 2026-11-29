<#
.SYNOPSIS
  The smoke test of the packaged desktop app on Windows: silent install, the app starts and starts the engine host, a suggestion is answered,
  the app quits and nothing is left running, silent uninstall. (tools/smoke/desktop-smoke.sh is the Linux and macOS one.)

.PARAMETER Setup
  The NSIS setup program (Grayling-<version>-windows-<arch>-setup.exe).
#>
param([Parameter(Mandatory = $true)][string]$Setup)
$ErrorActionPreference = 'Stop'
$tmp = Join-Path $env:RUNNER_TEMP ('grayling-smoke-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
if (-not $env:RUNNER_TEMP) { $tmp = Join-Path ([IO.Path]::GetTempPath()) ('grayling-smoke-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)) }
New-Item -ItemType Directory -Force -Path (Join-Path $tmp 'home') | Out-Null
$env:GRAYLING_FAKE = '1'
$env:GRAYLING_HOME = Join-Path $tmp 'home'
Remove-Item Env:GRAYLING_PROGRAM -ErrorAction SilentlyContinue

function Fail($m) {
  Write-Host "SMOKE FAILED: $m"
  if (Test-Path (Join-Path $env:GRAYLING_HOME 'app.log')) { Write-Host '--- app.log'; Get-Content (Join-Path $env:GRAYLING_HOME 'app.log') -TotalCount 20 }
  Get-Process -Name grayling, grayling-desktop, msedgewebview2 -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path -like "$installDir*" } | Stop-Process -Force -ErrorAction SilentlyContinue
  exit 1
}

# The per-user installation of Tauri's NSIS setup: %LOCALAPPDATA%\Grayling.
$installDir = Join-Path $env:LOCALAPPDATA 'Grayling'

Write-Host '== install (silent, per user: no administrator)'
$p = Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru -Wait
if ($p.ExitCode -ne 0) { Fail "the setup ended with $($p.ExitCode)" }
$app = Join-Path $installDir 'grayling-desktop.exe'
$program = Join-Path $installDir 'grayling.exe'
if (-not (Test-Path $app)) { Fail "$app does not exist after the installation" }
if (-not (Test-Path $program)) { Fail "$program does not exist: the engine host is not beside the app" }

Write-Host '== 1. the program the app carries, and the pages'
& $program --version
if ($LASTEXITCODE -ne 0) { Fail 'grayling --version' }
# The app is of the Windows subsystem: its --version goes to the console of the program that started it, so it is asked through cmd.
$versionLine = (& cmd /c "`"$app`" --version 2>&1" | Out-String).Trim()
Write-Host $versionLine
if ($versionLine -notmatch 'pages: real') { Fail 'the app carries the stand-in page, not the real ones: build the pages first (cd apps/desktop/ui; npm ci; npm run build), then the app' }

Write-Host '== 2. the app starts'
$proc = Start-Process -FilePath $app -ArgumentList '--hidden' -PassThru

Write-Host '== 3. the app starts the engine host and connects to it'
$engine = Join-Path $env:GRAYLING_HOME 'engine.json'
for ($i = 0; $i -lt 120 -and -not (Test-Path $engine); $i++) {
  if ($proc.HasExited) { Fail 'the app ended by itself' }
  Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $engine)) { Fail 'the engine host did not start within 60 s' }
$connected = $false
for ($i = 0; $i -lt 60 -and -not $connected; $i++) {
  $s = (& $program status 2>&1 | Out-String)
  if ($s -match 'desktop') { $connected = $true } else { Start-Sleep -Milliseconds 500 }
}
if (-not $connected) { Fail "the host does not list the client desktop: $s" }

Write-Host '== 4. a suggestion is answered'
$out = (& $program suggest 'Please let me know if you have any ques' --json 2>&1 | Out-String)
Write-Host $out
if ($out -notmatch '"show":true') { Fail "no suggestion was shown: $out" }
if ($out -notmatch '"word":"tion') { Fail "the word is not the one the fake brain gives: $out" }

Write-Host '== 5. a second start shows Settings in the first and ends'
& $app --settings general
Start-Sleep -Seconds 2
if ($proc.HasExited) { Fail 'the first copy ended when a second was started' }

Write-Host '== 6. quit'
& $app --quit
if (-not $proc.WaitForExit(15000)) { Fail 'the app did not end after --quit' }
& $program stop | Out-Null
Start-Sleep -Seconds 1
$left = Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue
if ($left) { Fail "something is still running: $($left | ForEach-Object { $_.Name })" }
Write-Host 'nothing is left running'

Write-Host '== uninstall (silent)'
$uninstaller = Join-Path $installDir 'uninstall.exe'
if (-not (Test-Path $uninstaller)) { Fail 'there is no uninstall.exe' }
Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait
# The uninstaller copies itself away and returns early: wait for the folder to go.
for ($i = 0; $i -lt 60 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 500 }
if (Test-Path $app) { Fail 'the program is still there after the uninstallation' }
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
Write-Host 'SMOKE OK'
