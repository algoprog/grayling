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
    // A program held still for a moment, as a busy one is: it answers nothing until it is let go.
    [DllImport("ntdll.dll")] public static extern int NtSuspendProcess(IntPtr process);
    [DllImport("ntdll.dll")] public static extern int NtResumeProcess(IntPtr process);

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

    /// A key with the Windows key held (and Shift when asked), as one SendInput: the shortcut of Improve is Windows+Shift+G.
    public static uint PressWin(ushort vk, bool shift) {
        List<INPUT> l = new List<INPUT>();
        l.Add(KeyInput(0x5B, false, true));
        if (shift) { l.Add(KeyInput(0x10, false, false)); }
        l.Add(KeyInput(vk, false, false));
        l.Add(KeyInput(vk, true, false));
        if (shift) { l.Add(KeyInput(0x10, true, false)); }
        l.Add(KeyInput(0x5B, true, true));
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

# What the letters on the screen look like, measured: the baseline and the x-height of the typed text just before the caret and of the grey text after it.
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;

public static class Ink {
    // The ink of a stretch of a picture: the lowest row (the baseline of letters without descenders) and the row the letters' tops are at (the
    // median of the columns' tops: the x-height of "ues" or "tions"), as "bottom,top,columns", or "none".
    static string Stretch(Bitmap bmp, int ox, int oy, int x0, int x1, int y0, int y1) {
        x0 = Math.Max(x0, ox); y0 = Math.Max(y0, oy); x1 = Math.Min(x1, ox + bmp.Width - 1); y1 = Math.Min(y1, oy + bmp.Height - 1);
        if (x1 <= x0 || y1 <= y0) return "none";
        int w = x1 - x0 + 1, h = y1 - y0 + 1;
        int[,] px = new int[w, h];
        Dictionary<int, int> seen = new Dictionary<int, int>();
        for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
            Color c = bmp.GetPixel(x0 - ox + x, y0 - oy + y);
            px[x, y] = (c.R << 16) | (c.G << 8) | c.B;
            int q = ((c.R >> 3) << 10) | ((c.G >> 3) << 5) | (c.B >> 3);
            int n; seen.TryGetValue(q, out n); seen[q] = n + 1;
        }
        int best = 0, bq = 0;
        foreach (KeyValuePair<int, int> kv in seen) if (kv.Value > best) { best = kv.Value; bq = kv.Key; }
        int br = ((bq >> 10) & 31) << 3, bg = ((bq >> 5) & 31) << 3, bb = (bq & 31) << 3;
        int[,] d = new int[w, h];
        int peak = 0;
        for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
            int v = px[x, y];
            int dd = Math.Max(Math.Abs(((v >> 16) & 255) - br), Math.Max(Math.Abs(((v >> 8) & 255) - bg), Math.Abs((v & 255) - bb)));
            d[x, y] = dd; if (dd > peak) peak = dd;
        }
        if (peak < 24) return "none";
        double lim = peak * 0.45;
        // A row that is ink from side to side is a line of the program's (the box's border, a ruler), not a letter's.
        bool[] wide = new bool[h];
        for (int y = 0; y < h; y++) { int n = 0; for (int x = 0; x < w; x++) if (d[x, y] >= lim) n++; wide[y] = n >= w * 0.85 && w >= 12; }
        int bottom = -1; List<int> tops = new List<int>();
        for (int x = 0; x < w; x++) {
            int top = -1, bot = -1;
            for (int y = 0; y < h; y++) if (!wide[y] && d[x, y] >= lim) { if (top < 0) top = y; bot = y; }
            if (top >= 0) { tops.Add(top + y0); if (y0 + bot > bottom) bottom = y0 + bot; }
        }
        if (tops.Count == 0) return "none";
        tops.Sort();
        return bottom + "," + tops[tops.Count / 2] + "," + tops.Count;
    }

    // The row most letters' bottoms are at in a stretch (the baseline: the mode of the columns' lowest ink rows), or -1.
    public static int Baseline(Bitmap bmp, int ox, int oy, int x0, int x1, int y0, int y1) {
        x0 = Math.Max(x0, ox); y0 = Math.Max(y0, oy); x1 = Math.Min(x1, ox + bmp.Width - 1); y1 = Math.Min(y1, oy + bmp.Height - 1);
        if (x1 <= x0 || y1 <= y0) return -1;
        int w = x1 - x0 + 1, h = y1 - y0 + 1;
        int[,] d = new int[w, h];
        Color bg = bmp.GetPixel(x0 - ox, y0 - oy);
        int peak = 0;
        for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
            Color c = bmp.GetPixel(x0 - ox + x, y0 - oy + y);
            int dd = Math.Max(Math.Abs(c.R - bg.R), Math.Max(Math.Abs(c.G - bg.G), Math.Abs(c.B - bg.B)));
            d[x, y] = dd; if (dd > peak) peak = dd;
        }
        if (peak < 24) return -1;
        Dictionary<int, int> count = new Dictionary<int, int>();
        for (int x = 0; x < w; x++) {
            int bot = -1;
            for (int y = 0; y < h; y++) if (d[x, y] >= peak * 0.45) bot = y;
            if (bot >= 0) { int n; count.TryGetValue(bot + y0, out n); count[bot + y0] = n + 1; }
        }
        int best = -1, bn = 0;
        foreach (KeyValuePair<int, int> kv in count) if (kv.Value > bn || (kv.Value == bn && kv.Key > best)) { bn = kv.Value; best = kv.Key; }
        return best;
    }

    // How strong the letters of a chip's word are: the strongest column of the first quarter of its ink (letters that did not change come first) and the
    // strongest of all (the letters that did), as "first quarter,all" (differences from the body's colour, 0-255), or "none".
    public static string Contrast(Bitmap bmp, int ox, int oy, int x0, int x1, int y0, int y1) {
        x0 = Math.Max(x0, ox); y0 = Math.Max(y0, oy); x1 = Math.Min(x1, ox + bmp.Width - 1); y1 = Math.Min(y1, oy + bmp.Height - 1);
        if (x1 <= x0 + 8 || y1 <= y0) return "none";
        Color bg = bmp.GetPixel(x0 - ox, y0 - oy);
        int w = x1 - x0 + 1;
        int[] col = new int[w];
        int all = 0;
        for (int x = 0; x < w; x++) for (int y = y0; y <= y1; y++) {
            Color c = bmp.GetPixel(x0 - ox + x, y - oy);
            int dd = Math.Max(Math.Abs(c.R - bg.R), Math.Max(Math.Abs(c.G - bg.G), Math.Abs(c.B - bg.B)));
            if (dd > col[x]) col[x] = dd;
            if (dd > all) all = dd;
        }
        if (all < 40) return "none";
        List<int> ink = new List<int>();
        for (int x = 0; x < w; x++) if (col[x] >= all * 0.4) ink.Add(x);
        if (ink.Count < 8) return "none";
        int q = 0;
        for (int i = 0; i < ink.Count / 4; i++) if (col[ink[i]] > q) q = col[ink[i]];
        return q + "," + all;
    }

    // The overlay's amber, #f0b429, drawn without anti-aliasing: exactly that (the orange fringes of ClearType's letters are not).
    static bool Amber(Color c) { return Math.Abs(c.R - 240) <= 12 && Math.Abs(c.G - 180) <= 12 && Math.Abs(c.B - 41) <= 12; }

    // The amber dots in a stretch: "first row,last row,shortest dot,longest dot,shortest gap,longest gap,dots" (along the first row; the ends of the
    // line are not counted: a cut dot is not a different dot), or "none".
    public static string Dots(Bitmap bmp, int ox, int oy, int x0, int y0, int w, int h) {
        int top = -1, bot = -1;
        for (int y = 0; y < h; y++) {
            bool any = false;
            for (int x = 0; x < w && !any; x++) {
                int px = x0 - ox + x, py = y0 - oy + y;
                if (px >= 0 && py >= 0 && px < bmp.Width && py < bmp.Height && Amber(bmp.GetPixel(px, py))) any = true;
            }
            if (any) { if (top < 0) top = y0 + y; bot = y0 + y; }
        }
        if (top < 0) return "none";
        List<int> runs = new List<int>(), gaps = new List<int>();
        int cur = 0, gap = 0; bool seen = false;
        for (int x = 0; x < w; x++) {
            int px = x0 - ox + x, py = top - oy;
            bool on = px >= 0 && py >= 0 && px < bmp.Width && py < bmp.Height && Amber(bmp.GetPixel(px, py));
            if (on) { if (cur == 0 && seen && gap > 0) gaps.Add(gap); cur++; gap = 0; seen = true; }
            else { if (cur > 0) { runs.Add(cur); cur = 0; } if (seen) gap++; }
        }
        if (cur > 0) runs.Add(cur);
        // The first and the last dot may be cut by the line's ends.
        if (runs.Count > 2) { runs.RemoveAt(runs.Count - 1); runs.RemoveAt(0); }
        if (runs.Count == 0) return "none";
        int rmin = int.MaxValue, rmax = 0, gmin = int.MaxValue, gmax = 0;
        foreach (int r in runs) { rmin = Math.Min(rmin, r); rmax = Math.Max(rmax, r); }
        foreach (int g in gaps) { gmin = Math.Min(gmin, g); gmax = Math.Max(gmax, g); }
        if (gaps.Count == 0) { gmin = 0; gmax = 0; }
        return top + "," + bot + "," + rmin + "," + rmax + "," + gmin + "," + gmax + "," + runs.Count;
    }

    // The letters before the caret (the last three or so of "ques": "ues" has no descender) and the grey ones after it ("tions" has none): "black;grey".
    public static string Measure(Bitmap bmp, int ox, int oy, int gx, int gy, int gw, int gh, double em) {
        int y0 = gy - gh / 4, y1 = gy + gh + gh / 4;
        string b = Stretch(bmp, ox, oy, gx - (int)Math.Round(1.0 * em), gx - (int)Math.Round(0.1 * em), y0, y1);
        string g = Stretch(bmp, ox, oy, gx + 2, gx + gw - 1, y0, y1);
        return b + ";" + g;
    }
}
'@


