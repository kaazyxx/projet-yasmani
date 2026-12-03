@echo off
setlocal EnableExtensions DisableDelayedExpansion
if not "%~1"=="" if /i not "%~1"=="pareto-residency" (
  echo Usage: Play-Yasmani.cmd pareto-residency 1>&2
  exit /b 2
)
if not defined YASMANI_GAME_DIR set "YASMANI_GAME_DIR=%~dp0..\NVIDIA.Xbox.v1.0.2.1"
if not exist "%YASMANI_GAME_DIR%\game_scarlett_master.exe" (
  echo Set YASMANI_GAME_DIR to your own dump folder containing game_scarlett_master.exe. 1>&2
  exit /b 2
)
set "runner=%~dp0yasmani-3d-rtx-pareto-residency.exe"
if not exist "%runner%" set "runner=%~dp0target\release\yasmani.exe"
if not exist "%runner%" (
  echo Extract the Windows release or run cargo build --release --locked -p yasmani. 1>&2
  exit /b 2
)
if not defined YASMANI_AMBIENT_AIR set "YASMANI_AMBIENT_AIR=1.5"
if not defined YASMANI_CACHE_DIR if defined YASMANI_HOME set "YASMANI_CACHE_DIR=%YASMANI_HOME%\cache-pareto"
if not defined YASMANI_CACHE_DIR set "YASMANI_CACHE_DIR=%LOCALAPPDATA%\Yasmani\cache-pareto"
if not defined YASMANI_TEXTURE_NO_WAIT set "YASMANI_TEXTURE_NO_WAIT=1"
if not defined YASMANI_RELAY set "YASMANI_RELAY=2"
if not defined YASMANI_WIDE_BACK set "YASMANI_WIDE_BACK=1"
if not defined YASMANI_CARD_REHASH_RUNS set "YASMANI_CARD_REHASH_RUNS=1"
if not defined YASMANI_JOIN_COPIES set "YASMANI_JOIN_COPIES=1"
if not defined YASMANI_INDIRECT_WINDOW set "YASMANI_INDIRECT_WINDOW=1"
if not defined YASMANI_RELAY_COPY set "YASMANI_RELAY_COPY=1"
if not defined YASMANI_CARD_STEPS set "YASMANI_CARD_STEPS=2"
if not defined YASMANI_INDIRECT_BATCH set "YASMANI_INDIRECT_BATCH=2"
if not defined YASMANI_MAP_THREADS set "YASMANI_MAP_THREADS=1"
if not defined YASMANI_CARD_AWAKE set "YASMANI_CARD_AWAKE=0"
if not defined YASMANI_SHOW_AFTER set "YASMANI_SHOW_AFTER=1"
if not defined YASMANI_AMBIENT set "YASMANI_AMBIENT=0.8"
if not defined YASMANI_THIN set "YASMANI_THIN=1"
if not defined YASMANI_JOIN_PARTS set "YASMANI_JOIN_PARTS=8"
if not defined YASMANI_UPLOAD_AHEAD set "YASMANI_UPLOAD_AHEAD=1"
if not defined YASMANI_LEVELS_ON_DEMAND set "YASMANI_LEVELS_ON_DEMAND=1"
if not defined YASMANI_CARD_BUFFERS_MIN_KB set "YASMANI_CARD_BUFFERS_MIN_KB=64"
if not defined YASMANI_LOG if not defined RUST_LOG set "YASMANI_LOG=warn"
"%runner%" run "%YASMANI_GAME_DIR%\game_scarlett_master.exe" --console series-s --execute
exit /b %errorlevel%
