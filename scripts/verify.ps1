[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('fast', 'scope', 'full', 'smoke')]
    [string]$Mode,

    [string]$Target = ''
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    Import-Module (Join-Path $repoRoot 'profile\AgentHelpers.psd1') -Force

    function Invoke-Step {
        param([string]$Label, [scriptblock]$Action)
        verifyj $Label $Action
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
    }

    function Test-PowerShellSyntax {
        $files = @(
            'profile/AgentHelpers.ps1',
            'profile/AgentHelpers.psm1',
            'profile/install-module.ps1',
            'plugins/agy-enhancer/install.ps1',
            'plugins/agy-handoff/install.ps1',
            'scripts/verify.ps1'
        )
        foreach ($f in $files) {
            $errs = $null
            [System.Management.Automation.Language.Parser]::ParseFile(
                (Resolve-Path $f).Path,
                [ref]$null,
                [ref]$errs
            ) | Out-Null
            if ($errs -and $errs.Count -gt 0) {
                Write-Output "Syntax error in $f"
                Write-Output ($errs | Out-String)
                exit 1
            }
        }
    }

    function Test-JsonManifests {
        $files = @(
            'plugins/agy-enhancer/plugin.json',
            'plugins/agy-enhancer/hooks.json',
            'plugins/agy-enhancer/config.json'
        )
        foreach ($j in $files) {
            Get-Content -LiteralPath $j -Raw -Encoding UTF8 | ConvertFrom-Json | Out-Null
        }
    }

    $enhancerManifest = 'plugins/agy-enhancer/Cargo.toml'
    $handoffManifest = 'plugins/agy-handoff/Cargo.toml'

    switch ($Mode) {
        'fast' {
            verifyj 'enhancer-clippy' cargo clippy --manifest-path $enhancerManifest --all-targets
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            verifyj 'enhancer-tests' cargo test --manifest-path $enhancerManifest -q
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            verifyj 'handoff-clippy' cargo clippy --manifest-path $handoffManifest --all-targets
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            verifyj 'handoff-tests' cargo test --manifest-path $handoffManifest -q
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            Invoke-Step 'pwsh-syntax' { Test-PowerShellSyntax }
        }
        'scope' {
            if ([string]::IsNullOrWhiteSpace($Target)) {
                Write-Output 'Usage: task verify:scope -- <test_filter>'
                exit 2
            }
            verifyj "scope:$Target" cargo test --manifest-path $enhancerManifest -q $Target
            exit $LASTEXITCODE
        }
        'full' {
            Invoke-Step 'enhancer-clippy-strict' {
                cargo clippy --manifest-path $enhancerManifest --all-targets -- -D warnings
            }

            verifyj 'enhancer-tests' cargo test --manifest-path $enhancerManifest -q
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            Invoke-Step 'handoff-clippy-strict' {
                cargo clippy --manifest-path $handoffManifest --all-targets -- -D warnings
            }

            verifyj 'handoff-tests' cargo test --manifest-path $handoffManifest -q
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            Invoke-Step 'json-manifests' { Test-JsonManifests }
            Invoke-Step 'pwsh-syntax' { Test-PowerShellSyntax }
        }
        'smoke' {
            $exe = Join-Path $repoRoot 'plugins\agy-enhancer\bin\agy-enhancer.exe'
            if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
                Write-Output "Binary not found: $exe (run plugins/agy-enhancer/install.ps1 -Build)"
                exit 1
            }

            $tempTelemetry = Join-Path ([System.IO.Path]::GetTempPath()) "agy-enhancer-smoke-$PID.jsonl"
            $prevTelemetryEnv = $env:AGY_ENHANCER_TELEMETRY_PATH
            $env:AGY_ENHANCER_TELEMETRY_PATH = $tempTelemetry
            try {
                verifyj 'smoke-enhancer-cli' $exe --help
                if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

                Invoke-Step 'smoke-session-start' {
                    $payload = [PSCustomObject]@{
                        hookEventName  = 'SessionStart'
                        workspacePaths = @($repoRoot)
                    } | ConvertTo-Json -Compress
                    $out = $payload | & $exe --session-start
                    if ($LASTEXITCODE -ne 0) { Write-Output $out; exit 1 }
                    $parsed = $out | ConvertFrom-Json
                    if ($null -eq $parsed.injectSteps) { Write-Output "Invalid SessionStart JSON: $out"; exit 1 }
                }

                Invoke-Step 'smoke-anti-bypass' {
                    $payload = [PSCustomObject]@{
                        hookEventName  = 'PreToolUse'
                        workspacePaths = @($repoRoot)
                        toolCall       = [PSCustomObject]@{
                            name = 'run_command'
                            args = [PSCustomObject]@{
                                CommandLine = 'git commit --no-verify -m "bypass"'
                            }
                        }
                    } | ConvertTo-Json -Depth 5 -Compress
                    $out = $payload | & $exe --pre-command
                    if ($LASTEXITCODE -ne 0) { Write-Output $out; exit 1 }
                    $parsed = $out | ConvertFrom-Json
                    if ($parsed.decision -ne 'deny') { Write-Output "Expected deny for --no-verify, got: $out"; exit 1 }
                }

                Invoke-Step 'smoke-safety-guard' {
                    $denyPayload = [PSCustomObject]@{
                        hookEventName  = 'PreToolUse'
                        workspacePaths = @($repoRoot)
                        toolCall       = [PSCustomObject]@{
                            name = 'run_command'
                            args = [PSCustomObject]@{
                                CommandLine = 'git add .env'
                            }
                        }
                    } | ConvertTo-Json -Depth 5 -Compress
                    $denyOut = $denyPayload | & $exe --pre-command
                    if ($LASTEXITCODE -ne 0) { Write-Output $denyOut; exit 1 }
                    if (($denyOut | ConvertFrom-Json).decision -ne 'deny') {
                        Write-Output "Expected deny for git add .env, got: $denyOut"; exit 1
                    }

                    $askPayload = [PSCustomObject]@{
                        hookEventName  = 'PreToolUse'
                        workspacePaths = @($repoRoot)
                        toolCall       = [PSCustomObject]@{
                            name = 'run_command'
                            args = [PSCustomObject]@{
                                CommandLine = 'git reset --hard HEAD'
                            }
                        }
                    } | ConvertTo-Json -Depth 5 -Compress
                    $askOut = $askPayload | & $exe --pre-command
                    if ($LASTEXITCODE -ne 0) { Write-Output $askOut; exit 1 }
                    if (($askOut | ConvertFrom-Json).decision -ne 'ask') {
                        Write-Output "Expected ask for git reset --hard, got: $askOut"; exit 1
                    }
                }

                Invoke-Step 'smoke-telemetry-stats' {
                    $statsJson = & $exe --stats 7 --json
                    if ($LASTEXITCODE -ne 0) { Write-Output $statsJson; exit 1 }
                    $parsed = $statsJson | ConvertFrom-Json
                    if ($parsed.total_events -lt 3) {
                        Write-Output "Expected >=3 recorded smoke telemetry events, got: $statsJson"; exit 1
                    }
                }
            }
            finally {
                if ($null -eq $prevTelemetryEnv) {
                    Remove-Item Env:AGY_ENHANCER_TELEMETRY_PATH -ErrorAction SilentlyContinue
                }
                else {
                    $env:AGY_ENHANCER_TELEMETRY_PATH = $prevTelemetryEnv
                }
                Remove-Item -LiteralPath $tempTelemetry -Force -ErrorAction SilentlyContinue
            }
        }
    }
}
finally {
    Pop-Location
}
