param(
  [switch]$RebuildNative
)

$ErrorActionPreference = "Stop"

$pythonPath = (Get-Command python -ErrorAction Stop).Path
$skillRoot = (Resolve-Path $PSScriptRoot).Path
$buildScriptPath = Join-Path $skillRoot "build.ps1"
$sharedLauncherHelperPath = Join-Path $HOME ".agents\skills\shared\Install-PythonCommandLaunchers.ps1"
$isWindowsPlatform = $env:OS -eq "Windows_NT"
$binaryName = if ($isWindowsPlatform) { "structure-analyzer.exe" } else { "structure-analyzer" }
$nativeBinaryPath = Join-Path $skillRoot (Join-Path "scripts" $binaryName)

if (-not (Test-Path -LiteralPath $sharedLauncherHelperPath)) {
  throw "Shared launcher helper not found: $sharedLauncherHelperPath"
}

. $sharedLauncherHelperPath

if ($RebuildNative -or -not (Test-Path -LiteralPath $nativeBinaryPath)) {
  & $buildScriptPath
}

Push-Location $skillRoot
try {
  & $pythonPath -m pip install --no-warn-script-location -e .
  $launcherInfo = Install-PythonCommandLaunchers -CommandName "structure-analyzer" -PythonPath $pythonPath -PythonModuleName "structure_analyzer"
  $launcherDirectory = $launcherInfo.LauncherDirectory
  $pathEntries = $env:PATH -split ";" | Where-Object { $_ }
  Write-Output ""
  Write-Output "Installed structure-analyzer."
  Write-Output "PowerShell launcher: $($launcherInfo.PowerShellLauncherPath)"
  Write-Output "Universal command launcher: $($launcherInfo.CommandLauncherPath)"
  if ($pathEntries -contains $launcherDirectory) {
    Write-Output "Verify with: structure-analyzer --help"
  }
  else {
    Write-Output "Add $launcherDirectory to PATH, then run: structure-analyzer --help"
  }
}
finally {
  Pop-Location
}
