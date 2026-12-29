[CmdletBinding()]
param([switch]$SkipInstall)
$ErrorActionPreference = "Stop"
function Assert-LocalConnectStep([string]$Step) {
  if ($LASTEXITCODE -ne 0) { throw "$Step failed ($LASTEXITCODE)" }
}
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
  if (-not $SkipInstall) {
    npm.cmd ci --prefix apps/desktop
    Assert-LocalConnectStep "Installing packages"
  }
  npm.cmd run build --prefix apps/desktop
  Assert-LocalConnectStep "Building the UI"
  cargo test --release --locked --workspace
  Assert-LocalConnectStep "Running tests"
  npm.cmd run package --prefix apps/desktop -- --ci
  Assert-LocalConnectStep "Packaging"
  & "$PSScriptRoot\Stage.ps1"
} finally {
  Pop-Location
}
