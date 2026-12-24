# What to run before each commit: the formatting check, the linter and the tests. CI runs the same.
#   scripts/check.ps1                            everything
#   scripts/check.ps1 -Package earlybird-core    one crate, while working on it
param([string]$Package)

Set-Location (Split-Path $PSScriptRoot)
$what = if ($Package) { @('-p', $Package) } else { @('--workspace') }

function Step($name, $arguments) {
    Write-Host "== $name" -ForegroundColor Cyan
    & cargo @arguments
    if ($LASTEXITCODE -ne 0) {
        Write-Host "$name failed" -ForegroundColor Red
        exit 1
    }
}

$format = if ($Package) { $what } else { @('--all') }
Step 'Formatting' (@('fmt') + $format + @('--check'))
Step 'Clippy' (@('clippy') + $what + @('--all-targets', '--locked', '--', '-D', 'warnings'))
Step 'Tests' (@('test') + $what + @('--locked', '--no-fail-fast'))
Write-Host 'All good' -ForegroundColor Green
