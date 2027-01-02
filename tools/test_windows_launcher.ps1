param([Parameter(Mandatory=$true)][string]$Launcher, [string]$Archive)
$ErrorActionPreference = "Stop"
$Launcher = (Resolve-Path $Launcher).Path
$fixture = Join-Path $env:RUNNER_TEMP ("windows-launcher-test-" + [Guid]::NewGuid())
$env:LXSEEK_DATA_DIR = Join-Path $fixture "data"
$env:LOCALAPPDATA = Join-Path $fixture "local"
New-Item -ItemType Directory $env:LXSEEK_DATA_DIR,$env:LOCALAPPDATA | Out-Null
$runtime = Join-Path $env:LXSEEK_DATA_DIR runtime.json
$first = $null
$concurrent = $null
$app = $null
try {
  $first = Start-Process -FilePath $Launcher -PassThru
  $concurrent = Start-Process -FilePath $Launcher -PassThru
  for ($i=0; $i -lt 90; $i++) {
    Start-Sleep -Seconds 1
    if ($first.HasExited -and $first.ExitCode -ne 0) { throw "Launcher failed" }
    if (Test-Path $runtime) {
      $info = Get-Content -Raw $runtime | ConvertFrom-Json
      $app = Get-Process -Id $info.pid -ErrorAction SilentlyContinue
      if ($app -and $app.MainWindowTitle -eq "蓝星网络" -and $app.Responding) { break }
    }
  }
  if (!$app -or $i -eq 90) { throw "No responsive desktop window" }
  if (!$first.WaitForExit(15000) -or $first.ExitCode -ne 0) { throw "Launcher did not exit successfully" }
  if (!$concurrent.WaitForExit(20000) -or $concurrent.ExitCode -ne 0) { throw "Concurrent launcher failed" }
  for ($settle=0; $settle -lt 25; $settle++) {
    $instances = @(Get-Process -Name lxseek-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($fixture, [StringComparison]::OrdinalIgnoreCase) })
    if ($instances.Count -eq 1 -and $instances[0].Id -eq $app.Id) { break }
    Start-Sleep -Seconds 1
  }
  if ($settle -eq 25) { throw "Concurrent launcher created duplicate desktop instances" }
  if ($Archive) {
    # Bind the actual runtime extraction to the exact, same-source ZIP receipt.
    $archivePath = (Resolve-Path $Archive).Path
    $zip = [IO.Compression.ZipFile]::OpenRead($archivePath)
    try {
      $entries = @($zip.Entries | Where-Object { $_.FullName.EndsWith("/BUILD-MANIFEST.json") })
      if ($entries.Count -ne 1) { throw "Missing or ambiguous archive manifest" }
      $reader = [IO.StreamReader]::new($entries[0].Open())
      try { $manifest = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
      $receipt = $manifest.standalone_launcher
      if ($receipt.kind -ne "one-click-launcher-v1" -or $receipt.source_sha -ne $env:GITHUB_SHA -or
          $receipt.sha256 -ne (Get-FileHash $Launcher -Algorithm SHA256).Hash.ToLowerInvariant()) {
        throw "Launcher receipt mismatch"
      }
      $bundle = Join-Path $env:LOCALAPPDATA ("LanXingNetwork/bundles/" + $receipt.runtime_bundle_sha256)
      $items = @($manifest.payloads.PSObject.Properties)
      if (@(Get-ChildItem -LiteralPath $bundle -Force).Count -ne $items.Count) { throw "Runtime inventory differs" }
      foreach ($item in $items) {
        $path = Join-Path $bundle $item.Name
        if ((Get-Item -LiteralPath $path).Length -ne $item.Value.bytes -or
            (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $item.Value.sha256) {
          throw "Runtime payload differs from archive"
        }
      }
    } finally { $zip.Dispose() }
  }
  $url = "http://127.0.0.1:$($info.port)"
  $headers = @{"X-Lxseek-Token"=$info.token}
  $health = Invoke-RestMethod "$url/api/health" -Headers $headers
  if (!$health.ok -or $health.pid -ne $app.Id) { throw "Desktop health failed" }
  $page = Invoke-WebRequest "$url/" -UseBasicParsing
  if ($page.StatusCode -ne 200 -or $page.Content -notmatch "蓝星网络") { throw "Embedded management page unavailable" }
  $second = Start-Process -FilePath $Launcher -PassThru
  if (!$second.WaitForExit(20000) -or $second.ExitCode -ne 0) { throw "Second launcher failed" }
  $again = Get-Content -Raw $runtime | ConvertFrom-Json
  if ($again.pid -ne $app.Id -or $again.port -ne $info.port -or $again.token -ne $info.token) {
    throw "Unexpected duplicate process or runtime"
  }
  # Transition lock may briefly reject quit while the profile is starting.
  for ($i=0; $i -lt 30; $i++) {
    $result = Invoke-RestMethod "$url/api/app/quit" -Method Post -Headers $headers -SkipHttpErrorCheck -StatusCodeVariable status
    if ($status -eq 200 -and $result.ok) { break }
    if ($status -ne 409) { throw "Unexpected quit status $status" }
    Start-Sleep -Seconds 1
  }
  if ($i -eq 30) { throw "Desktop startup remained busy" }
  if (!$app.WaitForExit(15000)) { throw "Desktop exit failed" }
  if (Test-Path $runtime) { throw "Runtime metadata not removed on exit" }
} finally {
  # CI-only isolated synthetic fixture, never stop unrelated processes.
  if ($app -and !$app.HasExited -and $app.Path.StartsWith($fixture, [StringComparison]::OrdinalIgnoreCase)) {
    Stop-Process -Id $app.Id -Force
  }
  if ($first -and !$first.HasExited) { Stop-Process -Id $first.Id -Force }
  if ($concurrent -and !$concurrent.HasExited) { Stop-Process -Id $concurrent.Id -Force }
  Get-Process -Name lxseek-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($fixture, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force
}
