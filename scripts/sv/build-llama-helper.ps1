# Builds the llama-helper sidecar inside a vcvars64 environment with the Ninja generator (target dir: see build-env.ps1).
# Usage: pwsh scripts/sv/build-llama-helper.ps1 [-Features vulkan|none]
param([string]$Features = 'vulkan')

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\build-env.ps1"
$featureArg = if ($Features -eq 'none') { '' } else { "--features $Features" }

$code = Invoke-ForkBuild $Root "cargo build --release -p llama-helper $featureArg"
Write-Output "STATUS llama-helper features=$Features exit=$code"
exit $code
