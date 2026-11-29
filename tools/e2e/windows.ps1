<#
.SYNOPSIS
  End-to-end test of Grayling's Windows system on a real desktop (GitHub's windows runners have an interactive one).

.DESCRIPTION
  Starts the harness (crates/grayling-windows/examples/harness.rs: the real loop with the real Windows system and a fake brain that knows
  "ques" -> "tions", "definately " -> "definitely"), opens programs, types into them with System.Windows.Forms.SendKeys (as a person
  would: key by key), and checks through the harness's log (one JSON line per event) and by reading the programs' text back that
  suggestions show, that Tab takes them, that Esc keeps what was typed, and that Tab goes to the program when nothing shows.

  Programs: Notepad, Edge (a local page: textarea, contenteditable, password field, a textarea with class grayling-box), WordPad when the
  computer has it, and a WPF TextBox made here. Each check prints "ok: ...", "failed: ..." or "skipped: ..."; all checks are done, and
  the exit code is 1 if any failed. Pictures, the harness's log and a summary are left in -Out (kept as artifacts).

  Runs in Windows PowerShell 5.1 (powershell.exe): the C# below is C# 5, and System.Windows.Automation needs the .NET Framework.
  Texts of the tests are in the log (GRAYLING_E2E=1): they are test texts. Nothing else is.
#>
param(
    [string]$Harness = "target\debug\examples\harness.exe",
    [string]$Out = "e2e-out",
    [int]$HarnessSeconds = 600,
    [double]$Patience = 1.0
)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Off
$Out = [System.IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$script:LogPath = Join-Path $Out 'harness.log'
$script:ErrPath = Join-Path $Out 'harness.err'
$script:Failed = New-Object System.Collections.ArrayList
$script:Passed = 0
$script:Skipped = 0
$script:Events = New-Object System.Collections.ArrayList
$script:LogPos = 0
$script:Shots = 0
$script:Procs = New-Object System.Collections.ArrayList

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class Win {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool LockSetForegroundWindow(uint code);
    [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint action, uint param, IntPtr value, uint winIni);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

    public static string Title(IntPtr h) {
        StringBuilder sb = new StringBuilder(512);
        GetWindowText(h, sb, sb.Capacity);
        return sb.ToString();
    }

    public static string Class(IntPtr h) {
        StringBuilder sb = new StringBuilder(256);
        GetClassName(h, sb, sb.Capacity);
        return sb.ToString();
    }

    public static uint Pid(IntPtr h) {
        uint p; GetWindowThreadProcessId(h, out p); return p;
    }

    /// Visible top-level windows: "hwnd|pid|class|title".
    public static List<string> Windows() {
        List<string> list = new List<string>();
        EnumWindows(delegate (IntPtr h, IntPtr l) {
            if (IsWindowVisible(h)) {
                list.Add(h.ToInt64() + "|" + Pid(h) + "|" + Class(h) + "|" + Title(h));
            }
            return true;
        }, IntPtr.Zero);
        return list;
    }

    /// How many visible windows of this class there are (the overlay's: GraylingOverlay).
    public static int CountVisible(string cls) {
        int n = 0;
        EnumWindows(delegate (IntPtr h, IntPtr l) {
            if (IsWindowVisible(h) && Class(h) == cls) { n++; }
            return true;
        }, IntPtr.Zero);
        return n;
    }

    /// The usual tricks for SetForegroundWindow to be allowed: the foreground lock off, the Alt key tapped, the input of the
    /// foreground thread shared for a moment.
    public static bool Force(IntPtr h) {
        SystemParametersInfo(0x2001, 0, IntPtr.Zero, 0x2);   // SPI_SETFOREGROUNDLOCKTIMEOUT = 0
        LockSetForegroundWindow(2);                           // LSFW_UNLOCK
        if (IsIconic(h)) { ShowWindow(h, 9); }                // SW_RESTORE
        IntPtr fg = GetForegroundWindow();
        uint fgPid;
        uint fgThread = GetWindowThreadProcessId(fg, out fgPid);
        uint me = GetCurrentThreadId();
        bool attached = false;
        if (fg != IntPtr.Zero && fgThread != me) { attached = AttachThreadInput(me, fgThread, true); }
        keybd_event(0x12, 0, 0, UIntPtr.Zero);                // Alt down
        keybd_event(0x12, 0, 2, UIntPtr.Zero);                // Alt up
        BringWindowToTop(h);
        ShowWindow(h, 5);                                     // SW_SHOW
        SetForegroundWindow(h);
        if (attached) { AttachThreadInput(me, fgThread, false); }
        return GetForegroundWindow() == h;
    }

    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero);  // left down
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);  // left up
    }
}
'@

