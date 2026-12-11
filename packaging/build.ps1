# Builds the release exe, the installer and a portable zip into target\installer.
#   powershell -ExecutionPolicy Bypass -File packaging\build.ps1 [-Version 0.2.0]
# Without -Version, the workspace version in Cargo.toml is used.
param([string]$Version)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Version) {
    $m = Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $Version = $m.Matches[0].Groups[1].Value
}
$Version = $Version.TrimStart('v')
Write-Host "Dynamio $Version"

cargo build --release --locked
if ($LASTEXITCODE) { throw "cargo build failed" }

$iscc = @(
    (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source,
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found: winget install JRSoftware.InnoSetup" }

& $iscc /Qp "/DAppVersion=$Version" packaging\dynamio.iss
if ($LASTEXITCODE) { throw "iscc failed" }

$out = "target\installer"
$zip = "$out\Dynamio-$Version-portable.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path target\release\dynamio.exe, README.md, LICENSE-MIT, LICENSE-APACHE -DestinationPath $zip

Get-ChildItem $out | Where-Object Name -like "*$Version*" | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower()
    "{0}  {1}" -f $hash, $_.Name
} | Set-Content "$out\SHA256SUMS-$Version.txt"
Get-ChildItem $out | Where-Object Name -like "*$Version*" | Format-Table Name, Length
