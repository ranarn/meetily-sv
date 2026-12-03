# Builds the Windows NSIS installer of the fork (Vulkan), release profile, no updater artifacts.
# Prerequisites: scripts/sv/build-llama-helper.ps1 has been run (sidecar in <repo>\target\release); the app is closed.
# Fork overrides (scripts/sv/tauri.fork.conf.json): NSIS only, no updater artifacts (we have no upstream signing key),
# and the updater endpoint points at this fork instead of upstream's releases, so upstream can never replace the fork build.
# Output: <repo>\target\release\bundle\nsis\*.exe

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\build-env.ps1"
$conf = Join-Path $PSScriptRoot 'tauri.fork.conf.json'

$busy = Get-Process meetily, llama-helper, ffmpeg -ErrorAction SilentlyContinue
if ($busy) { Write-Output "STATUS release blocked: close the app first ($($busy.ProcessName -join ', '))"; exit 2 }

Copy-LlamaHelper
$code = Invoke-ForkBuild "$Root\frontend" "pnpm tauri build --config `"$conf`" -- --features vulkan"
Write-Output "STATUS release-build exit=$code"
if ($code -eq 0) { Get-ChildItem "$TargetDir\release\bundle" -Recurse -Include *.exe, *.msi | Select-Object FullName, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } } | Format-Table -AutoSize | Out-String -Width 200 }
exit $code
