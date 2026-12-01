<#
.SYNOPSIS
  What Microsoft Edge's text prediction (the grey text in a text area, Tab takes it) shows after each letter of the texts.

.DESCRIPTION
  A local page with a textarea. Each text is typed letter by letter with SendInput (real key events, Edge in front). Before each letter
  (n characters typed) the script waits up to -WaitMs for the grey text, presses Tab (the page prevents Tab's default, so that the focus stays),
  and reads the textarea's value, which the page puts in the window's title: what was added is what Edge showed (nothing added: nothing shown).
  The text is then put back with Ctrl+Z (until the value is what it was) and the next letter is typed.

  -Mode probe   the records (the default)
  -Mode plain   typed without Tab; after -WaitMs a picture of the textarea at each place (the check that probing leaves the prediction as it is)
  -Poll single  one Tab after the whole wait (the default);  repeat: a Tab every 150 ms until something is added or the wait is over
#>
param(
    [Parameter(Mandatory)][string]$Texts,
    [Parameter(Mandatory)][string]$Out,
    [string]$Lang = 'en',
    [string]$Ids = '',
    [string]$Shard = '0/1',
    [int]$Limit = 0,
    [int]$WaitMs = 1000,
    [ValidateSet('probe', 'plain')][string]$Mode = 'plain',
    [ValidateSet('single', 'repeat')][string]$Poll = 'single',
    [string]$Records = '',
    [switch]$Offline
)
. (Join-Path $PSScriptRoot 'common.ps1')

$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'msedge.exe is not installed' }
$edgeVersion = (Get-Item $edge).VersionInfo.ProductVersion
Say "Edge $edgeVersion; Windows $(Windows-Version); mode $Mode, poll $Poll, wait $WaitMs ms"

# No policy of ours on Edge (tools/e2e/windows.ps1 turns the prediction off by policy: not here).
Remove-Item 'HKLM:\SOFTWARE\Policies\Microsoft\Edge' -Recurse -ErrorAction SilentlyContinue
Get-Process msedge -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Clear-Desktop $true

$page = Join-Path $Out 'page.html'
@'
<!doctype html><meta charset="utf-8"><title>T||E</title>
<style>html,body{margin:0;background:#fff}textarea{position:absolute;left:16px;top:16px;width:860px;height:140px;box-sizing:border-box;padding:8px;font:22px "Segoe UI",sans-serif;color:#000;background:#fff}</style>
<textarea id="ta"></textarea>
<script>
var ta=document.getElementById('ta');
function upd(){document.title='T|'+ta.value.replace(/ /g,'_').replace(/\n/g,'\\n')+'|E'}
ta.addEventListener('input',upd);
ta.addEventListener('keydown',function(e){if(e.key==='Tab')e.preventDefault()});
ta.focus();upd();
</script>
'@ | Set-Content -Path $page -Encoding UTF8
$url = 'file:///' + ($page -replace '\\', '/')
$profile = Join-Path $Out 'edge-profile'
$edgeArgs = @("--app=$url", "--user-data-dir=`"$profile`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,330', '--window-position=40,40')
$ep = Start-Process $edge -ArgumentList $edgeArgs -PassThru
$win = Find-Window { param($w) $w.Class -eq 'Chrome_WidgetWin_1' -and $w.Title -like 'T|*' } 60
if ($win -eq $null) { Save-Log 'windows.txt' ((List-Windows) -join "`n"); throw 'the test page did not open' }
$hwnd = $win.Hwnd
Say "page window: $($win.Title) pid $($win.Pid)"

function Get-Val {
    $t = [Win]::Title($hwnd)
    if (-not $t.StartsWith('T|')) { return $null }
    $i = $t.LastIndexOf('|E')   # (the text between can start with an E)
    if ($i -lt 2) { return $null }
    return $t.Substring(2, $i - 2).Replace('_', ' ').Replace('\n', "`n")
}
function Wait-Val([string]$want, [int]$ms = 1500) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalMilliseconds -lt $ms) { if ((Get-Val) -ceq $want) { return $true }; Start-Sleep -Milliseconds 8 }
    return ((Get-Val) -ceq $want)
}
function Focus-Page {
    [void](Bring-To-Front $win)
    Click-In $win 0.5 0.3
}
function Tab-Key { [void][Win]::Press([uint16]0x09, $false, $false, $false) }
function Undo-Key { [void][Win]::Press([uint16]0x5A, $true, $false, $false) }

