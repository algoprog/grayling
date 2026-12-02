# The text shown around the box (BoxState.around): pages and windows with text above a box, what the harness says of the text it read around
# the box (its length, a hash of its last 40 characters, and with GRAYLING_E2E=1 the text itself: these are test texts), against what the page
# has; a password above a box that is never in it; a box in a program that is left out or never read that gets none; and what reading it
# costs (the reads' median and 95th percentile, and the harness's processor time while typing, with the reading off and on).
# Dot-sourced by windows.ps1 (it uses its helpers: Mark, Wait-Ev, Events-Since, Focus-Program, Report, Check, Build-Exe, and so on).

if (-not ('Around' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Text;
public static class Around {
    // The words of a text, and a hash of the last n characters of it with its white space as single spaces and its ends trimmed
    // (FNV-1a over their UTF-8 bytes, 16 hex digits): the same as grayling_windows::tail_hash.
    public static int Words(string s) { return s.Split((char[])null, StringSplitOptions.RemoveEmptyEntries).Length; }
    public static string Tail(string s, int n) {
        string flat = string.Join(" ", s.Split((char[])null, StringSplitOptions.RemoveEmptyEntries));
        string tail = flat.Length > n ? flat.Substring(flat.Length - n) : flat;
        ulong h = 14695981039346656037UL;
        foreach (byte b in Encoding.UTF8.GetBytes(tail)) { h ^= b; unchecked { h *= 1099511628211UL; } }
        return h.ToString("x16");
    }
}
'@
}

$script:AroundNotes = New-Object System.Collections.ArrayList
function Around-Note([string]$m) { Report $m; [void]$script:AroundNotes.Add($m) }

# What each page ends with (the last text before its box): longer than 40 characters, so that where blocks are broken does not matter.
$script:AroundLast = @{
    chat = 'Sounds good, I will bring the printed copies of the agenda and the budget for everyone.'
    mail = 'Let me know if that works for you, and whether Priya can join us for lunch as well.'
    form = 'Your answer to the question above, in a few lines, as you would say it to a friend:'
    native = 'Your answer to the question above, in a few lines, as you would say it to a friend:'
}

function Around-Pages {
    $msgs = @(
        'Hi everyone, the quarterly planning meeting is moved to Thursday afternoon, please check the new invite.',
        'Thanks for the heads up, I can make it, although I will need to leave a little early for the dentist.',
        'No problem at all, we will start with the budget so that you can drop out before the roadmap part.',
        'Could someone share the latest numbers from the last quarter before we meet, so that we can read them?',
        'I uploaded the spreadsheet to the shared folder this morning, the totals are on the first sheet only.',
        'Great, I also added a short summary of the open risks at the top of the document for the newcomers.',
        'One more thing, the room on the third floor has no projector today, so we meet in the small one.',
        'The small room only fits eight people, so please tell me if you plan to join and I will count heads.',
        'Count me in, and Maria says she will come too, which makes ten with the people from the other team.',
        'Then we will need the big room after all, I will ask the front desk whether it is free on Thursday.',
        'The front desk says the big room is booked until noon, but after that it is free for the whole day.',
        'Perfect, let us move the start to one thirty then, and keep the agenda exactly as it was before.',
        'I will update the invite and send it again, please accept it so that I know who is coming along.',
        'Sounds good, I will bring the printed copies of the agenda and the budget for everyone.'
    )
    $filler = 1..26 | ForEach-Object { "Older message number $_ about the plans for the week, with enough words to fill a line of the chat." }
    $all = @($filler) + $msgs
    $divs = ($all | ForEach-Object { '<div class="m">' + [System.Net.WebUtility]::HtmlEncode($_) + '</div>' }) -join "`n"
    $chat = @'
<!doctype html><meta charset="utf-8"><title>Around chat</title>
<style>html,body{height:100%;margin:0}body{display:flex;flex-direction:column;font:15px/22px Segoe UI}
#list{flex:1;overflow:auto;padding:8px 16px}.m{margin:6px 0}
#ce{box-sizing:border-box;height:90px;margin:8px 16px;padding:6px;border:1px solid #888;font:15px/22px Segoe UI}</style>
<div id="list">@MSGS@</div>
<div id="ce" contenteditable="true" role="textbox" spellcheck="false"></div>
<script>var l=document.getElementById('list');l.scrollTop=l.scrollHeight;function fo(){document.getElementById('ce').focus()}fo();window.addEventListener('focus',fo);</script>
'@
    $chat = $chat.Replace('@MSGS@', $divs)
    $mail = @'
<!doctype html><meta charset="utf-8"><title>Around mail</title>
<style>body{margin:16px;font:15px/22px Segoe UI}input{font:15px Segoe UI;width:420px}blockquote{margin:12px 0;padding-left:12px;border-left:3px solid #aaa}
#ce{box-sizing:border-box;width:700px;height:200px;margin:8px 0;padding:6px;border:1px solid #888;font:15px/22px Segoe UI}</style>
<div><label>Subject: <input id="subj" type="text" value="Re: Lunch on Friday?"></label></div>
<blockquote>On Monday Sam wrote:<br>Hi there, are you free for lunch on Friday? I was thinking of the new place by the river, around noon.</blockquote>
<p>Let me know if that works for you, and whether Priya can join us for lunch as well.</p>
<div id="ce" contenteditable="true" role="textbox" spellcheck="false"></div>
<script>function fo(){document.getElementById('ce').focus()}fo();window.addEventListener('focus',fo);</script>
'@
    $form = @'
<!doctype html><meta charset="utf-8"><title>Around form</title>
<style>body{margin:16px;font:15px/22px Segoe UI}input{font:15px Segoe UI;width:300px}
#f{box-sizing:border-box;display:block;width:700px;height:250px;margin:8px 0;padding:6px;border:1px solid #888;font:15px/22px Segoe UI}</style>
<p>Tell us why you want to join the club, and what you hope to learn from the other members.</p>
<div><label for="pw">Password</label> <input id="pw" type="password" value="s3cretValue99"></div>
<label for="f">Your answer to the question above, in a few lines, as you would say it to a friend:</label>
<textarea id="f" spellcheck="false"></textarea>
<script>function fo(){document.getElementById('f').focus()}fo();window.addEventListener('focus',fo);</script>
'@
    $urls = @{}
    foreach ($p in @(@('chat', $chat), @('mail', $mail), @('form', $form))) {
        $path = Join-Path $Out ("around-" + $p[0] + ".html")
        Set-Content -Path $path -Value $p[1] -Encoding UTF8
        $urls[$p[0]] = 'file:///' + ($path -replace '\\', '/')
    }
    return $urls
}

# The reads of the text around the box that the harness said since $m: the `around` facts (path, counts, ms; never text).
function Around-Facts([int]$m) { return @(Events-Since $m { param($e) $e.ev -eq 'fact' -and $e.msg -like 'around path=*' }) }

function Around-Ms($facts) {
    $v = @($facts | ForEach-Object { if ($_.msg -match ' ms=([0-9.]+)') { [double]$Matches[1] } } | Sort-Object)
    if ($v.Count -eq 0) { return $null }
    return @{ N = $v.Count; P50 = $v[[int](($v.Count - 1) * 0.5)]; P95 = $v[[int](($v.Count - 1) * 0.95)]; Max = $v[$v.Count - 1] }
}

# Types until the harness says a read of the box with text around it; then the checks against what the page has.
function Check-Around($c, [string]$name, [string]$page, [string[]]$have, [string[]]$not, [int]$minWords, [int]$m0) {
    Ensure-Front $c
    $m = Mark
    $e = $null
    # (A read of the text around that is given up for the time it took, as a program's first read can be, is asked again 3 s later, with the next key.)
    for ($round = 0; $round -lt 3 -and $e -eq $null; $round++) {
        Send-Text $(if ($round -eq 0) { 'Please let me know if you have any' } else { ' and a little more' }) 40
        $e = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.exe -ne $null -and $e.exe -match $c.Exe -and $e.around -ne $null } $m 5
    }
    # (the fact of the read may be from before the keys: the last one said)
    $facts = Around-Facts 0
    $path = if ($facts.Count -gt 0) { ($facts | Select-Object -Last 1).msg } else { 'no around fact' }
    Check "${name}: the text around the box is read" ($e -ne $null) "no read with text around it; facts: $path; last read: $(Last-Read $c.Exe | ConvertTo-Json -Compress)"
    if ($e -eq $null) { return $null }
    $t = [string]$e.text_around
    $words = [Around]::Words($t)
    Around-Note ("${name}: around {0} chars, {1} words, tail {2}, the page's {3}; {4}" -f [int]$e.around, $words, $e.around_tail, [Around]::Tail($script:AroundLast[$page], 40), $path)
    Check "${name}: its length is what the harness says" ($t.Length -eq [int]$e.around) ("text " + $t.Length + " chars, said " + $e.around)
    Check "${name}: its last 40 characters are the page's" ($e.around_tail -eq [Around]::Tail($script:AroundLast[$page], 40)) ("tail '" + $(if ($t.Length -gt 60) { $t.Substring($t.Length - 60) } else { $t }) + "'")
    Check "${name}: it is at most 100 words, and at least $minWords" ($words -le 100 -and $words -ge $minWords) "$words words"
    foreach ($h in $have) { Check "${name}: it has '$h'" ($t -like "*$h*") ("text: '" + $(if ($t.Length -gt 200) { $t.Substring(0, 200) } else { $t }) + "'") }
    foreach ($x in $not) { Check "${name}: it has no '$x'" (-not ($t -like "*$x*")) 'it is there' }
    Check "${name}: it is not the box's own text" (-not ($t -like '*Please let me know*')) 'the typed text is in it'
    return $e
}

function Test-AroundIn([string]$label, [string]$exePath, [string]$exeRx, [string]$profileName) {
    Say "around in $label"
    $urls = Around-Pages
    $pages = @(
        @{ Tag = 'chat'; Title = 'Around chat'; Fy = 0.9; Have = @('printed copies of the agenda'); Not = @(); Min = 50 },
        @{ Tag = 'mail'; Title = 'Around mail'; Fy = 0.75; Have = @('new place by the river', 'Lunch on Friday'); Not = @(); Min = 20 },
        @{ Tag = 'form'; Title = 'Around form'; Fy = 0.55; Have = @('join the club'); Not = @('s3cretValue99', 'secretValue'); Min = 18 }
    )
    foreach ($pg in $pages) {
        $bargs = @("--app=$($urls[$pg.Tag])", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40')
        $bp = Start-Process $exePath -ArgumentList $bargs -PassThru
        $t = $pg.Title
        $bw = Find-Window { param($w) $w.Title -like "$t*" } 45
        if ($bw -eq $null) { Fail "${label} $($pg.Tag) around: the page opens" 'no window with the page title'; Get-Process | Where-Object { $_.Id -eq $bp.Id } | Stop-Process -Force -ErrorAction SilentlyContinue; continue }
        $m0 = Mark
        $ok = Focus-Program $bw $exeRx 0.5 $pg.Fy
        Check "${label} $($pg.Tag) around: in front and read by the harness" $ok 'not read'
        if ($ok) {
            $c = @{ Name = "$label $($pg.Tag)"; Win = $bw; Exe = $exeRx; Kind = 'title'; Id = 'ce' }
            $e = Check-Around $c "$label $($pg.Tag) around" $pg.Tag $pg.Have $pg.Not $pg.Min $m0
            if ($e -ne $null -and $pg.Tag -eq 'chat') {
                # Not on each key: another 4.5 s of typing, and the box is asked for its text around at most twice.
                $m = Mark
                Send-Text 'and then we can all go for lunch together, if the weather stays as nice as it is now.' 55
                $n = (Around-Facts $m).Count
                Check "$label chat around: not on each key (about 80 keys in 4.5 s: at most 3 reads of the text around)" ($n -le 3) "$n reads"
            }
        }
        Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like "$t*" } | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }
}

# A native window: a label, a password box, a label that ends as the pages do, and the text box with the focus. F9 moves to the password box.
$script:AroundSrc = @'
using System;
using System.Drawing;
using System.Windows.Forms;
public static class AroundBox {
    [STAThread] public static void Main(string[] args) {
        string tag = args.Length > 0 ? args[0] : "around";
        Form f = new Form();
        f.Text = "T|" + tag + "|"; f.Width = 900; f.Height = 440; f.StartPosition = FormStartPosition.Manual; f.Location = new Point(60, 60); f.TopMost = true;
        f.KeyPreview = true;
        Font font = new Font("Segoe UI", 12);
        Label q = new Label(); q.Text = "Question 1: why do you want to join the club, and what do you hope to learn?"; q.AutoSize = true; q.Font = font; q.Location = new Point(10, 10);
        Label p = new Label(); p.Text = "Password"; p.AutoSize = true; p.Font = font; p.Location = new Point(10, 50);
        TextBox pw = new TextBox(); pw.UseSystemPasswordChar = true; pw.Text = "hunter2native"; pw.Font = font; pw.Bounds = new Rectangle(110, 46, 300, 30);
        Label a = new Label(); a.Text = "Your answer to the question above, in a few lines, as you would say it to a friend:"; a.AutoSize = true; a.Font = font; a.Location = new Point(10, 96);
        TextBox tb = new TextBox(); tb.Multiline = true; tb.Font = font; tb.Bounds = new Rectangle(10, 130, 860, 220);
        f.Controls.AddRange(new Control[] { q, p, pw, a, tb });
        f.KeyDown += delegate (object s, KeyEventArgs e) { if (e.KeyCode == Keys.F9) { e.Handled = true; if (pw.Focused) { tb.Focus(); } else { pw.Focus(); } } };
        f.Shown += delegate { tb.Focus(); };
        Application.Run(f);
    }
}
'@

# The last `around_reads` the harness said (how many reads of the text around the system has made so far).
function Around-Reads { Pump-Log; for ($i = $script:Events.Count - 1; $i -ge 0; $i--) { $e = $script:Events[$i]; if ($e.ev -eq 'read' -and $e.around_reads -ne $null) { return [int64]$e.around_reads } }; return 0 }

function Test-AroundNative {
    Say 'around: a native window'
    $exe = Build-Exe 'aroundbox' $script:AroundSrc @([System.Windows.Forms.Form].Assembly.Location, [System.Drawing.Point].Assembly.Location)
    if ($exe -eq $null) { Fail 'around native: the test program builds' 'csc failed'; return }
    $keep = Join-Path $Out 'KeePass.exe'
    $left = Join-Path $Out 'leftout.exe'
    Copy-Item $exe $keep -Force
    Copy-Item $exe $left -Force
    # 1. A window with text above its box.
    $p = Start-Process $exe -ArgumentList 'around' -PassThru
    $w = Find-Window { param($w) $w.Title -like 'T|around|*' } 40
    if ($w -eq $null) { Fail 'around native: the window opens' 'none' } else {
        $m0 = Mark
        $ok = Focus-Program $w '(?i)aroundbox' 0.5 0.6
        Check 'around native: in front and read by the harness' $ok 'not read'
        if ($ok) {
            $c = @{ Name = 'native'; Win = $w; Exe = '(?i)aroundbox'; Kind = 'uia' }
            [void](Check-Around $c 'native around' 'native' @('join the club') @('hunter2native', 'hunter2') 15 $m0)
            # 2. The password box with the focus: nothing around it, and no read of it.
            Start-Sleep -Milliseconds 3500
            $r0 = Around-Reads
            $m = Mark
            Send-Keys '{F9}'
            Start-Sleep -Milliseconds 800
            Send-Text 'Please let me know if you have any ques' 40
            Start-Sleep -Milliseconds 3500
            $sec = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.secure -eq $true })
            $with = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.secure -eq $true -and $e.around -ne $null })
            Check 'around native password box: read as secure' ($sec.Count -ge 1) 'not read as secure'
            Check 'around native password box: no text around it' ($with.Count -eq 0) 'there is text around a password box'
            Check 'around native password box: the text around was not even read (reads of it before and after)' ((Around-Reads) -le $r0) ("before $r0, after " + (Around-Reads))
        }
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
    }
    Start-Sleep -Milliseconds 800
    # 3. A program the person left out: the loop says so after its first look at the box (`wanted` false), and nothing is read around it.
    Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"left_out": ["leftout"]}' -Encoding ASCII
    Start-Sleep -Milliseconds 2500
    try {
        # (a read of the text around that was asked for the box before is done by now; the window is told of before it is made, as it takes the focus by itself)
        Start-Sleep -Milliseconds 3500
        $r0 = Around-Reads
        $m = Mark
        $p = Start-Process $left -ArgumentList 'leftout' -PassThru
        $w = Find-Window { param($w) $w.Title -like 'T|leftout|*' } 40
        if ($w -eq $null) { Fail 'around left-out: the window opens' 'none' } else {
            $ok = Focus-Program $w '(?i)leftout' 0.5 0.6
            Check 'around left-out: in front and read by the harness' $ok 'not read'
            if ($ok) {
                Send-Text 'Please let me know if you have any ques' 60
                Start-Sleep -Milliseconds 4000
                $off = Wait-Ev { param($e) $e.ev -eq 'wanted' -and $e.on -eq $false } $m 5
                $reads = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.exe -match '(?i)leftout' })
                $with = @($reads | Where-Object { $_.around -ne $null })
                Check 'around left-out: the loop told the system that it does not want suggestions there' ($off -ne $null) 'no wanted=false'
                Check 'around left-out: the box is read by the system' ($reads.Count -ge 1) 'no read'
                Check 'around left-out: no text around it' ($with.Count -eq 0) 'there is text around the box'
                Check 'around left-out (a program the person left out): the text around was not read at all' ((Around-Reads) -le $r0) ("before $r0, after " + (Around-Reads))
            }
            try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
        }
    } finally {
        Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 2500
    }
    # 4. A program that is never read (a password manager's name): no text around, and no read of it.
    $p = Start-Process $keep -ArgumentList 'keepass' -PassThru
    $w = Find-Window { param($w) $w.Title -like 'T|keepass|*' } 40
    if ($w -eq $null) { Fail 'around keepass: the window opens' 'none' } else {
        $ok = Focus-Program $w '(?i)keepass' 0.5 0.6
        Check 'around keepass: in front and read by the harness' $ok 'not read'
        if ($ok) {
            Start-Sleep -Milliseconds 2000
            $r0 = Around-Reads
            $m = Mark
            Send-Text 'Please let me know if you have any ques' 60
            Start-Sleep -Milliseconds 4000
            $reads = @(Events-Since $m { param($e) $e.ev -eq 'read' -and $e.exe -match '(?i)keepass' })
            $with = @($reads | Where-Object { $_.around -ne $null })
            Check 'around keepass (a program that is never read): the box is read by the system' ($reads.Count -ge 1) 'no read'
            Check 'around keepass: no text around it' ($with.Count -eq 0) 'there is text around the box'
            Check 'around keepass: the text around was not read at all' ((Around-Reads) -le $r0) ("before $r0, after " + (Around-Reads))
        }
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
    }
    Start-Sleep -Milliseconds 800
}