# The pictures need real pixels.
[Win]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null

# ---- reporting ----------------------------------------------------------------------------------

function Say([string]$m) { Write-Host ("[{0:HH:mm:ss}] {1}" -f (Get-Date), $m) }
function Ok([string]$name) { $script:Passed++; Write-Host "ok: $name" }
function Fail([string]$name, [string]$why) { [void]$script:Failed.Add($name); Write-Host "failed: $name -- $why" }
function Skip([string]$name, [string]$why) { $script:Skipped++; Write-Host "skipped: $name -- $why" }
function Check([string]$name, $cond, [string]$why) { if ($cond) { Ok $name } else { Fail $name $why } }

function Shot([string]$name) {
    try {
        $script:Shots++
        $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
        $g.Dispose()
        $path = Join-Path $Out ("{0:00}-{1}.png" -f $script:Shots, $name)
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
    } catch { Say "screenshot failed: $($_.Exception.Message)" }
}

# ---- the harness's log ----------------------------------------------------------------------------

function Pump-Log {
    if (-not (Test-Path $script:LogPath)) { return }
    $fs = $null
    try {
        $fs = [System.IO.File]::Open($script:LogPath, 'Open', 'Read', 'ReadWrite')
        $len = $fs.Length - $script:LogPos
        if ($len -le 0) { return }
        [void]$fs.Seek($script:LogPos, 'Begin')
        $buf = New-Object byte[] $len
        $n = $fs.Read($buf, 0, $len)
    } catch { return } finally { if ($fs) { $fs.Close() } }
    $s = [System.Text.Encoding]::UTF8.GetString($buf, 0, $n)
    $cut = $s.LastIndexOf("`n")
    if ($cut -lt 0) { return }
    $head = $s.Substring(0, $cut + 1)
    $script:LogPos += [System.Text.Encoding]::UTF8.GetByteCount($head)
    foreach ($l in $head.Split("`n")) {
        $l = $l.Trim()
        if ($l.StartsWith('{') -and $l.EndsWith('}')) {
            try { [void]$script:Events.Add(($l | ConvertFrom-Json)) } catch { }
        }
    }
}

function Mark { Pump-Log; return $script:Events.Count }

# The first event at or after $From that $Pred says yes to (within $Sec seconds), else $null.
function Wait-Ev([scriptblock]$Pred, [int]$From, [double]$Sec = 10) {
    $t0 = Get-Date
    $seen = $From
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        Pump-Log
        for ($i = $seen; $i -lt $script:Events.Count; $i++) {
            if (& $Pred $script:Events[$i]) { return $script:Events[$i] }
        }
        $seen = $script:Events.Count
        Start-Sleep -Milliseconds 60
    }
    return $null
}

function Events-Since([int]$From, [scriptblock]$Pred) {
    Pump-Log
    $r = @()
    for ($i = $From; $i -lt $script:Events.Count; $i++) { if (& $Pred $script:Events[$i]) { $r += $script:Events[$i] } }
    return $r
}

