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
    [string]$Harness = "target\debug\examples\windows-harness.exe",
    [string]$Out = "e2e-out",
    [int]$HarnessSeconds = 1800,
    [double]$Patience = 1.0,
    # 'fonts': only the grey text's font in Edge and Chrome (the rest of the run is left out); 'around': only the text around the box (win-around.ps1).
    [string]$Only = '',
    # The fonts the app carries (apps/desktop/src-tauri/fonts): the harness is told where they are, as the app finds them in its resources.
    [string]$Fonts = '',
    # Phase 2: a web font no table knows (Page-Inter) and a system font (Georgia) must be found by the width of the text on the line.
    [switch]$Guess
)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Off
# Windows on Arm (GitHub's windows-11-arm runners are virtual machines): a call to another program costs several times what it does on the x64 ones, and the programs start slowly. The
# conditions the checks wait for are waited for twice as long (-Patience says it otherwise), and the harness is given a longer budget for reading the text around the box (the
# decision of what to do over the budget is tested in the crate).
$script:IsArm = $false
try { $script:IsArm = ([string][System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture) -eq 'Arm64' } catch { }
if ($script:IsArm -and -not $PSBoundParameters.ContainsKey('Patience')) { $Patience = 2.0 }
if ($script:IsArm) { $env:GRAYLING_AROUND_BUDGET_MS = '150' }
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

. (Join-Path $PSScriptRoot "win-lib.ps1")
. (Join-Path $PSScriptRoot "win-around.ps1")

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
    Drain-Watcher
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

# The monitors the loop was last told of (the harness says a line when they change): a list of @(x, y, w, h), or $null.
function Last-Screens {
    Pump-Log
    for ($i = $script:Events.Count - 1; $i -ge 0; $i--) {
        if ($script:Events[$i].ev -eq 'screens') {
            # as text "x,y,w,h" for each monitor (PowerShell unrolls a list of one list)
            $raw = $script:Events[$i].rects
            $nums = @($raw | ForEach-Object { $_ } | ForEach-Object { $_ })
            $out = @()
            for ($n = 0; $n + 3 -lt $nums.Count; $n += 4) { $out += ("{0},{1},{2},{3}" -f [int]$nums[$n], [int]$nums[$n + 1], [int]$nums[$n + 2], [int]$nums[$n + 3]) }
            return $out
        }
    }
    return @()
}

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

function Focus-Program($win, [string]$exeRx, [double]$fx = 0.5, [double]$fy = 0.5) {
    # A toast or another window can take the focus in between: up to three tries.
    for ($try = 0; $try -lt 3; $try++) {
        $m = Mark
        Clear-Desktop
        $front = Bring-To-Front $win
        Click-In $win $fx $fy
        $r = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.exe -ne $null -and $e.exe -match $exeRx -and $e.editable -eq $true } $m 8
        if ($r -eq $null) { $r = Last-Read $exeRx }
        if ($front -and $r -ne $null) { return $true }
    }
    return $false
}

# Waits for the text of the program $c to satisfy $pred and gives it: through UI Automation (Kind 'uia') or from the window's title (Kind 'title', Id).
function Read-Box($c, [scriptblock]$pred) {
    if ($c.Kind -eq 'title') { return (Wait-Page $pred $c.Win $c.Id 6) }
    return (Wait-Text $pred 6)
}

# $c: a program under test: Name, Win, Exe (a regex for the harness's `exe`), Read (a scriptblock: waits for a text condition and gives the text).
function Clear-Box($c) { Send-Keys '^a'; Send-Keys '{DEL}'; Start-Sleep -Milliseconds 300 }

# Whether the grey text $word is what showed last since $From; when something hid it meanwhile (the program did not answer for a while: Firefox as it
# starts), it is waited for to come back, as a person looking at it would, with nothing typed.
function Wait-Showing([string]$name, [int]$From, [string]$word, [double]$Sec = 15) {
    $shows = @(Events-Since $From { param($e) $e.ev -eq 'show' })
    if ($shows.Count -gt 0 -and (Ev-GreyIs $shows[$shows.Count - 1] $word)) { return $true }
    Say "${name}: the grey text is hidden just now; waiting for it to come back"
    $m = Mark
    return ((Wait-Ev { param($e) Ev-GreyIs $e $word } $m $Sec) -ne $null)
}

# A browser started for the first time keeps what reads it waiting for seconds at a time (Firefox, over its first ten seconds or so: UI Automation
# gives up on it, or a read takes more than the loop's 800 ms, and the grey text is rightly hidden and asked for again). The checks that follow are of
# the grey text in a program that answers, and the fake brain knows only a few words, so the sentence is tried until a whole round of it was
# answered at every read. What happens while a program does not answer is checked by itself (Test-Busy).
function Wait-Settled($c) {
    $name = $c.Name
    for ($round = 1; $round -le 10; $round++) {
        Ensure-Front $c
        Clear-Box $c
        $m = Mark
        Send-Text 'Please let me know if you have any ques'
        $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 10
        Start-Sleep -Milliseconds 4000
        $stalls = @(Events-Since $m { param($e) ($e.ev -eq 'read' -and $e.PSObject.Properties['box'] -ne $null -and $e.box -eq $null) -or ($e.ev -eq 'fact' -and ($e.msg -like 'no focused element*' -or $e.msg -like 'read timed out*' -or $e.msg -like '*no-text-source')) }).Count
        Say "${name}: settling, round ${round}: grey text $(if ($e) { 'shown' } else { 'not shown' }), reads not answered $stalls"
        if ($e -ne $null -and $stalls -eq 0) { break }
    }
    Clear-Box $c
}

# Tab on the grey text $word, and gives the box's text. A program that stops answering just as Tab is pressed gets the key itself (Grayling cannot tell
# then whether its word still fits), which in a page moves the focus on: Firefox on a slow computer does that. Then it is back to the box and the sentence
# again, up to three times. A Tab that takes nothing while the program answers is not tried again.
function Tab-OnGrey($c, [int]$From, [string]$word) {
    for ($try = 1; $try -le 3; $try++) {
        [void](Wait-Showing $c.Name $From $word)
        $m = Mark
        Send-Keys '{TAB}'
        $t = Read-Box $c { param($x) $x.TrimEnd().EndsWith('any questions') }
        if (($t -ne $null -and $t.TrimEnd().EndsWith('any questions')) -or $c.Kind -ne 'title' -or $try -eq 3) { break }
        $late = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.PSObject.Properties['box'] -ne $null -and $e.box -eq $null }).Count
        if ($late -eq 0) { break }
        Say "$($c.Name): the program stopped answering as Tab was pressed ($late reads without a box); back to the box and again"
        [void][Win]::Press([uint16]0x09, $false, $true, $false)
        Start-Sleep -Milliseconds 4000
        [void](Ensure-Front $c)
        [void](Clear-Box $c)
        $From = Mark
        [void](Send-Text 'Please let me know if you have any ques')
        $word = 'tions'
        [void](Wait-Ev { param($e) Ev-GreyIs $e $word } $From 15)
        Start-Sleep -Milliseconds 400
    }
    return $t
}

