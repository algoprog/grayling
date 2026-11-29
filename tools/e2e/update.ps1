<#
.SYNOPSIS
  The app updates itself, on Windows (tools/e2e/update.sh is Linux's and macOS's; .github/workflows/e2e-update.yml builds the app as 0.1.0 and as 0.1.1
  and runs this).

.DESCRIPTION
  The 0.1.0 setup program is run as a person runs it (/S, per user), the app is started with GRAYLING_FAKE=1 and `welcomed` in its settings, and a second client
  (the Node client, `other`) holds the engine host. GRAYLING_TEST_UPDATE=install makes the app look for an update and install it three seconds after its start
  (honoured only with GRAYLING_FAKE=1). The updater's server is tools/e2e/update-server.mjs on http://127.0.0.1:8899.

  What it checks is what update.sh's header says: a wrong signature, a truncated file and a download that stands still are refused and 0.1.0 goes on with nothing
  changed; no server is quiet; the update brings 0.1.1 (the app and the engine host) within two minutes, with one app and one `grayling serve`, the other client
  connected again by itself, desktop.json and the data kept, nothing left over (temporary files, .old files, an installer still running), the app back (its single
  instance answers `--settings`); the process that reads text boxes has no TCP or UDP socket at any time (sampled every 0.2 s from outside, Get-NetTCPConnection and
  Get-NetUDPEndpoint) and the updater's process has; quitting ends the engine host when nobody else uses it. The passive NSIS installer runs the hooks of
  windows/hooks.nsh (they stop the engine host before files are replaced).

.PARAMETER Old
  Grayling-0.1.0 setup program.
.PARAMETER New
  The 0.1.1 setup program the updater downloads (Grayling-windows-x64-setup.exe), with its `.sig` beside it.
.PARAMETER BadSig
  A well formed signature of something else, made with the same key.
.PARAMETER Work
  A folder for the run's files.
#>
param(
  [Parameter(Mandatory = $true)][string]$Old,
  [Parameter(Mandatory = $true)][string]$New,
  [Parameter(Mandatory = $true)][string]$BadSig,
  [Parameter(Mandatory = $true)][string]$Work
)
$ErrorActionPreference = 'Continue'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$W = (Resolve-Path $Work).Path
$HomeDir = Join-Path $W 'home'
$Port = 8899
$script:Pass = 0
$script:Fail = 0

function Say($t) { Write-Host $t }
function Ok($t) { $script:Pass++; Say "ok   $t" }
function Bad($t) { $script:Fail++; Say "FAIL $t" }
function Check($t, $cond) { if ($cond) { Ok $t } else { Bad $t } }
function Now { [int][DateTimeOffset]::UtcNow.ToUnixTimeSeconds() }

$InstallDir = Join-Path $env:LOCALAPPDATA 'Grayling'
$App = Join-Path $InstallDir 'grayling-desktop.exe'
$Node = (Get-Command node).Source
$env:GRAYLING_HOME = $HomeDir
$env:GRAYLING_FAKE = '1'
Remove-Item Env:GRAYLING_PROGRAM, Env:GRAYLING_TEST_UPDATE, Env:GRAYLING_TEST_UPDATE_STALL -ErrorAction SilentlyContinue
# The setup program that the updater runs starts the new app through the shell (explorer), which does not hand on this process's environment: the
# two variables that make this a test are also the person's own, for the length of the run (set here, taken away in Cleanup).
[Environment]::SetEnvironmentVariable('GRAYLING_HOME', $HomeDir, 'User')
[Environment]::SetEnvironmentVariable('GRAYLING_FAKE', '1', 'User')

# ---- processes -------------------------------------------------------------------------------------------------------------------