# Edge's settings that bear on the grey text, as they stand after the first start (the profile's Preferences).
function Dump-Prefs {
    Start-Sleep -Seconds 2
    $f = Join-Path $profile 'Default\Preferences'
    if (Test-Path $f) {
        $raw = [System.IO.File]::ReadAllText($f)
        $m = [regex]::Matches($raw, '"[^"]*(?:redict|ditor|riting|pellcheck|utocorrect)[^"]*"\s*:\s*(?:\{[^{}]{0,300}\}|[^,}]{0,80})')
        Save-Log 'edge-prefs.txt' (($m | ForEach-Object { $_.Value }) -join "`n")
    }
}

if (-not $Records) { $Records = if ($Mode -eq 'plain') { 'manifest.jsonl' } else { 'records.jsonl' } }
$recPath = Join-Path $Out $Records
Remove-Item $recPath -ErrorAction SilentlyContinue
New-Item -ItemType File -Force -Path $recPath | Out-Null
$items = Read-Texts $Texts $Lang $Shard $Limit
if ($Ids) { $want = $Ids.Split(','); $items = @($items | Where-Object { $want -contains $_.id }) }
Say "$($items.Count) texts ($Lang, shard $Shard)"
Focus-Page
$t0all = Get-Date; $states = 0; $errors = 0; $fallbacks = 0; $shown = 0

function Type-Text($t, [int]$attempt) {
    $text = [string]$t.text
    $buf = New-Object System.Text.StringBuilder
    # an empty box
    if ((Get-Val) -cne '') {
        [void][Win]::Press([uint16]0x41, $true, $false, $false); Start-Sleep -Milliseconds 40
        [void][Win]::Press([uint16]0x2E, $false, $false, $true); Start-Sleep -Milliseconds 40
        if (-not (Wait-Val '' 2000)) { return @{ error = 'the box could not be emptied' } }
    }
    for ($n = 0; $n -lt $text.Length; $n++) {
        $prefix = $text.Substring(0, $n)
        if ($Mode -eq 'probe') {
            $added = ''; $odd = ''
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $seen = -1
            if ($Poll -eq 'single') {
                Start-Sleep -Milliseconds $WaitMs
                Tab-Key
                $until = $sw.ElapsedMilliseconds + 400
                while ($sw.ElapsedMilliseconds -lt $until) { Start-Sleep -Milliseconds 40; $v = Get-Val; if ($v -cne $prefix) { Start-Sleep -Milliseconds 80; break } }
            } else {
                while ($true) {
                    Tab-Key
                    Start-Sleep -Milliseconds 100
                    $v = Get-Val
                    if ($v -cne $prefix) { Start-Sleep -Milliseconds 80; break }
                    if ($sw.ElapsedMilliseconds -ge $WaitMs) { break }
                    Start-Sleep -Milliseconds 50
                }
            }
            $v = Get-Val
            if ($v -cne $prefix) {
                $seen = [int]$sw.ElapsedMilliseconds
                if ($v -ne $null -and $v.StartsWith($prefix, [StringComparison]::Ordinal)) { $added = $v.Substring($prefix.Length) }
                else { Say "$($t.id) n=${n}: the box held '$v' after Tab"; $odd = [string]$v }
                # put it back
                $ok = $false
                for ($u = 0; $u -lt 8; $u++) { Undo-Key; Start-Sleep -Milliseconds 100; if (Wait-Val $prefix 300) { $ok = $true; break } }
                if (-not $ok) {
                    $script:fallbacks++
                    [void][Win]::Press([uint16]0x41, $true, $false, $false); Start-Sleep -Milliseconds 40
                    [void][Win]::Press([uint16]0x2E, $false, $false, $true); Start-Sleep -Milliseconds 100
                    foreach ($ch in $prefix.ToCharArray()) { Type-Char ($ch); Start-Sleep -Milliseconds 15 }
                    if (-not (Wait-Val $prefix 2000)) { return @{ error = "could not put the text back at n=${n}" } }
                }
            }
            $m = [regex]::Match($prefix, "[\p{L}\p{M}\p{N}]+(?:'[\p{L}\p{M}\p{N}]+)*'?$")
            $partial = if ($m.Success) { $m.Value } else { '' }
            $s = if ($added.Length -gt 0 -and $added.Trim().Length -gt 0) { J-List @(($partial + $added).TrimEnd()) } else { '[]' }
            if ($added.Trim().Length -gt 0) { $script:shown++ }
            [void]$buf.Append(('{{"id":{0},"n":{1},"s":{2},"added":{3},"ms":{4}{5}}}' -f (J $t.id), $n, $s, (J $added), $seen, $(if ($odd) { ',"odd":' + (J $odd) } else { '' })) + "`n")
            $script:states++
        } else {
            # not probed: the text is typed as a person types it, and the box is photographed one wait after each key
            Start-Sleep -Milliseconds $WaitMs
            $pf = '{0:000}_{1:000}.png' -f $script:ti, $n
            Shot-Box (Join-Path $boxes $pf)
            [void]$buf.Append(('{{"id":{0},"n":{1},"f":{2}}}' -f (J $t.id), $n, (J $pf)) + "`n")
            $script:states++
        }
        Type-Char ($text[$n])
        if (-not (Wait-Val ($text.Substring(0, $n + 1)) 1500)) { $gv = [string](Get-Val); return @{ error = "typed differently at n=${n}: '$gv' code points " + ((@($gv.ToCharArray()) | ForEach-Object { '{0:X4}' -f [int]$_ }) -join ' ') + " expected " + ((@($text.Substring(0, $n + 1).ToCharArray()) | ForEach-Object { '{0:X4}' -f [int]$_ }) -join ' ') + " title '" + [Win]::Title($hwnd) + "'" } }
    }
    return @{ records = $buf.ToString() }
}