# The program stops answering for a moment while grey text shows (its process is held still, as a busy one is: Firefox does this by itself as it
# starts, for longer than UI Automation waits for it). The grey text stays through a short moment, and after a long one comes back with nothing typed.
function Test-Busy($c) {
    $name = $c.Name
    Ensure-Front $c
    Clear-Box $c
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    if ($e -eq $null) { Fail "${name}: busy: grey text shows" 'no show of tions'; return }
    Start-Sleep -Milliseconds 1500
    [void](Wait-Showing $name $m 'tions')
    foreach ($ms in @(500, 3000)) {
        $p = Get-Process -Id $c.Win.Pid -ErrorAction SilentlyContinue
        if ($p -eq $null) { Fail "${name}: busy: the program's process" "no process $($c.Win.Pid)"; return }
        # The short hold is tried up to three times: Firefox may stop answering by itself just after one, which makes it longer than was meant.
        for ($try = 1; $try -le 3; $try++) {
            [void](Wait-Showing $name $m 'tions')
            $m1 = Mark
            $t0 = Get-Date
            try { $st = [Win]::NtSuspendProcess($p.Handle); Start-Sleep -Milliseconds $ms }
            finally { [void][Win]::NtResumeProcess($p.Handle) }
            $held = [int]((Get-Date) - $t0).TotalMilliseconds
            Start-Sleep -Milliseconds 6000
            $missed = @(Events-Since $m1 { param($e) ($e.ev -eq 'read' -and $e.unanswered -eq $true) -or ($e.ev -eq 'read' -and $e.PSObject.Properties['box'] -ne $null -and $e.box -eq $null) }).Count
            $said = @(Events-Since $m1 { param($e) $e.ev -eq 'fact' -and ($e.msg -like 'no focused element*' -or $e.msg -like 'read timed out*' -or $e.msg -like "the box's properties*") } | ForEach-Object { $_.msg }) -join ' | '
            $shows = @(Events-Since $m1 { param($e) $e.ev -eq 'show' })
            $hid = @($shows | Where-Object { $_.shown -ne $true -or $_.grey_text -eq $null }).Count
            Say "${name}: busy for $held ms (suspend $st): reads without a box $missed; shows after $($shows.Count), of them hidden $hid; $said"
            if ($ms -gt 500 -or $hid -eq 0) { break }
        }
        $showing = ($shows.Count -eq 0) -or (Wait-Showing $name $m1 'tions')
        Check "${name}: after $ms ms of the program not answering, the grey text shows (still or again), with nothing typed" ($showing -and (Overlay-Visible) -ge 1) ("last show: " + $(if ($shows.Count) { $shows[$shows.Count - 1] | ConvertTo-Json -Compress -Depth 4 } else { 'none' }))
        if ($ms -le 500) { Check "${name}: and through $ms ms of it the grey text was never taken away" ($hid -eq 0) "$hid shows that hid it" }
        $pl = @(Events-Since 0 { param($e) $e.ev -eq 'placed' -and $e.grey -ne $null })
        if ($pl.Count -gt 0) { [void](Check-Baseline "$name busy $ms" $pl[$pl.Count - 1].grey) }
    }
    $t = Tab-OnGrey $c $m 'tions'
    Check "${name}: Tab takes the word after the program was busy" ($t -ne $null -and $t.TrimEnd().EndsWith('any questions')) ("text ends: '" + $(if ($t) { $t.Substring([Math]::Max(0, $t.Length - 30)) } else { '(unreadable)' }) + "'")
}

# A completion taken with Tab; with $Shorten, letters of the grey text are typed first and it must shorten.
function Ensure-Front($c) {
    # Another window (a toast, Search, a terminal) can have taken the focus since the last test.
    if ($c.Win -ne $null -and [Win]::GetForegroundWindow() -ne $c.Win.Hwnd) { [void](Bring-To-Front $c.Win); Click-In $c.Win 0.5 0.4; Start-Sleep -Milliseconds 300 }
}

function Test-Completion($c, [bool]$Shorten = $false) {
    $name = $c.Name
    Ensure-Front $c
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
    [void](Wait-Showing $name $m 'tions')
    Shot-Placed "$name-grey"
    if ($p -ne $null) {
        $rd = Last-Read $c.Exe
        if ($rd -ne $null) { Say ("${name}: the program's line: caret=" + ($rd.caret -join ',') + " font=" + ($rd.font | ConvertTo-Json -Compress) + "; the grey window at " + ($p.grey -join ',')) }
        [void](Check-Baseline $name $p.grey)
    }
    if ($Shorten) {
        [void](Wait-Showing $name $m 'tions')
        $m1 = Mark
        Send-Text 't'
        $e1 = Wait-Ev { param($e) Ev-GreyIs $e 'ions' } $m1 5
        Check "${name}: typing 't' shortens the grey text to 'ions'" ($e1 -ne $null) 'no show of ions'
        # One letter at a time, each waited for: a program that is slow to answer (Firefox on a busy computer reads in 150-400 ms) may show two letters at once, and the loop takes that for
        # text that was pasted: it shows nothing until the next letter, as it should; what is checked here is the shortening, not a person who types faster than the program answers.
        Send-Text 'i'
        $e2a = Wait-Ev { param($e) Ev-GreyIs $e 'ons' } $m1 8
        Send-Text 'o'
        $e2 = Wait-Ev { param($e) Ev-GreyIs $e 'ns' } $m1 8
        Check "${name}: typing 'io' shortens it to 'ns'" ($e2 -ne $null) ("no show of ns (after 'i': " + $(if ($e2a) { "ons" } else { "nothing" }) + ")")
        Start-Sleep -Milliseconds 300
        Shot-Placed "$name-shortened"
    }
    $m2 = Mark
    $t = Tab-OnGrey $c $m $(if ($Shorten) { 'ns' } else { 'tions' })
    Check "${name}: Tab takes the word ('any questions')" ($t -ne $null -and $t.TrimEnd().EndsWith('any questions')) ("text ends: '" + $(if ($t) { $t.Substring([Math]::Max(0, $t.Length - 30)) } else { '(unreadable)' }) + "'")
    $ins = Wait-Ev { param($e) $e.ev -eq 'insert' } $m2 5
    Check "${name}: the harness inserted" ($ins -ne $null -and $ins.ok -eq $true) 'no successful insert'
    $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
    Check "${name}: hotkeys are released after" ($d -ne $null) 'the keys stay armed'
    return $true
}

# The space after a word that Tab takes (as a phone's keyboard puts one): Tab takes 'tions' and a space, so a letter typed next follows the space
# ('any questions x'); a comma typed next takes the space back ('any questions,'); with "Space after a word Tab takes" off in desktop.json (the
# harness looks at it every 2 s) there is no space ('any questionsx'). The checks read the space in the middle of the text, because a browser
# page's title drops a trailing one.
function Test-SpaceAfter($c) {
    $name = $c.Name
    $cases = @(
        @{ Typed = 'x'; Re = 'any questions\sx$'; Off = $false; What = "Tab puts a space after the word (the next letter follows it: 'any questions x')" },
        @{ Typed = ','; Re = 'any questions,$'; Off = $false; What = "a comma typed after the space takes it back ('any questions,')" },
        @{ Typed = 'x'; Re = 'any questionsx$'; Off = $true; What = "with the setting off Tab puts no space after the word ('any questionsx')" }
    )
    foreach ($case in $cases) {
        $re = $case.Re
        $settings = Join-Path $data 'desktop.json'
        # (What the file holds now stays: Edge is let in by it, and the file is put back as it was.)
        $before = if (Test-Path $settings) { Get-Content -Path $settings -Raw } else { $null }
        try {
            if ($case.Off) {
                $o = if ($before) { $before | ConvertFrom-Json } else { [pscustomobject]@{} }
                $o | Add-Member -NotePropertyName space_after -NotePropertyValue $false -Force
                Set-Content -Path $settings -Value ($o | ConvertTo-Json -Compress) -Encoding ASCII
                Start-Sleep -Milliseconds 2500
            }
            Ensure-Front $c
            Clear-Box $c
            $m = Mark
            Send-Text 'Please let me know if you have any ques'
            $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
            if ($e -eq $null) { Fail "${name}: $($case.What)" 'no grey text'; continue }
            Send-Keys '{TAB}'
            [void](Read-Box $c { param($x) $x.TrimEnd().EndsWith('any questions') })
            Start-Sleep -Milliseconds 500
            Send-Text $case.Typed
            $t = Read-Box $c { param($x) $x -match $re }
            Check "${name}: $($case.What)" ($t -ne $null -and $t -match $re) ("text ends: '" + $(if ($t) { $t.Substring([Math]::Max(0, $t.Length - 30)) } else { '(unreadable)' }) + "'")
        } finally {
            if ($case.Off) {
                if ($before) { Set-Content -Path $settings -Value $before -Encoding ASCII } else { Remove-Item -Path $settings -ErrorAction SilentlyContinue }
                Start-Sleep -Milliseconds 2500
            }
        }
    }
}

# Words typed wrong that the harness's brain knows, in this order: each test takes the next (a word kept with Esc is never offered again).
$script:Typos = @('definately', 'recieve', 'seperate', 'occured', 'untill', 'wich', 'accomodate', 'arguement', 'beleive', 'calender', 'commited', 'enviroment', 'goverment', 'harrass', 'immediatly', 'knowlege', 'libary', 'neccessary', 'occassion', 'publically')
$script:TypoRight = @{ 'definately' = 'definitely'; 'recieve' = 'receive'; 'seperate' = 'separate'; 'occured' = 'occurred'; 'untill' = 'until'; 'wich' = 'which'; 'accomodate' = 'accommodate'; 'arguement' = 'argument'; 'beleive' = 'believe'; 'calender' = 'calendar'; 'commited' = 'committed'; 'enviroment' = 'environment'; 'goverment' = 'government'; 'harrass' = 'harass'; 'immediatly' = 'immediately'; 'knowlege' = 'knowledge'; 'libary' = 'library'; 'neccessary' = 'necessary'; 'occassion' = 'occasion'; 'publically' = 'publicly' }
$script:TypoIx = 0
function Next-Typo { $t = $script:Typos[$script:TypoIx % $script:Typos.Count]; $script:TypoIx++; return $t }

