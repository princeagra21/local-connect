# Run after both Tauri builds and Stage-Portable.ps1. Inspect installers without running them.
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
  $version = (Get-Content -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
  if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid release version.' }
  $bundle = "Local Connect_${version}_x64"
  $setup = Get-Item -LiteralPath "target/release/bundle/nsis/$bundle-setup.exe"
  $msi = Get-Item -LiteralPath "target/release/bundle/msi/${bundle}_en-US.msi"
  $zip = Get-Item -LiteralPath "Local-Connect-Portable-$version.zip"
  if ($setup.VersionInfo.ProductName -ne 'Local Connect' -or $setup.VersionInfo.FileVersion -ne $version) {
    throw 'Unexpected NSIS installer product or version.'
  }
  $installer = New-Object -ComObject WindowsInstaller.Installer
  $db = $installer.OpenDatabase($msi.FullName, 0)
  $view = $db.OpenView('SELECT `Property`, `Value` FROM `Property`')
  $view.Execute()
  $properties = @{}
  while ($row = $view.Fetch()) { $properties[$row.StringData(1)] = $row.StringData(2) }
  $view.Close()
  if ($properties.ProductName -ne 'Local Connect' -or $properties.ProductVersion -ne $version) {
    throw 'Unexpected MSI product or version.'
  }
  $view = $db.OpenView('SELECT `FileName` FROM `File`')
  $view.Execute()
  $files = while ($row = $view.Fetch()) { $row.StringData(1).Split('|')[-1] }
  $view.Close()
  foreach ($file in 'local-connect.exe', 'LICENSE', 'THIRD-PARTY-NOTICES.txt') {
    if ($file -notin $files) { throw "Missing MSI file: $file" }
  }

  $folder = (New-Item -Path "release/$version" -ItemType Directory -Force).FullName
  $assets = [ordered]@{
    "Local-Connect-$version-x64.msi"       = $msi
    "Local-Connect-$version-x64-setup.exe" = $setup
    $zip.Name                              = $zip
  }
  $checksums = foreach ($name in $assets.Keys) {
    $destination = Join-Path $folder $name
    Copy-Item -LiteralPath $assets[$name].FullName -Destination $destination -Force
    $digest = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
    "$digest  $name"
  }
  # A plain LF-delimited manifest also works with sha256sum on Linux and Git Bash.
  [IO.File]::WriteAllText((Join-Path $folder 'SHA256SUMS.txt'), ($checksums -join "`n") + "`n", [Text.Encoding]::ASCII)
  Write-Output "Verified Windows packages in $folder"
  Write-Output $checksums
} finally {
  Pop-Location
}
