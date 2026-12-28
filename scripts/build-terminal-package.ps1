# Build the Windows identity package for an existing Bratan installation.
# Distribution signing is a separate step. Never generate or trust a certificate here.
param([string]$MakeAppx = 'makeappx.exe')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
$stage = Join-Path $root '.temp\terminal-package'
New-Item -ItemType Directory -Path $stage, "$root\dist" -Force | Out-Null
[xml]$xml = Get-Content -LiteralPath "$root\packaging\terminal\AppxManifest.xml" -Raw
$xml.Package.Identity.Version = "$version.0"
$xml.Save("$stage\AppxManifest.xml")
# Use a mapping so no temporary files or application binaries enter the sparse package.
@"
[Files]
"$stage\AppxManifest.xml" "AppxManifest.xml"
"$root\assets\icon\bratan-256.png" "Assets\Bratan.png"
"@ | Set-Content -LiteralPath "$stage\map.txt" -Encoding Unicode
$out = "$root\dist\Bratan.Terminal-$version-x64.unsigned.msix"
& $MakeAppx pack /o /nv /f "$stage\map.txt" /p $out
if ($LASTEXITCODE) { throw "MakeAppx failed ($LASTEXITCODE)" }
Write-Output $out
