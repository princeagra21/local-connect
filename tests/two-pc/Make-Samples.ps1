param([ValidateRange(1,2047)][int]$SizeMiB=8)
$ErrorActionPreference="Stop"
$folder=New-Item -ItemType Directory -Path (Join-Path (Get-Location) ("Local-Connect-Sample-" + [guid]::NewGuid().ToString("N").Substring(0,8)))
$text=Join-Path $folder.FullName "Notes.txt"
[IO.File]::WriteAllText($text,"Local Connect — नमस्ते`r`nLine two",[Text.UTF8Encoding]::new($false))
$binary=Join-Path $folder.FullName "Sample.bin"
$stream=[IO.File]::Open($binary,[IO.FileMode]::CreateNew)
try {
  $buf=New-Object byte[] (1MB)
  $random=[Random]::new(551)
  for ($i=0; $i -lt $SizeMiB; $i++) {
    $random.NextBytes($buf)
    $stream.Write($buf,0,$buf.Length)
  }
} finally {
  $stream.Dispose()
}
Get-FileHash -LiteralPath $text,$binary -Algorithm SHA256 | Format-List Path,Hash