# The display's scale (Settings -> Display -> Scale), the way the Settings page sets it: DisplayConfigSetDeviceInfo with the packet type -4 that the page uses
# (not in the headers; the steps are relative to the recommended one). Windows tells programs of the change (WM_DPICHANGED), as when a person does it.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class DpiScale {
    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint np, out uint nm);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint np, byte[] paths, ref uint nm, byte[] modes, IntPtr topo);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(byte[] packet);
    [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(byte[] packet);
    static readonly int[] Steps = { 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500 };

    static byte[] Packet(int type, int size, byte[] path) {
        byte[] p = new byte[size];
        BitConverter.GetBytes(type).CopyTo(p, 0); BitConverter.GetBytes(size).CopyTo(p, 4);
        Array.Copy(path, 0, p, 8, 8);      // the source's adapter
        Array.Copy(path, 8, p, 16, 4);     // the source's id
        return p;
    }

    static string First(out byte[] path) {
        path = null;
        uint np, nm;
        int r = GetDisplayConfigBufferSizes(2, out np, out nm);
        if (r != 0) return "GetDisplayConfigBufferSizes " + r;
        byte[] paths = new byte[72 * np], modes = new byte[64 * nm];
        r = QueryDisplayConfig(2, ref np, paths, ref nm, modes, IntPtr.Zero);
        if (r != 0 || np == 0) return "QueryDisplayConfig " + r + " paths " + np;
        path = new byte[72]; Array.Copy(paths, 0, path, 0, 72);
        return null;
    }

    // "min,current,max" of the first display's scale as steps from the recommended one, with the recommended one's index; or why not.
    public static string Info() {
        byte[] path; string why = First(out path);
        if (why != null) return why;
        byte[] g = Packet(-3, 32, path);
        int r = DisplayConfigGetDeviceInfo(g);
        if (r != 0) return "DisplayConfigGetDeviceInfo " + r;
        int min = BitConverter.ToInt32(g, 20), cur = BitConverter.ToInt32(g, 24), max = BitConverter.ToInt32(g, 28);
        int rec = -min;
        return min + "," + cur + "," + max + " (recommended " + Steps[Math.Max(0, Math.Min(rec, Steps.Length - 1))] + " %, now " + Steps[Math.Max(0, Math.Min(rec + cur, Steps.Length - 1))] + " %, up to " + Steps[Math.Max(0, Math.Min(rec + max, Steps.Length - 1))] + " %)";
    }

    // Sets the scale in percent; "ok" or why not.
    public static string Set(int percent) {
        byte[] path; string why = First(out path);
        if (why != null) return why;
        byte[] g = Packet(-3, 32, path);
        int r = DisplayConfigGetDeviceInfo(g);
        if (r != 0) return "DisplayConfigGetDeviceInfo " + r;
        int min = BitConverter.ToInt32(g, 20), max = BitConverter.ToInt32(g, 28), rec = -min;
        int idx = Array.IndexOf(Steps, percent);
        if (idx < 0) return "not a step: " + percent;
        int rel = idx - rec;
        if (rel < min || rel > max) return "refused: " + percent + " % is not offered here (up to " + Steps[Math.Min(rec + max, Steps.Length - 1)] + " %)";
        byte[] s = Packet(-4, 24, path);
        BitConverter.GetBytes(rel).CopyTo(s, 20);
        r = DisplayConfigSetDeviceInfo(s);
        return r == 0 ? "ok" : "DisplayConfigSetDeviceInfo " + r;
    }
}
'@


