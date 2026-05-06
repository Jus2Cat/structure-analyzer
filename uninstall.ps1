$ErrorActionPreference = "Stop"

$skillRoot = (Resolve-Path $PSScriptRoot).Path
$launcherDirectory = Join-Path $HOME ".local\bin"
$launcherPaths = @(
  (Join-Path $launcherDirectory "structure-analyzer.ps1"),
  (Join-Path $launcherDirectory "structure-analyzer.cmd")
)
$packageName = "structure-analyzer-skill"
$pythonCommand = Get-Command python -ErrorAction SilentlyContinue

Push-Location $skillRoot
try {
  foreach ($launcherPath in $launcherPaths) {
    if (Test-Path -LiteralPath $launcherPath) {
      Remove-Item -LiteralPath $launcherPath -Force
      Write-Output "Removed launcher: $launcherPath"
    }
    else {
      Write-Output "Launcher not found: $launcherPath"
    }
  }

  if ($null -eq $pythonCommand) {
    Write-Output "Python not found. Skipped package uninstall for $packageName."
  }
  else {
    python -m pip show $packageName *> $null
    if ($LASTEXITCODE -eq 0) {
      python -m pip uninstall -y $packageName
    }
    else {
      Write-Output "Package $packageName is not installed."
    }
  }
}
finally {
  Pop-Location
}