# What is running of ours: objects with Pid and Kind (app, updater, host, installer).
function Procs {
  $all = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue
  foreach ($p in $all) {
    $path = $p.ExecutablePath
    if (-not $path) { continue }
    if ($p.Name -eq 'grayling-desktop.exe' -and $path.StartsWith($InstallDir, 'OrdinalIgnoreCase')) {
      [pscustomobject]@{ Pid = [int]$p.ProcessId; Kind = $(if ($p.CommandLine -match '--updates') { 'updater' } else { 'app' }) }
    } elseif ($p.Name -eq 'grayling.exe' -and $path.StartsWith($InstallDir, 'OrdinalIgnoreCase') -and $p.CommandLine -match ' serve') {
      [pscustomobject]@{ Pid = [int]$p.ProcessId; Kind = 'host' }
    } elseif ($p.Name -match 'setup\.exe$' -and $p.Name -match 'Grayling|grayling') {
      [pscustomobject]@{ Pid = [int]$p.ProcessId; Kind = 'installer' }
    }
  }
}
function PidsOf($kind) { @(Procs | Where-Object { $_.Kind -eq $kind } | ForEach-Object { $_.Pid }) }
function CountOf($kind) { (PidsOf $kind).Count }
function WaitFor($seconds, [scriptblock]$cond) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) {
    if (& $cond) { return $true }
    Start-Sleep -Milliseconds 500
  }
  return $false
}
function Probe($field) { $o = & $Node (Join-Path $root 'tools\e2e\update-probe.mjs') $HomeDir $field 2>$null; if ($LASTEXITCODE -eq 0) { ($o | Out-String).Trim() } else { '' } }

# ---- install, start, quit ------------------------------------------------------------------------------------------------------

function Install-Old {
  if (Test-Path $InstallDir) { Remove-Item -Recurse -Force $InstallDir -ErrorAction SilentlyContinue }
  $p = Start-Process -FilePath $Old -ArgumentList '/S' -PassThru -Wait
  return ($p.ExitCode -eq 0 -and (Test-Path $App))
}
function Start-App([hashtable]$extra) {
  foreach ($k in $extra.Keys) { Set-Item -Path "Env:$k" -Value $extra[$k] }
  Start-Process -FilePath $App -ArgumentList '--hidden' -WindowStyle Hidden | Out-Null
  foreach ($k in $extra.Keys) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
}
function Quit-App {
  Start-Process -FilePath $App -ArgumentList '--quit' -WindowStyle Hidden | Out-Null
  if (-not (WaitFor 25 { (CountOf 'app') -eq 0 })) {
    foreach ($id in (PidsOf 'app')) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Bad 'the app did not end after --quit'
  }
  WaitFor 10 { (CountOf 'updater') -eq 0 } | Out-Null
}

# ---- the data the update must keep, and what must not be left over --------------------------------------------------------------

function Write-Data {
  New-Item -ItemType Directory -Force -Path (Join-Path $HomeDir 'kept') | Out-Null
  [IO.File]::WriteAllText((Join-Path $HomeDir 'desktop.json'), "{ `"welcomed`": true, `"precision`": 0.35, `"left_out`": [`"e2e.marker`"] }`n")
  [IO.File]::WriteAllText((Join-Path $HomeDir 'kept\marker.txt'), "what the person keeps`n")
}
function Hash-Of($paths) { ($paths | ForEach-Object { (Get-FileHash $_ -Algorithm SHA256).Hash }) -join '' }
function Data-Hash { Hash-Of @((Join-Path $HomeDir 'desktop.json'), (Join-Path $HomeDir 'kept\marker.txt')) }
function Install-Hash {
  # The programs and the uninstaller (files the running app holds open for writing, such as the engine host's lock and log, are not the installation's).
  $files = Get-ChildItem $InstallDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -in '.exe', '.dll' } | Sort-Object Name | ForEach-Object { "$($_.Name) $((Get-FileHash $_.FullName -Algorithm SHA256 -ErrorAction SilentlyContinue).Hash)" }
  $bytes = [Text.Encoding]::UTF8.GetBytes(($files -join "`n"))
  [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))
}
$LeftRe = 'grayling|tauri|nsis|nsx|[-_]setup|\.old$|\.part$'
function Leftovers {
  $out = @()
  # Temporary files and folders made since the start that look like ours.
  $tmp = [IO.Path]::GetTempPath().TrimEnd('\')
  $out += Get-ChildItem $tmp -Force -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -gt $script:T0 -and $_.Name -match $LeftRe -and -not $_.FullName.StartsWith($W, 'OrdinalIgnoreCase') } | ForEach-Object { $_.FullName }
  # Files in the installation that are not the program's own.
  $out += Get-ChildItem $InstallDir -Recurse -Force -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '\.(old|tmp|part|bak)$' -or $_.Name -match '~' } | ForEach-Object { $_.FullName }
  # An installer that still runs.
  $out += (PidsOf 'installer') | ForEach-Object { "installer process $_" }
  @($out | Sort-Object -Unique)
}
function No-Leftovers($what) {
  $l = Leftovers
  if ($l.Count -eq 0) { Ok "${what}: nothing is left over" } else { Bad "${what}: left over: $($l -join ' ')" }
}

