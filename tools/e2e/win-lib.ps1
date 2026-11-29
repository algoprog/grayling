# Shared by tools/e2e/windows.ps1 (the harness) and tools/e2e/app-windows.ps1 (the packed app): the Win32 helpers in C# (C# 5: Windows PowerShell
# 5.1 compiles it), pictures, keys typed with SendInput, windows found and brought to the front, the text read back through UI Automation.
# Dot-sourced: the callers define $Out, $Patience and the counters ($script:Passed, $script:Failed, $script:Skipped, $script:Shots).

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

    /// The titles of the visible windows of a class (the overlay's windows are named grayling-grey, grayling-chip and grayling-marks).
    public static List<string> VisibleTitles(string cls) {
        List<string> l = new List<string>();
        EnumWindows(delegate (IntPtr h, IntPtr p) {
            if (IsWindowVisible(h) && Class(h) == cls) { l.Add(Title(h)); }
            return true;
        }, IntPtr.Zero);
        return l;
    }

    [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterHotKey(IntPtr h, int id, uint mods, uint vk);
    [DllImport("user32.dll")] static extern bool UnregisterHotKey(IntPtr h, int id);

    /// Whether this process can hold the hotkey (it is not held by another program: Grayling's, while it runs, would be): 0 when it can, else
    /// the Win32 error (1409: taken).
    public static int HotkeyFree(uint mods, uint vk) {
        if (RegisterHotKey(IntPtr.Zero, 0x7E57, mods, vk)) { UnregisterHotKey(IntPtr.Zero, 0x7E57); return 0; }
        return Marshal.GetLastWin32Error();
    }

    public static void RightClick(int x, int y) {
        SetCursorPos(x, y);
        mouse_event(0x8, 0, 0, 0, UIntPtr.Zero);   // right down
        mouse_event(0x10, 0, 0, 0, UIntPtr.Zero);  // right up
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
    # Windows 11 asks Notepad's user to sign in with a Microsoft account (a WWAHost window that takes the focus): it is closed.
    Get-Process WWAHost -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    # ... and Search and the start menu, which open by themselves on a fresh Windows 11 and take the focus.
    Get-Process SearchHost, StartMenuExperienceHost, SearchApp -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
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
function Overlay-Titles { return @([Win]::VisibleTitles('GraylingOverlay')) }

function Set-Theme([int]$light) {
    $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
    Set-ItemProperty -Path $k -Name AppsUseLightTheme -Value $light -Type DWord
    Set-ItemProperty -Path $k -Name SystemUsesLightTheme -Value $light -Type DWord
    Start-Sleep -Milliseconds 2600   # the system reads the setting every 2 s
}

