# What the installer's hooks (hooks.nsh) run before they replace or remove the program: it is written out by the hooks (`make-hooks.py` makes hooks.nsh from this file).
# The first line of the file it is written to sets $d, the install folder. Quietly: the app is asked to quit (when it runs), the engine host to stop; then, up to 10 s, until
# both programs can be opened for writing; and only then are processes ended, and only those whose image is in the folder (never by name alone:
# Hydor may run a copy of its own).
$ErrorActionPreference = 'SilentlyContinue'
$d = $d.TrimEnd('\')
$app = Join-Path $d 'grayling-desktop.exe'
$engine = Join-Path $d 'grayling.exe'
function InFolder { Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($d + '\', [StringComparison]::OrdinalIgnoreCase) -and $_.ProcessId -ne $PID } }
if ((InFolder | Where-Object { $_.Name -eq 'grayling-desktop.exe' })) {
    $p = Start-Process $app -ArgumentList '--quit' -PassThru -WindowStyle Hidden
    [void]$p.WaitForExit(5000)
}
if (Test-Path $engine) {
    $p = Start-Process $engine -ArgumentList 'stop' -PassThru -WindowStyle Hidden
    [void]$p.WaitForExit(5000)
}
function Free {
    foreach ($f in $app, $engine) {
        if (Test-Path $f) { try { $s = [IO.File]::Open($f, 'Open', 'Write', 'None'); $s.Close() } catch { return $false } }
    }
    return $true
}
$t = [Diagnostics.Stopwatch]::StartNew()
while (-not (Free) -and $t.Elapsed.TotalSeconds -lt 10) { Start-Sleep -Milliseconds 250 }
if (-not (Free)) {
    InFolder | Where-Object { $_.Name -ne 'uninstall.exe' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
    Start-Sleep -Seconds 1
}