# ---- the server, the holder, the sampler -------------------------------------------------------------------------------------------

$ModeFile = Join-Path $W 'mode'
$Serve = Join-Path $W 'serve'
$script:Server = $null
function Start-Server {
  if ($script:Server -and -not $script:Server.HasExited) { return $true }
  Remove-Item (Join-Path $W 'server.ready') -ErrorAction SilentlyContinue
  $script:Server = Start-Process -FilePath $Node -ArgumentList @((Join-Path $root 'tools\e2e\update-server.mjs'), '--dir', $Serve, '--mode-file', $ModeFile, '--port', $Port, '--badsig', $BadSig, '--log', (Join-Path $W 'server.log'), '--ready', (Join-Path $W 'server.ready')) -PassThru -WindowStyle Hidden
  WaitFor 15 { Test-Path (Join-Path $W 'server.ready') }
}
function Stop-Server { if ($script:Server) { Stop-Process -Id $script:Server.Id -Force -ErrorAction SilentlyContinue; $script:Server = $null } }
$script:Holder = $null
function Start-Holder {
  Remove-Item (Join-Path $W 'holder.log.stop') -ErrorAction SilentlyContinue
  $script:Holder = Start-Process -FilePath $Node -ArgumentList @((Join-Path $root 'tools\e2e\update-holder.mjs'), $HomeDir, (Join-Path $W 'holder.log')) -PassThru -WindowStyle Hidden
}
function Stop-Holder {
  if (-not $script:Holder) { return }
  New-Item -ItemType File -Force -Path (Join-Path $W 'holder.log.stop') | Out-Null
  if (-not $script:Holder.WaitForExit(10000)) { Stop-Process -Id $script:Holder.Id -Force -ErrorAction SilentlyContinue }
  $script:Holder = $null
}
function Holder-Last { $f = Join-Path $W 'holder.log'; if (Test-Path $f) { (Get-Content $f -Tail 1) } else { '' } }

