# What the workflow runs for each step: the settings come from the environment (KIND, LANGS, SHARD, LIMIT, TEXTS, EXTRA).
param([Parameter(Mandatory)][ValidateSet('predict', 'hwkb', 'edge', 'reocr')][string]$Step, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Continue'
$here = $PSScriptRoot
$repo = (Resolve-Path (Join-Path $here '..\..')).Path
$kind = $env:KIND
$limit = if ($env:LIMIT) { [int]$env:LIMIT } else { 0 }
$shard = if ($env:SHARD) { $env:SHARD } else { '0/1' }
$langs = if ($env:LANGS) { $env:LANGS } else { 'en' }
$texts = if ($env:TEXTS -eq 'dev' -or -not $env:TEXTS) { Join-Path $here 'dev-texts.jsonl' } else { Join-Path $repo 'evals\data\texts.jsonl' }
$out = Join-Path $repo $Out
New-Item -ItemType Directory -Force -Path $out | Out-Null

switch ($Step) {
    'reocr' {
        # the kept pictures of an earlier run (earlier\<job>\hwkb\shots or earlier\<job>\edge\boxes), read again by the OCR's passes
        $exe = Join-Path $out 'predict\bin\predict.exe'
        dotnet build (Join-Path $here 'predict') -c Release -o (Join-Path $out 'predict\bin') 2>&1 | Select-Object -Last 3
        if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
        $sample = $null
        if ($env:EXTRA -eq 'sample') { $sample = Get-Content (Join-Path $here 'check\strip-sample-files.json') -Raw | ConvertFrom-Json }   # only the pictures of the hand-checked sample
        foreach ($d in Get-ChildItem (Join-Path $repo 'earlier') -Directory) {
            $dest = Join-Path $out $d.Name
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            $shots = Join-Path $d.FullName 'hwkb\shots'; $boxes = Join-Path $d.FullName 'edge\boxes'
            if ($sample) {
                $fs = $sample.PSObject.Properties[$d.Name]
                if (-not $fs) { continue }
                $sel = Join-Path $dest 'sel'; New-Item -ItemType Directory -Force -Path $sel | Out-Null
                foreach ($f in $fs.Value) { Copy-Item (Join-Path $shots $f) $sel }
                $shots = $sel
            }
            if (Test-Path $shots) { & $exe strips $shots (Join-Path $dest 'words.jsonl') 2 }
            if (Test-Path $boxes) { & $exe boxes $boxes (Join-Path $dest 'boxes.jsonl') }
        }
    }
    'predict' {
        $o = Join-Path $out 'predict'
        New-Item -ItemType Directory -Force -Path $o | Out-Null
        $full = @{}; if ($env:EXTRA -eq 'install-language') { $full['Full'] = $true }
        & (Join-Path $here 'langs.ps1') -Langs $(if ($kind -eq 'diag') { 'es-ES' } else { $env:CAPS }) -Out $o @full
        dotnet build (Join-Path $here 'predict') -c Release -o (Join-Path $o 'bin') 2>&1 | Select-Object -Last 15
        if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
        $exe = Join-Path $o 'bin\predict.exe'
        if ($kind -eq 'diag') {
            & $exe run --texts $texts --out (Join-Path $o 'records.jsonl') --meta (Join-Path $o 'meta.json') --langs 'en,es' --limit 2
            & $exe diag --out (Join-Path $o 'diag.txt')
        } else {
            & $exe run --texts $texts --out (Join-Path $o 'records.jsonl') --meta (Join-Path $o 'meta.json') --langs $langs --shard $shard --limit $limit
        }
        Get-Content (Join-Path $o 'meta.json')
    }
    'hwkb' {
        $o = Join-Path $out 'hwkb'
        New-Item -ItemType Directory -Force -Path $o | Out-Null
        $exe = Join-Path $out 'predict\bin\predict.exe'
        if (-not (Test-Path $exe)) { dotnet build (Join-Path $here 'predict') -c Release -o (Join-Path $out 'predict\bin') 2>&1 | Select-Object -Last 3 }
        if ($kind -eq 'autospace') {
            & (Join-Path $here 'hwkb.ps1') -Out $o -AutoSpace -Exe $exe
        } elseif ($kind -eq 'diag') {
            & (Join-Path $here 'hwkb.ps1') -Out $o -Diag
            & $exe ocr @(Get-ChildItem $o -Filter '*.png' | ForEach-Object { $_.FullName }) | Out-File (Join-Path $o 'ocr.txt') -Encoding UTF8
        } else {
            & (Join-Path $here 'hwkb.ps1') -Out $o -Texts $texts -Lang $langs -Shard $shard -Limit $limit -KeepEvery 20 -Ids $env:IDS
            & $exe strips (Join-Path $o 'shots') (Join-Path $o 'words.jsonl') 2
            # the pictures stay (the readings are checked and can be made again from them)
        }
    }
    'edge' {
        $o = Join-Path $out 'edge'
        $exe = Join-Path $out 'predict\bin\predict.exe'
        if (-not (Test-Path $exe)) { dotnet build (Join-Path $here 'predict') -c Release -o (Join-Path $out 'predict\bin') 2>&1 | Select-Object -Last 3 }
        if ($kind -eq 'edgeprobe') {
            # the Tab method on the ten sentences of the check: Tab at each place, then the text put back with Ctrl+Z
            & (Join-Path $here 'edge.ps1') -Texts $texts -Out $o -Lang $langs -Shard $shard -Limit $limit -Mode probe -Poll single
        } else {
            & (Join-Path $here 'edge.ps1') -Texts $texts -Out $o -Lang $langs -Shard $shard -Limit $limit -Mode plain -Ids $env:IDS
            & $exe boxes (Join-Path $o 'boxes') (Join-Path $o 'boxes.jsonl')
            if ($kind -ne 'edgecheck') {
                # the pictures with grey text stay (the readings are checked and can be made again from them); the others have nothing to read
                $grey = @{}
                foreach ($line in [System.IO.File]::ReadLines((Join-Path $o 'boxes.jsonl'))) { if ($line -match '"f":"([^"]+)".*?"grey":(\d+)') { $grey[$Matches[1]] = [int]$Matches[2] } }
                Get-ChildItem (Join-Path $o 'boxes') -Filter '*.png' | Where-Object { -not ($grey[$_.Name] -gt 40) } | Remove-Item -Force
            }
        }
    }
}
