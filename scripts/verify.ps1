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

    switch ($Mode) {
        'fast' {
            verifyj 'enhancer-clippy' cargo clippy --manifest-path $enhancerManifest --all-targets
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            verifyj 'enhancer-tests' cargo test --manifest-path $enhancerManifest -q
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

            Invoke-Step 'json-manifests' { Test-JsonManifests }
            Invoke-Step 'pwsh-syntax' { Test-PowerShellSyntax }
        }
        'smoke' {
            $exe = Join-Path $repoRoot 'plugins\agy-enhancer\bin\agy-enhancer.exe'
            if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
                Write-Output "Binary not found: $exe (run plugins/agy-enhancer/install.ps1 -Build)"
                exit 1
            }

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
        }
    }
}
finally {
    Pop-Location
}
