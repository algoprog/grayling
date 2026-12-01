# What this Windows has: versions, the language features, Edge, the input settings. Written to -Out\info.txt.
param([Parameter(Mandatory)][string]$Out)
. (Join-Path $PSScriptRoot 'common.ps1')
$ErrorActionPreference = 'Continue'
$sb = New-Object System.Text.StringBuilder
function L($x) { [void]$sb.AppendLine([string]$x) }
L "== Windows: $(Windows-Version)"
L "runner image: $env:ImageOS $env:ImageVersion"
L "session: $((Get-Process -Id $PID).SessionId); screen $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
L "== dotnet"; L ((dotnet --list-sdks 2>&1) -join "`n")
L "== Edge"
foreach ($p in @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")) { if (Test-Path $p) { L "$p $((Get-Item $p).VersionInfo.ProductVersion)" } }
L "== user languages"; try { L ((Get-WinUserLanguageList | ForEach-Object { "$($_.LanguageTag): $($_.InputMethodTips -join ',')" }) -join "`n") } catch { L $_ }
L "== language capabilities"; try { L ((Get-WindowsCapability -Online -Name 'Language.*' | Where-Object { $_.Name -match 'Language\.Basic~~~(en-US|es-ES|de-DE|fr-FR|pt-BR|it-IT|el-GR|pl-PL|tr-TR)' -or $_.State -eq 'Installed' } | ForEach-Object { "$($_.Name) $($_.State)" }) -join "`n") } catch { L $_ }
L "== Install-Language available: $([bool](Get-Command Install-Language -ErrorAction SilentlyContinue))"
L "== processes"; L ((Get-Process | Where-Object { $_.ProcessName -match 'TextInput|ctfmon|ShellExperience|SearchHost|StartMenu|Notepad|msedge' } | ForEach-Object { "$($_.ProcessName) $($_.Id)" }) -join "`n")
L "== Notepad"; try { L ((Get-AppxPackage *Notepad* | ForEach-Object { "$($_.Name) $($_.Version)" }) -join "`n") } catch { L $_ }
L (Get-Item "$env:SystemRoot\System32\notepad.exe" | ForEach-Object { "notepad.exe $($_.Length) $($_.VersionInfo.FileVersion)" })
L "== HKCU Input\Settings"; try { L ((Get-ItemProperty 'HKCU:\Software\Microsoft\Input\Settings' | Out-String)) } catch { L "none: $_" }
L "== HKCU InputPersonalization"; try { L ((Get-ItemProperty 'HKCU:\Software\Microsoft\InputPersonalization' | Out-String)) } catch { L "none: $_" }
L "== TextInput files"; L ((Get-ChildItem "$env:SystemRoot\SystemApps" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'TextInput|InputApp' } | ForEach-Object { $_.Name }) -join "`n")
L "== Windows.Data.Text dlls"; L ((Get-ChildItem "$env:SystemRoot\System32" -Filter '*TextPrediction*' -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) $($_.VersionInfo.FileVersion)" }) -join "`n")
Save-Log 'info.txt' $sb.ToString()
Get-Content (Join-Path $Out 'info.txt')
