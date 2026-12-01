# Installs the typing feature (Language.Basic) of languages that this Windows does not have yet, and says what came of it.
param([Parameter(Mandatory)][string]$Langs, [Parameter(Mandatory)][string]$Out, [switch]$Full)
$ErrorActionPreference = 'Continue'
$log = Join-Path $Out 'langs.txt'
function L($x) { Write-Host $x; Add-Content -Path $log -Value $x -Encoding UTF8 }
foreach ($tag in $Langs.Split(',', [StringSplitOptions]::RemoveEmptyEntries)) {
    $name = "Language.Basic~~~$tag~0.0.1.0"
    $c = Get-WindowsCapability -Online -Name $name -ErrorAction SilentlyContinue
    L "$name before: $($c.State)"
    if ($c -and $c.State -ne 'Installed') {
        $t0 = Get-Date
        $j = Start-Job -ScriptBlock { param($n) Add-WindowsCapability -Online -Name $n -ErrorAction Stop } -ArgumentList $name
        if (Wait-Job $j -Timeout 900) { try { $r = Receive-Job $j -ErrorAction Stop; L "  Add-WindowsCapability: restart needed $($r.RestartNeeded), $([int]((Get-Date) - $t0).TotalSeconds) s" } catch { L "  Add-WindowsCapability failed: $($_.Exception.Message)" } }
        else { L "  Add-WindowsCapability: still running after 900 s, given up"; Stop-Job $j }
        $c = Get-WindowsCapability -Online -Name $name -ErrorAction SilentlyContinue
        L "  after: $($c.State)"
    }
}

# -Full: the language as a person adds it in Settings (Install-Language: the language pack with its features) and put in the language list of the user
if ($Full) {
    foreach ($tag in $Langs.Split(',', [StringSplitOptions]::RemoveEmptyEntries)) {
        if ($tag -eq 'en-US') { continue }
        $t0 = Get-Date
        $j = Start-Job -ScriptBlock { param($t) Install-Language -Language $t -ErrorAction Stop } -ArgumentList $tag
        if (Wait-Job $j -Timeout 1500) { try { $r = Receive-Job $j -ErrorAction Stop; L "Install-Language ${tag}: $($r.Status) $($r.Exit) $([int]((Get-Date) - $t0).TotalSeconds) s" } catch { L "Install-Language ${tag} failed: $($_.Exception.Message)" } }
        else { L "Install-Language ${tag}: still running after 1500 s, given up"; Stop-Job $j }
        try { $l = Get-WinUserLanguageList; if (-not ($l | Where-Object { $_.LanguageTag -eq $tag })) { $l.Add($tag); Set-WinUserLanguageList $l -Force }; L ("languages now: " + ((Get-WinUserLanguageList | ForEach-Object { $_.LanguageTag }) -join ', ')) } catch { L "language list: $($_.Exception.Message)" }
    }
}
