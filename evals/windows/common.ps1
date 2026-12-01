# Shared by edge.ps1, hwkb.ps1 and diag.ps1: the texts, the records, the key helpers of tools/e2e/win-lib.ps1.
# Dot-sourced after the caller has defined $Out (a folder).

$ErrorActionPreference = 'Stop'
$script:Utf8 = New-Object System.Text.UTF8Encoding($false)
$Patience = 1.0
$script:Passed = 0; $script:Skipped = 0; $script:Shots = 0
$script:Failed = New-Object System.Collections.ArrayList
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
. (Join-Path $PSScriptRoot '..\..\tools\e2e\win-lib.ps1')

# A JSON string; everything outside printable ASCII as \uXXXX.
function J([string]$s) {
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.Append('"')
    foreach ($c in $s.ToCharArray()) {
        $i = [int]$c
        if ($i -eq 34) { [void]$sb.Append('\"') }
        elseif ($i -eq 92) { [void]$sb.Append('\\') }
        elseif ($i -lt 32 -or $i -gt 126) { [void]$sb.Append(('\u{0:x4}' -f $i)) }
        else { [void]$sb.Append($c) }
    }
    [void]$sb.Append('"')
    return $sb.ToString()
}
function J-List($items) { return '[' + ((@($items) | ForEach-Object { J ([string]$_) }) -join ',') + ']' }

function Append-Text([string]$path, [string]$s) { [System.IO.File]::AppendAllText($path, $s, $script:Utf8) }

# The texts of a language, this shard's (the k-th of the language's texts with k mod n = i), at most $limit.
function Read-Texts([string]$path, [string]$lang, [string]$shard = '0/1', [int]$limit = 0) {
    $sh = $shard.Split('/'); $si = [int]$sh[0]; $sn = [int]$sh[1]
    $all = @()
    foreach ($line in [System.IO.File]::ReadLines($path, $script:Utf8)) {
        if ($line.Trim().Length -eq 0) { continue }
        $j = $line | ConvertFrom-Json
        if ($lang -eq '*' -or $j.lang -eq $lang -or $j.lang.StartsWith($lang + '-')) { $all += $j }
    }
    $mine = @()
    for ($k = 0; $k -lt $all.Count; $k++) { if ($k % $sn -eq $si) { $mine += $all[$k] } }
    if ($limit -gt 0 -and $mine.Count -gt $limit) { $mine = $mine[0..($limit - 1)] }
    return ,$mine
}

function Windows-Version {
    $k = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    return "$($k.ProductName) $($k.DisplayVersion) build $($k.CurrentBuild).$($k.UBR) ($($env:PROCESSOR_ARCHITECTURE))"
}

function Process-Name([int]$procId) { try { return (Get-Process -Id $procId -ErrorAction Stop).ProcessName } catch { return "pid$procId" } }

# The UI Automation tree under an element, as text.
function Dump-Uia($el, [int]$depth, [int]$max, $sb, [string]$indent = '') {
    try {
        $c = $el.Current
        [void]$sb.AppendLine("$indent[$($c.ControlType.ProgrammaticName -replace 'ControlType\.','')] name='$($c.Name)' class='$($c.ClassName)' id='$($c.AutomationId)' pid=$($c.ProcessId) rect=$($c.BoundingRectangle) off=$($c.IsOffscreen)")
    } catch { return }
    if ($depth -ge $max) { return }
    try {
        $kids = $el.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($k in $kids) { Dump-Uia $k ($depth + 1) $max $sb "$indent  " }
    } catch { }
}

# The visible top-level windows, as "process class 'title'" lines.
function List-Windows {
    $l = @()
    foreach ($w in [Win]::Windows()) {
        $p = $w.Split('|', 4)
        $l += ("{0} class={1} title='{2}'" -f (Process-Name ([int]$p[1])), $p[2], $p[3])
    }
    return $l
}

function Save-Log([string]$name, $text) { [System.IO.File]::WriteAllText((Join-Path $Out $name), [string]$text, $script:Utf8) }

# Every top-level window, visible or not, with its process, class, rectangle and extended style.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class AllWin {
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] static extern int GetWindowLong(IntPtr h, int i);
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc p, IntPtr l);
    public static List<string> Children(long top) {
        List<string> l = new List<string>();
        EnumChildWindows(new IntPtr(top), delegate (IntPtr h, IntPtr p) {
            StringBuilder t = new StringBuilder(256), c = new StringBuilder(256);
            GetWindowText(h, t, 256); GetClassName(h, c, 256);
            RECT r; GetWindowRect(h, out r);
            l.Add(c + "|" + (IsWindowVisible(h) ? "vis" : "hid") + "|" + r.L + "," + r.T + "," + (r.R - r.L) + "x" + (r.B - r.T) + "|" + t);
            return true;
        }, IntPtr.Zero);
        return l;
    }
    public static List<string> List() {
        List<string> l = new List<string>();
        EnumWindows(delegate (IntPtr h, IntPtr p) {
            StringBuilder t = new StringBuilder(256), c = new StringBuilder(256);
            GetWindowText(h, t, 256); GetClassName(h, c, 256);
            uint pid; GetWindowThreadProcessId(h, out pid);
            RECT r; GetWindowRect(h, out r);
            l.Add(pid + "|" + c + "|" + (IsWindowVisible(h) ? "vis" : "hid") + "|" + r.L + "," + r.T + "," + (r.R - r.L) + "x" + (r.B - r.T) + "|ex=" + GetWindowLong(h, -20).ToString("x") + "|" + t);
            return true;
        }, IntPtr.Zero);
        return l;
    }
}
'@
function List-AllWindows {
    $l = @()
    foreach ($w in [AllWin]::List()) { $p = $w.Split('|', 2); $l += ("{0} {1}" -f (Process-Name ([int]$p[0])), $p[1]) }
    return $l
}

# A character typed as a key where the layout has one, else as a Unicode packet. (win-lib.ps1's TypeChar passes the character to VkKeyScan as ANSI,
# so Greek, Polish and Turkish letters turned into '?' or the nearest Latin letter: this one asks VkKeyScanW.)
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class Typer {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern short VkKeyScanW(char c);
}
'@
function Type-Char([char]$c) {
    $s = [int][Typer]::VkKeyScanW($c)
    if ($s -eq -1 -or ($s -band 0x600) -ne 0) { [void][Win]::SendUnicode([string]$c); return }
    [void][Win]::Press([uint16]($s -band 0xff), $false, (($s -band 0x100) -ne 0), $false)
}