function Ev-GreyIs($e, [string]$word) { return ($e.ev -eq 'show' -and $e.shown -eq $true -and $e.grey_text -ne $null -and $e.grey_text[0] -eq $word) }
function Ev-ChipIs($e, [string]$typed, [string]$word) { return ($e.ev -eq 'show' -and $e.chip_text -ne $null -and $e.chip_text[0] -eq $typed -and $e.chip_text[1] -eq $word) }
function Ev-Armed($e, [string]$key) { return ($e.ev -eq 'arm' -and ($e.keys -contains $key)) }
function Ev-Disarmed($e) { return ($e.ev -eq 'arm' -and (@($e.keys)).Count -eq 0) }

function Last-Read([string]$exe) {
    Pump-Log
    for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { $e = $script:Events[$i]; if ($e.ev -eq 'read' -and $e.exe -ne $null -and ($exe -eq '' -or $e.exe -eq $exe)) { return $e } }
    return $null
}

# ---- driving programs -----------------------------------------------------------------------------

function Send-Text([string]$s, [int]$delay = 25) {
    foreach ($ch in $s.ToCharArray()) {
        $k = [string]$ch
        if ('+^%~(){}[]'.Contains($k)) { $k = '{' + $k + '}' }
        [System.Windows.Forms.SendKeys]::SendWait($k)
        Start-Sleep -Milliseconds $delay
    }
}

function Send-Keys([string]$k) { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 60 }

function Find-Window([scriptblock]$Pred, [double]$Sec = 20) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        foreach ($w in [Win]::Windows()) {
            $p = $w.Split('|', 4)
            $o = New-Object PSObject -Property @{ Hwnd = [IntPtr][int64]$p[0]; Pid = [int]$p[1]; Class = $p[2]; Title = $p[3] }
            if (& $Pred $o) { return $o }
        }
        Start-Sleep -Milliseconds 200
    }
    return $null
}

function Bring-To-Front($win) {
    for ($i = 0; $i -lt 10; $i++) {
        if ([Win]::Force($win.Hwnd)) { Start-Sleep -Milliseconds 300; return $true }
        Start-Sleep -Milliseconds 250
    }
    Say "could not bring $($win.Class) to the front; foreground is: $([Win]::Title([Win]::GetForegroundWindow()))"
    return $false
}

function Click-In($win, [double]$fx = 0.5, [double]$fy = 0.5) {
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($win.Hwnd, [ref]$r)
    [Win]::Click([int]($r.Left + ($r.Right - $r.Left) * $fx), [int]($r.Top + ($r.Bottom - $r.Top) * $fy))
    Start-Sleep -Milliseconds 300
}

function Get-FocusedText {
    try {
        $el = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($el -eq $null) { return $null }
        try { $tp = $el.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern); return $tp.DocumentRange.GetText(-1) } catch { }
        try { $vp = $el.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern); return $vp.Current.Value } catch { }
    } catch { }
    return $null
}

function Wait-Text([scriptblock]$Pred, [double]$Sec = 6) {
    $t0 = Get-Date
    $t = $null
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        $t = Get-FocusedText
        if ($t -ne $null -and (& $Pred $t)) { return $t }
        Start-Sleep -Milliseconds 100
    }
    return $t
}

function Page-Text($win, [string]$id) {
    $t = [Win]::Title($win.Hwnd)
    $p = $t.Split('|', 3)
    if ($p.Count -ge 3 -and $p[1] -eq $id) { return $p[2].Replace('\n', "`n") }
    return $null
}

function Wait-Page([scriptblock]$Pred, $win, [string]$id, [double]$Sec = 6) {
    $t0 = Get-Date
    $t = $null
    while (((Get-Date) - $t0).TotalSeconds -lt ($Sec * $Patience)) {
        $t = Page-Text $win $id
        if ($t -ne $null -and (& $Pred $t)) { return $t }
        Start-Sleep -Milliseconds 100
    }
    return $t
}

function Overlay-Visible { return [Win]::CountVisible('GraylingOverlay') }

