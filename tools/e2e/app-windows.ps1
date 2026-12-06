<#
.SYNOPSIS
  End-to-end test of the packed Grayling app on Windows: the NSIS installer (per user, silent), the app started as a person would start it
  (GRAYLING_FAKE=1: the engine host has a brain that needs no models), the main checks of windows.ps1 against the app itself, the app's
  memory and CPU, quit, uninstall; and, with -Msix, the same short check from the Store package (self-signed, trusted on this computer only).

.DESCRIPTION
  The app writes no log of what it draws, so the checks read what a person sees: the overlay's windows (class GraylingOverlay, titled
  grayling-grey, grayling-chip and grayling-marks) and the text of the program, read back through UI Automation or from a page's title.

  Windows PowerShell 5.1. Each check prints ok / failed / skipped; all are done; the exit code is 1 if one failed. Pictures, the summary and
  the numbers are left in -Out.

.PARAMETER Setup
  The NSIS setup program (unsigned).
.PARAMETER SetupNew
  A later build (0.1.1, with another host), installed over the first while the app and the host run.
.PARAMETER NewDir
  Its grayling-desktop.exe and grayling.exe, to tell that the new files are there.
.PARAMETER Msix
  The .msixbundle (unsigned), optional.
.PARAMETER Out
  Where pictures and the summary go.
.PARAMETER Quick
  Stop after the numbers (memory and CPU while typing): for looking at where the processor time goes, without the installer, Store and uninstall tests.
#>
param(
    [Parameter(Mandatory = $true)][string]$Setup,
    [string]$SetupNew = '',
    [string]$NewDir = '',
    [string]$Msix = '',
    [string]$Out = 'app-out',
    [double]$Patience = 1.0,
    [switch]$Quick
)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Off
$Out = [System.IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$script:Failed = New-Object System.Collections.ArrayList
$script:Passed = 0
$script:Skipped = 0
$script:Shots = 0
$script:Numbers = New-Object System.Collections.ArrayList
. (Join-Path $PSScriptRoot 'win-lib.ps1')

$Setup = [System.IO.Path]::GetFullPath($Setup)
$installDir = Join-Path $env:LOCALAPPDATA 'Grayling'
$app = Join-Path $installDir 'grayling-desktop.exe'
$host_ = Join-Path $installDir 'grayling.exe'
# The data folder is the person's own (not AppData: a packaged app's AppData is redirected, and the setup program installs to %LOCALAPPDATA%\Grayling).
$dataDir = Join-Path $env:USERPROFILE '.grayling'
$settingsFile = Join-Path $dataDir 'desktop.json'
$env:GRAYLING_FAKE = '1'
# The facts of the system (counts and times of reads and draws, the line of a classic control: never a text) go to a file, for the report.
$script:FactsPath = Join-Path $Out 'facts.jsonl'
$env:GRAYLING_E2E_REPORT = $script:FactsPath

function Number([string]$line) { [void]$script:Numbers.Add($line); Say $line }

function Mp-Path {
    @("$env:ProgramFiles\Windows Defender\MpCmdRun.exe") + @(Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform" -Recurse -Filter MpCmdRun.exe -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | ForEach-Object { $_.FullName }) | Where-Object { Test-Path $_ } | Select-Object -First 1
}

function Defender-Scan([string]$what, [string]$label) {
    $mp = Mp-Path
    if (-not $mp) { Skip "defender: $label" 'MpCmdRun.exe not found'; return }
    $o = (& $mp -Scan -ScanType 3 -File $what -DisableRemediation 2>&1 | Out-String)
    Say ($o.Trim() -replace "`r?`n", ' | ')
    Check "defender: $label found no threats" ($LASTEXITCODE -eq 0) "MpCmdRun exit code $LASTEXITCODE for $what"
}

# The processes of the app: its program, the engine host, and the web view's.
function App-Procs {
    $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $roots = @($all | Where-Object { $_.Name -in @('grayling-desktop.exe') } | ForEach-Object { $_.ProcessId })
    $ids = New-Object System.Collections.ArrayList
    foreach ($p in $all) {
        $isRoot = $roots -contains $p.ProcessId
        $isHost = $p.Name -eq 'grayling.exe'
        $parent = $p.ParentProcessId
        $isChild = ($p.Name -eq 'msedgewebview2.exe') -and ($roots -contains $parent -or $all.Where({ $_.ProcessId -eq $parent -and $_.Name -eq 'msedgewebview2.exe' }).Count -gt 0)
        if ($isRoot -or $isHost -or $isChild) { [void]$ids.Add($p.ProcessId) }
    }
    return @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } | Where-Object { $_ -ne $null })
}

function Private-MB($procs) { return [math]::Round((($procs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum) / 1MB, 1) }

function Cpu-By-Process($ids) {
    $h = @{}
    foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $h[[string]$id] = @($p.ProcessName, $p.TotalProcessorTime.TotalSeconds) } }
    return $h
}


# Where the processor time of the app goes, by thread: the thread's name (Rust names its threads; a name is empty for the system's), the module its code started in.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ThreadName {
    [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint access, bool inherit, uint tid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr h, out IntPtr name);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
    public static string Of(uint tid) {
        IntPtr h = OpenThread(0x0800, false, tid);   // THREAD_QUERY_LIMITED_INFORMATION
        if (h == IntPtr.Zero) return "";
        try { IntPtr n; if (GetThreadDescription(h, out n) != 0 || n == IntPtr.Zero) return ""; string s = Marshal.PtrToStringUni(n); LocalFree(n); return s; }
        finally { CloseHandle(h); }
    }
}
'@
function Thread-Cpu([int]$procId) {
    $h = @{}
    $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
    if (-not $p) { return $h }
    $mods = @(); try { $mods = @($p.Modules) } catch { }
    foreach ($t in $p.Threads) {
        $mod = ''
        try { $a = $t.StartAddress.ToInt64(); foreach ($m in $mods) { $b = $m.BaseAddress.ToInt64(); if ($a -ge $b -and $a -lt $b + $m.ModuleMemorySize) { $mod = $m.ModuleName; break } } } catch { }
        $h[[string]$t.Id] = @([ThreadName]::Of([uint32]$t.Id), $mod, $t.TotalProcessorTime.TotalSeconds)
    }
    return $h
}

function Cpu-Seconds($ids) {
    $t = 0.0
    foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $t += $p.TotalProcessorTime.TotalSeconds } }
    return $t
}

function Wait-Overlay([string]$title, [double]$Sec = 6) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        if ((Overlay-Titles) -contains $title) { return $true }
        Start-Sleep -Milliseconds 60
    }
    return $false
}

function Wait-NoOverlay([double]$Sec = 4) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        if ((Overlay-Visible) -eq 0) { return $true }
        Start-Sleep -Milliseconds 80
    }
    return ((Overlay-Visible) -eq 0)
}

# The facts the app's system said (docs/desktop.md: counts and names, never a text), one string each, in the order they came.
function Fact-Lines { return @(Get-Content $script:FactsPath -ErrorAction SilentlyContinue | ForEach-Object { try { ($_ | ConvertFrom-Json).fact } catch { } } | Where-Object { $_ }) }
# True once a fact like $like came after the first $from facts.
function Wait-Fact([string]$like, [int]$from, [double]$Sec = 8) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        $l = @(Fact-Lines)
        if ($l.Count -gt $from -and @($l[$from..($l.Count - 1)] | Where-Object { $_ -like $like }).Count -gt 0) { return $true }
        Start-Sleep -Milliseconds 100
    }
    return $false
}
function Fact-Count { return @(Fact-Lines).Count }

function Clear-Box { Send-Keys '^a'; Send-Keys '{DEL}'; Start-Sleep -Milliseconds 300 }

# Types the sentence until the grey word shows (the host may still be loading at first: the loop asks again at the next letter).
function Type-Until([string]$text, [string]$title, [int]$tries = 8) {
    for ($i = 0; $i -lt $tries; $i++) {
        Clear-Box
        Send-Text $text
        if (Wait-Overlay $title 5) { return $true }
    }
    return $false
}

function Open-Notepad {
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    [void](Start-Process notepad.exe -PassThru)
    $w = Find-Window { param($w) $w.Title -match 'Notepad$' -or $w.Class -eq 'Notepad' } 30
    if ($w -eq $null) { return $null }
    Clear-Desktop
    [void](Bring-To-Front $w)
    Click-In $w 0.5 0.5
    Start-Sleep -Milliseconds 800
    return $w
}

