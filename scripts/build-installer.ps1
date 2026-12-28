# Build the ZIP and the per-user x64 installer together.
param(
    [switch]$NoBuild,
    [ValidateSet('debug', 'release')][string]$Profile = 'release',
    [string]$Iscc = 'C:\Program Files\Inno Setup 7\ISCC.exe'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!(Test-Path -LiteralPath $Iscc) -or (& $Iscc --version) -notmatch '^7\.') {
    throw "Inno Setup 7 is required at $Iscc (or use -Iscc)."
}
$dist = & "$PSScriptRoot\dist.ps1" -Profile $Profile -NoBuild:$NoBuild -PassThru
$setup = "$root\dist\Bratan-Setup-$($dist.Version)-x64.exe"
& $Iscc --quiet --no-ide-signtools "--define=AppVersion=$($dist.Version)" "--define=Payload=$($dist.Stage)" "$root\packaging\bratan.iss"
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $setup)) { throw "ISCC failed ($LASTEXITCODE)" }
foreach ($file in $dist.Zip, $setup) {
    $file
    "SHA256 $((Get-FileHash -LiteralPath $file).Hash)"
}
