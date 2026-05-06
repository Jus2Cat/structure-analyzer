param(
  [switch]$Debug
)

$ErrorActionPreference = "Stop"

$skillRoot = (Resolve-Path $PSScriptRoot).Path
$configuration = if ($Debug) { "debug" } else { "release" }
$isWindowsPlatform = $env:OS -eq "Windows_NT"
$binaryName = if ($isWindowsPlatform) { "structure-analyzer.exe" } else { "structure-analyzer" }
$builtBinaryPath = Join-Path $skillRoot (Join-Path "target" (Join-Path $configuration $binaryName))
$scriptsDirectory = Join-Path $skillRoot "scripts"
$targetBinaryPath = Join-Path $scriptsDirectory $binaryName

New-Item -ItemType Directory -Force -Path $scriptsDirectory | Out-Null

Push-Location $skillRoot
try {
  if ($Debug) {
    cargo build
  }
  else {
    cargo build --release
  }
}
finally {
  Pop-Location
}

Copy-Item -LiteralPath $builtBinaryPath -Destination $targetBinaryPath -Force
Write-Output "Copied $builtBinaryPath -> $targetBinaryPath"
