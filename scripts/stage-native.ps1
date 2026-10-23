# Stages the seven DLLs the installer bundles into src-tauri/native
# ("Native DLLs" in the README):
#   - sherpa-onnx and ONNX Runtime, which the sherpa-onnx-sys crate downloads
#     while it builds and copies next to the build output in target/<profile>;
#   - the Visual C++ runtime, from the Visual C++ Redistributable in System32.
#
#   powershell -ExecutionPolicy Bypass -File scripts/stage-native.ps1
#
# Needs cargo on PATH. Stops with an error naming any DLL it can't find.

param(
  [string]$BuildProfile = "debug",
  [string]$Destination = (Join-Path $PSScriptRoot "..\src-tauri\native")
)

$ErrorActionPreference = "Stop"
$srcTauri = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\src-tauri"))

Write-Host "Building sherpa-onnx-sys ($BuildProfile) to fetch the sherpa-onnx and ONNX Runtime DLLs..."
$cargoArgs = @("build", "-p", "sherpa-onnx-sys")
if ($BuildProfile -eq "release") { $cargoArgs += "--release" }
Push-Location $srcTauri
try {
  & cargo @cargoArgs
  if ($LASTEXITCODE -ne 0) { throw "cargo build -p sherpa-onnx-sys failed (exit code $LASTEXITCODE)." }
} finally {
  Pop-Location
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $srcTauri "target" }
$buildDir = Join-Path $targetDir $BuildProfile
$system32 = Join-Path $env:SystemRoot "System32"

# A restored build cache (CI) counts sherpa-onnx-sys as built, so its build
# script doesn't run and the DLLs it copies aren't there. Clean just that
# package and build it again.
if (-not (Test-Path (Join-Path $buildDir "sherpa-onnx-c-api.dll"))) {
  Write-Host "The DLLs aren't in $buildDir yet; rebuilding sherpa-onnx-sys..."
  $cleanArgs = @("clean", "-p", "sherpa-onnx-sys")
  if ($BuildProfile -eq "release") { $cleanArgs += "--release" }
  Push-Location $srcTauri
  try {
    & cargo @cleanArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo clean -p sherpa-onnx-sys failed (exit code $LASTEXITCODE)." }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build -p sherpa-onnx-sys failed (exit code $LASTEXITCODE)." }
  } finally {
    Pop-Location
  }
}

$files = @(
  @{ Name = "onnxruntime.dll"; From = $buildDir },
  @{ Name = "onnxruntime_providers_shared.dll"; From = $buildDir },
  @{ Name = "sherpa-onnx-c-api.dll"; From = $buildDir },
  @{ Name = "sherpa-onnx-cxx-api.dll"; From = $buildDir },
  @{ Name = "msvcp140.dll"; From = $system32 },
  @{ Name = "vcruntime140.dll"; From = $system32 },
  @{ Name = "vcruntime140_1.dll"; From = $system32 }
)

$missing = @($files | Where-Object { -not (Test-Path (Join-Path $_.From $_.Name)) } | ForEach-Object { Join-Path $_.From $_.Name })
if ($missing.Count -gt 0) {
  throw ("These DLLs weren't found:`n  " + ($missing -join "`n  ") +
    "`nThe first four come from building sherpa-onnx-sys; the Visual C++ ones need the Visual C++ Redistributable 2015-2022 (x64).")
}

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
foreach ($f in $files) {
  Copy-Item -LiteralPath (Join-Path $f.From $f.Name) -Destination $Destination -Force
  Write-Host "  $($f.Name)  <-  $($f.From)"
}
Write-Host "Staged $($files.Count) DLLs in $((Resolve-Path $Destination).Path)."
