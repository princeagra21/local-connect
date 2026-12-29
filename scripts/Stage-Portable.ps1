# Run after the portable Tauri build. No installer or user data is included.
[CmdletBinding()]
param([switch]$SideBySide)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $version = (Get-Content -LiteralPath 'apps/desktop/src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
    $binary = Get-Item -LiteralPath 'target/release/local-connect.exe'
    $guide = Get-Item -LiteralPath 'START-HERE.md'
    if ($version -notmatch '^\d+\.\d+\.\d+$' -or
        $binary.VersionInfo.ProductName -ne 'Local Connect Portable' -or
        $binary.VersionInfo.FileVersion -ne $version -or
        !(Get-Content -LiteralPath $guide.FullName -TotalCount 1).Contains(" $version Portable")) {
        throw 'Check the portable build metadata and quick start version.'
    }

    $destination = if ($SideBySide) { "Local-Connect-Portable-$version" } else { 'portable' }
    $folder = (New-Item -Path $destination -ItemType Directory -Force).FullName
    $archive = "Local-Connect-Portable-$version.zip"
    $exe = 'Local-Connect-Portable.exe'
    $notice = 'THIRD-PARTY-NOTICES.txt'
    $sums = 'SHA256SUMS.txt'
    $files = @($exe, $sums, $guide.Name, 'LICENSE', $notice)
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $folder $exe) -Force
    Copy-Item -LiteralPath $guide.FullName -Destination $folder -Force
    Copy-Item -LiteralPath 'LICENSE' -Destination $folder -Force
    $text = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $notice).Path)
    $text = $text -replace '^Local Connect [0-9.]+ ', "Local Connect $version Portable "
    $text = $text.Replace("The offline installer separately includes Microsoft's WebView2 runtime.", 'The portable app needs WebView2 on the PC.')
    [IO.File]::WriteAllText((Join-Path $folder $notice), $text)
    $digest = (Get-FileHash -LiteralPath $binary.FullName -Algorithm SHA256).Hash
    "$digest  $exe" | Set-Content -Encoding ascii -LiteralPath (Join-Path $folder $sums)
    $paths = $files | ForEach-Object { Join-Path $folder $_ }
    Compress-Archive -LiteralPath $paths -DestinationPath $archive -Force
    $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $archive).Path)
    try {
        if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected archive contents.' }
        foreach ($name in $files) {
            $entry = $zip.GetEntry($name)
            if (!$entry) { throw "Missing $name" }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            $expected = (Get-FileHash -LiteralPath (Join-Path $folder $name) -Algorithm SHA256).Hash
            if ($actual -ne $expected -or ($name -eq $exe -and $actual -ne $digest)) {
                throw "SHA-256 mismatch for $name"
            }
            Write-Output "PASS  $name  $($entry.Length) bytes  SHA256 $actual"
        }
    } finally { $zip.Dispose() }
    $file = Get-Item -LiteralPath $archive
    $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    Write-Output "ZIP   $archive  $($file.Length) bytes  SHA256 $hash"
} finally {
    Pop-Location
}
