# The UX benchmark: runs every scenario of scenarios.json in its own off-screen debug Pover (fresh settings home,
# web answers from recorded files) and saves a screenshot of each window it shows.
#
#   bench\prepare.ps1                      # once: local inputs (Client.txt tail, a PoB build, a loot filter)
#   bench\run.ps1 -Mode record -Parallel 1 # once: records the web answers the scenarios need (one request each)
#   bench\run.ps1                          # any time after: replay only, nothing reaches the network
#   bench\run.ps1 -Only '^craft'           # a subset, by scenario id (regex)
#
# Output: %LOCALAPPDATA%\pover-bench\runs\<run>\ with <id>.png (main window), <id>~<n>.png (overlays), <id>.log and
# index.md (every scenario, its group and what it shows), the input for the ux-reviewer agent.
# Every debug Pover this starts is stopped before it returns (also when cut short).
param(
  [ValidateSet("replay", "record")] [string]$Mode = "replay",
  [string]$Only = "",
  [int]$Parallel = 4,
  [string]$Run = (Get-Date -Format "yyyyMMdd-HHmmss"),
  [string]$Root = (Join-Path $env:LOCALAPPDATA "pover-bench"),
  [string]$Exe = (Join-Path (Split-Path -Parent $PSScriptRoot) "target\debug\pover.exe"),
  [int]$Timeout = 90
)
$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
if ($Mode -eq "record") { $Parallel = 1 }
$spec = Get-Content (Join-Path $PSScriptRoot "scenarios.json") -Raw | ConvertFrom-Json
$list = @($spec.scenarios | Where-Object { -not $Only -or $_.id -match $Only })
$inputs = Join-Path $Root "inputs"
$fixtures = Join-Path $Root "fixtures"
$out = Join-Path $Root "runs\$Run"
$homes = Join-Path $Root "homes\$Run"
New-Item -ItemType Directory -Force $out, $homes, $fixtures | Out-Null

# Settings every run starts from: the recorded Client.txt, no update check, no hotkey conflicts with a running Pover.
$config = @{
  window = @{ checkUpdates = $false; startMinimized = $false }
  hud = @{ enabled = $false }
  log = @{ file = (Join-Path $inputs "Client.txt") }
}
# The reviewers' description of the app: README's Features, Game rules and Settings sections.
$readme = Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) "README.md") -Encoding UTF8
$from = [array]::IndexOf($readme, "## Features"); $to = [array]::IndexOf($readme, "## Building")
$readme[$from..($to - 1)] | Set-Content -Encoding utf8 (Join-Path $out "app-features.md")
$configFile = Join-Path $out "bench-config.json"
$config | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 $configFile

function Stop-DebugPover {
  for ($i = 0; $i -lt 20; $i++) {
    $left = @(Get-CimInstance Win32_Process -Filter "Name='pover.exe'" | Where-Object { $_.ExecutablePath -eq $Exe })
    if ($left.Count -eq 0) { return }
    foreach ($p in $left) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
  }
  Write-Warning "a debug Pover is still running"
}

function Stop-Tree([int]$id) {
  Get-CimInstance Win32_Process -Filter "ParentProcessId=$id" | ForEach-Object { Stop-Tree $_.ProcessId }
  Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
}

function Start-Scenario($s) {
  $h = Join-Path $homes $s.id
  if (Test-Path $h) { Remove-Item -Recurse -Force $h }
  New-Item -ItemType Directory $h | Out-Null
  $size = if ($s.size) { $s.size } else { $spec.default_size }
  $env:POVER_HOME = $h
  $env:POVER_DEMO = "offscreen,size:$size,$($s.demo)"
  $env:POVER_BENCH_OUT = $out
  $env:POVER_BENCH_NAME = $s.id
  $env:POVER_BENCH_WAIT = if ($s.wait) { "$($s.wait)" } else { "3000" }
  $env:POVER_BENCH_CONFIG = $configFile
  $env:POVER_NET_FIXTURES = $fixtures
  $env:POVER_NET_MODE = $Mode
  $env:POVER_GAME_FOLDER = Join-Path $inputs "game"
  $env:POVER_WORKER_EXE = $Exe
  $build = Get-ChildItem (Join-Path $inputs "build") -Filter *.xml -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($build) { $env:POVER_DEMO_BUILD = $build.FullName }
  $p = Start-Process -FilePath $Exe -PassThru -WindowStyle Hidden
  [pscustomobject]@{ s = $s; p = $p; started = Get-Date; home = $h }
}

