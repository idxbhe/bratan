#requires -Version 5.1
# Local debug suites. Keep the plain workspace command in CI and release builds.
param(
    [ValidateSet('Quick', 'Tabs', 'Settings', 'Paste', 'Functional', 'Performance', 'Full')]
    [string]$Suite = 'Quick'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$jobs = [Math]::Max(1, [int][Math]::Floor([Environment]::ProcessorCount / 2))
if ($env:CARGO_BUILD_JOBS -match '^[1-9]\d*$') {
    $jobs = [Math]::Min($jobs, [int]$env:CARGO_BUILD_JOBS)
}

function Invoke-BratanTests([string[]]$Targets = @(), [string[]]$Filters = @()) {
    # Select targets within the workspace so feature resolution matches Full.
    $selection = foreach ($target in $Targets) { '--test'; $target }
    & cargo test --locked --workspace --jobs $jobs --no-fail-fast @selection -- --test-threads=1 @Filters
    if ($LASTEXITCODE) { throw "Cargo failed for $Suite ($LASTEXITCODE)" }
}

$tabs = @('chrome', 'view', 'motion', 'new_tab_menu')
$timing = @(
    'ui_thread_never_holds_pane_output'
    'input_not_starved_by_flood'
    'search_keeps_input_fast_while_flooding'
    'remote_input_round_trip_is_fast'
)

Push-Location -LiteralPath $root
try {
    $tmp = [IO.Directory]::CreateDirectory((Join-Path $root '.temp')).FullName
    $oldTemp = $env:TEMP, $env:TMP, $env:TMPDIR
    try {
        $env:TEMP = $env:TMP = $env:TMPDIR = $tmp
        switch ($Suite) {
            Quick { Invoke-BratanTests ($tabs + 'settings' + 'paste') }
            Tabs { Invoke-BratanTests ($tabs + 'model') }
            Settings { Invoke-BratanTests -Targets 'settings','view','edit','parse' }
            Paste {
                Invoke-BratanTests -Targets 'paste'
                Invoke-BratanTests -Targets 'pane' -Filters 'paste'
            }
            Functional {
                $skip = foreach ($name in $timing) { '--skip'; $name }
                Invoke-BratanTests -Filters $skip
            }
            Performance {
                Invoke-BratanTests -Targets 'latency','pane','session' -Filters (@('--exact', '--nocapture') + $timing)
            }
            Full { Invoke-BratanTests }
        }
    } finally {
        $env:TEMP, $env:TMP, $env:TMPDIR = $oldTemp
    }
} finally {
    Pop-Location
}