# A word typed wrong before the caret: the chip, the underline, Tab puts the right word in; then (with $Esc) another one that Esc keeps.

# An input method (Japanese, Chinese or Korean) that is open in a native mode: what is typed is a composition, which the input method ends with Tab, Space and Enter itself,
# so nothing may show and no key may be held; with it closed (direct input) the grey text shows as with any layout. Where the image has no input method the decision is tested
# in crates/grayling-windows/src/text.rs with fake answers, and this says so.
$script:ImeChecked = $false; $script:ImeHkl = 0
function Ime-Available {
    if (-not $script:ImeChecked) {
        $script:ImeChecked = $true
        foreach ($id in @('00000411', '00000804', '00000412', '00000404')) {
            $h = [Ime]::Load($id)
            Say ("input method probe: layout $id loaded as 0x{0:X}, an input method: {1}" -f $h, $(if ($h -ne 0) { [Ime]::IsIme($h) } else { $false }))
            if ($h -ne 0 -and [Ime]::IsIme($h)) { $script:ImeHkl = $h; break }
        }
    }
    return $script:ImeHkl
}
# The window's thread is typing with the input method $hkl (asked for with a message that the program takes in its own time: a slow computer, or a program that has just started, takes
# seconds; the request is made again every few seconds): true when it does.
function Ime-Enable($win, $hkl) {
    $t0 = Get-Date
    $tries = 0
    while (((Get-Date) - $t0).TotalSeconds -lt (20 * $Patience)) {
        if ([Ime]::LayoutOf($win.Hwnd) -eq $hkl) { return $true }
        if ($tries % 8 -eq 0) { [Ime]::Activate($win.Hwnd, $hkl) }
        $tries++
        Start-Sleep -Milliseconds 400
    }
    return ([Ime]::LayoutOf($win.Hwnd) -eq $hkl)
}

function Test-InputMethod($c) {
    $name = $c.Name
    $hkl = Ime-Available
    if ($hkl -eq 0) { Skip "${name}: an input method open in a native mode" 'this image has no input method (the Windows images carry Japanese, Chinese and Korean as optional features); the decision is tested with fake answers in text.rs'; return }
    Ensure-Front $c
    $m0 = Mark
    $active = Ime-Enable $c.Win $hkl
    Say ("${name}: the input method is the program's keyboard: $active (layout 0x{0:X}, wanted 0x{1:X})" -f [Ime]::LayoutOf($c.Win.Hwnd), $hkl)
    [Ime]::SetMode($c.Win.Hwnd, $true); Start-Sleep -Milliseconds 500
    Clear-Box $c
    # (A program may close the input method when its window changes: it is opened again just before typing.)
    [Ime]::SetMode($c.Win.Hwnd, $true); Start-Sleep -Milliseconds 400
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    Start-Sleep -Milliseconds 2000
    $imeFacts = @(Events-Since $m0 { param($e) $e.ev -eq 'fact' -and $e.msg -like 'input method:*' }) | ForEach-Object { $_.msg }
    Say ("${name}: the loop's facts about the input method: " + (@($imeFacts | Select-Object -Last 2) -join ' | '))
    # Whether the program answers (UI Automation's TextEditPattern.GetActiveComposition) about a composition itself: then the loop believes it, as it should, and text typed as Unicode
    # packets (all this script types with) is no composition however the input method is set; a composition has to be made with real keys. A program that does not answer (a classic
    # Edit control, a browser) is taken to be composing while the input method is open in a native mode.
    $answers = (@($imeFacts | Select-Object -Last 1) -join '') -match 'the box says true'
    if (-not $answers) {
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        $armed = @(Events-Since $m { param($e) $e.ev -eq 'arm' -and (@($e.keys)).Count -gt 0 })
        $comp = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.composing -eq $true })
        Check "${name}: the input method open in a native mode: the box is read as composing" ($comp.Count -ge 1) ('no read with composing; ' + (Why-Nothing $c $m))
        Check "${name}: the input method open in a native mode: nothing shows" ($shown.Count -eq 0 -and (Overlay-Visible) -eq 0) 'something showed while the input method was open'
        Check "${name}: the input method open in a native mode: no key is held (Tab stays the input method's)" ($armed.Count -eq 0) 'a hotkey was armed'
    } else {
        # A real composition: the keys k and a, which the input method makes a hiragana of (in the box, underlined, until Enter or Esc).
        Clear-Box $c
        [Ime]::SetMode($c.Win.Hwnd, $true); Start-Sleep -Milliseconds 400
        $m = Mark
        [void][Win]::Press([uint16][char]'K', $false, $false, $false); Start-Sleep -Milliseconds 150
        [void][Win]::Press([uint16][char]'A', $false, $false, $false)
        $t = Read-Box $c { param($x) $x -match '[\u3040-\u30ff\uff00-\uffef]' }
        if ($t -eq $null -or -not ($t -match '[\u3040-\u30ff\uff00-\uffef]')) {
            Skip "${name}: a composition by the input method" ("the keys did not make a composition here (the box: '" + $t + "'), so there is nothing to tell it from")
        } else {
            $first = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.composing -eq $true } $m 8
            Check "${name}: a composition made by the input method: the box is read as composing" ($first -ne $null) ('no read with composing; ' + (Why-Nothing $c $m) + "; the box: '" + $t + "'")
            if ($first -ne $null) {
                $from = $script:Events.IndexOf($first)
                Start-Sleep -Milliseconds 1500
                $shown = @(Events-Since $from { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
                $armed = @(Events-Since $from { param($e) $e.ev -eq 'arm' -and (@($e.keys)).Count -gt 0 })
                Check "${name}: a composition made by the input method: nothing shows" ($shown.Count -eq 0 -and (Overlay-Visible) -eq 0) 'something showed during a composition'
                Check "${name}: a composition made by the input method: no key is held (Tab stays the input method's)" ($armed.Count -eq 0) 'a hotkey was armed during a composition'
            }
            Send-Keys '{ESC}'; Start-Sleep -Milliseconds 200; Send-Keys '{ESC}'
        }
    }
    # closed (direct input)
    [Ime]::SetMode($c.Win.Hwnd, $false); Start-Sleep -Milliseconds 500
    Clear-Box $c
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 10
    Check "${name}: the input method closed: the grey text shows" ($e -ne $null) ('no show of tions; ' + (Why-Nothing $c $m))
    Send-Keys '{ESC}'
    [Ime]::Activate($c.Win.Hwnd, [Ime]::Load('00000409')); Start-Sleep -Milliseconds 500
}

