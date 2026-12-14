#!/usr/bin/env pwsh
# Build Keybred from the workspace root.
param(
    [Parameter(Position = 0)]
    [ValidateSet(
        "build", "build-only", "test", "clippy", "coverage", "validate",
        "clean", "help"
    )]
    [string]$Command = "build",
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
if ($Help -or $Command -eq "help") {
    Write-Host @"
Usage: ./build.ps1 [command]

  build       Validate, then build the release binary (default)
  build-only  Build the release binary
  test        Run workspace tests through xtask
  clippy      Lint the workspace and tooling feature combinations
  coverage    Check coverage through xtask
  validate    Run every quality gate
  clean       Remove Cargo build artifacts
  help        Show this help
"@
    exit 0
}

switch ($Command) {
    "build" {
        & cargo xtask validate
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        & cargo build --release -p keybred
    }
    "build-only" { & cargo build --release -p keybred }
    "test"       { & cargo xtask test }
    "clippy"     { & cargo xtask clippy }
    "coverage"   { & cargo xtask coverage }
    "validate"   { & cargo xtask validate }
    "clean"      { & cargo clean }
}
exit $LASTEXITCODE
