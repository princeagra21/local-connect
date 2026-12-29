[CmdletBinding()]
param([switch]$SkipInstall, [switch]$TestUI)
$ErrorActionPreference = "Stop"
function Assert-LocalConnectStep([string]$Step) {
  if ($LASTEXITCODE -ne 0) { throw "$Step failed ($LASTEXITCODE)" }
}
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
  $version = (Get-Content -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
  $npmVersion = (Get-Content -LiteralPath 'apps/desktop/package.json' -Raw | ConvertFrom-Json).version
  $portable = Get-Content -LiteralPath 'apps/desktop/src-tauri/tauri.portable.conf.json' -Raw | ConvertFrom-Json
  $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
  Assert-LocalConnectStep "Reading Rust versions"
  if ($version -notmatch '^\d+\.\d+\.\d+$' -or $version -ne $npmVersion -or
      ($metadata.packages | Where-Object { $_.version -ne $version }) -or
      $portable.app.windows[0].title -ne "Local Connect Portable $version" -or
      !(Get-Content -LiteralPath 'THIRD-PARTY-NOTICES.txt' -TotalCount 1).StartsWith("Local Connect $version ")) {
    throw "Align the Rust, npm, Tauri, portable title and notice versions before packaging."
  }
  if (-not $SkipInstall) {
    npm.cmd ci --prefix apps/desktop
    Assert-LocalConnectStep "Installing packages"
  }
  npm.cmd run build --prefix apps/desktop
  Assert-LocalConnectStep "Building the UI"
  if ($TestUI) {
    & './apps/desktop/node_modules/.bin/playwright.cmd' install --only-shell chromium
    Assert-LocalConnectStep "Installing Playwright Chromium"
    npm.cmd test --prefix apps/desktop
    Assert-LocalConnectStep "Testing the UI"
  }
  cargo test --release --locked --workspace
  Assert-LocalConnectStep "Running tests"
  npm.cmd run package --prefix apps/desktop
  Assert-LocalConnectStep "Building the MSI and EXE installers"
  # Both Tauri builds write local-connect.exe. Bundle the installed app first.
  npm.cmd run portable --prefix apps/desktop
  Assert-LocalConnectStep "Building the portable app"
  & "$PSScriptRoot\Stage-Portable.ps1"
  & "$PSScriptRoot\Stage.ps1"
} finally {
  Pop-Location
}
