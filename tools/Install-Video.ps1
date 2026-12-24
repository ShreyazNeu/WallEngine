# Run with PowerShell 7 from the extracted portable package or the source tree.
[CmdletBinding()]
param([string]$Destination)
$ErrorActionPreference = 'Stop'
if (!$Destination) {
    $root = Split-Path $PSScriptRoot
    $Destination = if (Test-Path "$root/WallEngine.exe") { $root } else { "$root/target/release" }
}
$Destination = (Resolve-Path -LiteralPath $Destination).Path
if (!(Test-Path -LiteralPath "$Destination/WallEngine.exe" -PathType Leaf) -or
    !((Test-Path -LiteralPath "$Destination/WallEngine.Host.exe" -PathType Leaf) -or
      (Test-Path -LiteralPath "$Destination/wallengine-host.exe" -PathType Leaf))) {
    throw 'Choose the folder containing both WallEngine executables.'
}
$url = 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z'
$archiveHash = '9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5'
$dllHash = '0CDEA144D82472C0FA7B74E6184D30CBEA123D2BCAD9F4F8DEC9BDED4FCCB62A'
$dll = Join-Path $Destination 'libmpv-2.dll'
if (Test-Path -LiteralPath $dll) {
    if ((Get-FileHash -LiteralPath $dll).Hash -eq $dllHash) { 'Video runtime already installed.'; return }
    throw 'A different libmpv-2.dll is present. Move it aside before continuing.'
}
$temp = New-Item -ItemType Directory -Path (Join-Path $Destination ([guid]::NewGuid().ToString()))
$archive = Join-Path $temp.FullName 'mpv.7z'
$library = Join-Path $temp.FullName 'libmpv-2.dll'
try {
    Invoke-WebRequest -Uri $url -OutFile $archive
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $archiveHash) { throw 'Unexpected archive hash.' }
    & "$env:SystemRoot\System32\tar.exe" -xf $archive -C $temp.FullName libmpv-2.dll
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $library).Hash -ne $dllHash) { throw 'Cannot verify libmpv-2.dll.' }
    [IO.File]::Move($library, $dll)
    'Video runtime verified. Restart WallEngine.'
} finally {
    foreach ($file in $archive,$library) {
        if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
    }
    [IO.Directory]::Delete($temp.FullName)
}
