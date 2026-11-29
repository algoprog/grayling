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
.PARAMETER Msix
  The .msixbundle (unsigned), optional.
.PARAMETER Out
  Where pictures and the summary go.
#>
param(
    [Parameter(Mandatory = $true)][string]$Setup,
    [string]$Msix = '',
    [string]$Out = 'app-out',
    [double]$Patience = 1.0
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
$settingsFile = Join-Path $installDir 'desktop.json'
$env:GRAYLING_FAKE = '1'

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

function Write-Settings([string]$json) { [System.IO.File]::WriteAllText($settingsFile, $json, (New-Object System.Text.UTF8Encoding($false))) }

function Start-App([string]$extra = '--hidden') {
    if ($extra -eq '') { $script:AppProc = Start-Process -FilePath $app -PassThru } else { $script:AppProc = Start-Process -FilePath $app -ArgumentList $extra -PassThru }
    Start-Sleep -Milliseconds 500
}

# `--quit`: the app and its web view go; the engine host stays by design (one engine per person, it ends after ten idle minutes).
function Quit-App([string]$exe = '') {
    if ($exe -eq '') { $exe = $app }
    & $exe --quit 2>&1 | Out-Null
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
    if (Test-Path $exe) { & $exe stop 2>&1 | Out-Null }
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt 15) {
        if (@(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -eq 0) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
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
function Tray-Menu-Shot([string]$name) {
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
        $icon = & $find
        if ($icon -eq $null) {
            # the overflow: the chevron
            $tray = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')))
            if ($tray -ne $null) {
                $all = $tray.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                foreach ($e in $all) { if ($e.Current.Name -match 'Chevron|Hidden') { $b = $e.Current.BoundingRectangle; [Win]::Click([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2)); break } }
                Start-Sleep -Milliseconds 900
                $icon = & $find
            }
        }
        if ($icon -eq $null) {
            $names = @(); $tray2 = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')))
            if ($tray2 -ne $null) { foreach ($e in $tray2.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) { if ($e.Current.Name) { $names += $e.Current.Name } } }
            Skip "tray menu picture ($name)" ('the tray icon was not found with UI Automation; names in the taskbar: ' + (($names | Select-Object -First 25) -join ' | ')); return
        }
        $b = $icon.Current.BoundingRectangle
        [Win]::RightClick([int]($b.X + $b.Width / 2), [int]($b.Y + $b.Height / 2))
        Start-Sleep -Milliseconds 900
        Shot $name
        Ok "tray menu picture ($name)"
        Send-Keys '{ESC}'
        Start-Sleep -Milliseconds 300
    } catch { Skip "tray menu picture ($name)" $_.Exception.Message }
}

# ---- the page for the browsers -------------------------------------------------------------------

$pageFile = Join-Path $Out 'page.html'
Copy-Item (Join-Path $PSScriptRoot 'e2e-page.html') $pageFile -Force
$pageUrl = 'file:///' + ($pageFile -replace '\\', '/')

# ---- the checks ---------------------------------------------------------------------------------

$msixPfn = $null
try {
    Say "OS: $([Environment]::OSVersion.VersionString); PowerShell $($PSVersionTable.PSVersion); screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
    Clear-Desktop $true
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
    Tray-Menu-Shot 'tray-menu-welcome'
    Check 'the app quits (no process of the app or its web view is left)' (Quit-App) 'still running'
    [void](Stop-Host)

    } catch { Fail 'section: the welcome window (not welcomed yet)' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the app, welcomed =================
    Say 'the app, welcomed'
    Write-Settings '{"welcomed":true}'
    Start-App '--hidden'
    Check 'the engine host is started by the app and connects' (Wait-Host 90) ("the host does not list the client desktop: " + (Host-Status))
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
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x.TrimEnd().EndsWith('any question') } 8
            Check 'notepad: Tab takes the word' ($t -ne $null -and $t.TrimEnd().EndsWith('any question')) ("text: '" + $t + "'")
            Check 'notepad: nothing shows after' (Wait-NoOverlay 4) 'the overlay stays'
        }
        # a typo
        Clear-Box
        Send-Text 'I definately '
        $ok = (Wait-Overlay 'grayling-chip' 8)
        Check 'notepad: the chip for a typo shows' $ok 'no grayling-chip window'
        Check 'notepad: and the dotted line under the word' ((Overlay-Titles) -contains 'grayling-marks') 'no grayling-marks window'
        if ($ok) {
            Start-Sleep -Milliseconds 400
            Shot 'notepad-chip'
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
        while (((Get-Date) - $t0).TotalSeconds -lt 20) { Send-Text 'thank you for the meeting ' 60; if ($script:Shots -lt 0) { break } }
        $typing = ((Cpu-Seconds $ids) - $c0) / ((Get-Date) - $t0).TotalSeconds * 100
        $by1 = Cpu-By-Process $ids; $el = ((Get-Date) - $t0).TotalSeconds
        $parts = @(); foreach ($k in $by1.Keys) { if ($by0.ContainsKey($k)) { $parts += ("{0} {1}%" -f $by1[$k][0], [math]::Round(($by1[$k][1] - $by0[$k][1]) / $el * 100, 2)) } }
        Number ("CPU while typing by process: " + ($parts -join ', '))
        Number ("CPU while typing (20 s, one key every 60 ms): " + [math]::Round($typing, 2) + " % of one core (the app's processes together)")
        Number ("memory after typing, private bytes: " + (Private-MB @(App-Procs)) + " MB")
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
        Send-Keys '{F9}{F9}{F9}{F9}'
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
        Shot "$label-password"
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }

    } catch { Fail 'section: Edge and Chrome' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the settings window =================
    Say 'settings'
    & $app --settings general 2>&1 | Out-Null
    $t0 = Get-Date; $ws = @()
    while (((Get-Date) - $t0).TotalSeconds -lt (20 * $Patience) -and $ws.Count -eq 0) { Start-Sleep -Milliseconds 500; $ws = @(App-Windows) }
    Check 'the settings window opens (in WebView2)' ($ws.Count -ge 1) 'no window of the app'
    Start-Sleep -Seconds 3
    $ws = @(App-Windows)
    if ($ws.Count -gt 0) { Shot-Window $ws[0] 'settings-window'; foreach ($w in $ws) { Say "app window: '$($w.Title)'" } }
    $pw = @(App-Procs)
    Number ("memory with the settings window open, private bytes: " + (Private-MB $pw) + " MB in " + $pw.Count + " processes (" + (($pw | Group-Object ProcessName | ForEach-Object { $_.Name + ' x' + $_.Count + ' ' + (Private-MB @($_.Group)) + ' MB' }) -join ', ') + ")")
    Tray-Menu-Shot 'tray-menu'
    & $app --settings programs 2>&1 | Out-Null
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
    # ================= uninstall =================
    Say 'uninstall'
    # The engine host is running when the person uninstalls (another program started it, or the app was quit a moment ago): the uninstaller must stop it.
    [void](Start-Process -FilePath $host_ -ArgumentList 'serve' -WindowStyle Hidden)
    Start-Sleep -Seconds 3
    Check 'the engine host runs before the uninstall' (@(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -ge 1) 'grayling serve did not stay up'
    $before = @(Get-ChildItem $installDir -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring($installDir.Length + 1) })
    Say ("data files before: " + (($before | Where-Object { $_ -notmatch '\.(exe|dll|ico)$' -and $_ -notmatch 'uninstall' } | Select-Object -First 12) -join ', '))
    $un = Join-Path $installDir 'uninstall.exe'
    Check 'there is an uninstaller' (Test-Path $un) 'no uninstall.exe'
    if (Test-Path $un) {
        Start-Process -FilePath $un -ArgumentList '/S' -Wait
        for ($i = 0; $i -lt 60 -and (Test-Path $app); $i++) { Start-Sleep -Milliseconds 500 }
        Check 'the program is removed' (-not (Test-Path $app)) 'grayling-desktop.exe is still there'
        Check 'the engine host was stopped and is removed by the uninstaller' ((-not (Test-Path $host_)) -and @(Get-Process -Name grayling -ErrorAction SilentlyContinue).Count -eq 0) 'grayling.exe is still there or running'
        $after = @(Get-ChildItem $installDir -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring($installDir.Length + 1) })
        Number ("after the uninstall the data folder holds: " + $(if ($after.Count) { ($after | Select-Object -First 12) -join ', ' } else { 'nothing (the folder is removed)' }) + " (the silent uninstaller keeps the person's data: settings, bags, the host's files)")
        Check 'the person''s settings are kept by the silent uninstall' ($after -contains 'desktop.json') 'desktop.json is gone'
        $leftRun = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
        Check 'no autostart entry is left in the Run key' (-not ($leftRun.PSObject.Properties | Where-Object { $_.Name -match 'Grayling' })) 'a Run entry is left'
    }
    # the data stays unless the person wants it gone: this test removes it itself
    Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1
    Remove-Item -Recurse -Force $installDir -ErrorAction SilentlyContinue

    } catch { Fail 'section: uninstall' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
    try {
    # ================= the Store package =================
    if ($Msix -ne '') {
        Say 'msix'
        $Msix = [System.IO.Path]::GetFullPath($Msix)
        Check 'the msixbundle exists' (Test-Path $Msix) $Msix
        Number ("msixbundle: $([math]::Round((Get-Item $Msix).Length / 1MB, 1)) MB")
        Defender-Scan $Msix 'the msixbundle'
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
            # the bundle holds the msix packages; each is signed by makeappx? no: the bundle's signature covers the bundle
            try {
                Add-AppxPackage -Path $Msix -ErrorAction Stop
                $pkg = Get-AppxPackage | Where-Object { $_.Name -eq 'Grayling.Unconfigured' } | Select-Object -First 1
                Check 'msix: the package is installed' ($pkg -ne $null) 'Get-AppxPackage finds nothing'
                if ($pkg) {
                    $msixPfn = $pkg.PackageFamilyName
                    Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                    Say "package: $($pkg.PackageFullName) at $($pkg.InstallLocation)"
                    # the settings: where the app looks. A packaged app's writes to its AppData are redirected; reads fall through to the real folder.
                    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
                    Write-Settings '{"welcomed":true}'
                    # the environment of the activation: the user's variables (the fake brain)
                    [Environment]::SetEnvironmentVariable('GRAYLING_FAKE', '1', 'User')
                    $aumid = "$msixPfn!Grayling"
                    Start-Process "shell:AppsFolder\$aumid"
                    $t0 = Get-Date
                    while (((Get-Date) - $t0).TotalSeconds -lt 40 -and -not (Get-Process grayling-desktop -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 }
                    $ap = Get-Process grayling-desktop -ErrorAction SilentlyContinue | Select-Object -First 1
                    Check 'msix: the app starts from the package' ($ap -ne $null) 'no grayling-desktop process'
                    if ($ap) {
                        $path = $ap.Path
                        Say "app path: $path"
                        Check 'msix: it runs from the package''s folder' ($path -like "$($pkg.InstallLocation)*") $path
                        $t0 = Get-Date; $hp = $null
                        while (((Get-Date) - $t0).TotalSeconds -lt 90 -and $hp -eq $null) { Start-Sleep -Milliseconds 700; $hp = Get-Process grayling -ErrorAction SilentlyContinue | Select-Object -First 1 }
                        Check 'msix: the engine host is started from the package''s folder' ($hp -ne $null -and $hp.Path -like "$($pkg.InstallLocation)*") ("host: " + $(if ($hp) { $hp.Path } else { 'not running' }))
                        # where is the data? the package's own view, or the user's folder
                        Start-Sleep -Seconds 8
                        $real = Join-Path $env:LOCALAPPDATA 'Grayling'
                        $virt = Join-Path $env:LOCALAPPDATA "Packages\$msixPfn\LocalCache\Local\Grayling"
                        $realFiles = @(Get-ChildItem $real -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
                        $virtFiles = @(Get-ChildItem $virt -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
                        Number ("msix data: the user's folder $real holds [" + ($realFiles -join ', ') + "]; the package's redirected copy holds [" + ($virtFiles -join ', ') + "]")
                        Check 'msix: the data is in the user''s own folder (not redirected into the package)' ($realFiles -contains 'engine.json' -or $realFiles -contains 'engine.lock') ("the host's files are in the package's redirected folder: [" + ($virtFiles -join ', ') + "]")
                        # autostart: the startup task
                        $tk = Get-ChildItem "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$msixPfn" -ErrorAction SilentlyContinue
                        foreach ($k in $tk) { Say ("startup task key: " + $k.PSChildName + " = " + (($k.Property | ForEach-Object { "$_=" + (Get-ItemProperty $k.PSPath).$_ }) -join ' ')) }
                        $state = $null; foreach ($k in $tk) { $v = (Get-ItemProperty $k.PSPath).State; if ($v -ne $null) { $state = $v } }
                        Check 'msix: autostart is on through the package''s startup task (State 2)' ($state -eq 2) "State of the startup task: $state"
                        $run = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
                        Check 'msix: no Run-key entry (the Store''s copy starts through the task)' (-not ($run.PSObject.Properties | Where-Object { $_.Name -match 'Grayling' })) 'a Run entry exists'
                        # the check
                        # The packaged programs cannot be started from outside the package (access denied): the host's own files say it works.
                        Check 'msix: the host runs and the app is its client (engine.json in the user''s folder)' (Test-Path (Join-Path $real 'engine.json')) ("files: " + ($realFiles -join ', '))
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
                            Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                        }
                        $mw = @(App-Windows)
                        Say ("msix: windows of the app: " + (($mw | ForEach-Object { $_.Title }) -join ', '))
                        # the packaged program cannot be run from outside the package (access denied), so `--quit` is not tried: the process is ended
                        Get-Process -Name grayling-desktop -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                        Start-Sleep -Seconds 2
                        Get-Process -Name grayling -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
                        Start-Sleep -Seconds 1
                        Check 'msix: no program of the package is left running' (@(Get-Process -Name grayling, grayling-desktop -ErrorAction SilentlyContinue).Count -eq 0) 'still running'
                    }
                }
            } catch { Fail 'msix: installing' $_.Exception.Message }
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