# The display's resolution: Windows offers a scale only up to what the size of the display allows (a runner's display is small: up to 125 %).
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Resolution {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
        public int dmFields;
        public int dmPositionX, dmPositionY, dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels;
        public int dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency, dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2, dmPanningWidth, dmPanningHeight;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string dev, int mode, ref DEVMODE dm);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(ref DEVMODE dm, int flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(IntPtr dm, int flags);

    static DEVMODE New() { DEVMODE dm = new DEVMODE(); dm.dmSize = (short)Marshal.SizeOf(typeof(DEVMODE)); return dm; }

    public static string Current() { DEVMODE dm = New(); EnumDisplaySettings(null, -1, ref dm); return dm.dmPelsWidth + "x" + dm.dmPelsHeight; }

    // The modes at 32 bits as "WxH", the biggest last.
    public static string[] Modes() {
        SortedDictionary<long, string> m = new SortedDictionary<long, string>();
        DEVMODE dm = New();
        for (int i = 0; EnumDisplaySettings(null, i, ref dm); i++) if (dm.dmBitsPerPel == 32) m[(long)dm.dmPelsWidth * 100000 + dm.dmPelsHeight] = dm.dmPelsWidth + "x" + dm.dmPelsHeight;
        string[] r = new string[m.Count]; m.Values.CopyTo(r, 0); return r;
    }

    // For this session only (the registry's mode is back with Restore).
    public static string Set(int w, int h) {
        DEVMODE dm = New();
        if (!EnumDisplaySettings(null, -1, ref dm)) return "EnumDisplaySettings failed";
        dm.dmPelsWidth = w; dm.dmPelsHeight = h; dm.dmFields = 0x80000 | 0x100000;
        int r = ChangeDisplaySettings(ref dm, 4);
        return r == 0 ? "ok" : "ChangeDisplaySettings " + r;
    }

    public static void Restore() { ChangeDisplaySettings(IntPtr.Zero, 0); }
}
'@

# The scale of what the tests draw (1.0 at 100 %): where a check looks for things that scale (a chip's padding).
$script:UiScale = 1.0
function Set-DpiScale([int]$percent) {
    $r = [DpiScale]::Set($percent)
    if ($r -ne 'ok') { $script:DpiWhy = $r; return $false }
    Start-Sleep -Seconds 3
    $script:UiScale = $percent / 100.0
    return $true
}