# The person leaves out the program they are typing in, in the middle of typing: from that moment nothing more is read around its box (the count of
# reads, said by the harness with `wanted`, stays), and the reads of the box after it have no text around them. The program is a copy of the native
# window under a name of its own; the settings file is changed between two stretches of typing, and the second is longer than the 3 s after which
# the reading would have been asked again.
function Test-AroundLeftOutWhileTyping {
    Say 'around: left out in the middle of typing'
    $src = Join-Path $Out 'aroundbox.exe'
    if (-not (Test-Path $src)) { Skip 'around left out while typing' 'the test program was not built'; return }
    $exe = Join-Path $Out 'midout.exe'
    Copy-Item $src $exe -Force
    Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 3000
    $p = Start-Process $exe -ArgumentList 'midout' -PassThru
    try {
        $w = Find-Window { param($w) $w.Title -like 'T|midout|*' } 40
        if ($w -eq $null) { Fail 'around mid-typing: the window opens' 'none'; return }
        $ok = Focus-Program $w '(?i)midout' 0.5 0.6
        Check 'around mid-typing: in front and read by the harness' $ok 'not read'
        if (-not $ok) { return }
        $m = Mark
        $e = $null
        for ($round = 0; $round -lt 3 -and $e -eq $null; $round++) {
            Send-Text $(if ($round -eq 0) { 'Please let me know if you have any' } else { ' and a little more' }) 40
            $e = Wait-Ev { param($e) $e.ev -eq 'read' -and $e.exe -match '(?i)midout' -and $e.around -ne $null } $m 5
        }
        Check 'around mid-typing: the text around the box is read while the program is wanted' ($e -ne $null) 'no read with text around it'
        # Typing goes on, the settings change in the middle of it.
        Send-Text ' and then some more words to type while it is on' 40
        $m = Mark
        $t0 = Get-Date
        Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"left_out": ["midout"]}' -Encoding ASCII
        Send-Text ' and many more words typed after the program was left out, for long enough that the reading would be asked for again, which it must not be' 40
        $off = Wait-Ev { param($e) $e.ev -eq 'wanted' -and $e.on -eq $false } $m 5
        Check 'around mid-typing: the loop told the system that the program is not wanted' ($off -ne $null) 'no wanted=false'
        if ($off -ne $null) {
            $at = $script:Events.IndexOf($off)
            $frozen = [int64]$off.around_reads
            $after = @(Events-Since ($at + 1) { param($e) $e.ev -eq 'read' -and $e.exe -match '(?i)midout' })
            $with = @($after | Where-Object { $_.around -ne $null })
            $moved = @($after | Where-Object { $_.around_reads -ne $null -and [int64]$_.around_reads -ne $frozen })
            Say ("around mid-typing: wanted=false said $([int](($script:Events[$at].t) / 1000)) s into the run, reads of the text around then $frozen; " + $after.Count + ' reads of the box after it')
            Around-Note ("around mid-typing: left out while typing; the loop said wanted=false; reads of the text around frozen at $frozen; " + $after.Count + ' reads of the box after it, ' + $with.Count + ' with text around')
            Check 'around mid-typing: reads of the box went on after it' ($after.Count -ge 5) ("" + $after.Count + ' reads')
            Check 'around mid-typing: no text around in any read of the box after it' ($with.Count -eq 0) ("" + $with.Count + ' reads have it')
            Check 'around mid-typing: not one more read of the text around began after it (the count is frozen)' ($moved.Count -eq 0 -and (Around-Reads) -eq $frozen) ("frozen at $frozen, now " + (Around-Reads))
        }
    } finally {
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
        Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 2500
    }
}

