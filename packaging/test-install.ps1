# Installs, upgrades and uninstalls the built installer silently, checking each step.
#   powershell -ExecutionPolicy Bypass -File packaging\test-install.ps1 [-Keep]
# -Keep: install again at the end and leave Dynamio installed and running.
param([switch]$Keep)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$setup = Get-ChildItem "$root\target\installer\Dynamio-Setup-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
$app = "$env:LOCALAPPDATA\Programs\Dynamio"
$exe = "$app\dynamio.exe"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
Add-Type -Name W -Namespace T -MemberDefinition '[DllImport("user32.dll")] public static extern IntPtr FindWindow(string c, string n); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);'
$fails = 0
function Check($what, $ok) {
    if ($ok) { Write-Host "  ok   $what" -ForegroundColor Green } else { Write-Host "  FAIL $what" -ForegroundColor Red; $script:fails++ }
}
function Taskbar() { [T.W]::IsWindowVisible([T.W]::FindWindow('Shell_TrayWnd', $null)) }
function DynamioFrom() { Get-Process dynamio -ErrorAction SilentlyContinue | ForEach-Object { $_.Path } }
function Install() {
    $p = Start-Process $setup.FullName -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/TASKS=autostart' -PassThru -Wait
    $p.ExitCode
}

Write-Host "Testing $($setup.Name)"
# Any Dynamio already running (e.g. a dev build) quits cleanly first.
foreach ($p in @(DynamioFrom)) { & $p --quit | Out-Null }
Start-Sleep 1

Write-Host "1. fresh install"
Check "setup exit code 0" ((Install) -eq 0)
Check "exe installed" (Test-Path $exe)
Check "startup entry points at the installed exe" ((Get-ItemProperty $run -ErrorAction SilentlyContinue).Dynamio -eq "`"$exe`"")
Check "start menu shortcut" (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Dynamio.lnk")
Start-Process $exe; Start-Sleep 4
Check "installed Dynamio running" (@(DynamioFrom) -contains $exe)
Start-Process $exe; Start-Sleep 2
Check "second launch does not start another copy" (@(DynamioFrom).Count -eq 1)

Write-Host "2. upgrade over a running copy"
Check "setup exit code 0" ((Install) -eq 0)
Check "running copy was stopped" (@(DynamioFrom).Count -eq 0)
Check "taskbar given back" (Taskbar)
Check "no hidden-taskbar marker left" (-not (Test-Path "$env:APPDATA\Dynamio\.taskbar-hidden"))
Start-Process $exe; Start-Sleep 4
Check "Dynamio running again" (@(DynamioFrom) -contains $exe)

Write-Host "3. uninstall"
$p = Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru -Wait
Start-Sleep 2
Check "uninstaller exit code 0" ($p.ExitCode -eq 0)
Check "Dynamio stopped" (@(DynamioFrom).Count -eq 0)
Check "taskbar given back" (Taskbar)
Check "exe removed" (-not (Test-Path $exe))
Check "startup entry removed" ($null -eq (Get-ItemProperty $run -ErrorAction SilentlyContinue).Dynamio)
Check "start menu shortcut removed" (-not (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Dynamio.lnk"))
Check "settings kept" (Test-Path "$env:APPDATA\Dynamio\config.toml")

if ($Keep) {
    Write-Host "4. install again and launch"
    Check "setup exit code 0" ((Install) -eq 0)
    Start-Process $exe; Start-Sleep 3
    Check "Dynamio running from the install" (@(DynamioFrom) -contains $exe)
}
if ($fails) { Write-Host "$fails check(s) failed" -ForegroundColor Red; exit 1 } else { Write-Host "all checks passed" -ForegroundColor Green }
