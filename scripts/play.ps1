# Starts the title with the settings this fork is played with (README.md, "How to run it").
# It runs as the Series S, at 1280x720.
#   scripts\play.ps1 -Exe <path of your own copy's executable>
# -Safe         without the newer, faster ways (the first thing to try when something is wrong)
# -RayTracing   the title's own ray-traced indirect light: lit interiors, about a third slower
# -Build        target\diag (the default, the build all measurements are of) or target\release
# -More         other settings: -More @{YASMANI_PANEL='1'}
# Device-removed data keeps page faults only (YASMANI_D3D12_DRED=faults): the runtime's breadcrumbs
# after every command (=light) cost an RTX 2080 Ti about 37 ms of card time a frame. For a device
# loss: -More @{YASMANI_D3D12_DRED='light'}
# Run it from a normal window, not as administrator: the driver then keeps its shader cache elsewhere.
# These are the settings docs\findings.md was measured with. scripts\play-nvidia.ps1 and yasmani.exe play set
# more since (the heaps' records at the submit, write-combined copies left on the card, the texture pool's): to
# compare with those, pass them with -More.
param(
    [Parameter(Mandatory)][string]$Exe,
    [switch]$Safe,
    [switch]$RayTracing,
    [ValidateSet('diag', 'release')][string]$Build = 'diag',
    [hashtable]$More = @{}
)
$settings = @{
    YASMANI_TEXTURE_NO_WAIT = '1'; YASMANI_RELAY = '2'; YASMANI_WIDE_BACK = '1'; YASMANI_CARD_REHASH_RUNS = '1'
    YASMANI_JOIN_COPIES = '1'; YASMANI_INDIRECT_WINDOW = '1'; YASMANI_RELAY_COPY = '1'; YASMANI_CARD_STEPS = '2'
    YASMANI_INDIRECT_BATCH = '2'; YASMANI_MAP_THREADS = '1'; YASMANI_TITLE_PRIORITIES = '0'; YASMANI_CARD_AWAKE = '0'
    YASMANI_SHOW_AFTER = '1'; YASMANI_AMBIENT = '0.8'; YASMANI_D3D12_DRED = 'faults'; YASMANI_SKIP_PIPELINES = 'none'
    YASMANI_DISPLAY_MODE = '1280x720'
}
if ($Safe) {
    $settings.YASMANI_UNDER_WIDE = '0'; $settings.YASMANI_LAND_ECHO = '0'
} else {
    $settings.YASMANI_THIN = '1'; $settings.YASMANI_JOIN_PARTS = '8'; $settings.YASMANI_UPLOAD_AHEAD = '1'
}
if ($RayTracing) { $settings.YASMANI_BVH_BUILDER = '1' }
foreach ($k in $More.Keys) { $settings[$k] = $More[$k] }

$yasmani = Join-Path $PSScriptRoot "..\target\$Build\yasmani.exe"
if (-not (Test-Path $yasmani)) { Write-Host "No $yasmani. Build it first (README.md)."; exit 1 }
if (-not (Test-Path $Exe)) { Write-Host "No $Exe."; exit 1 }
# (Other settings left over in this window go; where your files are, and which card, stay: the launcher's KEPT,
# apps\yasmani\src\play.rs. Without YASMANI_HOME here the files went to %LOCALAPPDATA%, #751.)
$paths = 'YASMANI_MENU_PAD', 'YASMANI_HOME', 'YASMANI_ADAPTER', 'YASMANI_CONFIG', 'YASMANI_GAME_DIR', 'YASMANI_CACHE_DIR', 'YASMANI_DATA_DIR', 'YASMANI_STREAMLINE_DIR', 'YASMANI_FIDELITYFX_DIR', 'YASMANI_LOG'
Get-ChildItem Env:YASMANI_* | Where-Object { $_.Name -notin $paths } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
foreach ($k in $settings.Keys) { Set-Item "Env:$k" $settings[$k] }
$Exe = (Resolve-Path $Exe).Path
Push-Location (Join-Path $PSScriptRoot '..')   # yasmani.toml is looked for here
try { & $yasmani run $Exe --console series-s --execute } finally { Pop-Location }
exit $LASTEXITCODE