# What the reading costs: the same typing (one key every 60 ms) with the reading off and on, in a page and in a native window: the reads' median and
# 95th percentile (the harness's `stats`), the harness's processor time as a share of one core, and the reads of the text around (their own time).
function Cpu-Of($p) { $p.Refresh(); return $p.TotalProcessorTime.TotalSeconds }

function Cost-Run([string]$label, $c, [bool]$on, [int]$secs) {
    $noFile = Join-Path $data 'no-around'
    if ($on) { Remove-Item -Path $noFile -ErrorAction SilentlyContinue } else { New-Item -ItemType File -Force -Path $noFile | Out-Null }
    Start-Sleep -Milliseconds 600
    Ensure-Front $c
    Clear-Box $c
    # (the harness looks for these files every 100 ms)
    New-Item -ItemType File -Force -Path (Join-Path $data 'stats-reset') | Out-Null
    Start-Sleep -Milliseconds 500
    $m = Mark
    $c0 = Cpu-Of $hp; $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt $secs) { Send-Text 'the quick brown fox jumps over the lazy dog ' 60 }
    $el = ((Get-Date) - $t0).TotalSeconds; $c1 = Cpu-Of $hp
    New-Item -ItemType File -Force -Path (Join-Path $data 'stats-now') | Out-Null
    Start-Sleep -Milliseconds 700
    # (the last one: the harness also says them every 10 s)
    $st = @(Events-Since $m { param($e) $e.ev -eq 'stats' }) | Select-Object -Last 1
    $cpu = ($c1 - $c0) / $el * 100
    $a = Around-Ms (Around-Facts $m)
    $line = "cost ${label} reading " + $(if ($on) { 'on ' } else { 'off' }) + (": harness CPU {0:N2} % of one core over {1:N0} s; " -f $cpu, $el)
    if ($st -ne $null) { $line += ("reads of the box {0}: median {1:N2} ms, 95th percentile {2:N2} ms, max {3:N1} ms" -f $st.reads, $st.p50_ms, $st.p95_ms, $st.max_ms) } else { $line += 'no stats line' }
    if ($a -ne $null) { $line += ("; reads of the text around {0}: median {1:N1} ms, 95th percentile {2:N1} ms, max {3:N1} ms" -f $a.N, $a.P50, $a.P95, $a.Max) }
    Around-Note $line
    Remove-Item -Path $noFile -ErrorAction SilentlyContinue
    $script:CostOut = @{ Cpu = $cpu; P50 = $(if ($st) { $st.p50_ms } else { 0 }); P95 = $(if ($st) { $st.p95_ms } else { 0 }); Around = $a }
}

