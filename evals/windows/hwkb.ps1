<#
.SYNOPSIS
  Windows' suggestions for a hardware keyboard ("Show text suggestions when typing on the physical keyboard"): what its suggestion strip shows.

.DESCRIPTION
  The strip is drawn by the text input host (TextInputHost, "Windows Input Experience") as a picture: its window has no UI Automation children. So
  each text is typed into Notepad letter by letter with SendInput, and at each place (n characters typed, after -WaitMs) a picture is taken of the
  band of the editor above the line being typed (where the strip is drawn). Windows' own OCR (predict.exe strips) reads the words in the pictures,
  and merge.py makes the candidates of them (left to right, as shown).

  -Diag   layout checks: what the windows are, the strip at a few zoom levels, other text boxes (to see where the strip comes up)
  (default) the run: writes -Out\shots\*.png and -Out\manifest.jsonl
#>
param(
    [Parameter(Mandatory)][string]$Out,
    [string]$Texts,
    [string]$Lang = 'en',
    [string]$Ids = '',
    [string]$Shard = '0/1',
    [int]$Limit = 0,
    [int]$WaitMs = 700,
    [int]$ZoomOut = 3,
    [int]$Enters = 12,
    [int]$BandH = 150,
    [int]$KeepEvery = 0,
    [switch]$Diag,
    [string]$Exe = '',
    [switch]$AutoSpace
)
. (Join-Path $PSScriptRoot 'common.ps1')
$ErrorActionPreference = 'Continue'

function Set-Dword([string]$path, [string]$name, [int]$v) {
    if (-not (Test-Path $path)) { New-Item -Path $path -Force | Out-Null }
    Set-ItemProperty -Path $path -Name $name -Value $v -Type DWord
}
# The settings of Settings > Time & language > Typing (physical keyboard), and what is learnt turned off.
function Set-Input([int]$suggest = 1) {
    $k = 'HKCU:\Software\Microsoft\Input\Settings'
    Set-Dword $k 'EnableHwkbTextPrediction' $suggest
    Set-Dword $k 'EnableHwkbAutocorrection' 0
    Set-Dword $k 'EnableHwkbSpellchecking' 0
    Set-Dword $k 'EnableAutocorrection' 0
    Set-Dword $k 'EnableSpellchecking' 0
    Set-Dword $k 'EnableDoubleTapSpace' 0
    Set-Dword $k 'EnableAutoShiftEngage' 0
    Set-Dword $k 'EnableTextPrediction' $suggest
    Set-Dword $k 'MultilingualEnabled' 0
    Set-Dword $k 'InsightsEnabled' 0
    Set-Dword $k 'EnableKeyAudioFeedback' 0
    Set-Dword 'HKCU:\Software\Microsoft\InputPersonalization' 'RestrictImplicitTextCollection' 1
    Set-Dword 'HKCU:\Software\Microsoft\InputPersonalization' 'RestrictImplicitInkCollection' 1
    Set-Dword 'HKCU:\Software\Microsoft\Personalization\Settings' 'AcceptedPrivacyPolicy' 0
    Set-Dword 'HKCU:\Software\Microsoft\InputPersonalization\TrainedDataStore' 'HarvestContacts' 0
    try { Set-Dword 'HKLM:\SOFTWARE\Policies\Microsoft\InputPersonalization' 'AllowInputPersonalization' 0 } catch { }
}
function Kill-Strays { Get-Process wsl, OneDriveSetup -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }

Kill-Strays
Clear-Desktop $true
Set-Input 1
Get-Process TextInputHost -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
Save-Log 'input-settings.txt' ((Get-ItemProperty 'HKCU:\Software\Microsoft\Input\Settings' | Out-String))
$tih = @(Get-Process TextInputHost -ErrorAction SilentlyContinue | ForEach-Object { "$($_.ProcessName) $($_.Id) $($_.Path)" })
$tihFiles = @(Get-ChildItem "$env:SystemRoot\SystemApps" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'TextInput|InputApp' } | ForEach-Object { $_.FullName })
Save-Log 'text-input-host.txt' ("processes: " + ($tih -join '; ') + "`nSystemApps: " + ($tihFiles -join '; '))

