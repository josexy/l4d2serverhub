#Requires -Version 7.0
[CmdletBinding()]
param([string]$Msi, [string]$Zip, [string]$Exe, [string]$Version, [string]$WixBin)
$ErrorActionPreference = 'Stop'

function Read-InstallerRows($Database, [string]$Table) {
    $query = $Database.OpenView(('SELECT * FROM `{0}`' -f $Table))
    [void]$query.Execute()
    try {
        while ($row = $query.Fetch()) { $row }
    } finally { [void]$query.Close() }
}

function Read-InstallerFields($Database, [string]$Table, [int]$ValueColumn) {
    $fields = @{}
    foreach ($row in Read-InstallerRows $Database $Table) {
        $fields[$row.StringData(1)] = if ($Table -like 'Install*Sequence' -and $ValueColumn -eq 3) {
            $row.IntegerData($ValueColumn)
        } else { $row.StringData($ValueColumn) }
    }
    return $fields
}

function Assert-InstallerSequence($Database, [string]$Table, [string[]]$AfterGuard) {
    $actions = Read-InstallerFields $Database $Table 3
    $conditions = Read-InstallerFields $Database $Table 2
    $order = @('FindRelatedProducts', 'AppSearch', 'LaunchConditions', 'CostFinalize',
               'WixCloseApplications', 'RequireHubExit') + $AfterGuard
    $last = 0
    foreach ($action in $order) {
        if (!$actions.ContainsKey($action) -or $actions[$action] -le $last) {
            throw "$Table has a missing or misplaced $action"
        }
        $last = $actions[$action]
    }
    if ($conditions.AppSearch -cne 'NOT INSTALLDIR' -or
        $conditions.WixCloseApplications -ne '1' -or
        $conditions.RequireHubExit -cne 'HUB_RUNNING AND NOT UPGRADINGPRODUCTCODE') {
        throw "$Table has unexpected directory or running-app conditions"
    }
}

function Assert-InstallDirectory($Database) {
    $key = 'Software\l4d2serverhub\L4D2 Server Hub'
    $searches = Read-InstallerFields $Database 'AppSearch' 2
    if ($searches.Count -ne 1 -or $searches.INSTALLDIR -ne 'MachineInstallDir') {
        throw 'Expected a single machine-wide directory lookup'
    }
    # Root 2 = HKLM, type 18 = raw value in the 64-bit view.
    $locators = @(Read-InstallerRows $Database 'RegLocator')
    if ($locators.Count -ne 1 -or $locators[0].StringData(1) -ne $searches.INSTALLDIR -or
        $locators[0].IntegerData(2) -ne 2 -or $locators[0].StringData(3) -ne $key -or
        $locators[0].StringData(4) -ne 'InstallDir' -or $locators[0].IntegerData(5) -ne 18) {
        throw 'Unexpected installation directory search'
    }
    $entry = @(Read-InstallerRows $Database 'Registry' | Where-Object { $_.StringData(4) -eq 'InstallDir' })
    $keyPaths = Read-InstallerFields $Database 'Component' 6
    if ($entry.Count -ne 1 -or $entry[0].StringData(1) -ne $keyPaths.RegistryEntries -or
        $entry[0].IntegerData(2) -ne 2 -or $entry[0].StringData(3) -ne $key -or
        $entry[0].StringData(5) -cne '[INSTALLDIR]' -or $entry[0].StringData(6) -ne 'RegistryEntries') {
        throw 'Expected a machine-wide InstallDir registry key path'
    }
}

$packages = Split-Path -Parent (Resolve-Path -LiteralPath $Zip).Path
$manifest = Join-Path $packages 'SHA256SUMS-Windows-x64.txt'
$expectedSums = foreach ($file in $Msi, $Zip) {
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()
    "$hash  $([IO.Path]::GetFileName($file))`n"
}
# Decode the bytes directly so a BOM or CRLF cannot be silently discarded.
$actualSums = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($manifest))
if (!$actualSums.Equals(($expectedSums -join ''), [StringComparison]::Ordinal)) {
    throw 'SHA256SUMS-Windows-x64.txt does not match the MSI and portable ZIP or is not in canonical format'
}
Write-Output 'Verified SHA256SUMS-Windows-x64.txt for both packages'