function Test-AroundCost([string]$exePath, [string]$exeRx, [string]$profileName) {
    Say 'around: the cost'
    $urls = Around-Pages
    $bargs = @("--app=$($urls['chat'])", "--user-data-dir=`"$(Join-Path $Out $profileName)`"", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--window-size=900,500', '--window-position=40,40')
    $bp = Start-Process $exePath -ArgumentList $bargs -PassThru
    $bw = Find-Window { param($w) $w.Title -like 'Around chat*' } 45
    if ($bw -eq $null) { Fail 'around cost: the chat page opens' 'none'; Get-Process | Where-Object { $_.Id -eq $bp.Id } | Stop-Process -Force -ErrorAction SilentlyContinue; return }
    if (-not (Focus-Program $bw $exeRx 0.5 0.9)) { Fail 'around cost: the chat page is read' 'not read'; Get-Process | Where-Object { $_.Id -eq $bp.Id } | Stop-Process -Force -ErrorAction SilentlyContinue; return }
    $c = @{ Name = 'cost chat'; Win = $bw; Exe = $exeRx; Kind = 'title'; Id = 'ce' }
    $r = @()
    foreach ($want in @($false, $true, $false, $true)) { Cost-Run 'chat page' $c $want 15 | Out-Null; $r += , $script:CostOut }
    $ran = @($r | Where-Object { $_.Around -ne $null })
    Check 'around cost: the reading of the text around ran while it was on' ($ran.Count -ge 1) 'no read of the text around in the runs with it on'
    $offRuns = @($r[0], $r[2]); $onRuns = @($r[1], $r[3])
    $cpuOff = ($offRuns | ForEach-Object { $_.Cpu } | Measure-Object -Average).Average
    $cpuOn = ($onRuns | ForEach-Object { $_.Cpu } | Measure-Object -Average).Average
    Around-Note ("cost chat page, mean of two runs: harness CPU while typing {0:N2} % off, {1:N2} % on" -f $cpuOff, $cpuOn)
    Check 'around cost: the harness CPU while typing grows by less than 8 points of one core with the reading on (a runner varies by up to 5 from run to run: this catches a reading that runs away, the numbers are in the report)' (($cpuOn - $cpuOff) -lt 8) ("off $cpuOff, on $cpuOn")
    Get-Process | Where-Object { $_.Id -eq $bp.Id -or $_.MainWindowTitle -like 'Around chat*' } | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 800
}

function Run-Around {
    $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    $chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($edge) {
        # (Edge has predictions of its own, so Grayling leaves it alone unless it is let in.)
        Set-Content -Path (Join-Path $data 'desktop.json') -Value '{"let_in": ["msedge"]}' -Encoding ASCII
        Start-Sleep -Milliseconds 2500
        try { Test-AroundIn 'edge' $edge '(?i)msedge' 'around-edge-profile' }
        finally { Remove-Item -Path (Join-Path $data 'desktop.json') -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 2500 }
    } else { Skip 'around in edge' 'msedge.exe is not installed' }
    if ($chrome) { Test-AroundIn 'chrome' $chrome '(?i)chrome' 'around-chrome-profile' } else { Skip 'around in chrome' 'chrome.exe is not installed' }
    Test-AroundNative
    Test-AroundLeftOutWhileTyping
    if ($chrome) { Test-AroundCost $chrome '(?i)chrome' 'around-chrome-profile' }
}
