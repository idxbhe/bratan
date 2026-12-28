# Package a portable ZIP. build-installer.ps1 consumes this exact staging directory.
param(
    [switch]$NoBuild,
    [ValidateSet('debug', 'release')][string]$Profile = 'release',
    [switch]$PassThru
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -LiteralPath "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value
if (-not $NoBuild) {
    Push-Location $root
    try {
        & "$PSScriptRoot\check-zig.ps1" | Out-Host
        $flags = if ($Profile -eq 'release') { '--release' }
        cargo build --locked @flags -p bratan-client -p bratan-cli
        if ($LASTEXITCODE) { throw 'cargo build failed' }
    } finally { Pop-Location }
}

$bin = "$root\target\$Profile"
if ((Get-Item -LiteralPath "$bin\bratan.exe").VersionInfo.ProductVersion -ne $version) {
    throw "Build bratan.exe for version $version before packaging."
}
$payload = Import-PowerShellDataFile -LiteralPath "$root\packaging\payload.psd1"
$name = "bratan-$version-x64"
$out = if ($Profile -eq 'debug') { "$root\dist\debug" } else { "$root\dist" }
$stage = Join-Path $out $name
if (Test-Path -LiteralPath $stage) {
    $existing = Get-Item -LiteralPath $stage
    if ($existing.FullName -ne $stage -or $existing.LinkType) { throw "Unexpected staging path $stage" }
    Remove-Item -LiteralPath $stage -Force -Recurse
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null
foreach ($f in $payload.Binaries) { Copy-Item -LiteralPath "$bin\$f" -Destination $stage }
foreach ($f in $payload.Support) { Copy-Item -LiteralPath "$root\packaging\$f" -Destination $stage }
foreach ($asset in $payload.Assets.GetEnumerator()) {
    Copy-Item -LiteralPath (Join-Path $root $asset.Value) -Destination (Join-Path $stage $asset.Key) -Recurse
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = "$stage.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip)
if ($PassThru) { return [pscustomobject]@{Version=$version; Stage=$stage; Zip=$zip} }
$zip
"SHA256 $((Get-FileHash -LiteralPath $zip).Hash)"