function Test-Typo($c, [bool]$Esc = $true) {
    $name = $c.Name
    # A program that corrects a typo itself (Windows 11 Notepad, a moment after the space: before the chip, or while it is up) leaves nothing to take with Tab: what it said is dropped
    # and the next word is tried, up to four times. A program that did not correct it gets every check, and fails the ones that fail.
    $done = $false
    for ($attempt = 1; $attempt -le 4 -and -not $done; $attempt++) {
        Ensure-Front $c
        Clear-Box $c
        $typo = Next-Typo
        $right = $script:TypoRight[$typo]
        $m = Mark
        Begin-Held
        Send-Text "I $typo "
        $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
        if ($e -eq $null -and (Program-Corrected $c $m $typo $right)) {
            Drop-Held
            Say "${name}: the program corrected '$typo' itself before the chip (try $attempt of 4)"
            continue
        }
        Check "${name}: the chip for a typo shows" ($e -ne $null) "no chip of $typo -> $right"
        if ($e -ne $null) {
            if ($e.since_change_ms -ne $null) { [void]$script:Latency.Add([double]$e.since_change_ms) }
            $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.chip -ne $null } $m 5
            Check "${name}: the chip was placed" ($p -ne $null) 'no placed chip'
            Check "${name}: the underline was placed" (@(Events-Since $m { param($e) $e.ev -eq 'placed' -and $e.marks -ne $null }).Count -ge 1) 'no placed underline (the span rectangles were not found)'
            Start-Sleep -Milliseconds 400
            Shot-Placed "$name-chip"
            $pms = @(Events-Since $m { param($e) $e.ev -eq 'placed' -and $e.marks -ne $null })
            # The letters that changed (the middle of the typed word and the right one, outside their common start and end): none for a letter taken out ("untill").
            $lp = 0; while ($lp -lt $typo.Length -and $lp -lt $right.Length -and $typo[$lp] -eq $right[$lp]) { $lp++ }
            $ls = 0; while ($ls -lt ($typo.Length - $lp) -and $ls -lt ($right.Length - $lp) -and $typo[$typo.Length - 1 - $ls] -eq $right[$right.Length - 1 - $ls]) { $ls++ }
            $changed = $right.Length - $lp - $ls
            $pc = @(Events-Since $m { param($e) $e.ev -eq 'placed' -and $e.chip -ne $null })
            if ($changed -gt 0 -and $pc.Count -gt 0) { Check-ChipLetters $name $pc[$pc.Count - 1].chip }
            if ($pms.Count -gt 0) { Check-Dots $name $pms[$pms.Count - 1].marks } else { Fail "${name}: the dotted line is below the letters" 'no placed marks' }
            $m2 = Mark
            Send-Keys '{TAB}'
            $t = Read-Box $c { param($x) $x -match ('I ' + [regex]::Escape($right) + '\s*$') }
            Check "${name}: Tab puts the right word in" ($t -ne $null -and $t -match ('I ' + [regex]::Escape($right) + '\s*$')) ("text: '" + $t + "'")
            $rep = Wait-Ev { param($e) $e.ev -eq 'replace' } $m2 5
            Check "${name}: the harness replaced" ($rep -ne $null -and $rep.ok -eq $true) 'no successful replace'
            if ($rep -eq $null -and (Program-Corrected $c $m $typo $right)) {
                Drop-Held
                Say "${name}: the program corrected '$typo' itself while the chip was up (try $attempt of 4)"
                continue
            }
        }
        Release-Held
        $done = $true
    }
    if (-not $done) {
        Drop-Held
        Skip "${name}: the chip for a typo" 'the program corrected every word that was tried by itself, before Grayling could be asked'
    }
    if ($Esc) {
        Clear-Box $c
        $typo = Next-Typo
        $right = $script:TypoRight[$typo]
        $m = Mark
        Send-Text "I $typo "
        $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
        if ($e -eq $null) {
            if (Program-Corrected $c $m $typo $right) { Skip "${name}: Esc: the chip shows" "the program corrected '$typo' itself" }
            else { Fail "${name}: Esc: the chip shows" 'no chip' }
        } else {
            $m2 = Mark
            Send-Keys '{ESC}'
            $d = Wait-Ev { param($e) Ev-Disarmed $e } $m2 5
            Check "${name}: Esc releases the keys" ($d -ne $null) 'keys still armed'
            $t = Read-Box $c { param($x) $x -match [regex]::Escape($typo) }
            if ($t -ne $null -and -not ($t -match [regex]::Escape($typo)) -and $t -match [regex]::Escape($right)) {
                Skip "${name}: Esc keeps the typo" 'the program corrected the word itself (its own autocorrect, as Windows 11 Notepad does)'
            } else {
                Check "${name}: Esc keeps the typo" ($t -ne $null -and $t -match [regex]::Escape($typo)) ("text: '" + $t + "'")
            }
            Start-Sleep -Milliseconds 300
            Check "${name}: nothing shows after Esc" ((Overlay-Visible) -eq 0) 'an overlay window is still visible'
        }
    }
}

# Nothing is showing: Tab goes to the program (a tab character, or the next field).
function Test-TabPasses($c) {
    $name = $c.Name
    Ensure-Front $c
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
    Ensure-Front $c
    Set-Theme $light
    $label = $(if ($light -eq 1) { 'light' } else { 'dark' })
    # (the settings are read by the system and the programs take a moment to follow; a window may have come in front meanwhile)
    Ensure-Front $c
    Clear-Box $c
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    Check "${name}: grey text shows ($label apps)" ($e -ne $null) ('no grey text; ' + (Why-Nothing $c $m))
    if ($e -eq $null) { Shot "$name-$label-nogrey" }
    Start-Sleep -Milliseconds 500
    Shot-Placed "$name-$label-grey"
    Send-Keys '{ESC}'
    Ensure-Front $c
    Clear-Box $c
    $typo = Next-Typo
    $right = $script:TypoRight[$typo]
    $m = Mark
    Send-Text "I $typo "
    $e = Wait-Ev { param($e) Ev-ChipIs $e $typo $right } $m 15
    $corrected = ($e -eq $null) -and (Program-Corrected $c $m $typo $right)
    if ($corrected) {
        Skip "${name}: the chip shows ($label apps)" "the program corrected '$typo' itself"
    } else {
        Check "${name}: the chip shows ($label apps)" ($e -ne $null) ('no chip; ' + (Why-Nothing $c $m))
        if ($e -eq $null) { Shot "$name-$label-nochip" }
    }
    Start-Sleep -Milliseconds 500
    Shot-Placed "$name-$label-chip"
    Send-Keys '{ESC}'
}

# What to say when nothing showed: who has the focus, what the loop read last, what it said since $From.
function Why-Nothing($c, [int]$From) {
    $fg = [Win]::GetForegroundWindow()
    $r = Last-Read ''
    $said = @(Events-Since $From { param($e) $e.ev -eq 'fact' } | Select-Object -Last 4 | ForEach-Object { $_.msg }) -join ' | '
    $reads = @(Events-Since $From { param($e) $e.ev -eq 'read' }).Count
    return ("in front: class " + [Win]::Class($fg) + " '" + [Win]::Title($fg) + "' (the program's window is " + $(if ($c.Win -ne $null -and $c.Win.Hwnd -eq $fg) { 'it' } else { 'not it' }) + "); reads since: $reads; the last: " + $(if ($r) { ($r | ConvertTo-Json -Compress -Depth 3) } else { 'none' }) + "; facts since: $said")
}

# The text the program has now: through UI Automation or from the window's title.
function Box-Text($c) {
    if ($c.Kind -eq 'title') { return (Page-Text $c.Win $c.Id) }
    return (Get-FocusedText)
}