# What every program is asked: a completion taken with Tab.
function Test-Completion([string]$name, $win, [scriptblock]$ReadText, [string]$exe) {
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    if ($e -eq $null) {
        $r = Last-Read $exe
        Fail "${name}: grey text shows" ("no show of 'tions'; last read: " + ($(if ($r) { $r | ConvertTo-Json -Compress } else { 'none' })))
        Shot "$name-nogrey"
        return $false
    }
    Ok "${name}: grey text shows"
    $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.grey -ne $null } $m 5
    Check "${name}: the overlay was placed" ($p -ne $null) 'no placed rectangle for the grey text'
    Check "${name}: an overlay window is visible" ((Overlay-Visible) -ge 1) 'no visible GraylingOverlay window'
    $armed = Wait-Ev { param($e) Ev-Armed $e 'Tab' } $m 5
    Check "${name}: Tab is armed" ($armed -ne $null) 'Tab was never armed'
    Start-Sleep -Milliseconds 400
    Shot "$name-grey"
    $m2 = Mark
    Send-Keys '{TAB}'
    $t = & $ReadText { param($x) $x.TrimEnd().EndsWith('any questions') }
    Check "${name}: Tab takes the word ('any questions')" ($t -ne $null -and $t.TrimEnd().EndsWith('any questions')) ("text ends: '" + $(if ($t) { $t.Substring([Math]::Max(0, $t.Length - 30)) } else { '(unreadable)' }) + "'")
    $ins = Wait-Ev { param($e) $e.ev -eq 'insert' } $m2 5
    Check "${name}: the harness inserted" ($ins -ne $null -and $ins.ok -eq $true) 'no successful insert'
    $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
    Check "${name}: hotkeys are released after" ($d -ne $null) 'the keys stay armed'
    return $true
}

# ---- start -------------------------------------------------------------------------------------

Say "OS: $([Environment]::OSVersion.VersionString); PowerShell $($PSVersionTable.PSVersion); screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
if (-not (Test-Path $Harness)) { Write-Host "failed: the harness is not at $Harness"; exit 1 }
$Harness = [System.IO.Path]::GetFullPath($Harness)
$data = Join-Path $Out 'data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
$env:GRAYLING_E2E = '1'
$hp = $null

