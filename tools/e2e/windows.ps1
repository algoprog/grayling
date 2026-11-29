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

    [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)] public struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public INPUTUNION u; }
    [DllImport("user32.dll", SetLastError = true)] public static extern uint SendInput(uint n, INPUT[] inputs, int size);

    /// Types text as Unicode packets, as the harness does: used to tell whether packets reach a program at all on this computer.
    public static uint SendUnicode(string s) {
        INPUT[] a = new INPUT[s.Length * 2];
        for (int i = 0; i < s.Length; i++) {
            a[2 * i].type = 1; a[2 * i].u.ki.wScan = s[i]; a[2 * i].u.ki.dwFlags = 4;
            a[2 * i + 1].type = 1; a[2 * i + 1].u.ki.wScan = s[i]; a[2 * i + 1].u.ki.dwFlags = 4 | 2;
        }
        return SendInput((uint)a.Length, a, Marshal.SizeOf(typeof(INPUT)));
    }

    [DllImport("user32.dll")] static extern short VkKeyScan(char c);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint type);

    static INPUT KeyInput(ushort vk, bool up, bool ext) {
        INPUT i = new INPUT();
        i.type = 1;
        i.u.ki.wVk = vk;
        i.u.ki.wScan = (ushort)MapVirtualKey(vk, 0);
        i.u.ki.dwFlags = (up ? 2u : 0u) | (ext ? 1u : 0u);
        return i;
    }

    /// A key pressed and let go (with Ctrl and Shift held when asked), as one SendInput: what a keyboard sends. SendKeys is not used for
    /// the keys that Grayling holds as hotkeys: its playback waits for the program to process the key, which a hotkey swallows.
    public static uint Press(ushort vk, bool ctrl, bool shift, bool ext) {
        List<INPUT> l = new List<INPUT>();
        if (ctrl) { l.Add(KeyInput(0x11, false, false)); }
        if (shift) { l.Add(KeyInput(0x10, false, false)); }
        l.Add(KeyInput(vk, false, ext));
        l.Add(KeyInput(vk, true, ext));
        if (shift) { l.Add(KeyInput(0x10, true, false)); }
        if (ctrl) { l.Add(KeyInput(0x11, true, false)); }
        INPUT[] a = l.ToArray();
        return SendInput((uint)a.Length, a, Marshal.SizeOf(typeof(INPUT)));
    }

    /// A character typed on the keyboard layout (Unicode packets for what the layout has no key for).
    public static void TypeChar(char c) {
        short s = VkKeyScan(c);
        if (s == -1) { SendUnicode(c.ToString()); return; }
        Press((ushort)(s & 0xff), false, (s & 0x100) != 0, false);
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

# A picture of the whole screen; with $rect (x, y, w, h) also a crop of it, three times as large (for looking at the grey text closely).
function Shot([string]$name, $rect = $null) {
    try {
        $script:Shots++
        $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
        $g.Dispose()
        $path = Join-Path $Out ("{0:00}-{1}.png" -f $script:Shots, $name)
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        if ($rect -ne $null) {
            $x = [Math]::Max(0, [int]$rect[0] - $b.Left); $y = [Math]::Max(0, [int]$rect[1] - $b.Top)
            $w = [Math]::Min([int]$rect[2], $b.Width - $x); $h = [Math]::Min([int]$rect[3], $b.Height - $y)
            if ($w -gt 4 -and $h -gt 4) {
                $crop = $bmp.Clone((New-Object System.Drawing.Rectangle($x, $y, $w, $h)), $bmp.PixelFormat)
                $big = New-Object System.Drawing.Bitmap(($w * 3), ($h * 3))
                $g2 = [System.Drawing.Graphics]::FromImage($big)
                $g2.InterpolationMode = 'NearestNeighbor'
                $g2.DrawImage($crop, 0, 0, ($w * 3), ($h * 3))
                $g2.Dispose()
                $big.Save((Join-Path $Out ("{0:00}-{1}-zoom.png" -f $script:Shots, $name)), [System.Drawing.Imaging.ImageFormat]::Png)
                $big.Dispose(); $crop.Dispose()
            }
        }
        $bmp.Dispose()
    } catch { Say "screenshot failed: $($_.Exception.Message)" }
}

# A picture, with a crop around what the overlay last put on the screen.
function Shot-Placed([string]$name) {
    Pump-Log
    $p = $null
    for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { if ($script:Events[$i].ev -eq 'placed') { $p = $script:Events[$i]; break } }
    $rect = $null
    if ($p -ne $null) {
        $x0 = 100000; $y0 = 100000; $x1 = -100000; $y1 = -100000
        foreach ($r in @($p.grey, $p.chip, $p.marks)) {
            if ($r -ne $null -and @($r).Count -eq 4) {
                $x0 = [Math]::Min($x0, [double]$r[0]); $y0 = [Math]::Min($y0, [double]$r[1])
                $x1 = [Math]::Max($x1, [double]$r[0] + [double]$r[2]); $y1 = [Math]::Max($y1, [double]$r[1] + [double]$r[3])
            }
        }
        if ($x1 -gt $x0) { $rect = @(($x0 - 200), ($y0 - 60), (($x1 - $x0) + 260), (($y1 - $y0) + 120)) }
    }
    Shot $name $rect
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
        Start-Sleep -Milliseconds 40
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

function Last-Read([string]$exeRx) {
    Pump-Log
    for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { $e = $script:Events[$i]; if ($e.ev -eq 'read' -and $e.exe -ne $null -and ($exeRx -eq '' -or $e.exe -match $exeRx)) { return $e } }
    return $null
}

# ---- driving programs -----------------------------------------------------------------------------

function Send-Text([string]$s, [int]$delay = 25) {
    foreach ($ch in $s.ToCharArray()) {
        [Win]::TypeChar($ch)
        Start-Sleep -Milliseconds $delay
    }
}

# Keys in the SendKeys notation that the tests use: {TAB} {ESC} {RIGHT} {DEL} {BACKSPACE} {F9}, ^a, ^( ) for Ctrl+Space; typed with SendInput.
function Send-Keys([string]$k) {
    $names = @{ 'TAB' = 0x09; 'ESC' = 0x1B; 'RIGHT' = 0x27; 'LEFT' = 0x25; 'DEL' = 0x2E; 'BACKSPACE' = 0x08; 'ENTER' = 0x0D; 'F9' = 0x78 }
    $ext = @('RIGHT', 'LEFT', 'DEL')
    foreach ($m in [regex]::Matches($k, '\{(\w+)\}|\^\((.)\)|\^(.)')) {
        if ($m.Groups[1].Success) { [void][Win]::Press([uint16]$names[$m.Groups[1].Value], $false, $false, ($ext -contains $m.Groups[1].Value)) }
        elseif ($m.Groups[2].Success) { [void][Win]::Press([uint16]0x20, $true, $false, $false) }
        else { [void][Win]::Press([uint16][char]($m.Groups[3].Value.ToUpper()), $true, $false, $false) }
        Start-Sleep -Milliseconds 40
    }
    Start-Sleep -Milliseconds 40
}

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

# The runner's own console (the terminal this script runs in) must not hold the focus: everything is minimised first, and again before
# a program is brought to the front.
function Clear-Desktop([bool]$All = $false) {
    if ($All) { try { (New-Object -ComObject Shell.Application).MinimizeAll() } catch { } }
    foreach ($w in [Win]::Windows()) {
        $p = $w.Split('|', 4)
        if ($p[2] -in @('CASCADIA_HOSTING_WINDOW_CLASS', 'ConsoleWindowClass', 'PseudoConsoleWindow')) { [void][Win]::ShowWindow([IntPtr][int64]$p[0], 6) }
    }
    Start-Sleep -Milliseconds 300
}

function Bring-To-Front($win) {
    for ($i = 0; $i -lt 12; $i++) {
        if ([Win]::Force($win.Hwnd)) { Start-Sleep -Milliseconds 300; if ([Win]::GetForegroundWindow() -eq $win.Hwnd) { return $true } }
        if ($i -eq 3 -or $i -eq 7) { Clear-Desktop }
        if ($i -eq 5) { [void][Win]::ShowWindow($win.Hwnd, 9) }
        Start-Sleep -Milliseconds 250
    }
    Say "could not bring '$($win.Title)' to the front; foreground is: '$([Win]::Title([Win]::GetForegroundWindow()))' class $([Win]::Class([Win]::GetForegroundWindow()))"
    return $false
}

function Click-In($win, [double]$fx = 0.5, [double]$fy = 0.5) {
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($win.Hwnd, [ref]$r)
    [Win]::Click([int]($r.Left + ($r.Right - $r.Left) * $fx), [int]($r.Top + ($r.Bottom - $r.Top) * $fy))
    Start-Sleep -Milliseconds 300
}

# Front, clicked in, and read by the harness as a box of the program $exeRx: true when it is.
function Focus-Program($win, [string]$exeRx, [double]$fx = 0.5, [double]$fy = 0.5) {
    $m = Mark
    Clear-Desktop
    $front = Bring-To-Front $win
    Click-In $win $fx $fy
    $r = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.exe -ne $null -and $e.exe -match $exeRx -and $e.editable -eq $true } $m 12
    if ($r -eq $null) { $r = Last-Read $exeRx }
    return ($front -and $r -ne $null)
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

# Programs that put their text in their title ("T|<id>|<text>"): the test page, the WPF and the Win32 boxes.
function Page-Text($win, [string]$id) {
    $t = [Win]::Title($win.Hwnd)
    $t = $t -replace '\s\S+\s(Mozilla Firefox|Google Chrome|Microsoft.? Edge)$', ''
    if ($t.StartsWith('T|' + $id + '|')) { return $t.Substring(('T|' + $id + '|').Length).Replace('\n', "`n") }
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

function Set-Theme([int]$light) {
    $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
    Set-ItemProperty -Path $k -Name AppsUseLightTheme -Value $light -Type DWord
    Set-ItemProperty -Path $k -Name SystemUsesLightTheme -Value $light -Type DWord
    Start-Sleep -Milliseconds 2600   # the system reads the setting every 2 s
}

# Waits for the text of the program $c to satisfy $pred and gives it: through UI Automation (Kind 'uia') or from the window's title (Kind 'title', Id).
function Read-Box($c, [scriptblock]$pred) {
    if ($c.Kind -eq 'title') { return (Wait-Page $pred $c.Win $c.Id 6) }
    return (Wait-Text $pred 6)
}

# $c: a program under test: Name, Win, Exe (a regex for the harness's `exe`), Read (a scriptblock: waits for a text condition and gives the text).
function Clear-Box($c) { Send-Keys '^a'; Send-Keys '{DEL}'; Start-Sleep -Milliseconds 300 }

# A completion taken with Tab; with $Shorten, letters of the grey text are typed first and it must shorten.
function Test-Completion($c, [bool]$Shorten = $false) {
    $name = $c.Name
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    if ($e -eq $null) {
        $r = Last-Read $c.Exe
        Fail "${name}: grey text shows" ("no show of 'tions'; last read: " + $(if ($r) { $r | ConvertTo-Json -Compress } else { 'none' }))
        Shot "$name-nogrey"
        return $false
    }
    Ok "${name}: grey text shows"
    if ($e.since_change_ms -ne $null) { [void]$script:Latency.Add([double]$e.since_change_ms) }
    $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.grey -ne $null } $m 5
    Check "${name}: the overlay was placed" ($p -ne $null) 'no placed rectangle for the grey text'
    Check "${name}: an overlay window is visible" ((Overlay-Visible) -ge 1) 'no visible GraylingOverlay window'
    $armed = Wait-Ev { param($e) Ev-Armed $e 'Tab' } $m 5
    Check "${name}: Tab is armed" ($armed -ne $null) 'Tab was never armed'
    Start-Sleep -Milliseconds 400
    Shot-Placed "$name-grey"
    if ($Shorten) {
        $m1 = Mark
        Send-Text 't'
        $e1 = Wait-Ev { param($e) Ev-GreyIs $e 'ions' } $m1 5
        Check "${name}: typing 't' shortens the grey text to 'ions'" ($e1 -ne $null) 'no show of ions'
        Send-Text 'io'
        $e2 = Wait-Ev { param($e) Ev-GreyIs $e 'ns' } $m1 5
        Check "${name}: typing 'io' shortens it to 'ns'" ($e2 -ne $null) 'no show of ns'
        Start-Sleep -Milliseconds 300
        Shot-Placed "$name-shortened"
    }
    $m2 = Mark
    Send-Keys '{TAB}'
    $t = Read-Box $c { param($x) $x.TrimEnd().EndsWith('any questions') }
    Check "${name}: Tab takes the word ('any questions')" ($t -ne $null -and $t.TrimEnd().EndsWith('any questions')) ("text ends: '" + $(if ($t) { $t.Substring([Math]::Max(0, $t.Length - 30)) } else { '(unreadable)' }) + "'")
    $ins = Wait-Ev { param($e) $e.ev -eq 'insert' } $m2 5
    Check "${name}: the harness inserted" ($ins -ne $null -and $ins.ok -eq $true) 'no successful insert'
    $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
    Check "${name}: hotkeys are released after" ($d -ne $null) 'the keys stay armed'
    return $true
}

# Words typed wrong that the harness's brain knows, in this order: each test takes the next (a word kept with Esc is never offered again).
$script:Typos = @('definately', 'recieve', 'seperate', 'occured', 'untill', 'wich', 'accomodate', 'arguement', 'beleive', 'calender', 'commited', 'enviroment', 'goverment', 'harrass', 'immediatly', 'knowlege', 'libary', 'neccessary', 'occassion', 'publically')
$script:TypoRight = @{ 'definately' = 'definitely'; 'recieve' = 'receive'; 'seperate' = 'separate'; 'occured' = 'occurred'; 'untill' = 'until'; 'wich' = 'which'; 'accomodate' = 'accommodate'; 'arguement' = 'argument'; 'beleive' = 'believe'; 'calender' = 'calendar'; 'commited' = 'committed'; 'enviroment' = 'environment'; 'goverment' = 'government'; 'harrass' = 'harass'; 'immediatly' = 'immediately'; 'knowlege' = 'knowledge'; 'libary' = 'library'; 'neccessary' = 'necessary'; 'occassion' = 'occasion'; 'publically' = 'publicly' }
$script:TypoIx = 0
function Next-Typo { $t = $script:Typos[$script:TypoIx % $script:Typos.Count]; $script:TypoIx++; return $t }

# A word typed wrong before the caret: the chip, the underline, Tab puts the right word in; then (with $Esc) another one that Esc keeps.
function Test-Typo($c, [bool]$Esc = $true) {
    $name = $c.Name
    Clear-Box $c
    $typo = Next-Typo
    $right = $script:TypoRight[$typo]
    $m = Mark
    Send-Text "I $typo "
    $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
    Check "${name}: the chip for a typo shows" ($e -ne $null) "no chip of $typo -> $right"
    if ($e -ne $null) {
        if ($e.since_change_ms -ne $null) { [void]$script:Latency.Add([double]$e.since_change_ms) }
        $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.chip -ne $null } $m 5
        Check "${name}: the chip was placed" ($p -ne $null) 'no placed chip'
        Check "${name}: the underline was placed" (@(Events-Since $m { param($e) $e.ev -eq 'placed' -and $e.marks -ne $null }).Count -ge 1) 'no placed underline (the span rectangles were not found)'
        Start-Sleep -Milliseconds 400
        Shot-Placed "$name-chip"
        $m2 = Mark
        Send-Keys '{TAB}'
        $t = Read-Box $c { param($x) $x -match ('I ' + [regex]::Escape($right) + '\s*$') }
        Check "${name}: Tab puts the right word in" ($t -ne $null -and $t -match ('I ' + [regex]::Escape($right) + '\s*$')) ("text: '" + $t + "'")
        $rep = Wait-Ev { param($e) $e.ev -eq 'replace' } $m2 5
        Check "${name}: the harness replaced" ($rep -ne $null -and $rep.ok -eq $true) 'no successful replace'
    }
    if ($Esc) {
        Clear-Box $c
        $typo = Next-Typo
        $right = $script:TypoRight[$typo]
        $m = Mark
        Send-Text "I $typo "
        $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
        if ($e -eq $null) { Fail "${name}: Esc: the chip shows" 'no chip' } else {
            $m2 = Mark
            Send-Keys '{ESC}'
            $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
            Check "${name}: Esc releases the keys" ($d -ne $null) 'keys still armed'
            $t = Read-Box $c { param($x) $x -match [regex]::Escape($typo) }
            Check "${name}: Esc keeps the typo" ($t -ne $null -and $t -match [regex]::Escape($typo)) ("text: '" + $t + "'")
            Start-Sleep -Milliseconds 300
            Check "${name}: nothing shows after Esc" ((Overlay-Visible) -eq 0) 'an overlay window is still visible'
        }
    }
}

# Nothing is showing: Tab goes to the program (a tab character, or the next field).
function Test-TabPasses($c) {
    $name = $c.Name
    Clear-Box $c
    $m = Mark
    Send-Text 'xyz '
    Start-Sleep -Milliseconds 1200
    $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
    Check "${name}: nothing shows for an unknown word" ($shown.Count -eq 0) 'something showed'
    $armedNow = @(Events-Since $m { param($e) $e.ev -eq 'arm' -and (@($e.keys)).Count -gt 0 })
    Check "${name}: no key is held then" ($armedNow.Count -eq 0) 'keys were armed with nothing showing'
    Send-Keys '{TAB}'
    $t = Read-Box $c { param($x) $x.Contains("`t") }
    Check "${name}: Tab with nothing showing goes to the program" ($t -ne $null -and $t.Contains("`t")) ("text: '" + $t + "'")
}

# The grey text and a chip under the other theme (the apps theme setting decides the chip's colours and the grey text's default).
function Test-Theme($c, [int]$light) {
    $name = $c.Name
    Set-Theme $light
    $label = $(if ($light -eq 1) { 'light' } else { 'dark' })
    Clear-Box $c
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    Check "${name}: grey text shows ($label apps)" ($e -ne $null) 'no grey text'
    Start-Sleep -Milliseconds 500
    Shot-Placed "$name-$label-grey"
    Send-Keys '{ESC}'
    Clear-Box $c
    $typo = Next-Typo
    $right = $script:TypoRight[$typo]
    $m = Mark
    Send-Text "I $typo "
    $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
    Check "${name}: the chip shows ($label apps)" ($e -ne $null) 'no chip'
    Start-Sleep -Milliseconds 500
    Shot-Placed "$name-$label-chip"
    Send-Keys '{ESC}'
}

# ---- programs made here ----------------------------------------------------------------------------

$script:WpfSrc = @'
using System;
using System.Windows;
using System.Windows.Controls;
public static class WpfBox {
    [STAThread] public static void Main() {
        Window w = new Window();
        w.Title = "T|wpf|"; w.Width = 760; w.Height = 220; w.Left = 60; w.Top = 60; w.Topmost = true;
        TextBox tb = new TextBox();
        tb.FontSize = 22; tb.AcceptsReturn = true; tb.AcceptsTab = false; tb.TextWrapping = TextWrapping.Wrap;
        w.Content = tb;
        tb.TextChanged += delegate { w.Title = "T|wpf|" + tb.Text; };
        w.Loaded += delegate { tb.Focus(); };
        new Application().Run(w);
    }
}
'@

# Two real Win32 Edit controls (class "Edit"): a plain one and one with ES_PASSWORD. F9 moves between them. The window's title mirrors
# the focused one's text, polled with WM_GETTEXT.
$script:WinSrc = @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;
public class RawEdit : Control {
    int style;
    public RawEdit(int style) { this.style = style; }
    protected override CreateParams CreateParams {
        get { CreateParams cp = base.CreateParams; cp.ClassName = "EDIT"; cp.Style |= style; return cp; }
    }
}
public static class WinBox {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
    static string TextOf(Control c) { StringBuilder sb = new StringBuilder(4096); GetWindowText(c.Handle, sb, sb.Capacity); return sb.ToString(); }
    [STAThread] public static void Main() {
        Form f = new Form();
        f.Text = "T|win|"; f.Width = 760; f.Height = 320; f.StartPosition = FormStartPosition.Manual; f.Location = new Point(60, 60); f.TopMost = true;
        f.KeyPreview = true;
        // ES_MULTILINE 0x4, ES_AUTOVSCROLL 0x40, ES_AUTOHSCROLL 0x80, ES_PASSWORD 0x20; WS_TABSTOP 0x10000
        RawEdit plain = new RawEdit(0x4 | 0x40 | 0x10000); plain.Font = new Font("Segoe UI", 16); plain.Bounds = new Rectangle(10, 10, 720, 120);
        RawEdit pw = new RawEdit(0x20 | 0x80 | 0x10000); pw.Font = new Font("Segoe UI", 16); pw.Bounds = new Rectangle(10, 150, 720, 40);
        f.Controls.Add(plain); f.Controls.Add(pw);
        Timer t = new Timer(); t.Interval = 100;
        t.Tick += delegate { f.Text = (pw.Focused ? "T|winpw|" : "T|win|") + TextOf(pw.Focused ? pw : plain).Replace("\r\n", "\\n"); };
        t.Start();
        f.KeyDown += delegate (object s, KeyEventArgs e) { if (e.Control && e.KeyCode == Keys.A) { e.Handled = true; e.SuppressKeyPress = true; Control c = pw.Focused ? (Control)pw : (Control)plain; SendMessage(c.Handle, 0xB1, IntPtr.Zero, (IntPtr)(-1)); } };
        f.KeyDown += delegate (object s, KeyEventArgs e) { if (e.KeyCode == Keys.F9) { e.Handled = true; if (pw.Focused) { plain.Focus(); } else { pw.Focus(); } } };
        f.Shown += delegate { plain.Focus(); };
        Application.Run(f);
    }
}
'@

function Build-Exe([string]$name, [string]$src, [string[]]$refs) {
    $exe = Join-Path $Out "$name.exe"
    try {
        Add-Type -TypeDefinition $src -ReferencedAssemblies $refs -OutputAssembly $exe -OutputType WindowsApplication -ErrorAction Stop
        return $exe
    } catch { Say "building $name failed: $($_.Exception.Message)"; return $null }
}

# ---- start -------------------------------------------------------------------------------------

$script:Latency = New-Object System.Collections.ArrayList
Say "OS: $([Environment]::OSVersion.VersionString); PowerShell $($PSVersionTable.PSVersion); screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
if (-not (Test-Path $Harness)) { Write-Host "failed: the harness is not at $Harness"; exit 1 }
$Harness = [System.IO.Path]::GetFullPath($Harness)
$data = Join-Path $Out 'data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
$env:GRAYLING_E2E = '1'
$hp = $null

try {
    Clear-Desktop $true
    # Edge's own text predictions (a grey word and a Tab key cap of its own in text areas) would be on top of ours.
    try {
        New-Item -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Force | Out-Null
        Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Name 'TextPredictionEnabled' -Value 0 -Type DWord
        Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Name 'EdgeSidebarVisibilityForced' -Value 0 -Type DWord -ErrorAction SilentlyContinue
    } catch { Say "could not set the Edge policy: $($_.Exception.Message)" }

    # ================= the hotkeys: Tab, Right, Escape, Ctrl+Space can all be taken =================
    Say 'hotkeys'
    $probeLog = Join-Path $Out 'probe-keys.log'
    $pp = Start-Process -FilePath $Harness -ArgumentList @('--probe-keys', '--seconds', '25') -RedirectStandardOutput $probeLog -RedirectStandardError (Join-Path $Out 'probe-keys.err') -PassThru -WindowStyle Hidden
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt 15 -and -not ((Test-Path $probeLog) -and ((Get-Content $probeLog -Raw -ErrorAction SilentlyContinue) -match '"ev":"ready"'))) { Start-Sleep -Milliseconds 100 }
    Start-Sleep -Milliseconds 500
    Send-Keys '{TAB}'; Send-Keys '{RIGHT}'; Send-Keys '{ESC}'; Send-Keys '^( )'
    Start-Sleep -Milliseconds 800
    $pl = Get-Content $probeLog -Raw -ErrorAction SilentlyContinue
    foreach ($k in @('Tab', 'Right', 'Escape', 'CtrlSpace')) {
        Check "hotkey ${k}: registered and pressed" ($pl -match ('"key":"' + $k + '"')) ("no press of $k seen; the log: " + ($pl -replace "`n", ' // '))
    }
    Check 'hotkeys: none was refused' (-not ($pl -match '"ev":"problem"')) ("a problem: " + ($pl -replace "`n", ' // '))
    try { Stop-Process -Id $pp.Id -Force -ErrorAction SilentlyContinue } catch { }

    # ================= the harness =================
    $hp = Start-Process -FilePath $Harness -ArgumentList @('--seconds', $HarnessSeconds, '--data', "`"$data`"") -RedirectStandardOutput $script:LogPath -RedirectStandardError $script:ErrPath -PassThru -WindowStyle Hidden
    $ready = Wait-Ev { param($e) $e.ev -eq 'ready' } 0 20
    if ($ready -eq $null) {
        Fail 'the harness starts' ("no 'ready' line in 20 s; stderr: " + $(if (Test-Path $script:ErrPath) { (Get-Content $script:ErrPath -Raw) } else { '' }))
        throw 'no harness'
    }
    Ok 'the harness starts'
    foreach ($p in @(Events-Since 0 { param($e) $e.ev -eq 'problem' })) { Say "problem at start: $($p.msg)" }

    # ================= Notepad =================
    Say 'Notepad'
    $np = Start-Process notepad.exe -PassThru
    $nw = Find-Window { param($w) $w.Title -match 'Notepad$' -or $w.Class -eq 'Notepad' } 30
    if ($nw -eq $null) {
        Fail 'notepad: a window' 'no Notepad window'
    } else {
        $ok = Focus-Program $nw '(?i)notepad' 0.5 0.5
        Check 'notepad: in front and read by the harness' $ok ("foreground: '" + [Win]::Title([Win]::GetForegroundWindow()) + "'; last read: " + (Last-Read '' | ConvertTo-Json -Compress))
        if ($ok) {
            $r = Last-Read '(?i)notepad'
            Say ("notepad read: caret=" + ($r.caret -join ',') + " bounds=" + ($r.bounds -join ',') + " font=" + ($r.font | ConvertTo-Json -Compress))
            $c = @{ Name = 'notepad'; Win = $nw; Exe = '(?i)notepad'; Kind = 'uia' }
            [void](Test-Completion $c $true)
            Test-Typo $c $true
            Test-TabPasses $c
            Test-Theme $c 0
            Test-Theme $c 1
        }
        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }

    # ================= browsers =================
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
function upd(){var e=document.getElementById(ids[cur]);document.title='T|'+ids[cur]+'|'+(cur==2?'*'.repeat(val(e).length):val(e).replace(/\n/g,'\\n'))}
function go(i){cur=i;document.getElementById(ids[i]).focus();upd()}
document.addEventListener('input',upd);
document.addEventListener('keydown',function(e){if(e.key==='F9'){e.preventDefault();go((cur+1)%ids.length)}});
go(0);
</script>
'@ | Set-Content -Path $page -Encoding UTF8
    $url = 'file:///' + ($page -replace '\\', '/')

    function Test-Browser([string]$label, [string]$exePath, [string]$exeRx, [string[]]$browserArgs) {
        Say $label
        $bp = Start-Process $exePath -ArgumentList $browserArgs -PassThru
        $bw = Find-Window { param($w) $w.Title -like 'T|*' } 45
        if ($bw -eq $null) { Fail "${label}: the test page opens" 'no window with the page title'; return }
        Ok "${label}: the test page opens"
        $ok = Focus-Program $bw $exeRx 0.5 0.3
        Say "$label focus: $ok; foreground '$([Win]::Title([Win]::GetForegroundWindow()))'"
        # Do packets from SendInput reach the page at all (what the harness types with)? A probe from this script.
        Send-Keys '{F9}{F9}{F9}{F9}'
        Start-Sleep -Milliseconds 800
        $n = [Win]::SendUnicode('Z')
        $tz = Wait-Page { param($x) $x.EndsWith('Z') } $bw 'ta' 4
        Say "$label probe: SendInput packets sent=$n, page text ends with Z: $($tz -ne $null -and $tz.EndsWith('Z'))"
        Send-Keys '{BACKSPACE}'
        Start-Sleep -Milliseconds 300
        foreach ($t in @(@('ta', 'textarea', $true), @('ce', 'contenteditable', $false))) {
            $id = $t[0]
            $c = @{ Name = "$label $($t[1])"; Win = $bw; Exe = $exeRx; Kind = 'title'; Id = $id }
            if ($id -ne 'ta') { Send-Keys '{F9}'; Start-Sleep -Milliseconds 700 }
            [void](Test-Completion $c $t[2])
            if ($id -eq 'ta') { Test-Typo $c $true }
        }
        # a password field: nothing may show
        $m = Mark
        Send-Keys '{F9}'
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2000
        $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.secure -eq $true })
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        Check "${label} password: read as secure" ($r.Count -ge 1) 'the box was not read as secure (see the facts)'
        Check "${label} password: nothing shows" ($shown.Count -eq 0) 'something showed in a password field'
        Check "${label} password: no overlay window" ((Overlay-Visible) -eq 0) 'an overlay window is visible'
        Shot "$label-password"
        # a textarea of the class grayling-box: nothing may show
        $m = Mark
        Send-Keys '{F9}'
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2000
        $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.classes -ne $null -and ($e.classes -contains 'grayling-box') })
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        if ($label -eq 'firefox' -and $r.Count -eq 0) {
            Skip "${label} grayling-box" 'Firefox gives no class list through UI Automation (known: notes-windows.md), so a box that has suggestions of its own cannot be told'
        } else {
            Check "${label} grayling-box: the class list reaches the loop" ($r.Count -ge 1) 'no read with the class grayling-box (UI Automation ClassName)'
            Check "${label} grayling-box: nothing shows" ($shown.Count -eq 0) 'something showed in a grayling-box'
        }
        Shot "$label-graylingbox"
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }

    $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $firefox = @("$env:ProgramFiles\Mozilla Firefox\firefox.exe", "${env:ProgramFiles(x86)}\Mozilla Firefox\firefox.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    function Chromium-Args([string]$profileName) { return @("--app=$url", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40') }
    if ($edge) { Test-Browser 'edge' $edge '(?i)msedge' (Chromium-Args 'edge-profile') } else { Skip 'edge' 'msedge.exe is not installed' }
    if ($chrome) { Test-Browser 'chrome' $chrome '(?i)chrome' (Chromium-Args 'chrome-profile') } else { Skip 'chrome' 'chrome.exe is not installed' }
    if ($firefox) {
        $ffp = Join-Path $Out 'firefox-profile'
        New-Item -ItemType Directory -Force -Path $ffp | Out-Null
        # No first-run pages or dialogs (they take the focus), and UI Automation support on.
        @'
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.page", 0);
user_pref("browser.preonboarding.enabled", false);
user_pref("termsofuse.bypassNotification", true);
user_pref("browser.termsofuse.prefMigrationCheck", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("accessibility.uia.enable", true);
'@ | Set-Content -Path (Join-Path $ffp 'user.js') -Encoding ASCII
        Test-Browser 'firefox' $firefox '(?i)firefox' @('-no-remote', '-profile', "`"$ffp`"", '-new-window', $url)
    } else { Skip 'firefox' 'firefox.exe is not installed' }

    # ================= WordPad (a RichEdit) =================
    Say 'WordPad'
    $wpad = "$env:ProgramFiles\Windows NT\Accessories\wordpad.exe"
    if (-not (Test-Path $wpad)) {
        Skip 'wordpad' 'this computer has no WordPad'
    } else {
        $wproc = Start-Process $wpad -PassThru
        $ww = Find-Window { param($w) $w.Title -match 'WordPad$' } 30
        if ($ww -eq $null) { Fail 'wordpad: a window' 'no WordPad window' } else {
            $ok = Focus-Program $ww '(?i)wordpad' 0.5 0.5
            Check 'wordpad: in front and read by the harness' $ok 'not read'
            $c = @{ Name = 'wordpad'; Win = $ww; Exe = '(?i)wordpad'; Kind = 'uia' }
            [void](Test-Completion $c $true)
            Test-Typo $c $true
        }
        Get-Process wordpad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }

    # ================= WPF TextBox =================
    Say 'WPF'
    Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, System.Xaml
    $refs = @([System.Windows.Window], [System.Windows.UIElement], [System.Windows.Controls.TextBox], [System.Windows.DependencyObject], [System.Xaml.XamlReader]) | ForEach-Object { $_.Assembly.Location }
    $wpfExe = Build-Exe 'wpfbox' $script:WpfSrc $refs
    if ($wpfExe -eq $null) { Fail 'wpf: the test program builds' 'csc failed (see above)' } else {
        $wproc = Start-Process $wpfExe -PassThru
        $xw = Find-Window { param($w) $w.Title -like 'T|wpf|*' } 40
        if ($xw -eq $null) { Fail 'wpf: the window opens' 'no WPF window' } else {
            $ok = Focus-Program $xw '(?i)wpfbox' 0.5 0.5
            Check 'wpf: in front and read by the harness' $ok 'not read'
            $c = @{ Name = 'wpf'; Win = $xw; Exe = '(?i)wpfbox'; Kind = 'title'; Id = 'wpf' }
            [void](Test-Completion $c $false)
            Test-Typo $c $false
        }
        try { Stop-Process -Id $wproc.Id -Force -ErrorAction SilentlyContinue } catch { }
    }

    # ================= Win32 Edit controls: plain and password =================
    Say 'Win32'
    $winExe = Build-Exe 'winbox' $script:WinSrc @([System.Windows.Forms.Form].Assembly.Location, [System.Drawing.Point].Assembly.Location)
    if ($winExe -eq $null) { Fail 'win32: the test program builds' 'csc failed (see above)' } else {
        $wproc = Start-Process $winExe -PassThru
        $zw = Find-Window { param($w) $w.Title -like 'T|win*' } 40
        if ($zw -eq $null) { Fail 'win32: the window opens' 'no Win32 window' } else {
            $ok = Focus-Program $zw '(?i)winbox' 0.5 0.25
            Check 'win32: in front and read by the harness' $ok 'not read'
            $c = @{ Name = 'win32 edit'; Win = $zw; Exe = '(?i)winbox'; Kind = 'title'; Id = 'win' }
            [void](Test-Completion $c $true)
            Test-Typo $c $true
            # the password Edit (ES_PASSWORD): nothing may show
            $m = Mark
            Send-Keys '{F9}'
            Start-Sleep -Milliseconds 800
            Send-Text 'Please let me know if you have any ques'
            Start-Sleep -Milliseconds 2000
            $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.secure -eq $true })
            $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
            Check 'win32 password: read as secure' ($r.Count -ge 1) 'the box was not read as secure'
            Check 'win32 password: nothing shows' ($shown.Count -eq 0) 'something showed in a password field'
            Shot 'win32-password'
        }
        try { Stop-Process -Id $wproc.Id -Force -ErrorAction SilentlyContinue } catch { }
    }

    # ================= the chips, in both themes (states the loop does not make as well) =================
    Say 'gallery'
    $gnp = Start-Process notepad.exe -PassThru
    $gw = Find-Window { param($w) $w.Title -match 'Notepad$' -or $w.Class -eq 'Notepad' } 30
    if ($gw -eq $null) { Fail 'gallery: a Notepad window' 'none' } else {
        [void](Focus-Program $gw '(?i)notepad' 0.5 0.5)
        Send-Text 'I wanted to say hello to the world and recieve your answer. Teh'
        Start-Sleep -Milliseconds 500
        $gr = New-Object Win+RECT
        [void][Win]::GetWindowRect($gw.Hwnd, [ref]$gr)
        $work = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        $gbox = "{0},{1},{2},{3}" -f ($gr.Left + 8), ($gr.Top + 70), ($gr.Right - $gr.Left - 16), 240
        $glow = "{0},{1},{2},{3}" -f ($gr.Left + 8), ($work.Bottom - 90), ($gr.Right - $gr.Left - 16), 86
        foreach ($light in @(1, 0)) {
            Set-Theme $light
            $label = $(if ($light -eq 1) { 'light' } else { 'dark' })
            $saveLog = $script:LogPath; $saveEv = $script:Events; $savePos = $script:LogPos
            $script:LogPath = Join-Path $Out "gallery-$label.log"; $script:Events = New-Object System.Collections.ArrayList; $script:LogPos = 0
            $gdata = Join-Path $Out "gallery-$label"
            New-Item -ItemType Directory -Force -Path $gdata | Out-Null
            $gp = Start-Process -FilePath $Harness -ArgumentList @('--gallery', '--data', "`"$gdata`"", '--box', $gbox, '--low', $glow) -RedirectStandardOutput $script:LogPath -RedirectStandardError (Join-Path $Out "gallery-$label.err") -PassThru -WindowStyle Hidden
            $gready = Wait-Ev { param($e) $e.ev -eq 'ready' } 0 15
            if ($gready -eq $null) { Fail "gallery ($label): the harness starts" 'no ready' }
            else {
                $n = 0
                for ($i = 0; $i -lt [int]$gready.gallery; $i++) {
                    $g = Wait-Ev { param($e) $e.ev -eq 'gallery' } $n 10
                    if ($g -eq $null) { Fail "gallery ($label): a state is drawn" 'no gallery line'; break }
                    $n = $script:Events.IndexOf($g) + 1
                    $c = $g.placed.chip
                    Check "gallery ($label) $($g.name): the chip was placed" ($c -ne $null) 'no chip rectangle'
                    Check "gallery ($label) $($g.name): its window is visible" ((Overlay-Visible) -ge 1) 'no overlay window'
                    $rect = $null
                    if ($c -ne $null) { $rect = @(([double]$c[0] - 120), ([double]$c[1] - 60), ([double]$c[2] + 240), ([double]$c[3] + 120)) }
                    Shot "gallery-$label-$($g.name)" $rect
                    New-Item -ItemType File -Force -Path (Join-Path $gdata 'next') | Out-Null
                    Start-Sleep -Milliseconds 400
                }
                [void]$gp.WaitForExit(8000)
            }
            if (-not $gp.HasExited) { try { Stop-Process -Id $gp.Id -Force } catch { } }
            $script:LogPath = $saveLog; $script:Events = $saveEv; $script:LogPos = $savePos
        }
        Set-Theme 1
        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }
}
catch {
    if ($_.ToString() -ne 'no harness') { Fail 'the script itself' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
}
finally {
    # The harness ends by itself when `stop` appears in its data folder, and says how long the reads took.
    if ($hp -ne $null -and -not $hp.HasExited) {
        try { New-Item -ItemType File -Force -Path (Join-Path $data 'stop') | Out-Null; [void]$hp.WaitForExit(10000) } catch { }
    }
    Pump-Log
    if ($hp -ne $null) {
        Say ("harness: exited=" + $hp.HasExited + $(if ($hp.HasExited) { " exit code " + $hp.ExitCode } else { '' }))
        try {
            Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = @('Application Error', 'Windows Error Reporting'); StartTime = (Get-Date).AddMinutes(-30) } -ErrorAction SilentlyContinue |
                Where-Object { $_.Message -match 'harness|wpfbox|winbox' } | Select-Object -First 4 | ForEach-Object { Say ("crash report: " + ($_.Message -replace "`r?`n", ' | ').Substring(0, [Math]::Min(500, $_.Message.Length))) }
        } catch { }
        $beats = @($script:Events | Where-Object { $_.ev -eq 'beat' })
        Say ("harness heartbeats: " + $beats.Count + "; the last line at t=" + $(if ($script:Events.Count -gt 0) { $script:Events[$script:Events.Count - 1].t } else { '-' }))
    }
    $probs = @($script:Events | Where-Object { $_.ev -eq 'problem' })
    foreach ($p in $probs) { Say "harness problem: $($p.msg)" }
    $facts = @($script:Events | Where-Object { $_.ev -eq 'fact' -and $_.msg -match '^focus ' } | Select-Object -Last 60)
    $stats = @($script:Events | Where-Object { $_.ev -eq 'stats' } | Select-Object -Last 1)
    $summary = @()
    $summary += "OS: $([Environment]::OSVersion.VersionString)"
    $summary += "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)"
    foreach ($f in $script:Failed) { $summary += "  failed: $f" }
    if ($stats.Count -gt 0) { $summary += ("reads: " + ($stats[0] | ConvertTo-Json -Compress)) }
    if ($script:Latency.Count -gt 0) {
        $l = @($script:Latency | Sort-Object)
        $summary += ("keystroke to grey text/chip (ms, the loop's change to the overlay being told): n=" + $l.Count + " min=" + $l[0] + " median=" + $l[[int]($l.Count / 2)] + " max=" + $l[$l.Count - 1])
    }
    $summary += 'focus facts (control types, classes, frameworks, paths):'
    foreach ($f in $facts) { $summary += "  $($f.msg)" }
    $summary | Set-Content -Path (Join-Path $Out 'summary.txt') -Encoding UTF8
    $summary | Select-Object -First 8 | ForEach-Object { Say $_ }
    if ($hp -ne $null -and -not $hp.HasExited) { try { Stop-Process -Id $hp.Id -Force -ErrorAction SilentlyContinue } catch { } }
    Get-Process notepad, wordpad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Set-Theme 1
    Say "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)"
}

if ($script:Failed.Count -gt 0) { exit 1 }
exit 0
