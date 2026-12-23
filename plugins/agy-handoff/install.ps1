[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [switch]$Build,
    [switch]$SkipGlobal
)

$ErrorActionPreference = 'Stop'

$pluginRoot = $PSScriptRoot
$releaseExe = Join-Path $pluginRoot 'target\release\agy-handoff.exe'

# 1. Build release binary when -Build is specified or binary is missing
if ($Build -or (-not (Test-Path -LiteralPath $releaseExe -PathType Leaf))) {
    Write-Host '[Build] Compiling agy-handoff in release mode...' -ForegroundColor Cyan
    Push-Location $pluginRoot
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "Cargo build failed with exit code $LASTEXITCODE"
        }
    }
    finally {
        Pop-Location
    }
}

if (-not (Test-Path -LiteralPath $releaseExe -PathType Leaf)) {
    throw "Compiled binary not found: $releaseExe"
}

if (-not $SkipGlobal) {
    $appDataDir = if (-not [string]::IsNullOrWhiteSpace($env:ANTIGRAVITY_APP_DATA_DIR)) {
        $env:ANTIGRAVITY_APP_DATA_DIR
    }
    else {
        Join-Path $env:USERPROFILE '.gemini\antigravity-cli'
    }

    $binDir = Join-Path $appDataDir 'bin'
    $handoffExe = Join-Path $binDir 'handoff.exe'
    $agyHandoffExe = Join-Path $binDir 'agy-handoff.exe'

    if ($PSCmdlet.ShouldProcess($binDir, 'Deploy handoff.exe and agy-handoff.exe')) {
        if (-not (Test-Path -LiteralPath $binDir)) {
            New-Item -ItemType Directory -Path $binDir -Force | Out-Null
        }
        Copy-Item -LiteralPath $releaseExe -Destination $handoffExe -Force
        Copy-Item -LiteralPath $releaseExe -Destination $agyHandoffExe -Force
        Write-Host "[Global] Deployed binaries to: $binDir" -ForegroundColor Green
    }

    $globalPluginDir = Join-Path $env:USERPROFILE '.gemini\config\plugins\agy-handoff'
    $globalSkillsDir = Join-Path $globalPluginDir 'skills'

    if ($PSCmdlet.ShouldProcess($globalPluginDir, 'Sync plugin manifest/skills and prune stale artifacts')) {
        if (-not (Test-Path -LiteralPath $globalPluginDir)) {
            New-Item -ItemType Directory -Path $globalPluginDir -Force | Out-Null
        }

        Copy-Item -LiteralPath (Join-Path $pluginRoot 'plugin.json') -Destination (Join-Path $globalPluginDir 'plugin.json') -Force

        $skillsSrc = Join-Path $pluginRoot 'skills'
        if (Test-Path -LiteralPath $skillsSrc) {
            if (-not (Test-Path -LiteralPath $globalSkillsDir)) {
                New-Item -ItemType Directory -Path $globalSkillsDir -Force | Out-Null
            }
            Copy-Item -Path (Join-Path $skillsSrc '*') -Destination $globalSkillsDir -Recurse -Force
        }

        $workflowsSrc = Join-Path $pluginRoot 'workflows'
        $globalWorkflowsDir = Join-Path $globalPluginDir 'workflows'
        if (Test-Path -LiteralPath $workflowsSrc) {
            if (-not (Test-Path -LiteralPath $globalWorkflowsDir)) {
                New-Item -ItemType Directory -Path $globalWorkflowsDir -Force | Out-Null
            }
            Copy-Item -Path (Join-Path $workflowsSrc '*') -Destination $globalWorkflowsDir -Recurse -Force
        }

        # Prune stale source/build artifacts that do not belong in the deployed plugin directory
        foreach ($stale in @('Cargo.toml', 'Cargo.lock', '.gitignore', 'src', 'target')) {
            $stalePath = Join-Path $globalPluginDir $stale
            if (Test-Path -LiteralPath $stalePath) {
                Remove-Item -LiteralPath $stalePath -Recurse -Force
                Write-Host "[Cleanup] Removed stale artifact: $stalePath" -ForegroundColor Yellow
            }
        }

        Write-Host "[Global] Synced plugin cleanly to: $globalPluginDir" -ForegroundColor Green
    }
}

Write-Host 'agy-handoff is ready!' -ForegroundColor Green