# Input methods (Japanese, Chinese, Korean): a keyboard layout loaded, put on a window, and opened in a native mode or closed, the way a person does with the language bar.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Ime {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr LoadKeyboardLayout(string id, uint flags);
    [DllImport("imm32.dll")] static extern bool ImmIsIME(IntPtr hkl);
    [DllImport("imm32.dll")] static extern IntPtr ImmGetDefaultIMEWnd(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    public static long Load(string id) { return LoadKeyboardLayout(id, 0).ToInt64(); }
    public static bool IsIme(long hkl) { return ImmIsIME(new IntPtr(hkl)); }
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    // The keyboard layout of the thread that owns the window (what Windows says the program types with now).
    public static long LayoutOf(IntPtr hwnd) { uint pid; uint tid = GetWindowThreadProcessId(hwnd, out pid); return GetKeyboardLayout(tid).ToInt64(); }
    public static void Activate(IntPtr hwnd, long hkl) { PostMessage(hwnd, 0x50, IntPtr.Zero, new IntPtr(hkl)); }   // WM_INPUTLANGCHANGEREQUEST
    // Open in a native mode (hiragana/hangul/chinese, full shape), or closed with the conversion mode of direct input.
    // The window of the program's thread that has the keyboard focus (a program that draws its text in a window of its own, as the packaged Notepad does, has it there, not in the
    // top-level window): the input method's state is that window's. The top-level window when the thread says none.
    [StructLayout(LayoutKind.Sequential)] struct GTI { public int cbSize; public uint flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public int cl, ct, cr, cb; }
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint tid, ref GTI g);
    public static IntPtr FocusOf(IntPtr top) {
        uint pid; uint tid = GetWindowThreadProcessId(top, out pid);
        GTI g = new GTI(); g.cbSize = Marshal.SizeOf(typeof(GTI));
        if (GetGUIThreadInfo(tid, ref g) && g.hwndFocus != IntPtr.Zero) { return g.hwndFocus; }
        return top;
    }
    public static void SetMode(IntPtr hwnd, bool native) {
        IntPtr w = ImmGetDefaultIMEWnd(FocusOf(hwnd));
        if (w == IntPtr.Zero) return;
        SendMessage(w, 0x283, new IntPtr(6), new IntPtr(native ? 1 : 0));          // WM_IME_CONTROL, IMC_SETOPENSTATUS
        SendMessage(w, 0x283, new IntPtr(2), new IntPtr(native ? 9 : 0));          // IMC_SETCONVERSIONMODE: NATIVE | FULLSHAPE, or none
    }
}
'@

# The pictures need real pixels.
[Win]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null


# ---- reporting ----------------------------------------------------------------------------------

function Say([string]$m) { Write-Host ("[{0:HH:mm:ss}] {1}" -f (Get-Date), $m) }
# Results can be held back (Begin-Held ... Drop-Held or Release-Held): a try of a check that the program itself made pointless (Windows 11 Notepad corrects a typo by itself a moment
# after the space) is dropped and made again with the next word, and what it said is not counted. Nothing is held unless a test asks for it.
$script:Held = $null
function Begin-Held { $script:Held = New-Object System.Collections.ArrayList }
function Drop-Held { $script:Held = $null }
function Release-Held {
    $h = $script:Held
    $script:Held = $null
    if ($null -eq $h) { return }
    foreach ($r in $h) {
        if ($r[0] -eq 'ok') { Ok $r[1] } elseif ($r[0] -eq 'failed') { Fail $r[1] $r[2] } else { Skip $r[1] $r[2] }
    }
}
function Ok([string]$name) { if ($null -ne $script:Held) { [void]$script:Held.Add(@('ok', $name, '')); return }; $script:Passed++; Write-Host "ok: $name" }
function Fail([string]$name, [string]$why) { if ($null -ne $script:Held) { [void]$script:Held.Add(@('failed', $name, $why)); return }; [void]$script:Failed.Add($name); Write-Host "failed: $name -- $why" }
function Skip([string]$name, [string]$why) { if ($null -ne $script:Held) { [void]$script:Held.Add(@('skipped', $name, $why)); return }; $script:Skipped++; Write-Host "skipped: $name -- $why" }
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

# Where an overlay window is (x, y, width, height), by its title, or $null.
function Overlay-Rect([string]$title) {
    foreach ($w in [Win]::Windows()) {
        $p = $w.Split('|', 4)
        if ($p[2] -eq 'GraylingOverlay' -and $p[3] -eq $title) {
            $r = New-Object Win+RECT
            if ([Win]::GetWindowRect([IntPtr][int64]$p[0], [ref]$r)) { return @($r.Left, $r.Top, ($r.Right - $r.Left), ($r.Bottom - $r.Top)) }
        }
    }
    return $null
}

# Which Notepad is it: the packaged one of Windows 11 (RichEditD2DPT, in WindowsApps) or the old one of System32 (an Edit control)? Said in the log, so that a failure says which.
function Notepad-Kind($win) {
    $path = ''
    try { $path = (Get-Process -Id $win.Pid -ErrorAction Stop).Path } catch { }
    $kind = $(if ($path -match 'WindowsApps') { 'packaged' } elseif ($path -ne '') { 'classic' } else { 'unknown' })
    return "$kind ($path)"
}

