$ErrorActionPreference = "Stop"
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
  $version = (Get-Content -LiteralPath "apps/desktop/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json).version
  $folder = New-Item -Path release -ItemType Directory -Force
  $setupName = "Local-Connect-$version-x64-setup.exe"
  Copy-Item -LiteralPath "target/release/bundle/nsis/Local Connect_$($version)_x64-setup.exe" -Destination (Join-Path $folder.FullName $setupName)
  Copy-Item -LiteralPath START-HERE.md -Destination $folder.FullName
  Copy-Item -LiteralPath LICENSE, THIRD-PARTY-NOTICES.txt -Destination $folder.FullName -Force
  $file = Get-Item -LiteralPath "release/$setupName"
  $digest = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  "$digest  $setupName" | Set-Content -Encoding ascii -LiteralPath "release/SHA256SUMS.txt"
  Write-Output "Staged $setupName ($($file.Length) bytes)"
  Write-Output "SHA256 $digest"
} finally {
  Pop-Location
}
