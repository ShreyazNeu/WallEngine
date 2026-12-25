# Run after cargo build --release --workspace --locked.
param(
    [string]$Compiler = 'ISCC.exe',
    [string]$Bin = 'target/release',
    [string]$Output = 'target/setup',
    [string]$LocalVideo
)
$ErrorActionPreference = 'Stop'
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$manager = (Get-Item "$Bin/wallengine.exe").VersionInfo
$engine = (Get-Item "$Bin/wallengine-host.exe").VersionInfo
if ($manager.OriginalFilename -ne 'WallEngine.exe' -or $engine.OriginalFilename -ne 'WallEngine.Host.exe' -or
    $manager.ProductVersion -ne $engine.ProductVersion) { throw 'Build both executables from the same release.' }

$directory = (New-Item -ItemType Directory -Force -Path $Output).FullName
$icon = Get-ChildItem "$Bin/build" -Recurse -Filter app.ico |
    Where-Object { $_.Directory.Name -eq 'out' -and $_.FullName -match '[\\/]wallengine[\\/-]' } |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$icon) { throw 'Build the release workspace first to generate the app icon.' }

$options = @('/Qp', "/DBin=$Bin", "/DIcon=$($icon.FullName)", "/O$directory")
if ($LocalVideo) {
    # For private offline use only. Public builds fetch the pinned upstream archive.
    $dll = (Resolve-Path -LiteralPath $LocalVideo).Path
    if ((Get-FileHash -LiteralPath $dll).Hash -ne '0CDEA144D82472C0FA7B74E6184D30CBEA123D2BCAD9F4F8DEC9BDED4FCCB62A') {
        throw 'Unexpected video runtime.'
    }
    $options += "/DLocalVideo=$dll"
}
& $Compiler @options "$PSScriptRoot/WallEngine.iss"
if ($LASTEXITCODE) { throw 'Installer compilation failed.' }
Get-FileHash -LiteralPath "$directory/WallEngine Setup.exe"