# Notepad, and its window. On Windows 11 the packaged Notepad is wanted when the computer has it, and always the same one: `notepad.exe` starts either of them (the classic one
# is what runs while the packaged one is not set up yet for the account that has just signed in, which on a fresh runner is for the first minutes). Elsewhere `notepad.exe`.
function Open-Notepad([double]$Sec = 30) {
    $match = { param($w) $w.Title -match 'Notepad$' -or $w.Class -eq 'Notepad' }
    $pk = $null
    try { $pk = Get-AppxPackage -Name 'Microsoft.WindowsNotepad' -ErrorAction SilentlyContinue | Select-Object -First 1 } catch { }
    $w = $null
    if ($pk -ne $null -and $pk.PackageFamilyName) {
        # (a window that is there already is not the one just started: Find-Window takes the first it sees, so none may be there)
        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
        try { Start-Process explorer.exe -ArgumentList ("shell:AppsFolder\" + $pk.PackageFamilyName + "!App") } catch { Say "notepad: could not start the packaged one: $($_.Exception.Message)" }
        $w = Find-Window $match 20
        if ($w -ne $null -and (Notepad-Kind $w) -notmatch '^packaged') {
            Say ("notepad: asked for the packaged one, got " + (Notepad-Kind $w))
        }
    }
    if ($w -eq $null) {
        $np = Start-Process notepad.exe -PassThru
        $w = Find-Window $match $Sec
    }
    if ($w -ne $null) { Say ("notepad: " + (Notepad-Kind $w)) }
    if ($w -ne $null -and (Notepad-Kind $w) -match '^packaged' -and -not $script:NotepadSettingsDone) {
        $changed = Set-NotepadAutocorrectOff $w
        if ($changed) {
            Start-Sleep -Milliseconds 800
            Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 1000
            try { Start-Process explorer.exe -ArgumentList ("shell:AppsFolder\" + $pk.PackageFamilyName + "!App") } catch { }
            $w = Find-Window $match 20
        }
    }
    return $w
}

# Windows that take the focus by themselves on a fresh Windows 11 computer: the installer of the Windows Subsystem for Linux (wsl.exe in a Windows Terminal window: "Press any key to
# install ...", which a test that types into the program in front then answers), the sign-in of Notepad's account (WWAHost), a terminal. Watched from another thread of this script,
# every 150 ms: a terminal in front is made small again (which gives the focus back to the window under it), and what is wanted gone is ended; what happened goes to the log.
$script:Watch = $null
function Start-Watcher {
    if ($script:Watch -ne $null) { return }
    $script:Watch = [hashtable]::Synchronized(@{ Stop = $false; Log = (New-Object System.Collections.ArrayList); Fg = ''; Seen = '' })
    $rs = [runspacefactory]::CreateRunspace()
    $rs.Open()
    $ps = [powershell]::Create()
    $ps.Runspace = $rs
    [void]$ps.AddScript({
        param($w)
        $terms = @('CASCADIA_HOSTING_WINDOW_CLASS', 'ConsoleWindowClass', 'PseudoConsoleWindow')
        $n = 0
        while (-not $w.Stop) {
            try {
                $fg = [Win]::GetForegroundWindow()
                $cls = [Win]::Class($fg)
                $key = "$cls|" + [Win]::Pid($fg)
                if ($key -ne $w.Fg) {
                    $w.Fg = $key
                    if ($w.Log.Count -lt 300) {
                        $exe = ''
                        try { $exe = (Get-Process -Id ([int][Win]::Pid($fg)) -ErrorAction Stop).ProcessName } catch { }
                        [void]$w.Log.Add("the window in front is now: class $cls, process $exe, title '$([Win]::Title($fg))'")
                    }
                }
                if ($terms -contains $cls) {
                    if ($w.Seen -ne $key) {
                        $w.Seen = $key
                        $kids = ''
                        try {
                            $all = Get-CimInstance Win32_Process -ErrorAction Stop
                            $kids = (@($all | Where-Object { $_.Name -match '^(wsl|wslhost|bash|cmd|powershell|pwsh|OpenConsole|conhost|WindowsTerminal)\.exe$' } | ForEach-Object { "$($_.Name)[$($_.ProcessId)<-$($_.ParentProcessId)]: $($_.CommandLine)" }) -join ' | ')
                        } catch { }
                        [void]$w.Log.Add("a terminal took the focus: '$([Win]::Title($fg))' (process $([Win]::Pid($fg))); processes: $kids; it is made small")
                    }
                    [void][Win]::ShowWindow($fg, 6)
                }
                $n++
                if ($n % 2 -eq 0) {
                    foreach ($p in @(Get-Process -Name 'wsl', 'wslhost', 'WWAHost' -ErrorAction SilentlyContinue)) {
                        [void]$w.Log.Add("ended: $($p.ProcessName) ($($p.Id))")
                        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
                    }
                }
            } catch { }
            Start-Sleep -Milliseconds 150
        }
    }).AddArgument($script:Watch)
    [void]$ps.BeginInvoke()
    $script:WatchPs = $ps
}
function Drain-Watcher {
    if ($script:Watch -eq $null) { return }
    $l = $script:Watch.Log
    while ($l.Count -gt 0) {
        $m = $l[0]
        try { $l.RemoveAt(0) } catch { break }
        Say "watcher: $m"
    }
}
function Stop-Watcher {
    if ($script:Watch -eq $null) { return }
    Drain-Watcher
    $script:Watch.Stop = $true
    $script:Watch = $null
}

# GitHub's Windows 11 Arm image has an agent (hosted-compute-agent) that runs `wsl.exe --update --confirm` every 30 seconds, and the console window of that takes the focus from the
# program under test each time. On a runner, wsl.exe is made to fail to start for the length of the run (an Image File Execution Options entry with a debugger that is not there),
# and put back after; nothing else uses it here. Not done anywhere else (this changes the computer).
$script:WslBlocked = $false
function Block-Wsl {
    if ($env:GITHUB_ACTIONS -ne 'true') { return }
    try {
        $k = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\wsl.exe'
        if (Test-Path $k) { Say 'wsl.exe: an entry of its own is there already; left as it is'; return }
        New-Item -Path $k -Force | Out-Null
        Set-ItemProperty -Path $k -Name Debugger -Value 'C:\gray-no-such-debugger\wsl-blocked.exe' -Type String
        $script:WslBlocked = $true
        Say 'wsl.exe: made to fail to start for this run (it opens a console window every 30 s that takes the focus)'
    } catch { Say "wsl.exe: could not be blocked: $($_.Exception.Message)" }
}
function Unblock-Wsl {
    if (-not $script:WslBlocked) { return }
    try { Remove-Item -Path 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\wsl.exe' -Recurse -Force -ErrorAction SilentlyContinue } catch { }
    $script:WslBlocked = $false
}

# The packaged Notepad corrects typos by itself a moment after the space (Settings: spell check and autocorrect), which leaves nothing for Grayling to offer in it. They are turned off
# in its Settings page through UI Automation, once (the setting is kept in its package), and what the page has is said in the log. Notepad is then started again.
$script:NotepadSettingsDone = $false
function Set-NotepadAutocorrectOff($win) {
    if ($script:NotepadSettingsDone) { return $false }
    $script:NotepadSettingsDone = $true
    $changed = $false
    try {
        $A = [System.Windows.Automation.AutomationElement]
        $root = $A::FromHandle($win.Hwnd)
        $togglePat = [System.Windows.Automation.TogglePattern]::Pattern
        $cond = New-Object System.Windows.Automation.PropertyCondition($A::IsTogglePatternAvailableProperty, $true)
        $want = { param($list) @($list | Where-Object { $_.Current.Name -match '(?i)auto-?correct|spell' }) }
        [void](Bring-To-Front $win)
        [void][Win]::Press([uint16]0x1B, $false, $false, $false)      # Esc: leaves the key tips that the Alt key of Bring-To-Front started
        Start-Sleep -Milliseconds 300
        $found = @()
        for ($try = 0; $try -lt 3 -and @(& $want $found).Count -eq 0; $try++) {
            # The gear button of the title bar opens the Settings page.
            $btn = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, 'Settings')))
            if ($btn -eq $null) {
                $bn = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition($A::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button))) | ForEach-Object { $_.Current.Name } | Where-Object { $_ -ne '' })
                Say ("notepad settings: no button called Settings; the buttons: " + ($bn -join ' | '))
            } else {
                try { $btn.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() } catch { Say "notepad settings: the Settings button could not be pressed: $($_.Exception.Message)" }
            }
            Start-Sleep -Milliseconds 2500
            $found = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond) | ForEach-Object { $_ })
        }
        Say "notepad settings: $($found.Count) switches on the page"
        foreach ($el in $found) {
            $nm = $el.Current.Name
            $tp = $el.GetCurrentPattern($togglePat)
            $st = [string]$tp.Current.ToggleState
            Say "notepad settings: switch '$nm' is $st"
            if ($nm -match '(?i)auto-?correct|spell') {
                if ($st -eq 'On') { $tp.Toggle(); $changed = $true; Say "notepad settings: '$nm' turned off" }
            }
        }
        $names = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_ } | Where-Object { $_.Current.Name -ne '' } | Select-Object -First 70 | ForEach-Object { $_.Current.Name })
        Say ("notepad settings: the page: " + ($names -join ' | '))
        Shot 'notepad-settings'
    } catch { Say "notepad settings: $($_.Exception.Message)" }
    return $changed
}