# Whether the program changed the typo $typo into $right by itself (Windows 11 Notepad does, a moment after the space): the text of the box now, or any text the loop read since $From,
# has the right word and no typo, and the loop did not replace it. Grayling's own replacement is told by a `replace` line, so it is not taken for the program's.
function Program-Corrected($c, [int]$From, [string]$typo, [string]$right) {
    if (@(Events-Since $From { param($e) $e.ev -eq 'replace' }).Count -gt 0) { return $false }
    $has = { param($t) $t -ne $null -and $t -match ('(?<![A-Za-z])' + [regex]::Escape($right) + '(?![A-Za-z])') -and $t -notmatch ('(?<![A-Za-z])' + [regex]::Escape($typo) + '(?![A-Za-z])') }
    if (& $has (Box-Text $c)) { return $true }
    foreach ($e in @(Events-Since $From { param($e) $e.ev -eq 'read' -and $e.text -ne $null })) { if (& $has $e.text) { return $true } }
    return $false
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
        # Per-monitor aware (v2), as the programs that follow the display's scale are: not stretched by Windows when the scale changes.
        $manifest = Join-Path $Out 'permonitor.manifest'
        Set-Content -Path $manifest -Encoding UTF8 -Value '<?xml version="1.0" encoding="UTF-8" standalone="yes"?><assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness></windowsSettings></application></assembly>'
        $cp = New-Object System.CodeDom.Compiler.CompilerParameters
        foreach ($a in @('System.dll', 'System.Core.dll', 'System.Xml.dll')) { [void]$cp.ReferencedAssemblies.Add($a) }
        [void]$cp.ReferencedAssemblies.AddRange($refs)
        $cp.GenerateExecutable = $true
        $cp.OutputAssembly = $exe
        $cp.CompilerOptions = "/target:winexe /win32manifest:`"$manifest`""
        Add-Type -TypeDefinition $src -CompilerParameters $cp -ErrorAction Stop
        return $exe
    } catch { Say "building $name failed: $($_.Exception.Message)"; return $null }
}

# A screen reader runs (docs/accessibility.md): Windows is told so the way NVDA and JAWS tell it, SystemParametersInfo(SPI_SETSCREENREADER).
# Nothing shows and Tab stays Tab; with "Suggest while a screen reader is on" in desktop.json the grey text shows again, and the suggestion is
# announced (a UI Automation notification: that it was raised is checked, not that anyone heard it, which a runner cannot).
if (-not ('ScreenReaderSign' -as [type])) {
    Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class ScreenReaderSign {
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SystemParametersInfo(uint action, uint param, ref int value, uint flags);
    public static bool Set(bool on) { int v = 0; return SystemParametersInfo(0x0047, on ? 1u : 0u, ref v, 3u); }
    public static bool Get() { int v = 0; SystemParametersInfo(0x0046, 0, ref v, 0u); return v != 0; }
}
'@
}
function Test-ScreenReader($c) {
    $name = $c.Name
    $set = [ScreenReaderSign]::Set($true)
    Check "${name}: SPI_SETSCREENREADER was accepted" ($set -and [ScreenReaderSign]::Get()) 'Windows did not take the sign (SPI_GETSCREENREADER stays false)'
    try {
        # Focus asks for the sign (and within 2 s it is asked anyway).
        [void](Focus-Program $c.Win $c.Exe 0.5 0.5)
        Start-Sleep -Milliseconds 2500
        Clear-Box $c
        $m = Mark
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2500
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        Check "${name}: a screen reader runs: nothing shows" ($shown.Count -eq 0) 'something showed'
        $armedNow = @(Events-Since $m { param($e) $e.ev -eq 'arm' -and (@($e.keys)).Count -gt 0 })
        Check "${name}: and no key is held" ($armedNow.Count -eq 0) 'keys were armed'
        $reads = @(Events-Since $m { param($e) $e.ev -eq 'read' })
        Check "${name}: and the box is not read" ($reads.Count -eq 0) ("" + $reads.Count + ' reads')
        Send-Keys '{TAB}'
        $t = Read-Box $c { param($x) $x.Contains("`t") }
        Check "${name}: and Tab stays Tab" ($t -ne $null -and $t.Contains("`t")) ("text: '" + $t + "'")
        # The person allows it.
        Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"with_screen_reader": true}' -Encoding ASCII
        Start-Sleep -Milliseconds 2500
        Clear-Box $c
        $m = Mark
        Send-Text 'Please let me know if you have any ques'
        $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
        Check "${name}: a screen reader runs and the setting is on: the grey text shows" ($e -ne $null) 'no grey text'
        $a = Wait-Ev { param($e) $e.ev -eq 'announce' } $m 5
        Check "${name}: and the suggestion was announced (UiaRaiseNotificationEvent)" ($a -ne $null) 'no announcement'
        $f = @(Events-Since $m { param($e) $e.ev -eq 'fact' -and $e.msg -match 'announce failed' })
        Check "${name}: and the notification did not fail" ($f.Count -eq 0) ($f | ForEach-Object { $_.msg })
        Send-Keys '{ESC}'
    } finally {
        Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue
        [void][ScreenReaderSign]::Set($false)
        Start-Sleep -Milliseconds 2500
    }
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
if ($Fonts -eq '') { $Fonts = Join-Path $PSScriptRoot '..\..\apps\desktop\src-tauri\fonts' }
$Fonts = [System.IO.Path]::GetFullPath($Fonts)

# ---- the grey text's font in a page with a web font -------------------------------------------------------
# A page whose boxes are in "Slack-Lato" (an @font-face of Lato, as Slack names it), "Page-Inter" (Inter under a name no table knows) and Georgia, at 15px/22px: the
# family the overlay drew in (a fact of the harness: "grey font: ..."), the size, and the grey text's baseline and x-height against the typed text's, from the screen;
# then at a page zoom of 125 %. What Chromium says (FontName, FontSize, weight, italic) is kept in fonts-report.txt.
$script:FontsReport = Join-Path $Out 'fonts-report.txt'
$script:FontPx100 = @{}
function Report([string]$m) { Say $m; Add-Content -Path $script:FontsReport -Value $m -Encoding UTF8 }

# Inter under a name nothing here knows, as base64: Chromium says the name inside the font file, so the file's "Inter" is made "Zeta5" (same length: the tables stay
# where they are), in the name table's UTF-16 and ASCII forms. Nothing then leads from the name to a font: the grey text's font is found by the width of the text.
function Patched-Inter {
    $ib = [System.IO.File]::ReadAllBytes((Join-Path $Fonts 'Inter-Variable.ttf'))
    $find = @([byte[]][char[]]'Inter', [byte[]](0,73,0,110,0,116,0,101,0,114))
    $put = @([byte[]][char[]]'Zeta5', [byte[]](0,90,0,101,0,116,0,97,0,53))
    $patched = 0
    for ($k = 0; $k -lt 2; $k++) {
        $f = $find[$k]; $q = $put[$k]
        for ($i = 0; $i -le $ib.Length - $f.Length; $i++) {
            if ($ib[$i] -eq $f[0]) {
                $same = $true
                for ($j = 1; $j -lt $f.Length; $j++) { if ($ib[$i + $j] -ne $f[$j]) { $same = $false; break } }
                if ($same) { for ($j = 0; $j -lt $f.Length; $j++) { $ib[$i + $j] = $q[$j] }; $patched++ }
            }
        }
    }
    Report "Page-Inter: the font's own name made unknown ($patched places changed)"
    return [Convert]::ToBase64String($ib)
}

function Fonts-Page {
    $lato = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes((Join-Path $Fonts 'Lato-Regular.ttf')))
    $inter = Patched-Inter
    $html = @'
<!doctype html><meta charset="utf-8"><title>start</title>
<style>
@font-face{font-family:"Slack-Lato";src:url(data:font/ttf;base64,@LATO@) format("truetype")}
@font-face{font-family:"Page-Inter";src:url(data:font/ttf;base64,@INTER@) format("truetype");font-weight:100 900}
body{margin:16px;font:15px/22px Segoe UI}
textarea,div[contenteditable]{display:block;box-sizing:border-box;width:640px;height:56px;margin:8px 0;padding:6px;border:1px solid #888}
#ta,#ce{font:15px/22px "Slack-Lato",sans-serif}
#pi{font:15px/22px "Page-Inter",sans-serif}
#ge{font:15px/22px Georgia,serif}
</style>
<textarea id="ta" spellcheck="false"></textarea>
<div id="ce" contenteditable="true" spellcheck="false"></div>
<textarea id="pi" spellcheck="false"></textarea>
<textarea id="ge" spellcheck="false"></textarea>
<script>
var ids=['ta','ce','pi','ge'],cur=0;
function val(e){return e.value!==undefined?e.value:e.innerText}
function upd(){var e=document.getElementById(ids[cur]);document.title='T|'+ids[cur]+'|'+val(e).replace(/\n/g,'\\n')}
function go(i){cur=i;document.getElementById(ids[i]).focus();upd()}
document.addEventListener('input',upd);
document.addEventListener('keydown',function(e){if(e.key==='F9'){e.preventDefault();go((cur+1)%ids.length)}});
Promise.all([document.fonts.load('15px "Slack-Lato"'),document.fonts.load('15px "Page-Inter"')]).then(function(){go(0)});
go(0);
</script>
'@
    $html = $html.Replace('@LATO@', $lato).Replace('@INTER@', $inter)
    $path = Join-Path $Out 'fonts-page.html'
    Set-Content -Path $path -Value $html -Encoding UTF8
    return ('file:///' + ($path -replace '\\', '/'))
}

