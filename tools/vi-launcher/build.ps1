param([string]$Out = '')
# Builds VILauncher.exe with the C# compiler that ships with Windows (.NET Framework 4).
# -Out <path> builds another file (for when the launcher is open).
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Out) { $Out = "$here\VILauncher.exe" }
$fw = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319'
$wpf = Join-Path $fw 'WPF'
$refs = @(
    "$wpf\PresentationFramework.dll", "$wpf\PresentationCore.dll", "$wpf\WindowsBase.dll",
    "$fw\System.Xaml.dll", "$fw\System.dll", "$fw\System.Core.dll"
) | ForEach-Object { "/reference:$_" }
$icon = Join-Path $here 'src\launcher.ico'
$iconArg = if (Test-Path $icon) { "/win32icon:$icon" } else { $null }
$args_ = @('/nologo', '/target:winexe', '/optimize+', "/out:$Out",
    "/resource:$here\src\Window.xaml,Window.xaml") + $refs + @($iconArg | Where-Object { $_ }) + @("$here\src\Launcher.cs")
& "$fw\csc.exe" @args_
if ($LASTEXITCODE -ne 0) { throw "csc failed ($LASTEXITCODE)" }
Write-Host "built $Out"