# What the packaged Notepad has in its settings (the hive in its package folder; it is read once Notepad is closed), said in the log: its spell check and autocorrect settings are among
# them, and a Notepad that corrects typos by itself is a program in which a typo is not left for Grayling to offer.
function Dump-NotepadSettings {
    try {
        $d = Join-Path $env:LOCALAPPDATA 'Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\Settings\settings.dat'
        if (-not (Test-Path $d)) { Say "notepad settings: none at $d"; return }
        Say ("notepad settings: $d, " + (Get-Item $d).Length + ' bytes')
        Start-Sleep -Milliseconds 800
        $o = & reg.exe load 'HKU\GraylingNotepad' $d 2>&1
        Say ("notepad settings: reg load: " + ($o -join ' '))
        $lines = @(& reg.exe query 'HKU\GraylingNotepad' /s 2>&1)
        foreach ($l in ($lines | Select-Object -First 150)) { if ("$l".Trim() -ne '') { Say "notepad settings: $l" } }
        [void](& reg.exe unload 'HKU\GraylingNotepad' 2>&1)
    } catch { Say "notepad settings: $($_.Exception.Message)" }
}

# A toast ("Would you like to pin Firefox to your taskbar?") over the program under test hides the text and can take the focus: the notifications are turned off for this account.
function Disable-Toasts {
    try {
        $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications'
        if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
        Set-ItemProperty -Path $k -Name ToastEnabled -Value 0 -Type DWord
        $k2 = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings'
        if (-not (Test-Path $k2)) { New-Item -Path $k2 -Force | Out-Null }
        Set-ItemProperty -Path $k2 -Name NOC_GLOBAL_SETTING_TOASTS_ENABLED -Value 0 -Type DWord
    } catch { Say "could not turn the toasts off: $($_.Exception.Message)" }
}

function Set-Theme([int]$light) {
    $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    if (-not (Test-Path $k)) { New-Item -Path $k -Force | Out-Null }
    Set-ItemProperty -Path $k -Name AppsUseLightTheme -Value $light -Type DWord
    Set-ItemProperty -Path $k -Name SystemUsesLightTheme -Value $light -Type DWord
    Start-Sleep -Milliseconds 2600   # the system reads the setting every 2 s
}