try {
    $hp = Start-Process -FilePath $Harness -ArgumentList @('--seconds', $HarnessSeconds, '--data', "`"$data`"") -RedirectStandardOutput $script:LogPath -RedirectStandardError $script:ErrPath -PassThru -WindowStyle Hidden
    $ready = Wait-Ev { param($e) $e.ev -eq 'ready' } 0 20
    if ($ready -eq $null) {
        Fail 'the harness starts' ("no 'ready' line in 20 s; stderr: " + $(if (Test-Path $script:ErrPath) { (Get-Content $script:ErrPath -Raw) } else { '' }))
        throw 'no harness'
    }
    Ok 'the harness starts'
    $probs = @(Events-Since 0 { param($e) $e.ev -eq 'problem' })
    foreach ($p in $probs) { Say "problem at start: $($p.msg)" }

    # ================= Notepad =================
    Say 'Notepad'
    $np = Start-Process notepad.exe -PassThru
    $nw = Find-Window { param($w) $w.Title -match 'Notepad$' -or $w.Class -eq 'Notepad' } 30
    if ($nw -eq $null) {
        Fail 'notepad: a window' 'no Notepad window'
    } else {
        [void]$script:Procs.Add($nw.Pid)
        $front = Bring-To-Front $nw
        Check 'notepad: in front' $front 'SetForegroundWindow was not allowed'
        Click-In $nw 0.5 0.5
        $m = Mark
        $r = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.exe -ne $null -and $e.exe -match '(?i)notepad' -and $e.editable -eq $true } $m 15
        if ($r -eq $null) {
            $facts = @(Events-Since 0 { param($e) $e.ev -eq 'fact' -and $e.msg -match 'focus ' })
            Fail 'notepad: the harness reads the box' ("no editable read of notepad; focus facts: " + (($facts | Select-Object -Last 4 | ForEach-Object { $_.msg }) -join ' // '))
        } else {
            Ok 'notepad: the harness reads the box'
            Say ("notepad read: caret=" + ($r.caret -join ',') + " bounds=" + ($r.bounds -join ',') + " font=" + ($r.font | ConvertTo-Json -Compress))
            Check 'notepad: a caret rectangle' ($r.caret -ne $null) 'caret is null'
            $fact = @(Events-Since 0 { param($e) $e.ev -eq 'fact' -and $e.msg -match 'focus exe=\S*notepad' }) | Select-Object -Last 1
            if ($fact) { Say "notepad fact: $($fact.msg)" }

            # 1. a completion
            [void](Test-Completion 'notepad' $nw { param($p) Wait-Text $p 6 } 'notepad')

            # 2. a typo: the chip, Tab
            Send-Keys '^a'; Send-Keys '{DEL}'
            Start-Sleep -Milliseconds 300
            $m = Mark
            Send-Text 'I definately '
            $e = Wait-Ev { param($e) Ev-ChipIs $e 'definately' 'definitely' } $m 15
            Check 'notepad: the chip for a typo shows' ($e -ne $null) 'no chip of definately -> definitely'
            if ($e -ne $null) {
                $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.chip -ne $null } $m 5
                Check 'notepad: the chip was placed' ($p -ne $null) 'no placed chip'
                Check 'notepad: the underline was placed' (@(Events-Since $m { param($e) $e.ev -eq 'placed' -and $e.marks -ne $null }).Count -ge 1) 'no placed underline (the span rectangles were not found)'
                Start-Sleep -Milliseconds 400
                Shot 'notepad-chip'
                $m2 = Mark
                Send-Keys '{TAB}'
                $t = Wait-Text { param($x) $x -match 'definitely' } 6
                Check 'notepad: Tab puts the right word in' ($t -ne $null -and $t -match 'I definitely\s*$') ("text: '" + $t + "'")
                $rep = Wait-Ev { param($e) $e.ev -eq 'replace' } $m2 5
                Check 'notepad: the harness replaced' ($rep -ne $null -and $rep.ok -eq $true) 'no successful replace'
            }

            # 3. Esc keeps what was typed
            Send-Keys '^a'; Send-Keys '{DEL}'
            Start-Sleep -Milliseconds 300
            $m = Mark
            Send-Text 'I definately '
            $e = Wait-Ev { param($e) Ev-ChipIs $e 'definately' 'definitely' } $m 15
            if ($e -eq $null) { Fail 'notepad: Esc: the chip shows' 'no chip' } else {
                $m2 = Mark
                Send-Keys '{ESC}'
                $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
                Check 'notepad: Esc releases the keys' ($d -ne $null) 'keys still armed'
                $t = Get-FocusedText
                Check 'notepad: Esc keeps the typo' ($t -ne $null -and $t -match 'definately') ("text: '" + $t + "'")
                Start-Sleep -Milliseconds 300
                Check 'notepad: nothing shows after Esc' ((Overlay-Visible) -eq 0) 'an overlay window is still visible'
            }

            # 4. Tab with nothing showing goes to the program
            Send-Keys '^a'; Send-Keys '{DEL}'
            Start-Sleep -Milliseconds 300
            $m = Mark
            Send-Text 'xyz '
            Start-Sleep -Milliseconds 1200
            Pump-Log
            $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
            Check 'notepad: nothing shows for an unknown word' ($shown.Count -eq 0) 'something showed'
            $armedNow = @(Events-Since $m { param($e) $e.ev -eq 'arm' -and (@($e.keys)).Count -gt 0 })
            Check 'notepad: no key is held then' ($armedNow.Count -eq 0) 'keys were armed with nothing showing'
            Send-Keys '{TAB}'
            $t = Wait-Text { param($x) $x.Contains("`t") } 4
            Check 'notepad: Tab with nothing showing goes to the program' ($t -ne $null -and $t.Contains("`t")) ("text: '" + $t + "'")
        }
        try { Stop-Process -Id $nw.Pid -Force -ErrorAction SilentlyContinue } catch { }
        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        # Notepad may ask to save: the process is gone anyway.
    }

    # ================= Edge =================
    Say 'Edge'
    $edge = $null
    foreach ($c in @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")) { if (Test-Path $c) { $edge = $c; break } }
    if ($edge -eq $null) {
        Skip 'edge' 'msedge.exe is not installed'
    } else {
        $page = Join-Path $Out 'page.html'
        @'
<!doctype html><meta charset="utf-8"><title>start</title>
<style>body{font:20px Segoe UI;margin:16px}textarea,div[contenteditable],input{display:block;box-sizing:border-box;width:640px;margin:8px 0;padding:6px;font:20px Segoe UI}textarea{height:70px}div[contenteditable]{height:70px;border:1px solid #888}</style>
<textarea id="ta"></textarea>
<div id="ce" contenteditable="true"></div>
<input id="pw" type="password">
<textarea id="gb" class="grayling-box"></textarea>
<script>
var ids=['ta','ce','pw','gb'],cur=0;
function val(e){return e.value!==undefined?e.value:e.innerText}
function upd(){var e=document.getElementById(ids[cur]);document.title='T|'+ids[cur]+'|'+val(e).replace(/\n/g,'\\n')}
function go(i){cur=i;document.getElementById(ids[i]).focus();upd()}
document.addEventListener('input',upd);
document.addEventListener('keydown',function(e){if(e.key==='F9'){e.preventDefault();go((cur+1)%ids.length)}});
go(0);
</script>
'@ | Set-Content -Path $page -Encoding UTF8
        $url = 'file:///' + ($page -replace '\\', '/')
        $profile = Join-Path $Out 'edge-profile'
        $ep = Start-Process $edge -ArgumentList @("--app=$url", "--user-data-dir=`"$profile`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40') -PassThru
        $ew = Find-Window { param($w) $w.Title -like 'T|*' } 40
        if ($ew -eq $null) {
            Fail 'edge: the test page opens' 'no window with the page title'
        } else {
            Ok 'edge: the test page opens'
            [void](Bring-To-Front $ew)
            Click-In $ew 0.5 0.3
            # Chromium builds its accessibility tree when a UI Automation client is there: give it a moment.
            Start-Sleep -Milliseconds 1500
            # --- textarea
            Send-Keys '{F9}{F9}{F9}{F9}'   # round the four fields and back to the first
            Start-Sleep -Milliseconds 500
            $reader = { param($p) Wait-Page $p $ew 'ta' 6 }
            [void](Test-Completion 'edge textarea' $ew $reader 'msedge')
            # --- contenteditable
            Send-Keys '{F9}'
            Start-Sleep -Milliseconds 600
            $reader = { param($p) Wait-Page $p $ew 'ce' 6 }
            [void](Test-Completion 'edge contenteditable' $ew $reader 'msedge')
            # --- password field: nothing may show
            Send-Keys '{F9}'
            Start-Sleep -Milliseconds 800
            $m = Mark
            Send-Text 'Please let me know if you have any ques'
            Start-Sleep -Milliseconds 2000
            $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.secure -eq $true })
            $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
            Check 'edge password: read as secure' ($r.Count -ge 1) 'the box was not read as secure (see the facts)'
            Check 'edge password: nothing shows' ($shown.Count -eq 0) 'something showed in a password field'
            Check 'edge password: no overlay window' ((Overlay-Visible) -eq 0) 'an overlay window is visible'
            Shot 'edge-password'
            # --- a textarea of the class grayling-box: nothing may show
            Send-Keys '{F9}'
            Start-Sleep -Milliseconds 800
            $m = Mark
            Send-Text 'Please let me know if you have any ques'
            Start-Sleep -Milliseconds 2000
            $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.classes -ne $null -and ($e.classes -contains 'grayling-box') })
            $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
            Check 'edge grayling-box: the class list reaches the loop' ($r.Count -ge 1) 'no read with the class grayling-box (UI Automation ClassName)'
            Check 'edge grayling-box: nothing shows' ($shown.Count -eq 0) 'something showed in a grayling-box'
            Shot 'edge-graylingbox'
        }
        Get-Process msedge -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like 'T|*' -or $_.Id -eq $ep.Id } | Stop-Process -Force -ErrorAction SilentlyContinue
    }

    # ================= WordPad (a RichEdit) =================
    Say 'WordPad'
    $wp = Get-Command write.exe -ErrorAction SilentlyContinue
    if ($wp -eq $null -or -not (Test-Path "$env:ProgramFiles\Windows NT\Accessories\wordpad.exe")) {
        Skip 'wordpad' 'this computer has no WordPad'
    } else {
        $wproc = Start-Process "$env:ProgramFiles\Windows NT\Accessories\wordpad.exe" -PassThru
        $ww = Find-Window { param($w) $w.Title -match 'WordPad$' } 30
        if ($ww -eq $null) { Fail 'wordpad: a window' 'no WordPad window' } else {
            [void](Bring-To-Front $ww)
            Click-In $ww 0.5 0.5
            Start-Sleep -Milliseconds 500
            [void](Test-Completion 'wordpad' $ww { param($p) Wait-Text $p 6 } 'wordpad')
        }
        Get-Process wordpad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }

    # ================= WPF TextBox =================
    Say 'WPF'
    $wpf = Join-Path $Out 'wpf.ps1'
    @'
Add-Type -AssemblyName PresentationFramework
$w = New-Object System.Windows.Window
$w.Title = 'T|wpf|'
$w.Width = 760; $w.Height = 220; $w.Left = 60; $w.Top = 60; $w.Topmost = $true
$tb = New-Object System.Windows.Controls.TextBox
$tb.FontSize = 22; $tb.AcceptsReturn = $true; $tb.TextWrapping = 'Wrap'
$w.Content = $tb
$tb.Add_TextChanged(({ param($s, $e) $w.Title = 'T|wpf|' + $s.Text }).GetNewClosure())
$w.Add_ContentRendered(({ [void]$tb.Focus() }).GetNewClosure())
[void]$w.ShowDialog()
'@ | Set-Content -Path $wpf -Encoding UTF8
    $wproc = Start-Process powershell.exe -ArgumentList @('-STA', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$wpf`"") -PassThru -WindowStyle Hidden
    $xw = Find-Window { param($w) $w.Title -like 'T|wpf|*' } 40
    if ($xw -eq $null) { Fail 'wpf: the window opens' 'no WPF window' } else {
        [void](Bring-To-Front $xw)
        Click-In $xw 0.5 0.5
        Start-Sleep -Milliseconds 500
        $reader = { param($p) Wait-Page $p $xw 'wpf' 6 }
        [void](Test-Completion 'wpf' $xw $reader 'powershell')
    }
    try { Stop-Process -Id $wproc.Id -Force -ErrorAction SilentlyContinue } catch { }
}
catch {
    if ($_.ToString() -ne 'no harness') { Fail 'the script itself' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
}
finally {
    Pump-Log
    # What the harness said that is a problem or a hotkey failure, for the report.
    $probs = @($script:Events | Where-Object { $_.ev -eq 'problem' })
    foreach ($p in $probs) { Say "harness problem: $($p.msg)" }
    $facts = @($script:Events | Where-Object { $_.ev -eq 'fact' -and $_.msg -match '^focus ' } | Select-Object -Last 40)
    $summary = @()
    $summary += "OS: $([Environment]::OSVersion.VersionString)"
    $summary += "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)"
    foreach ($f in $script:Failed) { $summary += "  failed: $f" }
    $summary += 'focus facts (control types, classes, frameworks, paths):'
    foreach ($f in $facts) { $summary += "  $($f.msg)" }
    $summary | Set-Content -Path (Join-Path $Out 'summary.txt') -Encoding UTF8
    if ($hp -ne $null -and -not $hp.HasExited) { try { Stop-Process -Id $hp.Id -Force -ErrorAction SilentlyContinue } catch { } }
    Get-Process notepad, wordpad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Say "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)"
}

if ($script:Failed.Count -gt 0) { exit 1 }
exit 0
