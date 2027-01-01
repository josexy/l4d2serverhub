#Requires -Version 7.0
[CmdletBinding()]
param([string]$WixBin)
$ErrorActionPreference = 'Stop'

function Find-PackagePython {
    $commands = Get-Command python.exe, python3.exe, py.exe -CommandType Application -All -ErrorAction SilentlyContinue
    foreach ($command in $commands) {
        # Do not launch the Microsoft Store execution aliases.
        if ($command.Source -match '\\WindowsApps\\(python3?|py)\.exe$') { continue }
        $options = @()
        if ($command.Name -eq 'py.exe') { $options += '-3' }
        try {
            $path = & $command.Source @options -I -X utf8 -c 'import sys; print(sys.executable); sys.exit(sys.version_info < (3, 10))' 2>$null
            if ($LASTEXITCODE -eq 0 -and $path -and (Test-Path -LiteralPath $path -PathType Leaf)) { return $path }
        } catch { continue }
    }
    throw 'Python 3.10+ is required. Install Python or the py launcher and add it to PATH.'
}

$originalFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Push-Location $root
try {
    $python = Find-PackagePython
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot read desktop version' }
    $version = ($metadata.packages | Where-Object name -EQ 'desktop').version
    if ($version -notmatch '^(\d+\.\d+\.\d+)(?:-[a-zA-Z0-9.-]+)?$') { throw 'Unexpected desktop version' }
    $numeric = $Matches[1]
    if (!(rustc -vV | Select-String '^host: x86_64-pc-windows-msvc$')) { throw 'Use the Windows x64 MSVC toolchain' }
    if (!$WixBin) {
        $candle = Get-Command candle.exe -ErrorAction SilentlyContinue
        if ($candle) { $WixBin = Split-Path -Parent $candle.Source }
        elseif ($env:WIX) { $WixBin = Join-Path $env:WIX 'bin' }
        else { throw 'WiX 3.14 is required. Pass -WixBin with the directory containing candle.exe and light.exe.' }
    }
    $WixBin = (Resolve-Path $WixBin).Path
    $target = $metadata.target_directory
    $output = Join-Path $target 'packages'
    $stage = Join-Path $target 'packaging\windows'
    $payload = Join-Path $stage 'payload'
    $base = Join-Path $output "L4D2-Server-Hub-v$version-Windows-x64"
    $object = Join-Path $stage 'Product.wixobj'
    $exe = Join-Path $target 'x86_64-pc-windows-msvc\release\l4d2-server-hub.exe'
    $icon = Join-Path $root 'assets\icons\icon.ico'
    New-Item -ItemType Directory -Force -Path $output, $payload | Out-Null

    # Scope static CRT to the packaged target. Host build tools retain their normal flags.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "$originalFlags -Ctarget-feature=+crt-static".Trim()
    cargo build --release --locked --target x86_64-pc-windows-msvc -p desktop
    if ($LASTEXITCODE) { throw 'Native build failed' }
    $info = (Get-Item -LiteralPath $exe).VersionInfo
    if ($info.ProductVersion -ne $version) { throw 'Unexpected executable version' }
    Copy-Item -LiteralPath $exe, (Join-Path $root 'LICENSE') -Destination $payload -Force
    $notices = Join-Path $payload 'THIRD-PARTY-NOTICES.txt'
    & $python -X utf8 scripts/package/notices.py $notices x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'Dependency checks failed' }

    & (Join-Path $WixBin 'candle.exe') -nologo -wx -arch x64 -ext WixUtilExtension "-dMsiVersion=$numeric" "-dIcon=$icon" "-dPayload=$payload" -out $object scripts/package/windows/Product.wxs
    if ($LASTEXITCODE) { throw 'WiX compilation failed' }
    & (Join-Path $WixBin 'light.exe') -nologo -wx -ext WixUIExtension -ext WixUtilExtension -cultures:en-us -spdb -out "$base.msi" $object
    if ($LASTEXITCODE) { throw 'WiX linking failed' }
    $files = @('l4d2-server-hub.exe','LICENSE','THIRD-PARTY-NOTICES.txt') | ForEach-Object { Join-Path $payload $_ }
    Compress-Archive -LiteralPath $files -DestinationPath "$base-Portable.zip" -CompressionLevel Optimal -Force
    $sums = Get-FileHash -Algorithm SHA256 -LiteralPath "$base.msi", "$base-Portable.zip" | ForEach-Object {
        '{0}  {1}' -f $_.Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_.Path)
    }
    $manifest = Join-Path $output 'SHA256SUMS-Windows-x64.txt'
    [IO.File]::WriteAllText($manifest, ($sums -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
    & (Join-Path $PSScriptRoot 'windows\verify.ps1') -Msi "$base.msi" -Zip "$base-Portable.zip" -Exe $exe -Version $numeric -WixBin $WixBin
    $sums
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $originalFlags
    Pop-Location
}
