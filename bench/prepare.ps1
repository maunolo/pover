# One-time: copies the benchmark's local inputs into %LOCALAPPDATA%\pover-bench\inputs (never into the repo):
#  - the end of the game's Client.txt, chat lines removed (whispers, party, trade and local chat);
#  - the most recent Path of Building (PoE2) build;
#  - one loot filter from the game's folder.
# Nothing here touches the network. Web answers are recorded separately: run.ps1 -Mode record.
param(
  [string]$Root = (Join-Path $env:LOCALAPPDATA "pover-bench"),
  [string]$ClientTxt = "",
  [int]$Lines = 60000,
  [string]$Filter = "StrictNeverSync.filter"
)
$ErrorActionPreference = "Stop"
$inputs = Join-Path $Root "inputs"
New-Item -ItemType Directory -Force (Join-Path $inputs "game") | Out-Null

# Client.txt: the newest of the usual install folders, unless given.
if (-not $ClientTxt) {
  $candidates = @()
  foreach ($d in (Get-PSDrive -PSProvider FileSystem).Root) {
    $candidates += Join-Path $d "SteamLibrary\steamapps\common\Path of Exile 2\logs\Client.txt"
    $candidates += Join-Path $d "Program Files (x86)\Steam\steamapps\common\Path of Exile 2\logs\Client.txt"
    $candidates += Join-Path $d "Program Files (x86)\Grinding Gear Games\Path of Exile 2\logs\Client.txt"
    $candidates += Join-Path $d "Program Files\Grinding Gear Games\Path of Exile 2\logs\Client.txt"
  }
  $ClientTxt = $candidates | Where-Object { Test-Path $_ } | Sort-Object { (Get-Item $_).LastWriteTime } -Descending | Select-Object -First 1
}
if ($ClientTxt -and (Test-Path $ClientTxt)) {
  # Only the game's own lines: system messages ("] : ...") and anything that isn't an INFO Client line. Chat lines
  # ("] Name: text", "] @From ...", "] #...", "] $...", "] &...", "] %...") are dropped.
  $kept = Get-Content -LiteralPath $ClientTxt -Tail $Lines -Encoding UTF8 | Where-Object {
    if ($_ -match '\[INFO Client \d+\] (.*)$') { $Matches[1].StartsWith(": ") } else { $true }
  }
  $out = Join-Path $inputs "Client.txt"
  [System.IO.File]::WriteAllLines($out, [string[]]$kept, (New-Object System.Text.UTF8Encoding $false))
  "Client.txt: $($kept.Count) lines -> $out"
} else {
  Write-Warning "no Client.txt found; the Campaign/Maps runs pages will be empty"
}

# The most recent PoB build.
$builds = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "Path of Building (PoE2)\Builds"
$build = Get-ChildItem $builds -Filter *.xml -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if ($build) {
  # Under its own name: the Build page shows the file's name.
  $dir = Join-Path $inputs "build"
  if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
  New-Item -ItemType Directory $dir | Out-Null
  Copy-Item $build.FullName $dir -Force
  "build: $($build.Name)"
} else {
  Write-Warning "no Path of Building build found; the Build page scenarios will show no build"
}

# A loot filter, in a stand-in for the game's folder.
$game = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "My Games\Path of Exile 2"
$f = Join-Path $game $Filter
if (-not (Test-Path $f)) { $f = Get-ChildItem $game -Filter *.filter -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName }
if ($f) {
  Copy-Item $f (Join-Path $inputs "game") -Force
  "filter: $(Split-Path -Leaf $f)"
} else {
  Write-Warning "no loot filter found; the Loot page scenarios will have nothing to import"
}
