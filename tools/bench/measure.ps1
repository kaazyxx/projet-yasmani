param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\..\target\release\yasmani.exe'),
    [string]$HomeDir = (Join-Path $env:USERPROFILE 'yasmani-bench'),
    [string]$Game = (Join-Path $env:USERPROFILE 'Downloads\Gta6\game_scarlett_master.exe'),
    [int]$Seconds = 250,
    [string]$Tag = 'run',
    [string[]]$Set = @(),
    [string]$Log = 'warn',
    [string]$Keys = ''
)
# Bench of Projet Yasmani: starts `yasmani play` on a home of its own (its own cache and logs;
# the progression save of the last bench run is removed, so scripted Enter presses start a new
# game into the prologue cell), samples the window title every 5 s, then stops the game.
# Writes <HomeDir>\measure-<Tag>.txt. The number compared: the median of the title's ms/frame
# between 100 and 245 s. Your own dump of the game is needed; the first run builds shaders.
# The game asks once for its legal terms in a new home: accept them yourself the first time.
$ErrorActionPreference = 'Stop'
# The last run's game must be gone first (its folder lock).
$w = 0; while ((Get-Process -Name yasmani -ErrorAction SilentlyContinue) -and $w -lt 60) { Start-Sleep 1; $w++ }; Start-Sleep 5
New-Item -ItemType Directory -Force $HomeDir | Out-Null
# A bench home only: the progression saves of earlier bench runs go.
if ($HomeDir -like '*bench*') {
    Get-ChildItem -Recurse -Directory (Join-Path $HomeDir 'data') -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^SARC' } | Remove-Item -Recurse -Force
}
$keys = if ($Keys) { $Keys } else { (12..60 | Where-Object { $_ % 4 -eq 0 } | ForEach-Object { "$($_):Enter" }) -join ',' }
Get-ChildItem Env: | Where-Object { $_.Name -like 'YASMANI_*' } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
$env:YASMANI_HOME = $HomeDir
$env:YASMANI_LOG = $Log
$args_ = @('play', $Game, '--set', "YASMANI_KEYS=$keys")
foreach ($s in $Set) { $args_ += @('--set', $s) }
$out = Join-Path $HomeDir "measure-$Tag.txt"
"start $(Get-Date -Format o) args: $($args_ -join ' ')" | Set-Content -Encoding utf8 $out
$p = Start-Process -FilePath $Exe -ArgumentList $args_ -WorkingDirectory (Split-Path $Exe) -PassThru
$t0 = Get-Date
while (((Get-Date) - $t0).TotalSeconds -lt $Seconds) {
    Start-Sleep -Seconds 5
    $el = [int]((Get-Date) - $t0).TotalSeconds
    $titles = Get-Process -Name yasmani -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle } | ForEach-Object { $_.MainWindowTitle }
    "$el`t$($titles -join ' | ')" | Add-Content -Encoding utf8 $out
    if (-not (Get-Process -Id $p.Id -ErrorAction SilentlyContinue) -and -not (Get-Process -Name yasmani -ErrorAction SilentlyContinue)) { "$el`texited" | Add-Content $out; break }
}
Get-Process -Name yasmani -ErrorAction SilentlyContinue | Stop-Process -Force
"end $(Get-Date -Format o)" | Add-Content $out
