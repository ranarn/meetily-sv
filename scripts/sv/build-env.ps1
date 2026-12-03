# Shared build environment for the fork's Windows build scripts. Dot-source it: . "$PSScriptRoot\build-env.ps1"
# The Cargo target dir lives inside the repo (<repo>\target, gitignored) but cargo/CMake reach it through a
# subst drive letter: nested CMake try-compile paths in llama-cpp-sys-2 hit MAX_PATH (260) with a long target path.
# The letter is fixed (not "first free") because Cargo's cache is keyed on paths; a new letter would rebuild everything.

$Root = (Resolve-Path "$PSScriptRoot\..\..").Path
$TargetDir = Join-Path $Root 'target'
$Vcvars = 'C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat'
$BuildDrive = if ($env:MEETILY_BUILD_DRIVE) { $env:MEETILY_BUILD_DRIVE } else { 'W:' }

# Runs $Command in cmd inside vcvars64 with Ninja and the short target dir; returns the exit code.
function Invoke-ForkBuild([string]$WorkDir, [string]$Command) {
    New-Item -ItemType Directory -Force $TargetDir | Out-Null
    # Cargo >= 1.100 uses the build-unit layout (build\<pkg>\<hash>\out). ort-sys 2.0.0-rc.10 finds the target dir
    # as OUT_DIR.ancestors().nth(3), which now lands in release\build, and panics copying DirectML.dll into the
    # missing build\examples and build\deps. Pre-creating them lets it finish; the app ships onnxruntime from
    # frontend\src-tauri\binaries\onnxruntime, not from this copy. Drop this once upstream moves past ort rc.10.
    foreach ($d in 'examples', 'deps') { New-Item -ItemType Directory -Force (Join-Path $TargetDir "release\build\$d") | Out-Null }
    $mapped = (subst) | Where-Object { $_ -like "${BuildDrive}\*" }
    $ownMapping = $mapped -and ($mapped -replace '^.*=> ', '') -eq $TargetDir
    if ($mapped -and -not $ownMapping) { throw "$BuildDrive is already subst'ed elsewhere: $mapped (set MEETILY_BUILD_DRIVE)" }
    if (-not $mapped) {
        if (Test-Path "$BuildDrive\") { throw "$BuildDrive is in use (set MEETILY_BUILD_DRIVE to a free letter)" }
        subst $BuildDrive $TargetDir
        if ($LASTEXITCODE) { throw "subst $BuildDrive failed" }
    }
    try {
        $cmd = "`"$Vcvars`" >nul && set `"CARGO_TARGET_DIR=$BuildDrive\`" && set `"CMAKE_GENERATOR=Ninja`" && set `"LIBCLANG_PATH=C:\Program Files\LLVM\bin`" && cd /d `"$WorkDir`" && $Command"
        cmd /c $cmd | Out-Host
        return $LASTEXITCODE
    } finally {
        subst $BuildDrive /d | Out-Null
    }
}

# Stages the llama-helper sidecar where tauri expects it.
function Copy-LlamaHelper {
    $binDir = Join-Path $Root 'frontend\src-tauri\binaries'
    New-Item -ItemType Directory -Force $binDir | Out-Null
    Copy-Item "$TargetDir\release\llama-helper.exe" "$binDir\llama-helper-x86_64-pc-windows-msvc.exe" -Force
}
