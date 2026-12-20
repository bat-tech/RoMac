param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
if ([string]::IsNullOrWhiteSpace($Version)) {
    $CargoToml = Get-Content (Join-Path $RootDir "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = "0.2.0"
    }
}

Write-Host "Building romac (Windows release v$Version)..."
cargo build --release --locked --manifest-path (Join-Path $RootDir "Cargo.toml")

$BundleDir = Join-Path $RootDir "target\bundle"
$StageDir = Join-Path $BundleDir "windows-stage"
$ZipPath = Join-Path $BundleDir "RoMac-$Version-windows-x64.zip"

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$SrcExe = Join-Path $RootDir "target\release\romac.exe"
$DstExe = Join-Path $StageDir "RoMac.exe"
Copy-Item -Path $SrcExe -Destination $DstExe -Force

Compress-Archive -Path $DstExe -DestinationPath $ZipPath -Force
Remove-Item -Recurse -Force $StageDir

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLower()
Write-Host "Windows ZIP created at: $ZipPath"
Write-Host "SHA-256: $Hash"
