param(
  [ValidateRange(1,7200)][int]$Seconds=60,
  [ValidateSet("Wired","WiFi")][string]$Link="Wired"
)
$ErrorActionPreference="Stop"
$path=Join-Path (Get-Location) ("Local-Connect-{0}-{1}.csv" -f $Link, (Get-Date -Format "yyyyMMdd-HHmmss"))
$workers=[Environment]::ProcessorCount
$last=Get-Process -Name "local-connect" | Select-Object -First 1
if (-not $last) {throw "Open Local Connect first."}
$cpu=$last.CPU
$watch=[Diagnostics.Stopwatch]::StartNew()
$time=0.0
for ($i=1; $i -le $Seconds; $i++) {
  Start-Sleep -Milliseconds 1000
  $current=Get-Process -Id $last.Id
  $now=$watch.Elapsed.TotalSeconds
  [PSCustomObject]@{
    TimeUTC=[DateTime]::UtcNow.ToString("o")
    Link=$Link
    CpuPercent=[Math]::Round(100*($current.CPU-$cpu)/($now-$time)/$workers,2)
    WorkingSetMiB=[Math]::Round($current.WorkingSet64/1MB,2)
    Threads=$current.Threads.Count
  } | Export-Csv -LiteralPath $path -NoTypeInformation -Append
  $cpu=$current.CPU
  $time=$now
}
Write-Output $path