# One box of the page: type the sentence until the grey text shows, say what the program said and what was drawn, check the family drawn ($want: a regex, or '' to only say), and the
# grey text's baseline and x-height against the typed text's.
function Test-FontBox($c, [string]$tag, [string]$want) {
    $name = "$($c.Name) $tag"
    Ensure-Front $c
    Clear-Box $c
    $m = Mark
    Send-Text 'Please let me know if you have any ques'
    $e = Wait-Ev { param($e) Ev-GreyIs $e 'tions' } $m 15
    if ($e -eq $null) { Fail "${name}: grey text shows" 'no show of tions'; Shot "$name-nogrey"; return }
    $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.grey -ne $null } $m 5
    Start-Sleep -Milliseconds 400
    $rd = Last-Read $c.Exe
    # (the harness says a fact again only when it changes: the last one said is the one in force)
    $drawn = @(Events-Since 0 { param($e) $e.ev -eq 'fact' -and $e.msg -like 'grey font:*' }) | Select-Object -Last 1
    $byWidth = @(Events-Since 0 { param($e) $e.ev -eq 'fact' -and $e.msg -like 'font by width:*' }) | Select-Object -Last 1
    if ($byWidth) { Report ("${name}: " + $byWidth.msg) }
    $f = if ($rd) { $rd.font } else { $null }
    Report ("${name}: the program says " + ($f | ConvertTo-Json -Compress) + "; caret " + $(if ($rd) { $rd.caret -join ',' } else { '-' }) + "; " + $(if ($drawn) { $drawn.msg } else { 'no font fact' }))
    if ($want -ne '') { Check "${name}: the grey text is drawn in $want" ($drawn -ne $null -and $drawn.msg -match $want) $(if ($drawn) { $drawn.msg } else { 'no fact of the font' }) }
    # The size drawn, against the one at 100 % in the same box: the page's zoom must be in it (125 % is 1.25 times; Chromium's FontSize does not have it).
    if ($drawn -ne $null -and $drawn.msg -match ', ([0-9.]+) px') {
        $px = [double]$Matches[1]
        $key = "$($c.Exe)|$($c.Id)"
        if ($c.Zoom -eq 100) { $script:FontPx100[$key] = $px }
        elseif ($script:FontPx100.ContainsKey($key)) {
            $ratio = $px / $script:FontPx100[$key]
            Report ("${name}: size drawn {0:N1} px, at 100 % {1:N1} px: x{2:N2}" -f $px, $script:FontPx100[$key], $ratio)
            Check "${name}: the size drawn follows the page's zoom (1.25 times the size at 100 %, within 6 %)" ([Math]::Abs($ratio / 1.25 - 1) -le 0.06) ("x$ratio")
        }
    }
    Shot-Placed ($name -replace '[^A-Za-z0-9]+', '-')
    if ($p -ne $null) { [void](Check-Baseline $name $p.grey) }
}

function Test-FontsIn([string]$label, [string]$exePath, [string]$exeRx, [string[]]$browserArgs) {
    Say "fonts in $label"
    $bp = Start-Process $exePath -ArgumentList $browserArgs -PassThru
    $bw = Find-Window { param($w) $w.Title -like 'T|*' } 45
    if ($bw -eq $null) { Fail "${label} fonts: the page opens" 'no window with the page title'; return }
    $ok = Focus-Program $bw $exeRx 0.5 0.3
    Check "${label} fonts: in front and read by the harness" $ok 'not read'
    if (-not $ok) { Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue; return }
    $boxes = @(
        @{ Id = 'ta'; Tag = 'textarea Slack-Lato'; Want = 'drawn in Lato \(' },
        @{ Id = 'ce'; Tag = 'contenteditable Slack-Lato'; Want = 'drawn in Lato \(' },
        @{ Id = 'pi'; Tag = 'textarea Page-Inter'; Want = $(if ($Guess) { 'drawn in Inter ' } else { '' }) },
        @{ Id = 'ge'; Tag = 'textarea Georgia'; Want = 'drawn in Georgia \(' }
    )
    foreach ($zoom in @(100, 125)) {
        if ($zoom -eq 125) {
            # Ctrl+= twice: 110 %, 125 % (the page's own zoom, which Chromium keeps for the site)
            for ($z = 0; $z -lt 2; $z++) { [void][Win]::Press([uint16]0xBB, $true, $false, $false); Start-Sleep -Milliseconds 500 }
            Start-Sleep -Milliseconds 800
        }
        foreach ($b in $boxes) {
            $c = @{ Name = "$label $zoom%"; Win = $bw; Exe = $exeRx; Kind = 'title'; Id = $b.Id; Zoom = $zoom }
            # Go to the box: F9 cycles the four.
            for ($k = 0; $k -lt 4; $k++) { $t = [Win]::Title($bw.Hwnd); if ($t.StartsWith('T|' + $b.Id + '|')) { break }; Send-Keys '{F9}'; Start-Sleep -Milliseconds 500 }
            # (At 100 % the width of 39 characters tells Inter from Georgia by 0.6 % against a noise of 0.7 %: no font is chosen then, and Segoe UI is drawn, never a
            # font of another kind; at 125 % Georgia does not fit the page's height at any zoom, and Inter is chosen.)
            $want = $b.Want
            if ($b.Id -eq 'pi' -and $zoom -eq 100 -and $want -ne '') { $want = 'drawn in (Inter|Segoe UI) ' }
            Test-FontBox $c $b.Tag $want
        }
    }
    [void][Win]::Press([uint16]0x30, $true, $false, $false)
    Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 800
}

