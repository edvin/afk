# Tries site/install.ps1 as someone would run it, with a release that's served from here: test_install.ps1 <the built afk>
param([string]$built)
$ErrorActionPreference = 'Stop'
$t = Join-Path $env:TEMP ('afk-install-' + [Guid]::NewGuid().ToString('N')); $rel = Join-Path $t 'rel'; $env:AFK_BIN = Join-Path $t 'bin'; $env:AFK_DIR = Join-Path $t 'run'
New-Item -ItemType Directory $rel, $env:AFK_DIR | Out-Null
Copy-Item $built "$rel\afk-windows-x86_64.exe"; Copy-Item "$PSScriptRoot\site\install.ps1" $rel
function Sums { "$((Get-FileHash "$rel\afk-windows-x86_64.exe").Hash.ToLower())  afk-windows-x86_64.exe" | Set-Content -Encoding ascii "$rel\SHA256SUMS" }
function Check($what, $ok) { if ($ok) { Write-Host "ok   $what" } else { Write-Host "FAIL $what"; $script:bad = $true } }
Sums
$port = Get-Random -Minimum 20000 -Maximum 40000; $env:AFK_FROM = "http://127.0.0.1:$port"
$srv = Start-Process python -ArgumentList '-m', 'http.server', $port, '--bind', '127.0.0.1', '--directory', $rel -PassThru -WindowStyle Hidden
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true); $was = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
$key.SetValue('Path', '%USERPROFILE%\odd;C:\one', 'ExpandString')
try {
    Start-Sleep 2
    irm "$env:AFK_FROM/install.ps1" | iex
    Check 'it installs, and is on the PATH here' ((afk version) -like 'afk *')
    Check 'and in new windows, with the rest as it was' ($key.GetValue('Path', '', 'DoNotExpandEnvironmentNames') -eq "%USERPROFILE%\odd;C:\one;$env:AFK_BIN")
    afk new shell going -d | Out-Null; Start-Sleep 2
    irm "$env:AFK_FROM/install.ps1" | iex
    Check 'again, while a session runs' ((afk ls --json | ConvertFrom-Json)[0].state -eq 'running')
    Check 'once on the PATH' (($key.GetValue('Path') -split ';' | Where-Object { $_ -eq $env:AFK_BIN }).Count -eq 1)
    afk rm going; Start-Sleep 1
    Add-Content "$rel\afk-windows-x86_64.exe" 'x'
    $said = ''; try { irm "$env:AFK_FROM/install.ps1" | iex } catch { $said = "$_" }
    Check 'what isn''t the release isn''t installed' ($said -like '*checksum*' -and (afk version) -like 'afk *')
    Copy-Item -Force $built "$rel\afk-windows-x86_64.exe"; irm "$env:AFK_FROM/install.ps1" | iex
    Check 'nothing is left beside it' (@(Get-ChildItem $env:AFK_BIN).Count -eq 1)
} finally {
    if ($null -eq $was) { $key.DeleteValue('Path') } else { $key.SetValue('Path', $was, 'ExpandString') }
    $key.Close(); Stop-Process $srv.Id; Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $t
}
if ($bad) { exit 1 }
exit 0