# Every 0.2 s: the TCP and UDP endpoints of the processes named grayling-desktop (listening ones too), each tagged app or updater. A job of its own.
$SamplerScript = {
  param($Log, $Stop)
  $kinds = @{}
  while (-not (Test-Path $Stop)) {
    $ids = @(Get-Process -Name 'grayling-desktop' -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
    if ($ids.Count -gt 0) {
      $lines = @()
      foreach ($id in $ids) {
        if (-not $kinds.ContainsKey($id)) {
          $c = (Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue).CommandLine
          $kinds[$id] = if ($c -match '--updates') { 'updater' } elseif ($c) { 'app' } else { 'unknown' }
        }
        foreach ($t in @(Get-NetTCPConnection -OwningProcess $id -ErrorAction SilentlyContinue)) {
          $lines += "$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()) $($kinds[$id]) $id tcp $($t.State) $($t.LocalAddress):$($t.LocalPort) $($t.RemoteAddress):$($t.RemotePort)"
        }
        foreach ($u in @(Get-NetUDPEndpoint -OwningProcess $id -ErrorAction SilentlyContinue)) {
          $lines += "$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()) $($kinds[$id]) $id udp - $($u.LocalAddress):$($u.LocalPort) -"
        }
      }
      if ($lines.Count -gt 0) { Add-Content -Path $Log -Value $lines }
    }
    Start-Sleep -Milliseconds 200
  }
}
$script:Sampler = $null
function Start-Sampler {
  Set-Content -Path (Join-Path $W 'net.log') -Value @()
  Remove-Item (Join-Path $W 'sampler.stop') -ErrorAction SilentlyContinue
  $script:Sampler = Start-Job -ScriptBlock $SamplerScript -ArgumentList (Join-Path $W 'net.log'), (Join-Path $W 'sampler.stop')
}
function Stop-Sampler {
  if (-not $script:Sampler) { return }
  New-Item -ItemType File -Force -Path (Join-Path $W 'sampler.stop') | Out-Null
  Wait-Job $script:Sampler -Timeout 15 | Out-Null
  Remove-Job $script:Sampler -Force -ErrorAction SilentlyContinue
  $script:Sampler = $null
}

function Cleanup {
  [Environment]::SetEnvironmentVariable('GRAYLING_HOME', $null, 'User')
  [Environment]::SetEnvironmentVariable('GRAYLING_FAKE', $null, 'User')
  Stop-Sampler
  Stop-Holder
  Stop-Server
  foreach ($id in (PidsOf 'updater') + (PidsOf 'app')) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
  foreach ($id in (PidsOf 'host')) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
}

function Finish {
  Say ''
  Say "update test: $($script:Pass) passed, $($script:Fail) failed"
  if ($script:Fail -gt 0) {
    foreach ($f in @((Join-Path $HomeDir 'app.log'), (Join-Path $HomeDir 'host.log'), (Join-Path $W 'server.log'), (Join-Path $W 'holder.log'))) {
      Say "--- $f"
      if (Test-Path $f) { Get-Content $f -TotalCount 40 }
    }
    Say '--- left in the temporary folder and the installation'
    Leftovers | ForEach-Object { Say $_ }
    Say '--- everything new in the temporary folder'
    Get-ChildItem ([IO.Path]::GetTempPath()) -Force -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -gt $script:T0 } | ForEach-Object { Say $_.FullName }
  }
  Cleanup
  exit $(if ($script:Fail -gt 0) { 1 } else { 0 })
}

# ---- the run ----------------------------------------------------------------------------------------------------------------------

