# Run in the workspace root with the previous Debug CLI (5f3538e).
param([Parameter(Mandatory)][string]$LegacyCli)
$ErrorActionPreference='Stop'
$before=@($env:VRMETRICS_TEST_ID,$env:VRMETRICS_OLD_CLI,$env:VRMETRICS_NEW_CLI)
try {
    $env:VRMETRICS_TEST_ID=[string]$PID
    $env:VRMETRICS_OLD_CLI=(Resolve-Path -LiteralPath $LegacyCli).Path
    cargo build --locked --target-dir target/upgrade-check -p vrmetrics-cli
    if ($LASTEXITCODE) {throw 'CLI build failed'}
    $env:VRMETRICS_NEW_CLI=(Resolve-Path target/upgrade-check/debug/vrmetrics-cli.exe).Path
    $version=(cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages | Where-Object name -eq 'vrmetrics-desktop' | Select-Object -ExpandProperty version
    & $env:VRMETRICS_NEW_CLI --check-compatibility $version steamvr_present
    if ($LASTEXITCODE) {throw 'Wrong CLI build'}
    cargo test -p vrmetrics-desktop -- --ignored --exact control::tests::upgrade_from_previous_collector --nocapture
    if ($LASTEXITCODE) {throw 'Upgrade failed'}
} finally {
    $env:VRMETRICS_TEST_ID,$env:VRMETRICS_OLD_CLI,$env:VRMETRICS_NEW_CLI=$before
}