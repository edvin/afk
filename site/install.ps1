# Installs afk on Windows, or a newer version of it: irm https://edvin.github.io/afk/install.ps1 | iex
# $env:AFK_BIN is the folder it goes in (~\.local\bin), $env:AFK_VERSION the version (the latest, else like 0.2.0).

function Install-Afk {
    # Only in here: the window it's run in keeps its own settings, and stays open when something's wrong.
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    if (-not [Environment]::Is64BitOperatingSystem) { throw "afk: it needs a 64-bit Windows." }

    $what = 'afk-windows-x86_64.exe'
    $from = 'https://github.com/edvin/afk/releases'
    if ($env:AFK_VERSION) { $from = "$from/download/v" + $env:AFK_VERSION.TrimStart('v') } else { $from = "$from/latest/download" }
    if ($env:AFK_FROM) { $from = $env:AFK_FROM }
    $bin = $env:AFK_BIN
    if (-not $bin) { $bin = Join-Path $env:USERPROFILE '.local\bin' }
    New-Item -ItemType Directory -Force -Path $bin | Out-Null
    $exe = Join-Path $bin 'afk.exe'
    $new = Join-Path $bin ('afk.new-' + [Guid]::NewGuid().ToString('N') + '.exe')
    $old = Join-Path $bin ('afk.old-' + [Guid]::NewGuid().ToString('N') + '.exe')

    try {
        Write-Host "Fetching $what"
        Invoke-WebRequest -UseBasicParsing -Uri "$from/$what" -OutFile $new
        $sums = Join-Path $bin ('afk.sums-' + [Guid]::NewGuid().ToString('N'))
        try { Invoke-WebRequest -UseBasicParsing -Uri "$from/SHA256SUMS" -OutFile $sums; $lines = Get-Content $sums } finally { Remove-Item -Force -ErrorAction SilentlyContinue $sums }
        $want = $lines | ForEach-Object { $p = $_ -split '\s+'; if ($p[1] -eq $what) { $p[0] } }
        $sha = [Security.Cryptography.SHA256]::Create()
        $f = [IO.File]::OpenRead($new)
        try { $have = -join ($sha.ComputeHash($f) | ForEach-Object { $_.ToString('x2') }) } finally { $f.Close() }
        if (-not $want -or $want -ne $have) { throw "afk: what was fetched isn't what was released (its checksum differs). Nothing is installed." }
        & $new version | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "afk: it doesn't run on this machine. Nothing is installed." }

        # One that runs can't be replaced, but it can be moved aside. It's cleared away by a later install.
        Get-ChildItem -Path $bin -Filter 'afk.old-*.exe' | Remove-Item -Force -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Move-Item -Force $exe $old }
        try { Move-Item $new $exe } catch { if (Test-Path $old) { Move-Item $old $exe }; throw }
        Remove-Item -Force -ErrorAction SilentlyContinue $old
    } finally { Remove-Item -Force -ErrorAction SilentlyContinue $new }

    Write-Host "$(& $exe version) is in $bin"
    if (($env:Path -split ';') -notcontains $bin) {
        # As it's written there, with what it has of other variables left as they are.
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        $was = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        if (($was -split ';') -notcontains $bin) {
            $key.SetValue('Path', (($was.TrimEnd(';'), $bin) | Where-Object { $_ }) -join ';', 'ExpandString')
            # Has Windows tell others that it changed.
            [Environment]::SetEnvironmentVariable('AFK_INSTALL', $null, 'User')
        }
        $key.Close()
        $env:Path = "$env:Path;$bin"
        Write-Host "It's on your PATH now, here and in windows you open from now on."
    }
    if ((& $exe ls --json) -join '' -ne '[]') { Write-Host "Sessions that are running keep the version they have. New ones get this one." }
    Write-Host "Start with: afk"
}

Install-Afk