Say '== preparing'
foreach ($d in @($HomeDir, $Serve)) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
foreach ($f in 'net.log', 'server.log', 'holder.log', 'sampler.stop', 'mode') { Remove-Item (Join-Path $W $f) -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force -Path $HomeDir, (Join-Path $Serve 'files') | Out-Null
$newName = Split-Path $New -Leaf
Copy-Item $New, "$New.sig" (Join-Path $Serve 'files')
& $Node (Join-Path $root 'tools\release\latest-json.mjs') --version 0.1.1 --dir (Join-Path $Serve 'files') --out (Join-Path $Serve 'latest.json') --base-url "http://127.0.0.1:$Port/files" 2>&1 | Out-Host
if (-not (Test-Path (Join-Path $Serve 'latest.json'))) { Say 'no latest.json'; exit 1 }
Set-Content -Path $ModeFile -Value 'ok'
if (-not (Test-Path (Join-Path $root 'packages\grayling\dist\node\index.js'))) { Say 'the Node client is not built (npm run build in packages/grayling)'; exit 1 }
$script:T0 = Get-Date
Start-Sleep -Seconds 1
if (-not (Install-Old)) { Say 'could not install the old setup program'; exit 1 }
Write-Data
if (-not (Start-Server)) { Say 'the server did not start'; exit 1 }
$beforeInstall = Install-Hash
$beforeData = Data-Hash
Start-Sampler

Say '== the 0.1.0 app, started as a person starts it'
Start-App @{ GRAYLING_TEST_UPDATE = 'none' }
if (-not (WaitFor 90 { Test-Path (Join-Path $HomeDir 'engine.json') })) { Bad 'the app did not start the engine host'; Finish }
Start-Holder
WaitFor 30 { (Probe 'clients') -match 'other' } | Out-Null
Check 'the app started the engine host, and the other client is connected' ((Probe 'clients') -eq 'desktop,other')
Check 'the app says 0.1.0' ((Probe 'desktop') -eq '0.1.0')
Check 'the engine host says 0.1.0' ((Probe 'engine') -eq '0.1.0')
Quit-App
Check 'quitting while another client is connected leaves the engine host running' ((CountOf 'host') -eq 1)
Check '...and the other client is still connected' ((Probe 'clients') -eq 'other')
$host0 = Probe 'pid'

# ---- what is refused ---------------------------------------------------------------------------------------------------------------

$script:LastTook = 0
function Scenario($mode, $expect, $what) {
  Say "== $what"
  Set-Content -Path $ModeFile -Value $mode
  Set-Content -Path (Join-Path $HomeDir 'app.log') -Value @()
  $began = Now
  Start-App @{ GRAYLING_TEST_UPDATE = 'install'; GRAYLING_TEST_UPDATE_STALL = '8' }
  WaitFor 90 { (Get-Content (Join-Path $HomeDir 'app.log') -ErrorAction SilentlyContinue) -match 'update-test .*(check failed|install failed|newest)' } | Out-Null
  $took = (Now) - $began
  $line = (Get-Content (Join-Path $HomeDir 'app.log') -ErrorAction SilentlyContinue | Where-Object { $_ -match 'update-test' } | Select-Object -Last 1)
  Say "     the app said: $line  (after $took s)"
  Check "${what}: the app says what the page shows" ("$line" -match [regex]::Escape($expect))
  Start-Sleep -Seconds 2
  Check "${what}: 0.1.0 goes on running (one app)" ((CountOf 'app') -eq 1)
  Check "${what}: the app says 0.1.0" ((Probe 'desktop') -eq '0.1.0')
  Check "${what}: the engine host is the same one" ((Probe 'pid') -eq $host0)
  Check "${what}: no updater process is left" ((CountOf 'updater') -eq 0)
  Check "${what}: the installed copy is unchanged" ((Install-Hash) -eq $beforeInstall)
  Check "${what}: desktop.json and the data are unchanged" ((Data-Hash) -eq $beforeData)
  No-Leftovers $what
  $script:LastTook = $took
  Quit-App
}
Scenario 'badsig' 'The update could not be installed' 'a wrong signature is refused'
Scenario 'truncated' 'The update could not be installed' 'a truncated file is refused'
Scenario 'stall' 'The update could not be installed' 'a download that stands still ends after the limit'
Check "the stalled download ended after the shortened limit (8 s): $($script:LastTook) s from the start" ($script:LastTook -ge 8 -and $script:LastTook -le 45)
Stop-Server
Scenario 'none' 'Grayling could not look for updates' "no server is quiet, and the page's error is plain"
Start-Server | Out-Null
Check 'the server answered the refused runs as asked' ((Get-Content (Join-Path $W 'server.log') -Raw) -match 'truncated')

# ---- the update -------------------------------------------------------------------------------------------------------------------

Say '== the update'
Set-Content -Path $ModeFile -Value 'ok'
Set-Content -Path (Join-Path $HomeDir 'app.log') -Value @()
Set-Content -Path (Join-Path $W 'net.log') -Value @()
$began = Now
Start-App @{ GRAYLING_TEST_UPDATE = 'install' }
WaitFor 30 { (CountOf 'app') -gt 0 } | Out-Null
$appPid0 = (PidsOf 'app' | Select-Object -First 1)
$doneIn = $null
for ($i = 0; $i -lt 240; $i++) {
  if ((Probe 'desktop') -eq '0.1.1' -and (Probe 'engine') -eq '0.1.1' -and (Holder-Last) -match 'connected .* 0\.1\.1') { $doneIn = (Now) - $began; break }
  Start-Sleep -Milliseconds 500
}
if ($doneIn -ne $null) { Ok "0.1.1 runs (the app, the engine host and the other client) after $doneIn s" } else { Bad "0.1.1 is not running after two minutes: app $(Probe 'desktop'), host $(Probe 'engine'), holder: $(Holder-Last)" }
Start-Sleep -Seconds 5
$running = (Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'grayling' } | ForEach-Object { '{0} {1}' -f $_.ProcessId, $_.CommandLine }) -join ' | '
Say ("     the installed program: {0}; running: {1}" -f (Get-Item $App).VersionInfo.ProductVersion, $running)
Say "     the app said: $((Get-Content (Join-Path $HomeDir 'app.log') -ErrorAction SilentlyContinue | Where-Object { $_ -match 'update-test' }) -join ';')"
Check 'the app that runs is not the one that was started' ((PidsOf 'app' | Select-Object -First 1) -ne $appPid0)
Check 'exactly one app is running' ((CountOf 'app') -eq 1)
Check 'exactly one grayling serve is running' ((CountOf 'host') -eq 1)
Check 'no updater process is left' ((CountOf 'updater') -eq 0)
Check 'the engine host is a new one' ((Probe 'pid') -ne $host0)
Check 'the other client is connected again by itself' ((Probe 'clients') -eq 'desktop,other')
Check '...it was disconnected and connected again (its own log says so)' (@(Get-Content (Join-Path $W 'holder.log') | Where-Object { $_ -match ' connected ' }).Count -ge 2)
Check 'desktop.json and the data are kept' ((Data-Hash) -eq $beforeData)
Check 'the installed copy is the new one' ((Install-Hash) -ne $beforeInstall)
$ver = (& cmd /c "`"$App`" --version 2>&1" | Out-String)
Check 'the app says 0.1.1' ($ver -match 'grayling-desktop 0\.1\.1')
# (The new app removes the folder the setup program ran from: it may take a moment.)
WaitFor 60 { (Leftovers).Count -eq 0 } | Out-Null
No-Leftovers 'the update'
# The app is back (in the tray): its single instance answers a second start, which ends by itself.
$second = Start-Process -FilePath $App -ArgumentList '--settings' -PassThru -WindowStyle Hidden
$ended = $second.WaitForExit(20000)
Check 'a second start is answered by the running app (it ends in time)' $ended
Start-Sleep -Seconds 2
Check '...and no second app is running' ((CountOf 'app') -eq 1)
Check 'the log of the new app has no panic' (-not ((Get-Content (Join-Path $HomeDir 'app.log') -Raw -ErrorAction SilentlyContinue) -match 'panic'))

# ---- the network ------------------------------------------------------------------------------------------------------------------

Stop-Sampler
$net = @(Get-Content (Join-Path $W 'net.log') -ErrorAction SilentlyContinue | Where-Object { $_ })
$mainSockets = @($net | Where-Object { ($_ -split ' ')[1] -eq 'app' })
$updaterSockets = @($net | Where-Object { ($_ -split ' ')[1] -eq 'updater' })
$unknown = @($net | Where-Object { ($_ -split ' ')[1] -eq 'unknown' })
Say "     sockets seen: app $($mainSockets.Count), updater $($updaterSockets.Count), not classified $($unknown.Count)"
if ($mainSockets.Count -eq 0) { Ok 'the process that reads text boxes had no TCP or UDP socket at any time' } else { Bad "the app had sockets: $(($mainSockets | Select-Object -Unique -First 5) -join ' | ')" }
if ($updaterSockets.Count -gt 0) { Ok "the updater's process had sockets (it does the talking): $(($updaterSockets | ForEach-Object { ($_ -split ' ')[5..6] -join ' ' } | Select-Object -Unique -First 3) -join ' | ')" } else { Bad "the sampler never saw the updater's process with a socket" }

# ---- quitting --------------------------------------------------------------------------------------------------------------------

Say '== quit'
Stop-Holder
Start-Sleep -Seconds 1
Quit-App
Check 'quitting ends the engine host too when nobody else uses it' (WaitFor 15 { (CountOf 'host') -eq 0 })
Check 'nothing of ours is running' ((@(Procs)).Count -eq 0)
Check "the engine host's files are gone" (-not (Test-Path (Join-Path $HomeDir 'engine.json')))

# The uninstaller, as a person would (the setup program of 0.1.1 put its own uninstall.exe there).
Finish
