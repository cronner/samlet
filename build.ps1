# Bygger samlet.exe (target\release\samlet.exe) eller kører en anden cargo-kommando.
#   .\build.ps1                 byg release
#   .\build.ps1 test            kør alle tests
#   .\build.ps1 check           typecheck
#   .\build.ps1 build -Debug    byg debug
param([string]$Command = "build", [switch]$Debug)
$ErrorActionPreference = "Stop"
& "$PSScriptRoot\scripts\vendor.ps1"
$cargoArgs = @($Command)
if ($Command -eq "build" -and -not $Debug) { $cargoArgs += "--release" }
if ($Command -eq "test" -or $Command -eq "check") { $cargoArgs += "--workspace" }
& "$PSScriptRoot\scripts\cargo.ps1" @cargoArgs
exit $LASTEXITCODE