$info = (Get-Item -LiteralPath $Exe).VersionInfo
if ($info.ProductName -ne 'L4D2 Server Hub' -or $info.OriginalFilename -ne 'l4d2-server-hub.exe' -or
    $info.CompanyName -ne 'l4d2serverhub' -or $info.LegalCopyright -ne 'Copyright (c) 2026 joxrays' -or
    $info.FileVersion -ne $info.ProductVersion -or ($info.ProductVersion -split '-')[0] -ne $Version) {
    throw 'Unexpected Windows executable version information'
}
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead((Resolve-Path $Exe).Path))
try {
    $reader.BaseStream.Position = 0x3C
    $pe = $reader.ReadUInt32()
    $reader.BaseStream.Position = $pe
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw 'Expected a PE x64 executable'
    }
    $reader.BaseStream.Position = $pe + 24 + 68
    if ($reader.ReadUInt16() -ne 2) { throw 'The packaged executable must use the GUI subsystem' }
} finally { $reader.Dispose() }

$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
if (!$dumpbin) {
    $finder = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $finder) {
        $dumpbin = & $finder -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    }
}
if (!$dumpbin) { throw 'MSVC dumpbin.exe is required to verify the portable dependencies' }
$imports = & $dumpbin /nologo /dependents $Exe
if ($LASTEXITCODE -or !($imports -match 'kernel32\.dll')) { throw 'Could not read PE dependencies' }
if ($imports -match '^\s*(?:vcruntime|msvcp|webview2|node|webkit)\S*\.dll\s*$') {
    throw 'Unexpected external runtime in portable executable'
}
Write-Output 'Verified x64 GUI executable and static MSVC runtime'

$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.OpenDatabase((Resolve-Path $Msi).Path, 0)
$properties = Read-InstallerFields $db 'Property' 2
$components = Read-InstallerFields $db 'Component' 2
$files = Read-InstallerFields $db 'File' 3
$conditions = Read-InstallerFields $db 'LaunchCondition' 2
$ranges = @{}
foreach ($row in Read-InstallerRows $db 'Upgrade') {
    $ranges[$row.StringData(7)] = @{
        Code=$row.StringData(1); Min=$row.StringData(2); Max=$row.StringData(3); Flags=$row.IntegerData(5)
    }
}
$expected = '{B9B1A312-4350-54AB-B055-05F7FB118F1A}'
if ($properties.ProductVersion -ne $Version -or $properties.ProductName -ne 'L4D2 Server Hub' -or
    $properties.UpgradeCode -ne $expected -or $properties.ALLUSERS -ne '1' -or
    $components.Path -ne '{4360AFDD-EC33-5529-B973-2968AA89BC52}' -or
    $ranges.Count -ne 2 -or $ranges.HUB_OLDER.Code -ne $expected -or
    $ranges.HUB_OLDER.Max -ne $Version -or $ranges.HUB_OLDER.Min -or ($ranges.HUB_OLDER.Flags -band 0x202) -or
    $ranges.HUB_SAME_OR_NEWER.Code -ne $expected -or $ranges.HUB_SAME_OR_NEWER.Max -or
    $ranges.HUB_SAME_OR_NEWER.Min -ne $Version -or ($ranges.HUB_SAME_OR_NEWER.Flags -band 0x102) -ne 0x102 -or
    !$conditions.ContainsKey('Installed OR NOT HUB_SAME_OR_NEWER') -or
    $properties.WIXUI_INSTALLDIR -cne 'INSTALLDIR' -or
    ($properties.SecureCustomProperties -split ';') -cnotcontains 'INSTALLDIR') {
    throw 'MSI identity, related-product detection or secure installation directory mismatch'
}
Assert-InstallDirectory $db
Assert-InstallerSequence $db 'InstallUISequence' @('MaintenanceWelcomeDlg', 'WelcomeDlg', 'ExecuteAction')
Assert-InstallerSequence $db 'InstallExecuteSequence' @('SetARPINSTALLLOCATION', 'InstallInitialize', 'RemoveExistingProducts', 'RegisterProduct')
$running = @(Read-InstallerRows $db 'WixCloseApplication')
if ($running.Count -ne 1 -or $running[0].StringData(2) -ne 'l4d2-server-hub.exe' -or
    $running[0].IntegerData(5) -ne 0 -or $running[0].StringData(7) -cne 'HUB_RUNNING') {
    throw 'Expected a detection-only running process check'
}
$routes = foreach ($row in Read-InstallerRows $db 'ControlEvent') {
    if ($row.StringData(1) -eq 'WelcomeDlg' -and $row.StringData(2) -eq 'Next' -and $row.StringData(3) -eq 'NewDialog') {
        '{0}|{1}|{2}' -f $row.StringData(4), $row.StringData(5), $row.IntegerData(6)
    }
}
# WiX's built-in license route must lose only to the first-install shortcut.
if ($routes.Count -ne 3 -or $routes -cnotcontains 'InstallDirDlg|NOT Installed|2' -or
    $routes -cnotcontains 'LicenseAgreementDlg|NOT Installed|1' -or
    $routes -cnotcontains 'VerifyReadyDlg|Installed AND PATCH|1') {
    throw 'Unexpected WelcomeDlg Next navigation'
}
$sources = Read-InstallerFields $db 'CustomAction' 3
$targets = Read-InstallerFields $db 'CustomAction' 4
$shortcuts = Read-InstallerFields $db 'Shortcut' 2
if ($shortcuts.Count -ne 2 -or $shortcuts.Launch -ne 'ApplicationProgramsFolder' -or
    $shortcuts.LaunchDesktop -ne 'DesktopFolder' -or $components.ContainsKey('UninstallShortcut')) {
    throw 'Expected only Start Menu and Desktop shortcuts'
}
if ($properties.ARPNOREPAIR -ne 'yes' -or $properties.ARPNOMODIFY -ne '1' -or
    $properties.ARPPRODUCTICON -ne 'ProductIcon' -or
    $sources.SetARPINSTALLLOCATION -cne 'ARPINSTALLLOCATION' -or $targets.SetARPINSTALLLOCATION -cne '[INSTALLDIR]') {
    throw 'Unexpected Add/Remove Programs metadata'
}
if ($files.Count -ne 3 -or $files.Path -notmatch 'l4d2-server-hub\.exe$') { throw 'Unexpected MSI payload' }

