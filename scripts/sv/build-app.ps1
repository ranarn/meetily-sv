# Builds the Tauri app (no bundle) inside a vcvars64 environment with Ninja (target dir: see build-env.ps1).
# Usage: pwsh scripts/sv/build-app.ps1   (run scripts/sv/build-llama-helper.ps1 first)
# Output: <repo>\target\release\meetily.exe

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\build-env.ps1"
Copy-LlamaHelper

$code = Invoke-ForkBuild "$Root\frontend" "pnpm tauri build --no-bundle --config `"$PSScriptRoot\tauri.fork.conf.json`" -- --features vulkan"
Write-Output "STATUS app-build exit=$code"
exit $code