$vars = "POVER_HOME", "POVER_DEMO", "POVER_BENCH_OUT", "POVER_BENCH_NAME", "POVER_BENCH_WAIT", "POVER_BENCH_CONFIG",
  "POVER_NET_FIXTURES", "POVER_NET_MODE", "POVER_GAME_FOLDER", "POVER_WORKER_EXE", "POVER_DEMO_BUILD"
$results = @()
$t0 = Get-Date
try {
  $queue = [System.Collections.Queue]::new($list)
  $running = @()
  while ($queue.Count -gt 0 -or $running.Count -gt 0) {
    while ($queue.Count -gt 0 -and $running.Count -lt $Parallel) { $running += Start-Scenario $queue.Dequeue() }
    Start-Sleep -Milliseconds 400
    $still = @()
    foreach ($r in $running) {
      $late = ((Get-Date) - $r.started).TotalSeconds -gt $Timeout
      if (-not $r.p.HasExited -and -not $late) { $still += $r; continue }
      if ($late -and -not $r.p.HasExited) { Stop-Tree $r.p.Id }
      $log = Join-Path $r.home "pover.log"
      if (Test-Path $log) { Copy-Item $log (Join-Path $out "$($r.s.id).log") -Force }
      $shots = @(Get-ChildItem $out -Filter "$($r.s.id)*.png" | Where-Object { $_.BaseName -eq $r.s.id -or $_.BaseName -like "$($r.s.id)~*" } | ForEach-Object Name)
      $status = if ($late) { "timeout" } elseif ($shots.Count -eq 0) { "no-screenshot" } else { "ok" }
      $secs = [math]::Round(((Get-Date) - $r.started).TotalSeconds, 1)
      "{0,-26} {1,-13} {2,5}s  {3}" -f $r.s.id, $status, $secs, ($shots -join " ")
      $results += [pscustomobject]@{ id = $r.s.id; group = $r.s.group; note = $r.s.note; status = $status; shots = $shots }
    }
    $running = $still
  }
} finally {
  foreach ($v in $vars) { Remove-Item "Env:$v" -ErrorAction SilentlyContinue }
  Stop-DebugPover
  # Each scenario's Pover home (settings, caches: ~170 MB a run) is scratch: its log is already copied to the run.
  Remove-Item $homes -Recurse -Force -ErrorAction SilentlyContinue
}

# The reviewers' index: by group, each scenario with what it shows and its screenshots.
$md = @("# Pover UX benchmark run $Run", "", "Mode: $Mode. Screenshots of the main window are ``<id>.png``; in-game overlay windows are ``<id>~<kind>.png`` (price, item, menu, hud, card, notice, stash, strip).", "")
foreach ($g in ($results | Group-Object group)) {
  $md += "## $($g.Name)", ""
  foreach ($r in ($g.Group | Sort-Object id)) {
    $md += "- **$($r.id)** ($($r.status)): $($r.note)"
    foreach ($f in $r.shots) { $md += "  - ``$f``" }
  }
  $md += ""
}
$md | Set-Content -Encoding utf8 (Join-Path $out "index.md")
$results | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 (Join-Path $out "index.json")
$misses = Join-Path $fixtures "misses.log"
$bad = @($results | Where-Object status -ne "ok").Count
"{0} scenarios in {1:N0}s, {2} without a screenshot -> {3}" -f $results.Count, ((Get-Date) - $t0).TotalSeconds, $bad, $out
if ($Mode -eq "replay" -and (Test-Path $misses)) { Write-Warning "requests with no recorded answer: see $misses" }