# Web apps found by the window's title (Gmail's compose box is in Arial, 13.333 px) and the width of the text across lines: a page titled as Gmail's inbox is, whose
# box is a contenteditable in Arial; and a text area in "Page-Inter" (Inter under a name no table knows) for two short lines. "Hi," and a letter on a line of its own are the
# start of a mail: the grey text must be in the page's font at the page's size from that first letter.
function Webapps-Pages {
    $gmail = @'
<!doctype html><meta charset="utf-8"><title>Inbox - me@example.com - Gmail</title>
<style>body{margin:16px;font:15px/22px Segoe UI} div[contenteditable]{box-sizing:border-box;width:640px;height:120px;margin:8px 0;padding:6px;border:1px solid #888;font:13.333px Arial,Helvetica,sans-serif}</style>
<div id="ce" contenteditable="true" role="textbox" aria-multiline="true" spellcheck="false"></div>
<script>document.getElementById('ce').focus();</script>
'@
    $lines = @'
<!doctype html><meta charset="utf-8"><title>Notes</title>
<style>
@font-face{font-family:"Page-Inter";src:url(data:font/ttf;base64,@INTER@) format("truetype");font-weight:100 900}
body{margin:16px;font:15px/22px Segoe UI} textarea{display:block;box-sizing:border-box;width:640px;height:120px;margin:8px 0;padding:6px;border:1px solid #888;font:15px/22px "Page-Inter",sans-serif}</style>
<textarea id="ce" spellcheck="false"></textarea>
<script>document.fonts.load('15px "Page-Inter"').then(function(){document.getElementById('ce').focus()});document.getElementById('ce').focus();</script>
'@
    $lines = $lines.Replace('@INTER@', (Patched-Inter))
    $g = Join-Path $Out 'webapp-gmail.html'; $l = Join-Path $Out 'webapp-lines.html'
    Set-Content -Path $g -Value $gmail -Encoding UTF8
    Set-Content -Path $l -Value $lines -Encoding UTF8
    return @{ Gmail = ('file:///' + ($g -replace '\\', '/')); Lines = ('file:///' + ($l -replace '\\', '/')) }
}

# Two lines into the box of the page in the window $bw: $line1, Enter, then $line2 until the grey word $word shows. The family drawn (a regex), the size ($px, 0: not
# checked) and, for the width ($byWidth), the fact that the font was found from text on two lines.
function Test-WebApp($c, [string]$name, [string]$line1, [string]$line2, [string]$word, [string]$want, [double]$px, [bool]$byWidth) {
    Ensure-Front $c
    Send-Text $line1 120
    Send-Keys '{ENTER}'
    Start-Sleep -Milliseconds 500
    $m = Mark
    Send-Text $line2
    $e = Wait-Ev { param($e) Ev-GreyIs $e $word } $m 15
    if ($e -eq $null) { Fail "${name}: grey text shows" "no show of '$word'; last read: $(Last-Read $c.Exe | ConvertTo-Json -Compress)"; Shot "$name-nogrey"; return }
    $p = Wait-Ev { param($e) $e.ev -eq 'placed' -and $e.grey -ne $null } $m 5
    Start-Sleep -Milliseconds 400
    $rd = Last-Read $c.Exe
    $drawn = @(Events-Since 0 { param($e) $e.ev -eq 'fact' -and $e.msg -like 'grey font:*' }) | Select-Object -Last 1
    $facts = @(Events-Since $m { param($e) $e.ev -eq 'fact' -and $e.msg -like 'font by width:*' })
    $f = if ($rd) { $rd.font } else { $null }
    Report ("${name}: the program says " + ($f | ConvertTo-Json -Compress) + "; " + $(if ($drawn) { $drawn.msg } else { 'no font fact' }))
    foreach ($fa in $facts) { Report ("${name}: " + $fa.msg) }
    if ($want -ne '') { Check "${name}: the grey text is drawn in $want" ($drawn -ne $null -and $drawn.msg -match $want) $(if ($drawn) { $drawn.msg } else { 'no fact of the font' }) }
    if ($px -gt 0) {
        $got = if ($drawn -ne $null -and $drawn.msg -match ', ([0-9.]+) px') { [double]$Matches[1] } else { 0 }
        Check "${name}: the size drawn is the page's ($px px, within 0.8)" ([Math]::Abs($got - $px) -le 0.8) "drawn at $got px"
    }
    if ($byWidth) { Check "${name}: the font was found by the width of the text on 2 lines" (@($facts | Where-Object { $_.msg -match ' on 2 lines' }).Count -gt 0) ((@($facts) | ForEach-Object { $_.msg }) -join ' // ') }
    Shot-Placed ($name -replace '[^A-Za-z0-9]+', '-')
    if ($p -ne $null) { [void](Check-Baseline $name $p.grey) }
}

function Test-WebAppsIn([string]$label, [string]$exePath, [string]$exeRx, [string]$profileName) {
    Say "web apps in $label"
    $urls = Webapps-Pages
    foreach ($pg in @(
        @{ Tag = 'gmail'; Url = $urls.Gmail; Title = 'Inbox - me@example.com - Gmail'; L1 = 'Hi,'; L2 = 'm'; Word = 'y'; Want = 'drawn in Arial \('; Px = 13.333; Width = $false },
        @{ Tag = 'two lines'; Url = $urls.Lines; Title = 'Notes'; L1 = 'Please let me know if you have any'; L2 = 'ques'; Word = 'tions'; Want = $(if ($Guess) { 'drawn in (Inter|Segoe UI) ' } else { '' }); Px = 0; Width = [bool]$Guess }
    )) {
        $bargs = @("--app=$($pg.Url)", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40')
        $bp = Start-Process $exePath -ArgumentList $bargs -PassThru
        $t = $pg.Title
        $bw = Find-Window { param($w) $w.Title -eq $t } 45
        if ($bw -eq $null) { Fail "${label} $($pg.Tag): the page opens" 'no window with the page title'; Get-Process | Where-Object { $_.Id -eq $bp.Id } | Stop-Process -Force -ErrorAction SilentlyContinue; continue }
        $ok = Focus-Program $bw $exeRx 0.3 0.25
        Check "${label} $($pg.Tag): in front and read by the harness" $ok 'not read'
        if ($ok) {
            $c = @{ Name = "$label web app"; Win = $bw; Exe = $exeRx; Kind = 'title'; Id = 'ce'; Zoom = 100 }
            Test-WebApp $c "$label $($pg.Tag)" $pg.L1 $pg.L2 $pg.Word $pg.Want $pg.Px $pg.Width
        }
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -eq $t } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }
}

function Run-Fonts {
    $furl = Fonts-Page
    $fedge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $fchrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    function FArgs([string]$profileName) { return @("--app=$furl", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40') }
    if ($fedge) {
        Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"let_in": ["msedge"]}' -Encoding ASCII
        Start-Sleep -Milliseconds 2500
        try { Test-FontsIn 'edge' $fedge '(?i)msedge' (FArgs 'fonts-edge-profile'); Test-WebAppsIn 'edge' $fedge '(?i)msedge' 'fonts-edge-profile' }
        finally { Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 2500 }
    } else { Skip 'fonts in edge' 'msedge.exe is not installed' }
    if ($fchrome) { Test-FontsIn 'chrome' $fchrome '(?i)chrome' (FArgs 'fonts-chrome-profile'); Test-WebAppsIn 'chrome' $fchrome '(?i)chrome' 'fonts-chrome-profile' } else { Skip 'fonts in chrome' 'chrome.exe is not installed' }
}

try {
    Clear-Desktop $true
    Disable-Toasts
    Block-Wsl
    Start-Watcher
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
    $hp = Start-Process -FilePath $Harness -ArgumentList @('--seconds', $HarnessSeconds, '--data', "`"$data`"", '--fonts', "`"$Fonts`"", '--no-around-file', "`"$(Join-Path $data 'no-around')`"") -RedirectStandardOutput $script:LogPath -RedirectStandardError $script:ErrPath -PassThru -WindowStyle Hidden
    $ready = Wait-Ev { param($e) $e.ev -eq 'ready' } 0 20
    if ($ready -eq $null) {
        Fail 'the harness starts' ("no 'ready' line in 20 s; stderr: " + $(if (Test-Path $script:ErrPath) { (Get-Content $script:ErrPath -Raw) } else { '' }))
        throw 'no harness'
    }
    Ok 'the harness starts'
    foreach ($p in @(Events-Since 0 { param($e) $e.ev -eq 'problem' })) { Say "problem at start: $($p.msg)" }
    if ($Only -eq 'fonts') { Run-Fonts; throw 'only fonts' }
    if ($Only -eq 'around') { Run-Around; throw 'only fonts' }

    # ================= Notepad =================
    Say 'Notepad'
    $nw = Open-Notepad 30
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
            Test-SpaceAfter $c
            Test-TabPasses $c
            Test-ScreenReader $c
            Test-Theme $c 0
            Test-Theme $c 1
            Test-InputMethod $c
            # The system's monitors, in the units of the boxes': the loop asks when the focus goes to a box (docs: `System::screens`)
            $scr = Last-Screens
            $pb = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
            $want = "$($pb.X),$($pb.Y),$($pb.Width),$($pb.Height)"
            $has = (@($scr) -contains $want)
            Check 'screens: the monitors the loop was told of include the primary screen, in pixels' $has ("told: " + (@($scr) -join ' ') + "; primary: $want")
        }
        Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Dump-NotepadSettings
    }

    # ================= browsers =================
    $page = Join-Path $Out 'page.html'
    @'
<!doctype html><meta charset="utf-8"><title>start</title>
<style>body{font:20px Segoe UI;margin:16px}textarea,div[contenteditable],input{display:block;box-sizing:border-box;width:640px;margin:8px 0;padding:6px;font:20px Segoe UI}textarea{height:70px}div[contenteditable]{height:70px;border:1px solid #888}</style>
<textarea id="ta" spellcheck="false"></textarea>
<div id="ce" contenteditable="true" spellcheck="false"></div>
<input id="pw" type="password">
<textarea id="gb" class="grayling-box" aria-autocomplete="inline"></textarea>
<div id="grayling-box-1" role="textbox" contenteditable="true" aria-autocomplete="both"></div>
<input id="ao" type="text" role="combobox" aria-autocomplete="inline">
<script>
var ids=['ta','ce','pw','gb','grayling-box-1','ao'],cur=0;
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
        Send-Keys '{F9}{F9}{F9}{F9}{F9}{F9}'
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
            elseif ($label -eq 'firefox' -or $script:IsArm) { Wait-Settled $c }
            [void](Test-Completion $c $t[2])
            if ($id -eq 'ta') { Test-Typo $c $true; Test-SpaceAfter $c; if ($label -eq 'chrome') { Test-InputMethod $c }; if ($label -eq 'firefox') { Test-Busy $c } }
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
        # a textarea of the class grayling-box, with aria-autocomplete="inline" beside it (what grayling/web sets): nothing may show, and the box says why: it completes by itself
        $m = Mark
        Send-Keys '{F9}'
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2000
        $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.classes -ne $null -and ($e.classes -contains 'grayling-box') })
        $ro = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.editable -eq $true -and $e.own_suggestions -eq $true })
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        $ariaFact = @(Events-Since $m { param($e) $e.ev -eq 'fact' -and $e.msg -like 'focus *aria=*' }) | ForEach-Object { $_.msg -replace '^focus ', '' } | Select-Object -Last 1
        Say "${label} grayling-box: the box as the loop read it: $ariaFact"
        # (A browser may tell it by the class, by its ARIA, or both: Chromium gives a textarea's class, not its aria-autocomplete; Firefox the other way round and both.)
        if ($label -eq 'firefox' -and $r.Count -eq 0 -and $ro.Count -eq 0) {
            Skip "${label} grayling-box (a textarea with an id of its own)" "Firefox gives no class list and no aria-autocomplete through UI Automation: a box with an id of its own cannot be told (a box without one gets the id grayling-box-…, below)"
        } else {
            Check "${label} grayling-box: the loop knows that it completes by itself (its class or its aria-autocomplete)" (($ro.Count -ge 1) -or ($r.Count -ge 1)) "neither the class nor own_suggestions; the box as read: $ariaFact"
            Check "${label} grayling-box: nothing shows" ($shown.Count -eq 0) 'something showed in a grayling-box'
        }
        Shot "$label-graylingbox"
        # A box without a class: a div with the id `grayling-box-1` (what grayling/web gives a box that has no id of its own; Firefox gives no class list, but the id is the AutomationId)
        $m = Mark
        Send-Keys '{F9}'
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2000
        $r = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.classes -ne $null -and ($e.classes -contains 'grayling-box') })
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        Check "${label} (a box with the id grayling-box-1): the loop knows that it completes by itself (its AutomationId)" ($r.Count -ge 1) 'no read with the class grayling-box'
        Check "${label} (a box with the id grayling-box-1): nothing shows" ($shown.Count -eq 0) 'something showed'
        # A box with only an aria-autocomplete: no browser gives it through UI Automation (found on the runners: not Chromium's AriaProperties, nothing in Firefox's), so it is
        # shown to be left alone only if the program says; otherwise skipped, saying so.
        $m = Mark
        Send-Keys '{F9}'
        Start-Sleep -Milliseconds 800
        Send-Text 'Please let me know if you have any ques'
        Start-Sleep -Milliseconds 2000
        $ro = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.editable -eq $true -and $e.own_suggestions -eq $true })
        $shown = @(Events-Since $m { param($e) $e.ev -eq 'show' -and $e.shown -eq $true })
        if ($ro.Count -ge 1) {
            Ok "${label} (input role=combobox, aria-autocomplete=inline): it reaches the loop (own_suggestions)"
            Check "${label} (input role=combobox, aria-autocomplete=inline): nothing shows" ($shown.Count -eq 0) 'something showed in a box that completes by itself'
        } else {
            Skip "${label} (input role=combobox, aria-autocomplete=inline)" 'the program gives aria-autocomplete through no UI Automation property (found on the runners: not in Chromium, not in Firefox); such a box is told by its class or its id'
        }
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'T|*' } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }

    $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $firefox = @("$env:ProgramFiles\Mozilla Firefox\firefox.exe", "${env:ProgramFiles(x86)}\Mozilla Firefox\firefox.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    function Chromium-Args([string]$profileName) { return @("--app=$url", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40') }
    if ($edge) {
        # Edge has text prediction of its own, so Grayling leaves it alone by default (policy.rs, OwnSuggestions; its unit tests say so). Here the
        # person lets it in (`let_in`), and Edge's own prediction is off (the policy above), so that the rest of this section is the browser's text boxes as before.
        Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"let_in": ["msedge"]}' -Encoding ASCII
        Start-Sleep -Milliseconds 2500
        try { Test-Browser 'edge' $edge '(?i)msedge' (Chromium-Args 'edge-profile') }
        finally { Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 2500 }
    } else { Skip 'edge' 'msedge.exe is not installed' }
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

    # ================= the font of the grey text in a page with web fonts =================
    Run-Fonts

    # ================= the text shown around the box =================
    Run-Around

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

    # ================= 150 % =================
    # The same checks with the display's scale at 150 % (Windows tells the programs, which draw bigger; the grey text, the dots and the chip follow the DPI of the monitor).
    Say 'dpi 150'
    Say ("display scale now: " + [DpiScale]::Info() + "; resolution " + [Resolution]::Current() + "; modes: " + ([Resolution]::Modes() -join ' '))
    $bigger = @([Resolution]::Modes() | Where-Object { $_ -match '^(\d+)x(\d+)$' -and [int]$Matches[1] -ge 1920 -and [int]$Matches[2] -ge 1080 } | Select-Object -First 1)
    $changedRes = $false
    if ($bigger.Count -eq 1 -and $bigger[0] -ne [Resolution]::Current()) {
        $wh = $bigger[0].Split('x')
        $r = [Resolution]::Set([int]$wh[0], [int]$wh[1])
        Say ("resolution to $($bigger[0]): $r; display scale: " + [DpiScale]::Info())
        $changedRes = ($r -eq 'ok')
    }
    if (-not (Set-DpiScale 150)) {
        if ($changedRes) { [Resolution]::Restore() }
        Skip 'dpi 150 %' ("the display's scale cannot be set on this computer: " + $script:DpiWhy)
    } else {
        try {
            Say ("display scale: " + [DpiScale]::Info())
            $dnw = Open-Notepad 30
            if ($dnw -eq $null) { Fail 'notepad at 150 %: a window' 'none' } else {
                $ok = Focus-Program $dnw '(?i)notepad' 0.5 0.5
                Check 'notepad at 150 %: in front and read by the harness' $ok 'not read'
                if ($changedRes) {
                    # (WM_DISPLAYCHANGE: the monitors are read again)
                    # (what the display is now, from the system: .NET's own `Screen` keeps the size it had when this script began)
                    $curRes = [Resolution]::Current().Split('x')
                    $dpb = [pscustomobject]@{ Width = [int]$curRes[0]; Height = [int]$curRes[1] }
                    $t0 = Get-Date; $now = $false
                    while (-not $now -and ((Get-Date) - $t0).TotalSeconds -lt 8) {
                        if (@(Last-Screens) | Where-Object { $_ -match "^-?\d+,-?\d+,$($dpb.Width),$($dpb.Height)$" }) { $now = $true }
                        if (-not $now) { Start-Sleep -Milliseconds 300 }
                    }
                    Check 'screens: after the display changed, the loop was told the new size' $now ("told: " + (@(Last-Screens) -join ' ') + "; now: $($dpb.Width)x$($dpb.Height)")
                }
                if ($ok) {
                    $c = @{ Name = 'notepad 150%'; Win = $dnw; Exe = '(?i)notepad'; Kind = 'uia' }
                    [void](Test-Completion $c $false)
                    Test-Typo $c $false
                }
            }
            Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            # (A WPF box made here is not tried at 150 %: it wraps its text while Windows tells it the scale, and the position it reports then is not the text's: a WPF program that
            # follows the scale is another matter. Win32 boxes, Notepad and the browsers are.)
            if ($winExe -ne $null) {
                $dp = Start-Process $winExe -PassThru
                $dw = Find-Window { param($w) $w.Title -like 'T|win*' } 40
                if ($dw -ne $null -and (Focus-Program $dw '(?i)winbox' 0.5 0.25)) {
                    $c = @{ Name = 'win32 edit 150%'; Win = $dw; Exe = '(?i)winbox'; Kind = 'title'; Id = 'win' }
                    [void](Test-Completion $c $true)
                    Test-Typo $c $false
                } else { Fail 'win32 at 150 %: the window opens and is read' 'no window or not read' }
                try { Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue } catch { }
            }
            if ($edge) {
                # (Edge has predictions of its own, so Grayling leaves it alone unless it is let in, as above.)
                Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"let_in": ["msedge"]}' -Encoding ASCII
                Start-Sleep -Milliseconds 2500
                try { Test-Browser 'edge 150%' $edge '(?i)msedge' (Chromium-Args 'edge-profile-150') }
                finally { Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 2500 }
            }
        } finally {
            [void](Set-DpiScale 100)
            $script:UiScale = 1.0
            if ($changedRes) { [Resolution]::Restore() }
        }
    }

    # ================= the chips, in both themes (states the loop does not make as well) =================
    Say 'gallery'
    $gw = Open-Notepad 30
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
    if ($_.ToString() -ne 'no harness' -and $_.ToString() -ne 'only fonts') { Fail 'the script itself' ($_.ToString() + ' at ' + $_.ScriptStackTrace) }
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
    if ($script:AroundNotes.Count -gt 0) {
        $summary += 'the text around the box (lengths, hashes of its last 40 characters, what reading it costs):'
        foreach ($n in $script:AroundNotes) { $summary += "  $n" }
    }
    $summary += 'focus facts (control types, classes, frameworks, paths):'
    foreach ($f in $facts) { $summary += "  $($f.msg)" }
    $summary | Set-Content -Path (Join-Path $Out 'summary.txt') -Encoding UTF8
    $summary | Select-Object -First 8 | ForEach-Object { Say $_ }
    if ($hp -ne $null -and -not $hp.HasExited) { try { Stop-Process -Id $hp.Id -Force -ErrorAction SilentlyContinue } catch { } }
    Get-Process notepad, wordpad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Stop-Watcher
    Unblock-Wsl
    Set-Theme 1
    Say "passed: $($script:Passed), failed: $($script:Failed.Count), skipped: $($script:Skipped)"
}

if ($script:Failed.Count -gt 0) { exit 1 }
exit 0