# Inspect the cabinet without running any installer action or registering a product.
if (!$WixBin) { $WixBin = Split-Path -Parent (Get-Command dark.exe).Source }
$target = [IO.Directory]::GetParent($packages).FullName
$expanded = Join-Path $target 'packaging\windows\expanded'
if (Test-Path -LiteralPath $expanded) {
    foreach ($dir in 'packaging', 'packaging\windows', 'packaging\windows\expanded') {
        $item = Get-Item -LiteralPath (Join-Path $target $dir) -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing to clean an unexpected MSI extraction path'
        }
    }
    Remove-Item -LiteralPath $expanded -Recurse -Force
}
& (Join-Path $WixBin 'dark.exe') -nologo -sui -x $expanded -o "$expanded.wxs" $Msi
if ($LASTEXITCODE) { throw 'MSI payload extraction failed' }
$archive = [System.IO.Compression.ZipFile]::OpenRead((Resolve-Path $Zip).Path)
try {
    $names = ($archive.Entries.FullName | Sort-Object) -join '|'
    if ($names -ne 'l4d2-server-hub.exe|LICENSE|THIRD-PARTY-NOTICES.txt') { throw "Unexpected ZIP contents $names" }
    $cabinetIds = @{'l4d2-server-hub.exe'='Path'; 'LICENSE'='LicenseFile'; 'THIRD-PARTY-NOTICES.txt'='NoticesFile'}
    foreach ($entry in $archive.Entries) {
        $stream = $entry.Open()
        try { $hash = (Get-FileHash -InputStream $stream).Hash } finally { $stream.Dispose() }
        if ($entry.Name -eq 'l4d2-server-hub.exe' -and $hash -ne (Get-FileHash -LiteralPath $Exe).Hash) {
            throw 'Portable executable mismatch'
        }
        $item = Join-Path $expanded "File\$($cabinetIds[$entry.Name])"
        if ($hash -ne (Get-FileHash -LiteralPath $item).Hash) { throw "MSI mismatch for $($entry.Name)" }
    }
} finally { $archive.Dispose() }
Write-Output 'Verified Windows MSI tables and package contents'
