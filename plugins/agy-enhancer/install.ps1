[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [switch]$Build,
    [switch]$Global,
    [switch]$SetupHelpers,
    [ValidatePattern('^\d+(?:\.\d+)?(?:[KkMm%])?$')]
    [string]$AutoCompactOverride = '280K',
    [switch]$SkipAutoCompactEnv
)

$ErrorActionPreference = 'Stop'

$pluginRoot = $PSScriptRoot
$releaseExe = Join-Path $pluginRoot 'target\release\agy-enhancer.exe'
$binDir = Join-Path $pluginRoot 'bin'
$localBinExe = Join-Path $binDir 'agy-enhancer.exe'

# 1. 編譯 (若指定 -Build 或 release 執行檔不存在)
if ($Build -or (-not (Test-Path -LiteralPath $releaseExe -PathType Leaf))) {
    Write-Host "[Build] Compiling agy-enhancer in release mode..." -ForegroundColor Cyan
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

# 2. 部署至本機 bin/
if (-not (Test-Path -LiteralPath $binDir)) {
    New-Item -ItemType Directory -Path $binDir -Force | Out-Null
}

if ($PSCmdlet.ShouldProcess($localBinExe, 'Copy compiled binary to local bin')) {
    Copy-Item -LiteralPath $releaseExe -Destination $localBinExe -Force
    Write-Host "[Local] Deployed binary to $localBinExe" -ForegroundColor Green
}

# 3. 若指定 -Global，則同步至全域外掛目錄 (~/.gemini/config/plugins/agy-enhancer)
if ($Global) {
    $globalPluginDir = Join-Path $env:USERPROFILE '.gemini\config\plugins\agy-enhancer'
    $globalBinDir = Join-Path $globalPluginDir 'bin'
    $globalBinExe = Join-Path $globalBinDir 'agy-enhancer.exe'
    $globalRulesDir = Join-Path $globalPluginDir 'rules'
    $globalSkillsDir = Join-Path $globalPluginDir 'skills'

    if ($PSCmdlet.ShouldProcess($globalPluginDir, 'Install plugin globally')) {
        if (-not (Test-Path -LiteralPath $globalBinDir)) {
            New-Item -ItemType Directory -Path $globalBinDir -Force | Out-Null
        }
        Copy-Item -LiteralPath $localBinExe -Destination $globalBinExe -Force
        Copy-Item -LiteralPath (Join-Path $pluginRoot 'plugin.json') -Destination (Join-Path $globalPluginDir 'plugin.json') -Force
        Copy-Item -LiteralPath (Join-Path $pluginRoot 'hooks.json') -Destination (Join-Path $globalPluginDir 'hooks.json') -Force

        $rulesSrc = Join-Path $pluginRoot 'rules'
        if (Test-Path -LiteralPath $rulesSrc) {
            if (-not (Test-Path -LiteralPath $globalRulesDir)) {
                New-Item -ItemType Directory -Path $globalRulesDir -Force | Out-Null
            }
            Copy-Item -Path (Join-Path $rulesSrc '*') -Destination $globalRulesDir -Recurse -Force
            $syncedRules = (Get-ChildItem -LiteralPath $rulesSrc -File | Sort-Object Name | Select-Object -ExpandProperty BaseName) -join ', '
            Write-Host "[Global] Synchronized rules ($syncedRules) to: $globalRulesDir" -ForegroundColor Cyan
        }

        $skillsSrc = Join-Path $pluginRoot 'skills'
        if (Test-Path -LiteralPath $skillsSrc) {
            if (-not (Test-Path -LiteralPath $globalSkillsDir)) {
                New-Item -ItemType Directory -Path $globalSkillsDir -Force | Out-Null
            }
            Copy-Item -Path (Join-Path $skillsSrc '*') -Destination $globalSkillsDir -Recurse -Force
            $syncedSkills = (Get-ChildItem -LiteralPath $skillsSrc -Directory | Sort-Object Name | Select-Object -ExpandProperty Name) -join ', '
            Write-Host "[Global] Synchronized skills ($syncedSkills) to: $globalSkillsDir" -ForegroundColor Cyan
        }

        $srcConfig = Join-Path $pluginRoot 'config.json'
        $globalConfig = Join-Path $globalPluginDir 'config.json'
        if (-not (Test-Path -LiteralPath $globalConfig)) {
            Copy-Item -LiteralPath $srcConfig -Destination $globalConfig -Force
        }
        elseif (Test-Path -LiteralPath $srcConfig) {
            try {
                $srcObj = Get-Content -LiteralPath $srcConfig -Raw -Encoding UTF8 | ConvertFrom-Json
                $dstObj = Get-Content -LiteralPath $globalConfig -Raw -Encoding UTF8 | ConvertFrom-Json
                $configChanged = $false

                # Merge newly introduced top-level config sections without overwriting existing user overrides
                $addedSections = @()
                foreach ($prop in $srcObj.PSObject.Properties) {
                    if ($prop.Name -eq 'model_profiles') { continue }
                    if ($null -eq $dstObj.PSObject.Properties[$prop.Name]) {
                        $dstObj | Add-Member -NotePropertyName $prop.Name -NotePropertyValue $prop.Value -Force
                        $addedSections += $prop.Name
                        $configChanged = $true
                    }
                }
                if ($addedSections.Count -gt 0) {
                    Write-Host "[Global] Added new config sections ($($addedSections -join ', ')) into existing config: $globalConfig" -ForegroundColor Cyan
                }
                $srcProfiles = @()
                if ($null -ne $srcObj.PSObject.Properties['model_profiles'] -and $null -ne $srcObj.model_profiles) {
                    $srcProfiles = @($srcObj.model_profiles)
                }
                if ($srcProfiles.Count -gt 0) {
                    $dstProfiles = @()
                    if ($null -ne $dstObj.PSObject.Properties['model_profiles'] -and $null -ne $dstObj.model_profiles) {
                        $dstProfiles = @($dstObj.model_profiles)
                    }
                    $existingByPattern = @{}
                    foreach ($p in $dstProfiles) {
                        if ($p.match_pattern) {
                            $existingByPattern[$p.match_pattern.ToString().Trim().ToLowerInvariant()] = $p
                        }
                    }
                    $mergedProfiles = @()
                    $added = @()
                    $handled = @{}
                    foreach ($sp in $srcProfiles) {
                        $key = $sp.match_pattern.ToString().Trim().ToLowerInvariant()
                        $handled[$key] = $true
                        if ($existingByPattern.ContainsKey($key)) {
                            $mergedProfiles += $existingByPattern[$key]
                        }
                        else {
                            $mergedProfiles += $sp
                            $added += $sp.match_pattern.ToString()
                        }
                    }
                    foreach ($dp in $dstProfiles) {
                        $key = if ($dp.match_pattern) { $dp.match_pattern.ToString().Trim().ToLowerInvariant() } else { '' }
                        if (-not $handled.ContainsKey($key)) {
                            $mergedProfiles += $dp
                        }
                    }
                    if ($added.Count -gt 0) {
                        $dstObj | Add-Member -NotePropertyName 'model_profiles' -NotePropertyValue $mergedProfiles -Force
                        $configChanged = $true
                        Write-Host "[Global] Merged new model_profiles ($($added -join ', ')) into existing config: $globalConfig" -ForegroundColor Cyan
                    }
                }
                if ($configChanged) {
                    $dstObj | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $globalConfig -Encoding UTF8
                }
            }
            catch {
                Write-Warning "[Global] Could not inspect/merge existing config.json ($globalConfig): $_"
            }
        }
        Write-Host "[Global] Successfully deployed plugin globally to: $globalPluginDir" -ForegroundColor Green
    }

    # 3b. 非破壞式設定 AGY_CLI_AUTO_COMPACT_OVERRIDE（對齊 AAEP model_profiles 水位）
    if (-not $SkipAutoCompactEnv) {
        $envVarName = 'AGY_CLI_AUTO_COMPACT_OVERRIDE'
        $existingAutoCompact = [Environment]::GetEnvironmentVariable($envVarName, 'User')
        $explicitOverride = $PSBoundParameters.ContainsKey('AutoCompactOverride')

        if ($explicitOverride -or [string]::IsNullOrWhiteSpace($existingAutoCompact)) {
            $targetValue = $AutoCompactOverride.Trim()
            if ($PSCmdlet.ShouldProcess("User env:$envVarName", "Set $envVarName=$targetValue")) {
                [Environment]::SetEnvironmentVariable($envVarName, $targetValue, 'User')
                if ($explicitOverride) {
                    Write-Host "[Global] Set $envVarName=$targetValue (User env; restart terminal/agy to apply)" -ForegroundColor Cyan
                }
                else {
                    Write-Host "[Global] Set default $envVarName=$targetValue (User env; restart terminal/agy to apply)" -ForegroundColor Cyan
                }
            }
        }
        else {
            Write-Host "[Global] Preserving existing $envVarName=$existingAutoCompact (pass -AutoCompactOverride <val> to change)" -ForegroundColor DarkGray
        }
    }
}

# 4. 協助安裝 AgentHelpers 模組 (PowerShell CLI 工具鏈)
if ($Global -or $SetupHelpers) {
    $workspaceRoot = Split-Path -Parent (Split-Path -Parent $pluginRoot)
    $moduleInstaller = Join-Path $workspaceRoot 'profile\install-module.ps1'
    if (Test-Path -LiteralPath $moduleInstaller) {
        Write-Host "[Helpers] Bootstrapping AgentHelpers PowerShell module..." -ForegroundColor Cyan
        pwsh -NoProfile -ExecutionPolicy Bypass -File $moduleInstaller -Copy
    }
}

Write-Host "agy-enhancer suite is ready!" -ForegroundColor Green