function Shot-Box([string]$name) {   # the box in the window, as a picture at $name
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($hwnd, [ref]$r)
    $x = $r.Left + 8; $y = $r.Top + 30; $w = ($r.Right - $r.Left) - 16; $h = 190
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $g.Dispose()
    $bmp.Save($name, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

$boxes = Join-Path $Out 'boxes'
New-Item -ItemType Directory -Force -Path $boxes | Out-Null
$script:ti = 0
$k = 0
foreach ($t in $items) {
    $k++; $script:ti = $k
    $res = $null
    for ($a = 0; $a -lt 2; $a++) {
        $res = Type-Text $t $a
        if ($res.records -ne $null) { break }
        Say "$($t.id): $($res.error) (attempt $($a + 1))"
        [void](Bring-To-Front $win)
    }
    if ($res.records -ne $null) { Append-Text $recPath $res.records }
    else { $errors++; Append-Text $recPath (('{{"id":{0},"error":{1}}}' -f (J $t.id), (J $res.error)) + "`n") }
    if ($k % 5 -eq 0 -or $k -eq $items.Count) { Say ("{0}/{1} texts, {2} states, {3} with grey text, {4:0} s" -f $k, $items.Count, $states, $shown, ((Get-Date) - $t0all).TotalSeconds) }
}
Dump-Prefs
Shot 'edge-end'
$meta = @{
    edge = $edgeVersion; windows = (Windows-Version); runner = $env:ImageOS + ' ' + $env:ImageVersion; mode = $Mode; poll = $Poll; wait_ms = $WaitMs
    texts = $items.Count; errors = $errors; states = $states; with_prediction = $shown; restore_fallbacks = $fallbacks; seconds = [int]((Get-Date) - $t0all).TotalSeconds
}
Save-Log 'meta.json' ($meta | ConvertTo-Json)
Get-Process msedge -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