# Is the grey text on the baseline of the text before it, and as tall (x-height)? From the screen, round the rectangle the overlay placed the grey text in
# ($grey: x, y, w, h in pixels). Says what it measured; passes when the baselines and the x-heights differ by at most one pixel. Returns the numbers.
function Check-Baseline([string]$name, $grey) {
    if ($grey -eq $null -or @($grey).Count -ne 4) { Fail "${name}: the grey text is on the text's baseline" 'the overlay did not say where the grey text is'; return $null }
    # Up to three looks: the program may stop answering just as the picture is taken (Firefox as it starts), which rightly hides the grey text; the next
    # look waits for it to show again.
    for ($try = 0; $try -lt 3; $try++) {
        if ($try -gt 0) {
            Say "${name}: no letters found (black: $($parts[0]), grey: $($parts[1])); looking again once the grey text shows"
            Start-Sleep -Milliseconds 700
            # With the harness's log (not in the app's own test): until the last thing shown is grey text again, at its place now.
            if (Get-Command Pump-Log -ErrorAction SilentlyContinue) {
                $until = (Get-Date).AddSeconds(15)
                do {
                    Pump-Log
                    $s = $null
                    for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { if ($script:Events[$i].ev -eq 'show') { $s = $script:Events[$i]; break } }
                    Start-Sleep -Milliseconds 500
                } while ((Get-Date) -lt $until -and -not ($s -ne $null -and $s.shown -eq $true -and $s.grey_text -ne $null))
                Pump-Log
                for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { if ($script:Events[$i].ev -eq 'placed' -and $script:Events[$i].grey -ne $null) { $grey = $script:Events[$i].grey; break } }
            }
        }
        $gx = [int][Math]::Round([double]$grey[0]); $gy = [int][Math]::Round([double]$grey[1]); $gw = [int][Math]::Round([double]$grey[2]); $gh = [int][Math]::Round([double]$grey[3])
        $em = $gh / 1.4
        $x0 = [int]($gx - 3 * $em); $y0 = [int]($gy - $gh); $w = [int](3 * $em + $gw + 8); $h = [int](3 * $gh)
        try {
            $v = [System.Windows.Forms.SystemInformation]::VirtualScreen
            $x0 = [Math]::Max($x0, $v.Left); $y0 = [Math]::Max($y0, $v.Top)
            $w = [Math]::Min($w, $v.Right - $x0); $h = [Math]::Min($h, $v.Bottom - $y0)
            $bmp = New-Object System.Drawing.Bitmap($w, $h)
            $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x0, $y0, 0, 0, $bmp.Size); $g.Dispose()
            $res = [Ink]::Measure($bmp, $x0, $y0, $gx, $gy, $gw, $gh, $em)
            $script:Shots++
            $big = New-Object System.Drawing.Bitmap(($w * 4), ($h * 4)); $g2 = [System.Drawing.Graphics]::FromImage($big)
            $g2.InterpolationMode = 'NearestNeighbor'; $g2.DrawImage($bmp, 0, 0, ($w * 4), ($h * 4)); $g2.Dispose()
            $big.Save((Join-Path $Out ("{0:00}-{1}-baseline.png" -f $script:Shots, ($name -replace '[^A-Za-z0-9]+', '-'))), [System.Drawing.Imaging.ImageFormat]::Png)
            $big.Dispose(); $bmp.Dispose()
        } catch { Fail "${name}: the grey text is on the text's baseline" ("could not measure: " + $_.Exception.Message); return $null }
        $parts = $res.Split(';')
        if ($parts[0] -ne 'none' -and $parts[1] -ne 'none') { break }
    }
    if ($parts[0] -eq 'none' -or $parts[1] -eq 'none') { Fail "${name}: the grey text is on the text's baseline" "no letters found to measure (black: $($parts[0]), grey: $($parts[1]))"; return $null }
    $b = $parts[0].Split(',') | ForEach-Object { [int]$_ }; $gr = $parts[1].Split(',') | ForEach-Object { [int]$_ }
    $dy = $gr[0] - $b[0]; $bx = $b[0] - $b[1] + 1; $gxh = $gr[0] - $gr[1] + 1; $dx = $gxh - $bx
    Say ("${name}: baseline black {0} grey {1} (grey {2:+0;-0;0} px); x-height black {3} grey {4} (grey {5:+0;-0;0} px); grey text size {6}" -f $b[0], $gr[0], $dy, $bx, $gxh, $dx, $gh)
    Check "${name}: the grey text's baseline is the typed text's (within 1 px)" ([Math]::Abs($dy) -le 1) ("grey is $dy px from the baseline of the typed letters")
    Check "${name}: the grey text is as tall as the typed text (x-height within 1 px)" ([Math]::Abs($dx) -le 1) ("x-height black $bx, grey $gxh")
    return @{ Dy = $dy; Dx = $dx }
}