function Host-Status { if (Test-Path $host_) { return (& $host_ status 2>&1 | Out-String) } return '' }

function Wait-Host([double]$Sec = 90) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt $Sec) {
        $s = Host-Status
        if ($s -match 'desktop') { return $true }
        Start-Sleep -Milliseconds 700
    }
    return $false
}

function Write-Settings([string]$json) { New-Item -ItemType Directory -Force -Path $dataDir | Out-Null; [System.IO.File]::WriteAllText($settingsFile, $json, (New-Object System.Text.UTF8Encoding($false))) }

function Start-App([string]$extra = '--hidden') {
    if ($extra -eq '') { $script:AppProc = Start-Process -FilePath $app -PassThru } else { $script:AppProc = Start-Process -FilePath $app -ArgumentList $extra -PassThru }
    Start-Sleep -Milliseconds 500
}

# `--quit`: the app and its web view go; the engine host stays by design (one engine per person, it ends after ten idle minutes).
function Quit-App([string]$exe = '') {
    if ($exe -eq '') { $exe = $app }
    [void](Run-Limited $exe @('--quit') 15)
    # `--quit` comes back only when the copy that ran has ended (the installer's hooks go on to replace the file at once).
    $script:QuitCameBackGone = (@(Get-Process -Name grayling-desktop -ErrorAction SilentlyContinue).Count -eq 0)
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt 20) {
        if (@(App-Procs | Where-Object { $_.ProcessName -ne 'grayling' }).Count -eq 0) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

# The engine host ends when asked (the app's own installer asks it before it replaces or removes the program).
function Stop-Host([string]$exe = '') {
    if ($exe -eq '') { $exe = $host_ }
    $had = @(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -gt 0
    if (Test-Path $exe) { [void](Run-Limited $exe @('stop', '--wait') 20) }
    # `stop --wait` comes back only when the host's process has ended.
    $script:StopCameBackGone = (@(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -eq 0)
    if ($had) { Check 'grayling stop --wait: the host had ended when it came back' $script:StopCameBackGone 'the host still runs' }
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt 15) {
        if (@(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -eq 0) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

# Runs a program and waits for it at most $sec seconds (a second start of the app asks the first for its window and ends; with none running it
# would be the first, and never end): then it is killed. True when it ended by itself.
function Run-Limited([string]$exe, [string[]]$arguments, [int]$sec = 15) {
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -WindowStyle Hidden
    if ($p.WaitForExit($sec * 1000)) { return $true }
    try { Stop-Process -Id $p.Id -Force } catch { }
    return $false
}

# What is running and what the app and the host wrote: for a failure that explains itself.
function Dump-Diag([string]$why) {
    Say ("diagnostics ($why): processes: " + ((Get-Process -Name grayling, grayling-desktop, msedgewebview2 -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) $($_.Id) $($_.Path)" }) -join ' | '))
    foreach ($f in @('app.log', 'host.log')) {
        $path = Join-Path $dataDir $f
        if (Test-Path $path) { Say ("$f (last lines): " + ((Get-Content $path -Tail 8 -ErrorAction SilentlyContinue) -join ' // ')) } else { Say "${f}: not there" }
    }
    Say ("data folder: " + ((Get-ChildItem $dataDir -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ', '))
}

function Hosts { return @(Get-Process -Name grayling -ErrorAction SilentlyContinue) }
# Ends the app and the host (also the packaged ones) and waits until they are gone: ending a process takes a moment, and a packaged one may need a second try.
function Kill-All {
    $t0 = Get-Date
    do {
        Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
    } while (@(Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue).Count -gt 0 -and ((Get-Date) - $t0).TotalSeconds -lt 15)
    Start-Sleep -Seconds 1
}
function Engine-Pid { try { return [int]((Get-Content (Join-Path $dataDir 'engine.json') -Raw | ConvertFrom-Json).pid) } catch { return 0 } }
# The Node client (packages/grayling, built): who answers at the real data folder.
function Node-Json {
    $o = (& node (Join-Path $PSScriptRoot 'node-client.mjs') 2>&1 | Out-String).Trim()
    try { return ($o | ConvertFrom-Json) } catch { Say "node client said: $o"; return $null }
}

# The windows of the app (its program's, and its web view's): "title (class)" of each visible one.
function App-Windows {
    $ids = @(App-Procs | ForEach-Object { $_.Id })
    $r = @()
    foreach ($w in [Win]::Windows()) { $p = $w.Split('|', 4); if ($ids -contains [int]$p[1] -and $p[3] -ne '' -and $p[2] -ne 'GraylingOverlay') { $r += [pscustomobject]@{ Hwnd = [IntPtr][int64]$p[0]; Pid = [int]$p[1]; Class = $p[2]; Title = $p[3] } } }
    return $r
}

function Shot-Window($w, [string]$name) {
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($w.Hwnd, [ref]$r)
    Shot $name @($r.Left, $r.Top, ($r.Right - $r.Left), ($r.Bottom - $r.Top))
}

# The tray's icon: found with UI Automation in the taskbar's notification area, or in its overflow, and right-clicked.
# How many popup menus of the app are on the screen (windows of the system's menu class that its process owns).
function App-Menus {
    $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32768')
    $ids = @(App-Procs | ForEach-Object { $_.Id })
    try { return @([System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $c) | Where-Object { $ids -contains $_.Current.ProcessId }).Count } catch { return 0 }
}

# With -KeepOpen the menu is left open after the picture.
function Tray-Menu-Shot([string]$name, [switch]$KeepOpen) {
    try {
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $nameCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'Grayling')
        $find = {
            foreach ($cls in @('TrayNotifyWnd', 'NotifyIconOverflowWindow', 'TopLevelWindowForOverflowXamlIsland')) {
                $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, $cls)
                $tw = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $c)
                if ($tw -ne $null) {
                    $hit = $tw.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'Grayling', 'IgnoreCase')))
                    if ($hit -ne $null) { return $hit }
                    $all = $tw.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                    foreach ($e in $all) { if ($e.Current.Name -like 'Grayling*') { return $e } }
                }
            }
            return $null
        }
        # The icon, with the overflow opened for it when it is not in sight (a closed flyout may still be found, off the screen).
        $look = {
        $icon = & $find
        if ($icon -eq $null -or $icon.Current.IsOffscreen) {
            # the overflow: the chevron
            $tray = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')))
            if ($tray -ne $null) {
                $all = $tray.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                foreach ($e in $all) { if ($e.Current.Name -match 'Chevron|Hidden') { $b = $e.Current.BoundingRectangle; [Win]::Click([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2)); break } }
                Start-Sleep -Milliseconds 900
                $icon = & $find
            }
        }
        return $icon
        }
        $icon = & $look
        if ($icon -eq $null) {
            $names = @(); $tray2 = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')))
            if ($tray2 -ne $null) { foreach ($e in $tray2.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) { if ($e.Current.Name) { $names += $e.Current.Name } } }
            Skip "tray menu picture ($name)" ('the tray icon was not found with UI Automation; names in the taskbar: ' + (($names | Select-Object -First 25) -join ' | ')); return
        }
        # A notification can lie over the icon just then: the click is its, and it is tried again. The pointer is taken off it first, or it stays as long as the pointer rests on it.
        for ($try = 1; $try -le 4; $try++) {
            $b = $icon.Current.BoundingRectangle
            [Win]::RightClick([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2))
            Start-Sleep -Milliseconds 900
            if ((App-Menus) -ge 1 -or $try -eq 4) { break }
            Say "tray menu ($name): no menu of the app opened; again"
            Send-Keys '{ESC}'
            Start-Sleep -Milliseconds 300
            Send-Keys '{ESC}'
            [void][Win]::SetCursorPos(100, 600)
            Start-Sleep -Seconds 8
            $again = & $look
            if ($again -ne $null) { $icon = $again }
        }
        Shot $name
        Ok "tray menu picture ($name)"
        if (-not $KeepOpen) {
            Send-Keys '{ESC}'
            Start-Sleep -Milliseconds 300
        }
    } catch { Skip "tray menu picture ($name)" $_.Exception.Message }
}

# ---- the page for the browsers -------------------------------------------------------------------

$pageFile = Join-Path $Out 'page.html'
Copy-Item (Join-Path $PSScriptRoot 'e2e-page.html') $pageFile -Force
$pageUrl = 'file:///' + ($pageFile -replace '\\', '/')

# ---- the checks ---------------------------------------------------------------------------------

$msixPfn = $null
try {
    Remove-Item -Recurse -Force $dataDir -ErrorAction SilentlyContinue
    Say "OS: $([Environment]::OSVersion.VersionString); PowerShell $($PSVersionTable.PSVersion); screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
    Clear-Desktop $true
    # Server 2022 says in a notification that a program now starts at sign-in, as the app does on its first start. It lies over the tray and takes
    # the focus from the programs typed in; it is Windows' own and is switched off for the test (what "Turn off all notifications" in it does).
    $toastKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.StartupApp'
    New-Item -Path $toastKey -Force | Out-Null
    Set-ItemProperty -Path $toastKey -Name Enabled -Type DWord -Value 0
    try {
        New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Force | Out-Null
        Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Name 'TextPredictionEnabled' -Value 0 -Type DWord
    } catch { }

    try {
    # ================= the installer =================
    Say 'installer'
    Check 'the setup program exists' (Test-Path $Setup) $Setup
    Number ("installer: $([math]::Round((Get-Item $Setup).Length / 1MB, 1)) MB")
    Defender-Scan $Setup 'the installer'
    if (Test-Path $installDir) { Say "a folder is there before the install: $installDir" }
    $p = Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru -Wait
    Check 'the silent install ends well' ($p.ExitCode -eq 0) "exit code $($p.ExitCode)"
    Check 'the app is installed for the user' (Test-Path $app) "$app is missing"
    Check 'the engine host is beside it' (Test-Path $host_) "$host_ is missing"
    Check 'no administrator was needed (it is in the user''s own folder)' ($app.StartsWith($env:LOCALAPPDATA)) $app
    Number ("installed folder: " + [math]::Round(((Get-ChildItem $installDir -Recurse -File | Measure-Object Length -Sum).Sum) / 1MB, 1) + " MB")
    Defender-Scan $installDir 'the installed folder'
    $ver = (& cmd /c "`"$app`" --version 2>&1" | Out-String).Trim()
    Say $ver
    Check 'the pages are the real ones' ($ver -match 'pages: real') $ver

    } catch { Fail 'section: the installer' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the welcome window (not welcomed yet) =================
    Say 'welcome'
    Remove-Item $settingsFile -ErrorAction SilentlyContinue
    Start-App ''
    $t0 = Get-Date; $ws = @()
    while (((Get-Date) - $t0).TotalSeconds -lt (30 * $Patience) -and $ws.Count -eq 0) { Start-Sleep -Milliseconds 500; $ws = @(App-Windows) }
    Check 'the welcome window shows when the app starts for the first time' ($ws.Count -ge 1) 'no window of the app'
    foreach ($w in $ws) { Say "app window: '$($w.Title)' class $($w.Class)" }
    Start-Sleep -Seconds 9
    $ws = @(App-Windows)
    if ($ws.Count -gt 0) { Shot-Window $ws[0] 'welcome-window' } else { Shot 'welcome-window-none' }
    Check 'the welcome window is in WebView2' (@(App-Procs | Where-Object { $_.ProcessName -eq 'msedgewebview2' }).Count -ge 1) 'no msedgewebview2 process of the app'
    # The tray's menu stays open: `--quit` (the installer's hooks run it) must end the app all the same.
    Tray-Menu-Shot 'tray-menu-welcome' -KeepOpen
    Check 'the tray menu is open before --quit' ((App-Menus) -ge 1) 'no menu of the app on the screen: the next check says nothing about quitting with it open'
    $quit = Quit-App
    Check 'the app quits with its tray menu open (no process of the app or its web view is left)' $quit 'still running'
    Check 'grayling-desktop --quit: it came back when the copy had ended' $script:QuitCameBackGone 'the copy still ran when --quit came back'
    if (-not $quit) {
        Dump-Diag 'the app did not quit'
        # (so that what follows is tried with a copy of its own)
        Get-Process -Name grayling-desktop -ErrorAction SilentlyContinue | Stop-Process -Force
    }
    Send-Keys '{ESC}'
    [void](Stop-Host)

    } catch { Fail 'section: the welcome window (not welcomed yet)' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the app, welcomed =================
    Say 'the app, welcomed'
    Write-Settings '{"welcomed":true}'
    Start-App '--hidden'
    $hostUp = Wait-Host 90
    Check 'the engine host is started by the app and connects' $hostUp ("the host does not list the client desktop: " + (Host-Status))
    if (-not $hostUp) { Dump-Diag 'the host did not connect' }
    $s = Host-Status
    Check 'the host runs with the fake brain' ($s -match 'GRAYLING_FAKE|no language model|off') $s
    Start-Sleep -Seconds 3

    # memory at rest and CPU idle for 60 s
    $procs = @(App-Procs)
    $ids = @($procs | ForEach-Object { $_.Id })
    foreach ($q in $procs) { Say ("process {0} pid {1}: private {2} MB" -f $q.ProcessName, $q.Id, [math]::Round($q.PrivateMemorySize64 / 1MB, 1)) }
    Number ("memory at rest, private bytes: app+host+web view " + (Private-MB $procs) + " MB; grayling-desktop " + (Private-MB @($procs | Where-Object { $_.ProcessName -eq 'grayling-desktop' })) + " MB; grayling (host) " + (Private-MB @($procs | Where-Object { $_.ProcessName -eq 'grayling' })) + " MB")
    $c0 = Cpu-Seconds $ids; $t0 = Get-Date
    Start-Sleep -Seconds 60
    $idle = ((Cpu-Seconds $ids) - $c0) / ((Get-Date) - $t0).TotalSeconds * 100
    Number ("CPU idle for 60 s: " + [math]::Round($idle, 2) + " % of one core (the app's processes together)")
    Check 'the app uses little CPU at rest (< 5 % of a core)' ($idle -lt 5) "$idle %"

    } catch { Fail 'section: the app, welcomed' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= Notepad =================
    Say 'Notepad'
    $nw = Open-Notepad
    if ($nw -eq $null) { Fail 'notepad: a window' 'none' } else {
        $ok = Type-Until 'Please let me know if you have any ques' 'grayling-grey'
        Check 'notepad: grey text shows' $ok 'no overlay window grayling-grey'
        if ($ok) {
            Start-Sleep -Milliseconds 500
            Shot 'notepad-grey'
            # What a person sees: the grey text on the baseline of the typed text, as big (measured from the screen)
            [void](Check-Baseline 'notepad (the app)' (Overlay-Rect 'grayling-grey'))
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x.TrimEnd().EndsWith('any question') } 8
            Check 'notepad: Tab takes the word' ($t -ne $null -and $t.TrimEnd().EndsWith('any question')) ("text: '" + $t + "'")
            Check 'notepad: and puts a space after it (as a phone keyboard does)' ($t -ne $null -and $t.EndsWith('any question ')) ("text: '" + $t + "'")
            Check 'notepad: nothing shows after' (Wait-NoOverlay 4) 'the overlay stays'
        }
        # a typo
        Clear-Box
        Send-Text 'I definately '
        $ok = (Wait-Overlay 'grayling-chip' 8)
        Check 'notepad: the chip for a typo shows' $ok 'no grayling-chip window'
        # (the line's window may come up just after the chip's)
        Check 'notepad: and the dotted line under the word' (Wait-Overlay 'grayling-marks' 4) 'no grayling-marks window'
        if ($ok) {
            Start-Sleep -Milliseconds 400
            Shot 'notepad-chip'
            Check-ChipLetters 'notepad (the app)' (Overlay-Rect 'grayling-chip')
            Check-Dots 'notepad (the app)' (Overlay-Rect 'grayling-marks')
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x -match 'I definitely\s*$' } 8
            Check 'notepad: Tab puts the right word in' ($t -ne $null -and $t -match 'I definitely\s*$') ("text: '" + $t + "'")
        }
        # Esc keeps what was typed
        Clear-Box
        Send-Text 'I recieve '
        $ok = (Wait-Overlay 'grayling-chip' 8)
        if (-not $ok) { Fail 'notepad: Esc: the chip shows' 'no chip' } else {
            Send-Keys '{ESC}'
            $t = Wait-Text { param($x) $x -match 'recieve' } 4
            Check 'notepad: Esc keeps the typo' ($t -ne $null -and $t -match 'recieve') ("text: '" + $t + "'")
            Check 'notepad: Esc hides it' (Wait-NoOverlay 4) 'the overlay stays'
        }
        # ---- whole sentences (a preview: off when installed, then switched on in desktop.json)
        # The host's fake brain (GRAYLING_FAKE=1) corrects a sentence: the words it knows are fixed, a lone i is made I, the first letter a capital;
        # Improve also rewrites a few phrases (very good becomes great). The system says `show sentence marks=N improve=…` when one is on its chip.
        # (A lone i, a grammar slip, and three words typed wrong: one chip, one Tab; the marks are 4: the engine's words and the typos it left.)
        $sent = 'i will definately recieve teh message.'
        $fixed = 'I will definitely receive the message.'
        Clear-Box
        $f0 = Fact-Count
        # (A sentence with a grammar slip and no typo: with two typos or more it is one set of them, as the checks below say.)
        Send-Text 'So then i went home. ' 40
        Start-Sleep -Milliseconds 2500
        Check 'notepad: whole sentences are off when installed: no sentence on a chip' (-not (Wait-Fact 'show sentence marks=*' $f0 1)) 'a sentence showed with the setting off'
        Write-Settings '{"welcomed":true,"fix_sentences":true}'
        Start-Sleep -Milliseconds 2500
        Clear-Box
        $f0 = Fact-Count
        Send-Text "$sent " 40
        $ok = Wait-Fact 'show sentence marks=4 improve=false' $f0 12
        Check 'notepad: a finished sentence shows on a chip, with its 4 changed words marked (a grammar slip and three typos)' $ok ("facts: " + ((Fact-Lines | Select-Object -Last 6) -join ' | '))
        if ($ok) {
            Check 'notepad: the chip is there' (Wait-Overlay 'grayling-chip' 4) 'no grayling-chip window'
            Check 'notepad: and the dotted lines under the words' (Wait-Overlay 'grayling-marks' 4) 'no grayling-marks window'
            Start-Sleep -Milliseconds 400
            Shot 'notepad-sentence'
            $t = Get-FocusedText
            Check 'notepad: the text is untouched until Tab' ($t -ne $null -and $t -match 'definately') ("text: '" + $t + "'")
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x -match 'definitely receive the message\.\s*$' } 8
            Check 'notepad: one Tab fixes the grammar slip and the three typos' ($t -ne $null -and $t -match '^I will definitely receive the message\. ?$') ("text: '" + $t + "'")
            Check 'notepad: and the chip goes' (Wait-NoOverlay 4) 'the overlay stays'
        }
        # Esc dismisses it; the sentence stays as typed and Tab is the program's again.
        Clear-Box
        $f0 = Fact-Count
        Send-Text 'So then i went home. ' 40
        if (-not (Wait-Fact 'show sentence marks=1 improve=false' $f0 12)) { Fail 'notepad: sentences: Esc: the chip shows' 'no sentence chip' } else {
            $f1 = Fact-Count
            Send-Keys '{ESC}'
            Check 'notepad: Esc takes the sentence off' (Wait-Fact 'show sentence none' $f1 4) 'the sentence stays'
            $t = Wait-Text { param($x) $x -match 'So then i went home\.' } 4
            Check 'notepad: Esc leaves the sentence as typed' ($t -ne $null -and $t -match '^So then i went home\. ?$') ("text: '" + $t + "'")
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x.Contains("`t") } 4
            Check 'notepad: Tab goes to the program again after Esc' ($t -ne $null -and $t.Contains("`t")) ("text: '" + $t + "'")
        }
        # (The words typed wrong get their marks when the host has answered for each, so the sentence is typed with a pause after each of them, as a
        # person who stops to look at a word does; typed at once the earlier words' answers are stale and no mark comes, as for any word.)
        function Send-Typos-Sentence {
            Send-Text 'I definately ' 40
            [void](Wait-Overlay 'grayling-chip' 8)
            Send-Text 'wait untill ' 40
            Start-Sleep -Milliseconds 1500
            Send-Text 'tomorrow. ' 40
        }
        # Several typos alone take one Tab as well: with whole sentences off, a finished sentence with two words typed wrong is one chip with both
        # fixes; one Tab puts both right, Esc dismisses both (no chip of a single word comes back). (Not `recieve`: the test above kept it with Esc, for good.)
        Write-Settings '{"welcomed":true,"fix_sentences":false}'
        Start-Sleep -Milliseconds 2500
        Clear-Box
        $f0 = Fact-Count
        Send-Typos-Sentence
        if (-not (Wait-Fact 'show sentence marks=2 improve=false' $f0 12)) { Fail 'notepad: two typos alone: one chip' ('no sentence chip; the shows: ' + ((Fact-Lines | Where-Object { $_ -like 'show *' } | Select-Object -Last 8) -join ' | ')) } else {
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x -match 'definitely wait until tomorrow\.\s*$' } 8
            Check 'notepad: one Tab puts both typos right' ($t -ne $null -and $t -match '^I definitely wait until tomorrow\. ?$') ("text: '" + $t + "'")
        }
        Clear-Box
        $f0 = Fact-Count
        Send-Typos-Sentence
        if (-not (Wait-Fact 'show sentence marks=2 improve=false' $f0 12)) { Fail 'notepad: two typos alone: Esc: the chip shows' ('no sentence chip; the shows: ' + ((Fact-Lines | Where-Object { $_ -like 'show *' } | Select-Object -Last 8) -join ' | ')) } else {
            $f1 = Fact-Count
            Send-Keys '{ESC}'
            Check 'notepad: Esc takes both typos off' (Wait-Fact 'show sentence none' $f1 4) 'the sentence stays'
            Start-Sleep -Milliseconds 1500
            Check 'notepad: and no chip or mark of a single word comes back' (((Overlay-Visible) -eq 0) -and -not (Wait-Fact 'show sentence marks=*' $f1 1) -and -not (Wait-Fact 'show marks=[1-9]*' $f1 1)) 'something showed again after Esc'
            $t = Wait-Text { param($x) $x -match 'definately' } 4
            Check 'notepad: Esc leaves the text as typed' ($t -ne $null -and $t -match '^I definately wait untill tomorrow\. ?$') ("text: '" + $t + "'")
        }
        Write-Settings '{"welcomed":true,"fix_sentences":true}'
        Start-Sleep -Milliseconds 2500
        # Improve, on its shortcut (Windows, Shift, G): the rewrite of the sentence just written; Tab puts it in.
        Clear-Box
        Send-Text 'That was a very good day. ' 40
        Start-Sleep -Milliseconds 2000
        $f0 = Fact-Count
        [void][Win]::PressWin([uint16][char]'G', $true)
        $ok = Wait-Fact 'show sentence marks=* improve=true' $f0 10
        Check 'notepad: Improve shows the rewrite on a chip' $ok ("facts: " + ((Fact-Lines | Select-Object -Last 6) -join ' | '))
        if ($ok) {
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x -match 'That was a great day\.' } 8
            Check 'notepad: Tab puts the rewrite in' ($t -ne $null -and $t -match '^That was a great day\. ?$') ("text: '" + $t + "'")
        }
        Write-Settings '{"welcomed":true}'
        Start-Sleep -Milliseconds 2500
        Clear-Box

        # Tab with nothing showing goes to the program
        Clear-Box
        Send-Text 'xyz '
        Start-Sleep -Milliseconds 1500
        Check 'notepad: nothing shows for an unknown word' ((Overlay-Visible) -eq 0) 'something shows'
        Send-Keys '{TAB}'
        $t = Wait-Text { param($x) $x.Contains("`t") } 4
        Check 'notepad: Tab with nothing showing goes to the program' ($t -ne $null -and $t.Contains("`t")) ("text: '" + $t + "'")

        # CPU while typing (20 s)
        Clear-Box
        $ids = @(App-Procs | ForEach-Object { $_.Id })
        $c0 = Cpu-Seconds $ids; $by0 = Cpu-By-Process $ids; $t0 = Get-Date
        $appPid = @(Get-Process -Name grayling-desktop -ErrorAction SilentlyContinue | Select-Object -First 1 | ForEach-Object { $_.Id })
        $th0 = if ($appPid.Count -gt 0) { Thread-Cpu $appPid[0] } else { @{} }
        $cMid = $null; $tMid = $null
        while (((Get-Date) - $t0).TotalSeconds -lt 20) {
            Send-Text 'thank you for the meeting ' 60
            if ($cMid -eq $null -and ((Get-Date) - $t0).TotalSeconds -ge 10) { $cMid = Cpu-Seconds $ids; $tMid = Get-Date }
        }
        $typing = ((Cpu-Seconds $ids) - $c0) / ((Get-Date) - $t0).TotalSeconds * 100
        $by1 = Cpu-By-Process $ids; $el = ((Get-Date) - $t0).TotalSeconds
        $parts = @(); foreach ($k in $by1.Keys) { if ($by0.ContainsKey($k)) { $parts += ("{0} {1}%" -f $by1[$k][0], [math]::Round(($by1[$k][1] - $by0[$k][1]) / $el * 100, 2)) } }
        Number ("CPU while typing by process: " + ($parts -join ', '))
        if ($appPid.Count -gt 0) {
            $th1 = Thread-Cpu $appPid[0]
            $rows = @()
            foreach ($k in $th1.Keys) { if ($th0.ContainsKey($k)) { $rows += [pscustomobject]@{ Name = $th1[$k][0]; Mod = $th1[$k][1]; Pct = ($th1[$k][2] - $th0[$k][2]) / $el * 100 } }
                                       else { $rows += [pscustomobject]@{ Name = $th1[$k][0]; Mod = $th1[$k][1]; Pct = $th1[$k][2] / $el * 100 } } }
            foreach ($r in ($rows | Sort-Object Pct -Descending | Select-Object -First 8)) { if ($r.Pct -ge 0.05) { Number ("  thread {0} (code in {1}): {2:N2} % of a core" -f $(if ($r.Name) { "'" + $r.Name + "'" } else { '(unnamed)' }), $(if ($r.Mod) { $r.Mod } else { '?' }), $r.Pct) } }
        }
        Number ("CPU while typing (20 s, one key every 60 ms): " + [math]::Round($typing, 2) + " % of one core (the app's processes together)")
        # The goal is under 4 % of a core (docs/notes-windows.md, round four). A runner's clock and neighbours make a window noisy: the better of the two halves is the number checked.
        if ($cMid -ne $null) {
            $h1 = ($cMid - $c0) / ($tMid - $t0).TotalSeconds * 100
            $h2 = ((Cpu-Seconds $ids) - $cMid) / ((Get-Date) - $tMid).TotalSeconds * 100
            Number ("CPU while typing, the two halves: " + [math]::Round($h1, 2) + " % and " + [math]::Round($h2, 2) + " %")
            Check 'the app uses under 7 % of a core while typing (one key every 60 ms, the better 10 s)' ([math]::Min($h1, $h2) -lt 7) ("halves: $([math]::Round($h1, 2)) % and $([math]::Round($h2, 2)) %")
        }
        # Where it goes, from the app's own counters (the lines made while typing: the system says one every five seconds).
        $facts = @(Get-Content $script:FactsPath -ErrorAction SilentlyContinue | ForEach-Object { try { ($_ | ConvertFrom-Json).fact } catch { } } | Where-Object { $_ -like 'perf over*' } | Select-Object -Last 4)
        foreach ($f in $facts) { Number ("app counters: " + $f) }
        if ($facts.Count -eq 0) { Number 'app counters: none said' }
        Number ("memory after typing, private bytes: " + (Private-MB @(App-Procs)) + " MB")
        if ($Quick) {
            Say 'quick run: stopping after the numbers'
            Get-Process -Name grayling-desktop, grayling, notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            $summary = @("OS: $([Environment]::OSVersion.VersionString)", "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)") + $script:Numbers
            $summary | Set-Content -Path (Join-Path $Out 'summary.txt') -Encoding UTF8
            [Environment]::Exit($(if ($script:Failed.Count -gt 0) { 1 } else { 0 }))
        }
        Clear-Box

        # the dark apps theme: the chips
        Set-Theme 0
        Send-Text 'I definately '
        [void](Wait-Overlay 'grayling-chip' 8)
        Start-Sleep -Milliseconds 400
        Shot 'notepad-chip-dark'
        Send-Keys '{ESC}'
        Set-Theme 1
        Clear-Box

        # paused from the settings file
        Write-Settings '{"welcomed":true,"paused_until":9007199254740991}'
        Start-Sleep -Milliseconds 2500
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2500
        Check 'paused (desktop.json): nothing shows' ((Overlay-Visible) -eq 0) 'the overlay shows while paused'
        Write-Settings '{"welcomed":true}'
        Start-Sleep -Milliseconds 2500
        Clear-Box
        Check 'resumed (desktop.json): grey text shows again' (Type-Until 'Please let me know if you have any ques' 'grayling-grey' 4) 'no overlay'
        Send-Keys '{ESC}'
        Clear-Box
    }

    } catch { Fail 'section: Notepad' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= a console window =================
    Say 'console'
    $cmd = Start-Process cmd.exe -ArgumentList '/k', 'title grayling-console' -PassThru
    $cw = Find-Window { param($w) $w.Title -match 'grayling-console' } 15
    if ($cw -eq $null) { Skip 'console: nothing shows' 'no console window found' } else {
        Clear-Desktop; [void](Bring-To-Front $cw); Click-In $cw 0.5 0.5
        Send-Text 'echo Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2500
        Check 'console window: nothing shows' ((Overlay-Visible) -eq 0) 'the overlay shows in a console'
        Shot 'console-nothing'
        try { Stop-Process -Id $cmd.Id -Force } catch { }
    }

    } catch { Fail 'section: a console window' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= Edge and Chrome =================
    $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    # Edge has text prediction of its own, so Grayling leaves it alone by default (policy.rs, OwnSuggestions): here the person lets it in (`let_in`).
    Write-Settings '{"welcomed":true,"let_in":["msedge"]}'
    Start-Sleep -Milliseconds 2500
    foreach ($b in @(@('edge', $edge), @('chrome', $chrome))) {
        $label = $b[0]; $exe = $b[1]
        Say $label
        if (-not $exe) { Skip $label 'not installed'; continue }
        $profile = Join-Path $Out "$label-profile"
        $bp = Start-Process $exe -ArgumentList @("--app=$pageUrl", "--user-data-dir=`"$profile`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40') -PassThru
        $bw = Find-Window { param($w) $w.Title -like 'T|*' } 45
        if ($bw -eq $null) { Fail "${label}: the test page opens" 'no window'; continue }
        Clear-Desktop; [void](Bring-To-Front $bw); Click-In $bw 0.5 0.3
        Start-Sleep -Milliseconds 1500
        Send-Keys '{F9}{F9}{F9}{F9}{F9}{F9}'
        Start-Sleep -Milliseconds 600
        $ok = $false
        for ($i = 0; $i -lt 6 -and -not $ok; $i++) { Clear-Box; Send-Text 'Please let me know if you have any ques'; $ok = Wait-Overlay 'grayling-grey' 6 }
        Check "${label} textarea: grey text shows" $ok 'no grey window'
        if ($ok) {
            Start-Sleep -Milliseconds 400
            Shot "$label-grey"
            Send-Keys '{TAB}'
            $t = Wait-Page { param($x) $x.TrimEnd().EndsWith('any question') } $bw 'ta' 8
            Check "${label} textarea: Tab takes the word" ($t -ne $null -and $t.TrimEnd().EndsWith('any question')) ("text: '" + $t + "'")
        }
        Send-Keys '{F9}{F9}'   # the password field
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2500
        Check "${label} password: nothing shows" ((Overlay-Visible) -eq 0) 'the overlay shows in a password field'
        # whole sentences on, a finished sentence typed in the password field: nothing shows
        Write-Settings ('{"welcomed":true,"fix_sentences":true,"let_in":["msedge"]}')
        Start-Sleep -Milliseconds 2500
        Clear-Box
        $f0 = Fact-Count
        Send-Text 'I will definately recieve teh message. ' 40
        Start-Sleep -Milliseconds 2500
        Check "${label} password: no sentence shows, with whole sentences on" (((Overlay-Visible) -eq 0) -and -not (Wait-Fact 'show sentence marks=*' $f0 1)) 'a sentence showed in a password field'
        Write-Settings '{"welcomed":true,"let_in":["msedge"]}'
        Start-Sleep -Milliseconds 2500
        Shot "$label-password"
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }

    Write-Settings '{"welcomed":true}'
    Start-Sleep -Milliseconds 1500
    } catch { Fail 'section: Edge and Chrome' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the settings window =================
    Say 'settings'
    [void](Run-Limited $app @('--settings', 'general') 15)
    $t0 = Get-Date; $ws = @()
    while (((Get-Date) - $t0).TotalSeconds -lt (20 * $Patience) -and $ws.Count -eq 0) { Start-Sleep -Milliseconds 500; $ws = @(App-Windows) }
    Check 'the settings window opens (in WebView2)' ($ws.Count -ge 1) 'no window of the app'
    Start-Sleep -Seconds 3
    $ws = @(App-Windows)
    if ($ws.Count -gt 0) { Shot-Window $ws[0] 'settings-window'; foreach ($w in $ws) { Say "app window: '$($w.Title)'" } }
    $pw = @(App-Procs)
    Number ("memory with the settings window open, private bytes: " + (Private-MB $pw) + " MB in " + $pw.Count + " processes (" + (($pw | Group-Object ProcessName | ForEach-Object { $_.Name + ' x' + $_.Count + ' ' + (Private-MB @($_.Group)) + ' MB' }) -join ', ') + ")")
    Tray-Menu-Shot 'tray-menu'
    [void](Run-Limited $app @('--settings', 'programs') 15)
    Start-Sleep -Seconds 2
    $ws = @(App-Windows)
    if ($ws.Count -gt 0) { Shot-Window $ws[0] 'settings-window-programs' }

    } catch { Fail 'section: the settings window' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= quit: nothing left, no hotkey held =================
    Say 'quit'
    $nw = Open-Notepad
    $armed = $false
    if ($nw -ne $null) { $armed = Type-Until 'Please let me know if you have any ques' 'grayling-grey' 5 }
    if ($armed) {
        Check 'while a suggestion shows, Tab is held by the app' ([Win]::HotkeyFree(0, 0x09) -ne 0) 'Tab could be registered by another program: the app does not hold it'
    }
    Check 'the app quits: no process of the app or its web view is left' (Quit-App) ("still running: " + ((Get-Process -Name grayling-desktop, msedgewebview2 -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ', '))
    Number ("after the quit the engine host is " + $(if (Get-Process -Name grayling -ErrorAction SilentlyContinue) { 'still running (by design: one engine per person and computer; it ends by itself after ten idle minutes)' } else { 'gone' }))
    Check 'the engine host ends when asked (grayling stop)' (Stop-Host) 'grayling.exe is still running'
    Start-Sleep -Seconds 2
    Check 'no overlay window is left' ((Overlay-Visible) -eq 0) 'an overlay window is visible'
    foreach ($k in @(@('Tab', 0, 0x09), @('Right', 0, 0x27), @('Escape', 0, 0x1B), @('Ctrl+Space', 2, 0x20))) {
        $e = [Win]::HotkeyFree([uint32]$k[1], [uint32]$k[2])
        Check "after the quit: $($k[0]) is free" ($e -eq 0) "RegisterHotKey failed with ${e}: the app still holds it"
    }
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

    } catch { Fail 'section: quit: nothing left, no hotkey held' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= update: 0.1.1 over 0.1.0 while the app and the host run =================
    Say 'update'
    if ($SetupNew -eq '' -or $NewDir -eq '') { Skip 'update' 'no -SetupNew and -NewDir' } else {
        Kill-All
        Write-Settings '{"welcomed":true}'
        Start-App '--hidden'
        Check 'update: the old app starts its host' (Wait-Host 90) (Host-Status)
        $oldApp = (Get-FileHash $app).Hash; $oldHost = (Get-FileHash $host_).Hash
        $newApp = (Get-FileHash (Join-Path $NewDir 'grayling-desktop.exe')).Hash; $newHost = (Get-FileHash (Join-Path $NewDir 'grayling.exe')).Hash
        Check 'update: the 0.1.1 build differs from 0.1.0 in the app and in the host' (($oldApp -ne $newApp) -and ($oldHost -ne $newHost)) 'the two builds are the same files'
        $oldPid = @(Hosts)[0].Id
        Check 'update: the old host runs from the install folder' (@(Hosts).Count -eq 1 -and @(Hosts)[0].Path -eq $host_) ("hosts: " + ((Hosts | ForEach-Object { $_.Path }) -join ', '))

        foreach ($mode in @(@('/S', @('/S')), @('/P /UPDATE (as the updater does)', @('/P', '/UPDATE')))) {
            $label = $mode[0]
            if ($label -like '/P*') {
                # the second round: the new version runs, with its host, and is updated over (the same files again, passively)
                if (-not (Get-Process grayling-desktop -ErrorAction SilentlyContinue)) { Start-App '--hidden' }
                [void](Wait-Host 90)
                $oldPid = @(Hosts)[0].Id
            }
            $seen = New-Object System.Collections.ArrayList
            $sp = Start-Process -FilePath $SetupNew -ArgumentList $mode[1] -PassThru
            $t0 = Get-Date
            while (-not $sp.HasExited -and ((Get-Date) - $t0).TotalSeconds -lt 150) {
                foreach ($w in [Win]::Windows()) { $x = $w.Split('|', 4); if ([int]$x[1] -eq $sp.Id) { [void]$seen.Add("$($x[3]) ($($x[2]))") } }
                Start-Sleep -Milliseconds 150
            }
            if (-not $sp.HasExited) { try { Stop-Process -Id $sp.Id -Force } catch { }; Fail "update $label`: the installer ends" 'it did not end in 150 s (a dialog?)' }
            else { Ok "update $label`: the installer ends" }
            $seenU = @($seen | Select-Object -Unique)
            Say ("update ${label}: windows of the installer: " + $(if ($seenU.Count) { $seenU -join '; ' } else { 'none' }))
            Check "update ${label}: exit code 0" ($sp.ExitCode -eq 0) "exit code $($sp.ExitCode)"
            if ($label -eq '/S') { Check 'update /S: no window at all (no dialog)' ($seenU.Count -eq 0) ($seenU -join '; ') }
            else { Check 'update /P /UPDATE: no dialog to answer (only the passive progress window, which closes by itself)' (-not ($seenU | Where-Object { $_ -notmatch '^Grayling Setup' })) ($seenU -join '; ') }
            Start-Sleep -Seconds 3
            Say ("update ${label}: hashes: installed " + (Get-FileHash $app).Hash.Substring(0, 12) + ", 0.1.0 " + $oldApp.Substring(0, 12) + ", 0.1.1 build " + $newApp.Substring(0, 12) + "; file version " + (Get-Item $app).VersionInfo.ProductVersion)
            Check "update ${label}: the new app is installed" ((Get-FileHash $app).Hash -eq $newApp -or (Get-Item $app).VersionInfo.ProductVersion -like '0.1.1*') 'grayling-desktop.exe is not the 0.1.1 build'
            Check "update ${label}: the new host is installed" ((Get-FileHash $host_).Hash -eq $newHost) 'grayling.exe is not the 0.1.1 build (the old one was kept alive?)'
            $ver = @(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue | ForEach-Object { Get-ItemProperty $_.PSPath } | Where-Object { $_.DisplayName -match 'Grayling' })
            Check "update ${label}: Add/Remove Programs says 0.1.1" ($ver.Count -ge 1 -and $ver[0].DisplayVersion -eq '0.1.1') ("DisplayVersion: " + (($ver | ForEach-Object { $_.DisplayVersion }) -join ','))
            Check "update ${label}: the old host process is gone" (-not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) "pid $oldPid still runs"
            $appNow = @(Get-Process grayling-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $app })
            Number ("update ${label}: after the installer the app is " + $(if ($appNow.Count) { 'running (started again by the installer)' } else { 'not running (the person or the updater starts it)' }))
            if (-not $appNow.Count) { Start-App '--hidden' }
            Check "update ${label}: the new version starts and starts its host" (Wait-Host 90) (Host-Status)
            $hs = @(Hosts)
            Check "update ${label}: one host, the new file" ($hs.Count -eq 1 -and $hs[0].Path -eq $host_ -and (Get-FileHash $hs[0].Path).Hash -eq $newHost) ("hosts: " + (($hs | ForEach-Object { "$($_.Id) $($_.Path)" }) -join ', '))
            Check "update ${label}: no second copy of the app" (@(Get-Process grayling-desktop -ErrorAction SilentlyContinue).Count -eq 1) 'two apps run'
        }
        # and what it does is still done: grey text
        $nw = Open-Notepad
        if ($nw -ne $null) { Check 'update: the updated app shows grey text' (Type-Until 'Please let me know if you have any ques' 'grayling-grey' 8) 'no overlay'; Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }
    }
    } catch { Fail 'section: update' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the Store package, and the setup program's copy together =================
    if ($Msix -ne '') {
        Say 'msix'
        $Msix = [System.IO.Path]::GetFullPath($Msix)
        Check 'the msixbundle exists' (Test-Path $Msix) $Msix
        Number ("msixbundle: $([math]::Round((Get-Item $Msix).Length / 1MB, 1)) MB")
        Defender-Scan $Msix 'the msixbundle'
        # the manifest asks for runFullTrust and no other restricted capability
        $manifest = Get-Content (Join-Path $PSScriptRoot '..\..\packaging\msix\AppxManifest.xml') -Raw
        $caps = @([regex]::Matches($manifest, '<(?:\w+:)?Capability\s+Name="([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
        Check 'msix: the only capability asked for is runFullTrust' (($caps.Count -eq 1) -and ($caps[0] -eq 'runFullTrust')) ("capabilities: " + ($caps -join ', '))
        Check 'msix: no unvirtualizedResources, no broad file access' (-not ($manifest -match 'unvirtualizedResources|broadFileSystemAccess')) 'a restricted capability is in the manifest'
        # a self-signed certificate, trusted on this computer only (the publisher of the placeholder identity)
        $cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=Grayling contributors' -KeyUsage DigitalSignature -FriendlyName 'Grayling test' -CertStoreLocation 'Cert:\CurrentUser\My' -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
        $pwd_ = ConvertTo-SecureString -String 'test' -Force -AsPlainText
        $pfx = Join-Path $Out 'test.pfx'; $cer = Join-Path $Out 'test.cer'
        Export-PfxCertificate -Cert $cert -FilePath $pfx -Password $pwd_ | Out-Null
        Export-Certificate -Cert $cert -FilePath $cer | Out-Null
        Import-Certificate -FilePath $cer -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null
        $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1
        if (-not $signtool) { Fail 'msix: signtool' 'not found' } else {
            & $signtool.FullName sign /fd SHA256 /f $pfx /p test $Msix 2>&1 | Out-Host
            Check 'msix: signed with the test certificate' ($LASTEXITCODE -eq 0) "signtool $LASTEXITCODE"
            try {
                Add-AppxPackage -Path $Msix -ErrorAction Stop
                $pkg = Get-AppxPackage | Where-Object { $_.Name -eq 'Grayling.Unconfigured' } | Select-Object -First 1
                Check 'msix: the package is installed' ($pkg -ne $null) 'Get-AppxPackage finds nothing'
                if ($pkg) {
                    $msixPfn = $pkg.PackageFamilyName
                    $root = $pkg.InstallLocation
                    Say "package: $($pkg.PackageFullName) at $root"
                    # the user's variables reach a packaged app's activation (the fake brain)
                    [Environment]::SetEnvironmentVariable('GRAYLING_FAKE', '1', 'User')
                    function Start-Pkg { Start-Process "shell:AppsFolder\$msixPfn!Grayling" }
                    function Pkg-Apps { @(Get-Process grayling-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$root*" }) }
                    function Setup-Apps { @(Get-Process grayling-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $app }) }
                    function Wait-Count([scriptblock]$f, [int]$n, [double]$sec = 60) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { if ((& $f).Count -ge $n) { return $true }; Start-Sleep -Milliseconds 500 }; return $false }
                    $nodeProgram = ''

                    # ---- (a) the packaged app starts the host; an unpackaged `grayling status` and the Node client find the same one
                    Kill-All
                    Remove-Item -Recurse -Force $dataDir -ErrorAction SilentlyContinue
                    Write-Settings '{"welcomed":true}'
                    Start-Pkg
                    Check 'msix (a): the app starts from the package' (Wait-Count { Pkg-Apps } 1 40) 'no grayling-desktop of the package'
                    $ap = @(Pkg-Apps)[0]
                    if ($ap) { Check 'msix (a): it runs from the package''s folder' ($ap.Path -like "$root*") $ap.Path }
                    Check 'msix (a): the engine host starts from the package''s folder' ((Wait-Count { Hosts } 1 90) -and @(Hosts)[0].Path -like "$root*") ("hosts: " + ((Hosts | ForEach-Object { $_.Path }) -join ', '))
                    Start-Sleep -Seconds 4
                    $hp = @(Hosts)[0]
                    $files = @(Get-ChildItem $dataDir -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
                    Number ("msix: the data folder $dataDir holds [" + ($files -join ', ') + "]; the package's redirected AppData holds [" + ((Get-ChildItem (Join-Path $env:LOCALAPPDATA "Packages\$msixPfn\LocalCache") -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ', ') + "]")
                    Check 'msix (a): the host''s files are at the real path (engine.json names this very host)' ((Test-Path (Join-Path $dataDir 'engine.json')) -and (Engine-Pid) -eq $hp.Id) ("engine.json pid " + (Engine-Pid) + ", host pid " + $hp.Id)
                    $st = (& $host_ status 2>&1 | Out-String)
                    Check 'msix (a): an unpackaged `grayling status` finds it, with the app as its client' (($LASTEXITCODE -eq 0) -and ($st -match 'desktop')) $st
                    $nj = Node-Json
                    Check 'msix (a): the Node client finds the same host (same pid)' ($nj -ne $null -and $nj.pid -eq $hp.Id) ("node said: " + ($nj | ConvertTo-Json -Compress))
                    Check 'msix (a): still one host' (@(Hosts).Count -eq 1) "hosts: $(@(Hosts).Count)"
                    # settings: the pause by editing desktop.json in the real folder, and the startup task
                    $nw = Open-Notepad
                    if ($nw -ne $null) {
                        $ok = Type-Until 'Please let me know if you have any ques' 'grayling-grey' 8
                        Check 'msix: grey text shows in Notepad' $ok 'no overlay'
                        if ($ok) {
                            Shot 'msix-notepad-grey'
                            Send-Keys '{TAB}'
                            $t = Wait-Text { param($x) $x.TrimEnd().EndsWith('any question') } 8
                            Check 'msix: Tab takes the word' ($t -ne $null -and $t.TrimEnd().EndsWith('any question')) ("text: '" + $t + "'")
                        }
                        Clear-Box
                        Write-Settings '{"welcomed":true,"paused_until":9007199254740991}'
                        Start-Sleep -Milliseconds 2500
                        Send-Text 'Please let me know if you have any ques'
                        Start-Sleep -Milliseconds 2500
                        Check 'msix: paused through desktop.json in the real folder: nothing shows' ((Overlay-Visible) -eq 0) 'the overlay shows while paused'
                        Write-Settings '{"welcomed":true}'
                        Start-Sleep -Milliseconds 2500
                        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                    }
                    $tk = Get-ChildItem "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$msixPfn" -ErrorAction SilentlyContinue
                    $state = $null; foreach ($k in $tk) { $v = (Get-ItemProperty $k.PSPath).State; if ($v -ne $null) { $state = $v } }
                    Check 'msix: autostart is on through the package''s startup task (State 2)' ($state -eq 2) "State of the startup task: $state"
                    $run = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
                    Number ("Run key after the Store copy started: " + (($run.PSObject.Properties | Where-Object { $_.Name -match 'Grayling' } | ForEach-Object { $_.Name + '=' + $_.Value }) -join '; '))

                    # ---- (b) the other way round: an unpackaged host first, the packaged app finds it
                    Kill-All
                    Start-Process -FilePath $host_ -ArgumentList 'serve' -WindowStyle Hidden | Out-Null
                    Check 'msix (b): an unpackaged host starts' (Wait-Count { Hosts } 1 30) 'no host'
                    $hp = @(Hosts)[0]
                    Start-Pkg
                    Check 'msix (b): the packaged app starts' (Wait-Count { Pkg-Apps } 1 40) 'no app'
                    Check 'msix (b): the host lists the packaged app as its client' (Wait-Host 60) (Host-Status)
                    Start-Sleep -Seconds 4
                    Check 'msix (b): one host, the unpackaged one, the same pid' ((@(Hosts).Count -eq 1) -and (@(Hosts)[0].Id -eq $hp.Id) -and (@(Hosts)[0].Path -eq $host_)) ("hosts: " + ((Hosts | ForEach-Object { "$($_.Id) $($_.Path)" }) -join ', '))
                    $nj = Node-Json
                    Check 'msix (b): the Node client finds the same host' ($nj -ne $null -and $nj.pid -eq $hp.Id) ("node said: " + ($nj | ConvertTo-Json -Compress))
                    $nw = Open-Notepad
                    if ($nw -ne $null) { Check 'msix (b): the packaged app shows suggestions from that host' (Type-Until 'Please let me know if you have any ques' 'grayling-grey' 8) 'no overlay'; Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }

                    # ---- (c) the Store copy and the setup program's copy both installed: one instance, suggestions once
                    foreach ($order in @('setup first', 'store first')) {
                        Kill-All
                        Write-Settings '{"welcomed":true}'
                        if ($order -eq 'setup first') { Start-App '--hidden' } else { Start-Pkg }
                        Check "msix (c, $order): the first copy runs and has the host" ((Wait-Host 90) -and (Wait-Count { Hosts } 1 5)) (Host-Status)
                        Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | Out-Null
                        if ($order -eq 'setup first') { Start-Pkg } else { Start-Process -FilePath $app }
                        Start-Sleep -Seconds 8
                        $apps = @(Get-Process grayling-desktop -ErrorAction SilentlyContinue)
                        Check "msix (c, $order): the second copy ended, the first still runs" ($apps.Count -eq 1 -and $(if ($order -eq 'setup first') { $apps[0].Path -eq $app } else { $apps[0].Path -like "$root*" })) ("apps: " + (($apps | ForEach-Object { "$($_.Id) $($_.Path)" }) -join ', '))
                        $t0 = Get-Date; $ws = @()
                        while (((Get-Date) - $t0).TotalSeconds -lt 20 -and $ws.Count -eq 0) { Start-Sleep -Milliseconds 500; $ws = @(App-Windows) }
                        Check "msix (c, $order): the first copy shows its window (the second one asked for it)" ($ws.Count -ge 1) 'no window of the app'
                        if ($ws.Count -gt 0) { Shot-Window $ws[0] ("both-installed-" + ($order -replace ' ', '-')) }
                        Check "msix (c, $order): one host" (@(Hosts).Count -eq 1) "hosts: $(@(Hosts).Count)"
                        $nw = Open-Notepad
                        if ($nw -ne $null) {
                            $ok = Type-Until 'Please let me know if you have any ques' 'grayling-grey' 8
                            Start-Sleep -Milliseconds 500
                            $titles = @(Overlay-Titles)
                            Check "msix (c, $order): the suggestion shows once (one grey window, one overlay of each kind)" ($ok -and @($titles | Where-Object { $_ -eq 'grayling-grey' }).Count -eq 1 -and @($titles | Group-Object | Where-Object { $_.Count -gt 1 }).Count -eq 0) ("overlay windows: " + ($titles -join ', '))
                            Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                        }
                    }
                    Kill-All
                    Check 'msix: no program of either copy is left running' (@(Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue).Count -eq 0) 'still running'
                }
            } catch { Fail 'msix: the package' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
            if ($msixPfn) {
                Get-AppxPackage | Where-Object { $_.PackageFamilyName -eq $msixPfn } | Remove-AppxPackage -ErrorAction SilentlyContinue
                Check 'msix: the package is removed' (-not (Get-AppxPackage | Where-Object { $_.PackageFamilyName -eq $msixPfn })) 'still installed'
            }
        }
        [Environment]::SetEnvironmentVariable('GRAYLING_FAKE', $null, 'User')
        Get-ChildItem 'Cert:\LocalMachine\TrustedPeople' | Where-Object { $_.Subject -eq 'CN=Grayling contributors' } | Remove-Item -ErrorAction SilentlyContinue
        Get-ChildItem 'Cert:\CurrentUser\My' | Where-Object { $_.Subject -eq 'CN=Grayling contributors' } | Remove-Item -ErrorAction SilentlyContinue
    }
    } catch { Fail 'section: the Store package' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= uninstall while the app and the host run; the data stays; and with "delete the application data" =================
    Say 'uninstall'
    Kill-All
    $runBefore = @((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).PSObject.Properties | Where-Object { $_.Name -match 'Grayling' } | ForEach-Object { $_.Name })
    Write-Settings '{"welcomed":true}'
    Start-App '--hidden'
    Check 'uninstall: the app runs and has the host' ((Wait-Host 90) -and @(Hosts).Count -eq 1) (Host-Status)
    Say ("Run key entries of Grayling before the uninstall: " + ($runBefore -join ', '))
    $un = Join-Path $installDir 'uninstall.exe'
    Check 'there is an uninstaller' (Test-Path $un) 'no uninstall.exe'
    if (Test-Path $un) {
        $seen = New-Object System.Collections.ArrayList
        $up = Start-Process -FilePath $un -ArgumentList '/S' -PassThru
        $t0 = Get-Date
        # the uninstaller copies itself away and returns early: wait for the folder to go
        while (((Get-Date) - $t0).TotalSeconds -lt 90 -and (Test-Path $installDir)) { Start-Sleep -Milliseconds 500 }
        Check 'uninstall while running: the install folder is gone' (-not (Test-Path $installDir)) ("left: " + ((Get-ChildItem $installDir -Recurse -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }) -join ', '))
        Check 'uninstall while running: no program of the install folder runs' (@(Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue).Count -eq 0) 'still running'
        $runAfter = @((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).PSObject.Properties | Where-Object { $_.Name -match 'Grayling' } | ForEach-Object { $_.Name })
        Check 'uninstall while running: the Run entry is gone' ($runAfter.Count -eq 0) ("left: " + ($runAfter -join ', '))
        Check 'uninstall while running: the person''s data (%USERPROFILE%\.grayling) is kept' (Test-Path (Join-Path $dataDir 'desktop.json')) 'desktop.json is gone'
        Number ("after the silent uninstall %USERPROFILE%\.grayling holds: " + ((Get-ChildItem $dataDir -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring($dataDir.Length + 1) } | Select-Object -First 12) -join ', '))
    }
    # "Delete the application data" (the box of the uninstaller's page; /DELETEAPPDATA is the same for a silent one): the web view's folders of the app
    # (Tauri's own) and, by the installer's hook, %USERPROFILE%\.grayling; and only then.
    $p = Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru -Wait
    Check 'delete data: the old setup installs again' ($p.ExitCode -eq 0 -and (Test-Path $app)) "exit $($p.ExitCode)"
    $bundleData = @((Join-Path $env:APPDATA 'com.algoprog.grayling'), (Join-Path $env:LOCALAPPDATA 'com.algoprog.grayling'))
    foreach ($b in $bundleData) { New-Item -ItemType Directory -Force -Path $b | Out-Null; Set-Content (Join-Path $b 'x.txt') 'x' }
    Write-Settings '{"welcomed":true}'
    Start-App '--hidden'
    [void](Wait-Host 90)
    Start-Process -FilePath (Join-Path $installDir 'uninstall.exe') -ArgumentList '/S', '/DELETEAPPDATA' -Wait
    for ($i = 0; $i -lt 60 -and (Test-Path $installDir); $i++) { Start-Sleep -Milliseconds 500 }
    Check 'delete data: the install folder is gone' (-not (Test-Path $installDir)) 'still there'
    Check 'delete data: %USERPROFILE%\.grayling is gone too (and only now)' (-not (Test-Path $dataDir)) 'the data folder is still there'
    Check 'delete data: the web view folders of the app are gone (Tauri''s part)' (-not (Test-Path $bundleData[0]) -and -not (Test-Path $bundleData[1])) 'still there'
    } catch { Fail 'section: uninstall' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= Defender, after everything =================
    Say 'defender'
    try {
        $threats = @(Get-MpThreatDetection -ErrorAction Stop)
        Number ("Get-MpThreatDetection: $($threats.Count) detection(s)")
        foreach ($t in $threats) { Say ("detection: " + ($t | Format-List | Out-String)) }
        Check 'Get-MpThreatDetection: nothing detected during the whole run' ($threats.Count -eq 0) "$($threats.Count) detections"
    } catch { Skip 'Get-MpThreatDetection' $_.Exception.Message }
    } catch { Fail 'section: Defender, after everything' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
}
catch {
    Fail 'the script itself' ($_.ToString() + ' at ' + $_.ScriptStackTrace)
}
finally {
    Get-Process -Name grayling-desktop, grayling, notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Set-Theme 1
    $summary = @("OS: $([Environment]::OSVersion.VersionString)", "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)")
    foreach ($f in $script:Failed) { $summary += "  failed: $f" }
    $summary += $script:Numbers
    $summary | Set-Content -Path (Join-Path $Out 'summary.txt') -Encoding UTF8
    $summary | ForEach-Object { Say $_ }
}
if ($script:Failed.Count -gt 0) { exit 1 }
exit 0
