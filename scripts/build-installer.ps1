# Build the ZIP and the per-user x64 installer together.
param(
    [switch]$NoBuild,
    [ValidateSet('debug', 'release')][string]$Profile = 'release',
    [string]$Iscc = $env:ISCC
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Iscc) { $Iscc = 'C:\Program Files\Inno Setup 7\ISCC.exe' }
if (!(Test-Path -LiteralPath $Iscc) -or (& $Iscc --version) -notmatch '^7\.') {
    throw "Inno Setup 7 is required at $Iscc (set ISCC or use -Iscc)."
}
$dist = & "$PSScriptRoot\dist.ps1" -Profile $Profile -NoBuild:$NoBuild -PassThru
$out = Split-Path -Parent $dist.Zip
$setup = "$out\Bratan-Setup-$($dist.Version)-x64.exe"
$defines = @()
if ($Profile -eq 'debug') { $defines += '--define=DebugSetup=1' }
& $Iscc @defines --quiet --no-ide-signtools "--output-dir=$out" `
    "--define=AppVersion=$($dist.Version)" "--define=Payload=$($dist.Stage)" "$root\packaging\bratan.iss"
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $setup)) { throw "ISCC failed ($LASTEXITCODE)" }
$hashes = Get-FileHash -LiteralPath $dist.Zip, $setup -Algorithm SHA256
$hashes | ForEach-Object {
    "$($_.Hash.ToLowerInvariant())  $(Split-Path -Leaf $_.Path)"
} | Set-Content -LiteralPath "$out\SHA256SUMS.txt" -Encoding Ascii
foreach ($file in $hashes) {
    $file.Path
    "SHA256 $($file.Hash)"
}
"$out\SHA256SUMS.txt"