# ---- Notepad ----------------------------------------------------------------------------------

function Start-Notepad {
    $p = Start-Process notepad.exe -PassThru
    $w = Find-Window { param($x) $x.Class -eq 'Notepad' } 30
    return $w
}
function Edit-Rect($win) {
    foreach ($c in [AllWin]::Children([int64]$win.Hwnd)) {
        $q = $c.Split('|', 4)
        if ($q[0] -in @('Edit', 'RichEditD2DPT', 'RICHEDIT50W') -and $q[1] -eq 'vis') {
            $m = [regex]::Match($q[2], '(-?\d+),(-?\d+),(\d+)x(\d+)')
            return @([int]$m.Groups[1].Value, [int]$m.Groups[2].Value, [int]$m.Groups[3].Value, [int]$m.Groups[4].Value)
        }
    }
    return $null
}
function Dismiss-Banner($win) {
    foreach ($c in [AllWin]::Children([int64]$win.Hwnd)) {
        $q = $c.Split('|', 4)
        if ($q[0] -eq 'Button' -and $q[3] -eq 'Dismiss' -and $q[1] -eq 'vis') {
            $m = [regex]::Match($q[2], '(-?\d+),(-?\d+),(\d+)x(\d+)')
            [Win]::Click([int]$m.Groups[1].Value + [int]([int]$m.Groups[3].Value / 2), [int]$m.Groups[2].Value + [int]([int]$m.Groups[4].Value / 2))
            Start-Sleep -Milliseconds 500
            return $true
        }
    }
    return $false
}
function Prepare-Notepad($win, [int]$zoomOut) {
    [void](Bring-To-Front $win)
    [void][Win]::ShowWindow($win.Hwnd, 3)   # maximised
    Start-Sleep -Milliseconds 800
    [void](Bring-To-Front $win)
    [void](Dismiss-Banner $win)
    $r = Edit-Rect $win
    if ($r) { [Win]::Click($r[0] + 200, $r[1] + 200) }
    Start-Sleep -Milliseconds 300
    for ($i = 0; $i -lt $zoomOut; $i++) { [void][Win]::Press([uint16]0xBD, $true, $false, $false); Start-Sleep -Milliseconds 150 }   # Ctrl and -
    Start-Sleep -Milliseconds 500
}
function Clear-Box([int]$enters) {
    [void][Win]::Press([uint16]0x41, $true, $false, $false); Start-Sleep -Milliseconds 60
    [void][Win]::Press([uint16]0x2E, $false, $false, $true); Start-Sleep -Milliseconds 150
    for ($i = 0; $i -lt $enters; $i++) { [void][Win]::Press([uint16]0x0D, $false, $false, $false); Start-Sleep -Milliseconds 25 }
}
function Shot-Rect([string]$path, [int]$x, [int]$y, [int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $g.Dispose()
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

$w = Start-Notepad
if ($w -eq $null) { Save-Log 'windows.txt' ((List-Windows) -join "`n"); throw 'Notepad did not open' }
Say "Notepad: class $($w.Class) pid $($w.Pid); Windows $(Windows-Version)"

# ---- diagnostics ------------------------------------------------------------------------------
if ($Diag) {
    $sb = New-Object System.Text.StringBuilder
    foreach ($zoom in @(0, 3, 6)) {
        Prepare-Notepad $w $zoom
        Clear-Box 12
        foreach ($ch in 'I am going to the sto'.ToCharArray()) { Type-Char ($ch); Start-Sleep -Milliseconds 25 }
        Start-Sleep -Milliseconds 1200
        $er = Edit-Rect $w
        [void]$sb.AppendLine("zoom-out steps ${zoom}: edit rect $($er -join ',')")
        [void]$sb.AppendLine('  windows: ' + ((List-AllWindows | Where-Object { $_ -match 'TextInputHost|CoreWindow' }) -join ' ;; '))
        Shot "layout-zoom$zoom"
        # Windows' own OCR of the band
        if ($er) { Shot-Rect (Join-Path $Out "band-zoom$zoom.png") $er[0] $er[1] $er[2] ([Math]::Min($BandH + 60, $er[3])) }
        # more typing at the end of the line, to see wrapping and the strip's place
        foreach ($ch in ' and then it is a very long line that goes on and on and on and on and on and on for quite a while longer'.ToCharArray()) { Type-Char ($ch); Start-Sleep -Milliseconds 15 }
        Start-Sleep -Milliseconds 1200
        Shot "layout-zoom$zoom-long"
        if ($er) { Shot-Rect (Join-Path $Out "band-zoom$zoom-long.png") $er[0] $er[1] $er[2] ([Math]::Min($BandH + 60, $er[3])) }
    }
    # other boxes: a Windows Forms text box and rich text box (Server 2025 has no strip in the old Notepad)
    $form = @'
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form; $f.Text = 'boxes'; $f.Width = 900; $f.Height = 500; $f.StartPosition = 'Manual'; $f.Left = 50; $f.Top = 50
$t = New-Object System.Windows.Forms.TextBox; $t.Multiline = $true; $t.Left = 10; $t.Top = 10; $t.Width = 860; $t.Height = 120; $t.Font = New-Object System.Drawing.Font('Segoe UI', 14)
$r = New-Object System.Windows.Forms.RichTextBox; $r.Left = 10; $r.Top = 150; $r.Width = 860; $r.Height = 150; $r.Font = New-Object System.Drawing.Font('Segoe UI', 14)
$f.Controls.Add($t); $f.Controls.Add($r)
$tm = New-Object System.Windows.Forms.Timer; $tm.Interval = 70000; $tm.Add_Tick({ $f.Close() }); $tm.Start()
$f.Add_Shown({ $t.Focus() })
[void]$f.ShowDialog()
'@
    Set-Content -Path (Join-Path $Out 'boxes.ps1') -Value $form
    $fp = Start-Process powershell -ArgumentList @('-NoProfile', '-STA', '-File', (Join-Path $Out 'boxes.ps1')) -PassThru
    $fw = Find-Window { param($x) $x.Title -eq 'boxes' } 30
    if ($fw) {
        foreach ($which in @(@('textbox', 0.5, 0.15), @('richtextbox', 0.5, 0.45))) {
            [void](Bring-To-Front $fw); Click-In $fw $which[1] $which[2]
            foreach ($ch in 'I am going to the sto'.ToCharArray()) { Type-Char ($ch); Start-Sleep -Milliseconds 25 }
            Start-Sleep -Milliseconds 1500
            Shot "forms-$($which[0])"
            [void]$sb.AppendLine("forms $($which[0]): " + ((List-AllWindows | Where-Object { $_ -match 'TextInputHost|CoreWindow' }) -join ' ;; '))
        }
        Stop-Process -Id $fp.Id -Force -ErrorAction SilentlyContinue
    }
    Save-Log 'hwkb-diag.txt' $sb.ToString()
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    return
}

# ---- auto_space: does taking the strip's first candidate put a space after the word? -----------------
if ($AutoSpace) {
    Prepare-Notepad $w 0
    $er = Edit-Rect $w
    $results = New-Object System.Collections.ArrayList
    $tests = @('I am going to the sto', 'Thank you for your hel', 'Could you please exp', 'We will meet at the stat')
    $ti = 0
    foreach ($method in @('keys', 'click')) {
        foreach ($prefix in $tests) {
            $ti++
            Kill-Strays
            Clear-Box 12
            foreach ($ch in $prefix.ToCharArray()) { Type-Char ($ch); Start-Sleep -Milliseconds 30 }
            Start-Sleep -Milliseconds 1500
            $dir = Join-Path $Out "as$ti"; New-Item -ItemType Directory -Force -Path $dir | Out-Null
            Shot-Rect (Join-Path $dir 'band.png') $er[0] $er[1] $er[2] 228
            & $Exe strips $dir (Join-Path $dir 'words.jsonl') 2 | Out-Null
            $ws = @()
            try { $wj = (Get-Content (Join-Path $dir 'words.jsonl') -Raw | ConvertFrom-Json); $ws = @($wj.w | Sort-Object { [double]$_[1] }) } catch { Say "words: $($_.Exception.Message)" }
            # the candidates: words with small gaps are one
            $runs = @(); $cur = $null
            foreach ($x in $ws) {
                if ($cur -and ([double]$x[1] - ($cur.x + $cur.w)) -le 16) { $cur.t += ' ' + $x[0]; $cur.w = [double]$x[1] + [double]$x[3] - $cur.x }
                else { if ($cur) { $runs += $cur }; $cur = @{ t = [string]$x[0]; x = [double]$x[1]; y = [double]$x[2]; w = [double]$x[3]; h = [double]$x[4] } }
            }
            if ($cur) { $runs += $cur }
            $cands = @($runs | ForEach-Object { $_.t })
            $before = (Get-FocusedText) -replace '[\r\n]+', ''
            if ($ti -in 1, 5) { Shot "autospace-$method-1-strip" }
            $note = ''
            if ($runs.Count -eq 0) { $note = 'no strip read' }
            elseif ($method -eq 'keys') {
                [void][Win]::Press([uint16]0x26, $false, $false, $true)   # Up: into the strip
                Start-Sleep -Milliseconds 700
                if ($ti -in 1, 5) { Shot "autospace-$method-2-up" }
                [void][Win]::Press([uint16]0x0D, $false, $false, $false)  # Enter
            } else {
                [Win]::Click([int]($er[0] + $runs[0].x + $runs[0].w / 2), [int]($er[1] + $runs[0].y + $runs[0].h / 2))
            }
            Start-Sleep -Milliseconds 900
            $after = (Get-FocusedText) -replace '[\r\n]+', ''
            if ($ti -in 1, 5) { Shot "autospace-$method-3-after" }
            Type-Char ([char]'z'); Start-Sleep -Milliseconds 400
            $after2 = (Get-FocusedText) -replace '[\r\n]+', ''
            [void]$results.Add([ordered]@{ method = $method; typed = $prefix; strip = $cands; before = $before; after = $after; after_then_z = $after2; note = $note })
            Say "autospace $method '$prefix' strip [$($cands -join ' | ')] -> '$after' then z: '$after2'"
        }
    }
    Save-Log 'autospace.json' (($results | ConvertTo-Json -Depth 5))
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    return
}

# ---- the run ----------------------------------------------------------------------------------
$items = Read-Texts $Texts $Lang $Shard $Limit
if ($Ids) { $want = $Ids.Split(','); $items = @($items | Where-Object { $want -contains $_.id }) }
Say "$($items.Count) texts ($Lang, shard $Shard)"
$shots = Join-Path $Out 'shots'
New-Item -ItemType Directory -Force -Path $shots | Out-Null
$manifest = Join-Path $Out 'manifest.jsonl'
Remove-Item $manifest -ErrorAction SilentlyContinue
New-Item -ItemType File -Path $manifest | Out-Null
Prepare-Notepad $w $ZoomOut
$er = Edit-Rect $w
if (-not $er) { throw 'no editor rectangle' }
Say "editor rectangle $($er -join ',')"
$t0 = Get-Date; $states = 0; $errors = 0; $ti = 0; $script:retyped = 0; $script:fglost = 0
foreach ($t in $items) {
    $ti++
    $text = [string]$t.text
    $lines = New-Object System.Text.StringBuilder
    $ok = $false; $why = ''
    for ($attempt = 0; $attempt -lt 2 -and -not $ok; $attempt++) {
        Kill-Strays
        if ([Win]::GetForegroundWindow() -ne $w.Hwnd) { [void](Bring-To-Front $w) }
        # the zoom, again for each text: keys can be lost while another window has the focus (that cost a third of the strips in one run): back to 100 %, then three steps down
        [void][Win]::Press([uint16]0x30, $true, $false, $false); Start-Sleep -Milliseconds 200
        for ($zi = 0; $zi -lt $ZoomOut; $zi++) { [void][Win]::Press([uint16]0xBD, $true, $false, $false); Start-Sleep -Milliseconds 200 }
        Clear-Box $Enters
        [void]$lines.Clear()
        for ($n = 0; $n -lt $text.Length; $n++) {
            Kill-Strays
            Start-Sleep -Milliseconds $WaitMs
            $f = '{0:000}_{1:000}.png' -f $ti, $n
            Shot-Rect (Join-Path $shots $f) $er[0] $er[1] $er[2] ([Math]::Min($BandH, $er[3]))
            [void]$lines.Append(('{{"id":{0},"n":{1},"f":{2}}}' -f (J $t.id), $n, (J $f)) + "`n")
            # the key goes in with Notepad in front; what the box holds is read back (it can take a moment to show), and a key that was lost is pressed again
            $want = $text.Substring(0, $n + 1)
            for ($try = 0; $try -lt 3; $try++) {
                if ([Win]::GetForegroundWindow() -ne $w.Hwnd) { $script:fglost++; Kill-Strays; [void](Bring-To-Front $w) }
                Type-Char ($text[$n])
                $g = $null; $t1 = Get-Date
                while (((Get-Date) - $t1).TotalMilliseconds -lt 500) {
                    Start-Sleep -Milliseconds 30
                    $g = Get-FocusedText
                    if ($g -ne $null) { $g = ($g -replace '[\r\n]+', '') }
                    if ($g -ceq $want) { break }
                }
                if ($g -ceq $want -or $g -eq $null) { break }
                $script:retyped++
                if ($g -ne $null -and $g.Length -gt $want.Length) { break }
            }
        }
        Start-Sleep -Milliseconds 300
        $got = (Get-FocusedText)
        if ($got -ne $null) { $got = ($got -replace '[\r\n]+', '').Trim() }
        if ($got -ceq $text) { $ok = $true } else { $why = "typed '$got'"; Say "$($t.id): $why (attempt $($attempt + 1))" }
    }
    if ($ok) { Append-Text $manifest $lines.ToString(); $states += $text.Length }
    else { $errors++; Append-Text $manifest (('{{"id":{0},"error":{1}}}' -f (J $t.id), (J $why)) + "`n") }
    if ($ti % 5 -eq 0 -or $ti -eq $items.Count) { Say ("{0}/{1} texts, {2} states, {3:0} s" -f $ti, $items.Count, $states, ((Get-Date) - $t0).TotalSeconds) }
    if ($KeepEvery -gt 0 -and $ti % $KeepEvery -eq 0) { Shot "hwkb-after-text-$ti" }
}
Shot 'hwkb-end'
$tihVer = ''; try { $tihVer = 'TextInputHost ' + (Get-ChildItem "$env:SystemRoot\SystemApps" -Recurse -Filter TextInputHost.exe -ErrorAction Stop | Select-Object -First 1).VersionInfo.FileVersion } catch { }
$meta = @{ text_input_host = $tihVer; windows = (Windows-Version); runner = "$env:ImageOS $env:ImageVersion"; wait_ms = $WaitMs; zoom_out = $ZoomOut; enters = $Enters; band_h = $BandH; edit_rect = $er; retyped_keys = $script:retyped; foreground_lost = $script:fglost; texts = $items.Count; errors = $errors; states = $states; seconds = [int]((Get-Date) - $t0).TotalSeconds }
Save-Log 'meta.json' ($meta | ConvertTo-Json)
Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