# Is the dotted line under a word typed wrong below the letters' baseline (not through their feet), with dots that are all the same? From the screen, round the
# rectangle the overlay placed the line in ($marks: x, y, w, h).
function Check-Dots([string]$name, $marks) {
    $d = $null; $base = -1; $why = 'the overlay did not say where the line is'
    # Up to three looks: the picture may be taken while the overlay is being laid again (a word was just typed); each look takes the rectangle placed last.
    for ($try = 0; $try -lt 3; $try++) {
        if ($try -gt 0) {
            Start-Sleep -Milliseconds 500
            if (Get-Command Pump-Log -ErrorAction SilentlyContinue) {
                Pump-Log
                for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { if ($script:Events[$i].ev -eq 'placed' -and $script:Events[$i].marks -ne $null) { $marks = $script:Events[$i].marks; break } }
            }
        }
        if ($marks -eq $null -or @($marks).Count -ne 4) { continue }
        $mx = [int][Math]::Round([double]$marks[0]); $my = [int][Math]::Round([double]$marks[1]); $mw = [int][Math]::Round([double]$marks[2]); $mh = [int][Math]::Round([double]$marks[3])
        try {
            $v = [System.Windows.Forms.SystemInformation]::VirtualScreen
            $x0 = [Math]::Max($mx - 4, $v.Left); $y0 = [Math]::Max($my - 40, $v.Top)
            $w = [Math]::Min($mw + 8, $v.Right - $x0); $h = [Math]::Min($mh + 48, $v.Bottom - $y0)
            $bmp = New-Object System.Drawing.Bitmap($w, $h)
            $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x0, $y0, 0, 0, $bmp.Size); $g.Dispose()
            $dots = [Ink]::Dots($bmp, $x0, $y0, $mx, $my, $mw, $mh)
            if ($dots -eq 'none') { $why = 'no amber dots on the screen'; $bmp.Dispose(); continue }
            $d = @($dots.Split(',') | ForEach-Object { [int]$_ })
            # the letters' bottom: the first half of the word, in the rows just above the dots
            $base = [Ink]::Baseline($bmp, $x0, $y0, $mx, $mx + [int]($mw * 0.45), $d[0] - 12, $d[0] - 1)
            $script:Shots++
            $big = New-Object System.Drawing.Bitmap(($w * 4), ($h * 4)); $g2 = [System.Drawing.Graphics]::FromImage($big)
            $g2.InterpolationMode = 'NearestNeighbor'; $g2.DrawImage($bmp, 0, 0, ($w * 4), ($h * 4)); $g2.Dispose()
            $big.Save((Join-Path $Out ("{0:00}-{1}-dots.png" -f $script:Shots, ($name -replace '[^A-Za-z0-9]+', '-'))), [System.Drawing.Imaging.ImageFormat]::Png)
            $big.Dispose(); $bmp.Dispose()
        } catch { $why = "could not measure: " + $_.Exception.Message; continue }
        if ($base -ge 0 -and $d[0] -gt $base -and $d[0] - $base -le 6 -and $d[2] -eq $d[3] -and $d[4] -eq $d[5] -and $d[6] -ge 3) { break }
    }
    if ($d -eq $null) { Fail "${name}: the dotted line is below the letters" $why; return }
    Say ("${name}: dots rows {0}-{1}, dot {2}-{3} px, gap {4}-{5} px, {6} dots; the letters' bottom row {7}" -f $d[0], $d[1], $d[2], $d[3], $d[4], $d[5], $d[6], $base)
    Check "${name}: the dotted line is below the letters (not through their feet)" ($base -ge 0 -and $d[0] -gt $base) ("first dot row $($d[0]), the letters' bottom row $base")
    Check "${name}: and close to them (within the line's descent)" ($base -ge 0 -and $d[0] - $base -le 6) ("first dot row $($d[0]), the letters' bottom row $base")
    Check "${name}: the dots are all the same, a dot's size apart" (($d[2] -eq $d[3]) -and ($d[4] -eq $d[5]) -and $d[6] -ge 3) ("dots $($d[2])-$($d[3]) px, gaps $($d[4])-$($d[5]) px, $($d[6]) dots")
}

# Do the letters of a chip's word that changed stand out from the ones that did not ("definitely": "i" in the full colour and semibold, the rest muted)?
# From the screen, in the middle of the chip placed at $chip (x, y, w, h), 100 % scale: the first letters (unchanged) must be clearly weaker than the strongest.
function Check-ChipLetters([string]$name, $chip) {
    if ($chip -eq $null -or @($chip).Count -ne 4) { return }
    $cx = [int][Math]::Round([double]$chip[0]); $cy = [int][Math]::Round([double]$chip[1]); $cw = [int][Math]::Round([double]$chip[2]); $ch = [int][Math]::Round([double]$chip[3])
    try {
        $v = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $x0 = [Math]::Max($cx, $v.Left); $y0 = [Math]::Max($cy, $v.Top); $w = [Math]::Min($cw, $v.Right - $x0); $h = [Math]::Min($ch, $v.Bottom - $y0)
        $bmp = New-Object System.Drawing.Bitmap($w, $h)
        $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x0, $y0, 0, 0, $bmp.Size); $g.Dispose()
        $mid = $cy + [int]($ch / 2)
        # the word: after the bar and the padding, before the key cap (about 52 px with its gap and padding)
        $k = $script:UiScale
        $res = [Ink]::Contrast($bmp, $x0, $y0, $cx + [int](24 * $k), $cx + $cw - [int](62 * $k), $mid - [int](8 * $k), $mid + [int](8 * $k))
        $script:Shots++
        $big = New-Object System.Drawing.Bitmap(($w * 4), ($h * 4)); $g2 = [System.Drawing.Graphics]::FromImage($big)
        $g2.InterpolationMode = 'NearestNeighbor'; $g2.DrawImage($bmp, 0, 0, ($w * 4), ($h * 4)); $g2.Dispose()
        $big.Save((Join-Path $Out ("{0:00}-{1}-chipletters.png" -f $script:Shots, ($name -replace '[^A-Za-z0-9]+', '-'))), [System.Drawing.Imaging.ImageFormat]::Png)
        $big.Dispose(); $bmp.Dispose()
    } catch { Fail "${name}: the changed letters of the chip stand out" ("could not measure: " + $_.Exception.Message); return }
    if ($res -eq 'none') { Fail "${name}: the changed letters of the chip stand out" 'no letters found to measure'; return }
    $p = $res.Split(',') | ForEach-Object { [int]$_ }
    Say ("${name}: the chip's letters: strength of the first (unchanged) ones $($p[0]), of the strongest $($p[1])")
    Check "${name}: the changed letters of the chip stand out (the unchanged ones are muted)" ($p[1] -ge $p[0] * 1.12) ("first letters $($p[0]), strongest $($p[1])")
}
