# =====================================================================
# 🤖 AGENT-NATIVE HIGH-DENSITY CLI HELPERS (V3 - Lean & Hardened)
# =====================================================================
# 本腳本提供專為 AI Agent 設計的低 Token、無重複功能 PowerShell 輔助函數。
# 可直接 dot-source: . ./profile/AgentHelpers.ps1
# 或由系統 PowerShell Profile ($PROFILE) 自動載入。
# =====================================================================

# 1. 結構大綱提取 (副檔名感知之多語言結構、類別、函式與標題索引)
function outline {
    param([Parameter(Mandatory=$true, ValueFromPipeline=$true)][string]$File)
    
    $resolved = (Resolve-Path -LiteralPath $File -ErrorAction Stop).Path
    $ext = [System.IO.Path]::GetExtension($resolved).ToLowerInvariant()

    $caseInsensitive = $false
    $p = switch ($ext) {
        # 1. Markdown / 文件綱要 (提取標題 #, ##, ###, ####)
        { $_ -in '.md', '.markdown', '.mdown', '.mkd' } {
            '^\s*#{1,4}\s+'
        }
        # 2. TypeScript / JavaScript / JSX / TSX (支援 function, 箭頭函式, Class 方法, type/interface)
        { $_ -in '.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs' } {
            '^\s*(export\s+(default\s+)?)?((async\s+)?function\b|(const|let|var)\s+\w+\s*=\s*(async\s+)?(\([^)]*\)|[a-zA-Z0-9_$]+)\s*=>|(class|interface|type|enum)\b|(public|private|protected|static|async|override|get|set)\s+(\w+)\s*\([^)]*\)\s*[:{])'
        }
        # 3. Python (捕捉 class 與 def，保留縮排結構)
        { $_ -in '.py', '.pyi' } {
            '^\s*(async\s+)?(def|class)\b'
        }
        # 4. Rust (fn, struct, enum, trait, impl, mod, type, macro_rules!)
        { $_ -in '.rs' } {
            '^\s*(pub(\([^)]+\))?\s+)?(async\s+)?(fn|struct|enum|trait|impl|mod|type|macro_rules!)\b'
        }
        # 5. C# / Java / Kotlin / Swift / Scala
        { $_ -in '.cs', '.java', '.kt', '.swift', '.scala' } {
            '^\s*(public|protected|private|static|async|override|virtual|final|abstract|class|interface|record|enum|fun|func)\b'
        }
        # 6. Go (func, type)
        { $_ -in '.go' } {
            '^\s*(func(\s+\([^)]+\))?|type)\s+\w+'
        }
        # 7. C / C++ / Header
        { $_ -in '.c', '.cpp', '.cxx', '.cc', '.h', '.hpp' } {
            '^\s*(((class|struct|enum|union|namespace)\s+\w+)|((inline|static|virtual|explicit|friend|constexpr)\s+)*[\w:<>&*]+\s+\w+\s*\([^;]*\)\s*(\{|const|\/\/))'
        }
        # 8. SQL
        { $_ -in '.sql' } {
            $caseInsensitive = $true
            '^\s*create\s+(or\s+replace\s+)?(table|view|procedure|function|trigger|index)\b'
        }
        # 9. PowerShell
        { $_ -in '.ps1', '.psm1' } {
            '^\s*(function|filter|configuration|class|enum)\s+\w+'
        }
        # 通用 Fallback (經典多語言正規式)
        default {
            '^\s*(@\w+|(export|default|pub(\([^)]+\))?|async|public|private|protected|static|final|abstract|override)\s+)*(fn|func|function|def|class|interface|type|struct|enum|impl|trait|mod)\b'
        }
    }

    # 輸出格式嚴格對齊原生 read_file ("{LineNumber}: {Content}")
    if ($caseInsensitive) {
        rg -n --field-match-separator ": " -i $p $resolved
    } else {
        rg -n --field-match-separator ": " $p $resolved
    }
}

# 2. 壓縮目錄清單 (解決 Get-ChildItem 肥大表格，保證輸出 Array，短鍵名 n, t, b)
function lsj {
    param([string]$Path = ".")
    $items = Get-ChildItem -Path $Path -Force -ErrorAction SilentlyContinue
    if (-not $items) { return "[]" }
    @($items | ForEach-Object {
        [PSCustomObject]@{
            n = $_.Name
            t = if ($_.PSIsContainer) { "d" } else { "f" }
            b = if ($_.PSIsContainer) { 0 } else { $_.Length }
        }
    }) | ConvertTo-Json -Compress
}

# 3. 大型檔案雷達 (事前防範讀檔超限，自動排除雜訊目錄)
function topj {
    param([int]$Count = 10, [string]$Path = ".")
    $root = (Resolve-Path $Path).Path
    $files = fd --type f --hidden --exclude .git --exclude node_modules --exclude .venv . $root
    if (-not $files) { return "[]" }
    $res = @($files | Get-Item -ErrorAction SilentlyContinue |
        Sort-Object Length -Descending |
        Select-Object -First $Count |
        ForEach-Object {
            [PSCustomObject]@{
                kb = [math]::Round($_.Length / 1KB, 1)
                p  = $_.FullName.Replace($root + "\", "").Replace("\", "/")
            }
        })
    if (-not $res) { return "[]" }
    $res | ConvertTo-Json -Compress
}

# 4. 靜默 HTTP 伺服器探測 (防範 Dev Server 探測時噴出幾萬 Token HTML 或錯誤堆疊)
function pingj {
    param([string]$Url = "http://localhost:3000", [int]$TimeoutSec = 2)
    try {
        $resp = Invoke-WebRequest -Uri $Url -TimeoutSec $TimeoutSec -UseBasicParsing -ErrorAction Stop
        [PSCustomObject]@{ ok = $true; code = [int]$resp.StatusCode } | ConvertTo-Json -Compress
    } catch {
        $code = if ($_.Exception.Response) { [int]$_.Exception.Response.StatusCode } else { $null }
        if ($code) {
            [PSCustomObject]@{ ok = $true; code = $code } | ConvertTo-Json -Compress
        } else {
            [PSCustomObject]@{ ok = $false; err = "unreachable" } | ConvertTo-Json -Compress
        }
    }
}

# 5. 複合連接埠探測 (秒查 Port 狀態與對應程序名稱，補足 Windows 二段式查詢痛點)
function portj {
    param([Parameter(Mandatory=$true)][int]$Port)
    $conns = Get-NetTCPConnection -LocalPort $Port -ErrorAction SilentlyContinue
    if (-not $conns) { return "[]" }
    @($conns | ForEach-Object {
        $pidNum = $_.OwningProcess
        $pName = if ($pidNum -gt 0) {
            (Get-Process -Id $pidNum -ErrorAction SilentlyContinue).ProcessName 
        } else { "System" }
        [PSCustomObject]@{
            port  = $_.LocalPort
            state = $_.State.ToString()
            pid   = $pidNum
            name  = if ($pName) { $pName } else { "unknown" }
        }
    }) | ConvertTo-Json -Compress
}

# 6. 結構化進程探測 (依記憶體排序之壓縮 JSON)
function psj {
    param([string]$Name = "*", [int]$Top = 20)
    $procs = Get-Process -Name $Name -ErrorAction SilentlyContinue
    if (-not $procs) { return "[]" }
    @($procs |
        Sort-Object WorkingSet64 -Descending |
        Select-Object -First $Top |
        ForEach-Object {
            [PSCustomObject]@{
                pid  = $_.Id
                name = $_.ProcessName
                mb   = [math]::Round($_.WorkingSet64 / 1MB, 1)
            }
        }) | ConvertTo-Json -Compress
}

# 7. 安靜強制終止進程 (支援 PID 或名稱，不噴錯)
function killp {
    param([Parameter(Mandatory=$true)][string]$Target)
    if ($Target -match '^\d+$') {
        Stop-Process -Id ([int]$Target) -Force -ErrorAction SilentlyContinue
        return "Killed PID: $Target"
    } else {
        $targets = Get-Process -Name $Target -ErrorAction SilentlyContinue
        if ($targets) {
            $pids = $targets.Id
            $targets | Stop-Process -Force -ErrorAction SilentlyContinue
            return "Killed '$Target' (PIDs: $($pids -join ', '))"
        }
        return "No matching process: $Target"
    }
}

# 8. 穿透 Session 隔離啟動互動 GUI 程式 (支援原生與非原生 Python/Node/Electron/Java 等框架)
function start-gui {
    param(
        [Parameter(Mandatory=$true)][string]$FilePath,
        [string]$ArgumentList = "",
        [string]$WorkingDirectory = ""
    )
    $workDir = if ($WorkingDirectory) { (Resolve-Path $WorkingDirectory).Path } else { (Get-Location).Path }
    $taskName = "AGY_Launch_$(Get-Random)"
    $actionParams = @{ Execute = $FilePath }
    if (-not [string]::IsNullOrWhiteSpace($ArgumentList)) {
        $actionParams['Argument'] = $ArgumentList
    }
    if (-not [string]::IsNullOrWhiteSpace($workDir)) {
        $actionParams['WorkingDirectory'] = $workDir
    }
    $action = New-ScheduledTaskAction @actionParams
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
    $principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive
    Register-ScheduledTask -TaskName $taskName -Action $action -Settings $settings -Principal $principal -Force | Out-Null
    Start-ScheduledTask -TaskName $taskName | Out-Null
    Start-Sleep -Milliseconds 600
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false | Out-Null
}

# 9. 低噪音驗證包裝器 (Context-Efficient Backpressure: 成功只回 1 行 JSON，失敗才輸出精簡錯誤並保留完整 log)
function verifyj {
    # 使用 $args 避免 PowerShell 參數綁定與被包裝指令的旗標 (-m, -l, -D, -v 等) 衝突
    if ($args.Count -lt 2) {
        [PSCustomObject]@{ ok = $false; err = "Usage: verifyj <label> <command> [args...]" } | ConvertTo-Json -Compress
        $global:LASTEXITCODE = 2
        return
    }

    $label = [string]$args[0]
    $maxLines = 60
    if ($env:VERIFYJ_MAX_LINES -and ($env:VERIFYJ_MAX_LINES -match '^\d+$')) {
        $maxLines = [int]$env:VERIFYJ_MAX_LINES
    }

    $cmdTokens = @($args | Select-Object -Skip 1)
    if ($cmdTokens.Count -ge 2 -and ($cmdTokens[0] -match '^--max-lines=(\d+)$')) {
        $maxLines = [int]$Matches[1]
        $cmdTokens = @($cmdTokens | Select-Object -Skip 1)
    }

    if ($cmdTokens.Count -lt 1) {
        [PSCustomObject]@{ ok = $false; label = $label; err = "Missing command" } | ConvertTo-Json -Compress
        $global:LASTEXITCODE = 2
        return
    }

    $prevEap = $ErrorActionPreference
    $hasNativePref = Test-Path variable:PSNativeCommandUseErrorActionPreference
    $prevNativePref = if ($hasNativePref) { $PSNativeCommandUseErrorActionPreference } else { $false }
    $ErrorActionPreference = 'Continue'
    if ($hasNativePref) { $PSNativeCommandUseErrorActionPreference = $false }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $rawLines = @()
    $exitCode = 0
    try {
        if ($cmdTokens[0] -is [scriptblock]) {
            $global:LASTEXITCODE = 0
            $rawLines = @(& $cmdTokens[0] 2>&1 | ForEach-Object { "$_" })
            $okCmd = $?
            $exitCode = if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { [int]$LASTEXITCODE } elseif ($okCmd) { 0 } else { 1 }
        } else {
            $exe = [string]$cmdTokens[0]
            $exeArgs = @($cmdTokens | Select-Object -Skip 1)
            $global:LASTEXITCODE = 0
            $rawLines = @(& $exe @exeArgs 2>&1 | ForEach-Object { "$_" })
            $okCmd = $?
            $exitCode = if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { [int]$LASTEXITCODE } elseif ($okCmd) { 0 } else { 1 }
        }
    } catch {
        $rawLines += "$_"
        $exitCode = if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { [int]$LASTEXITCODE } else { 1 }
    } finally {
        $sw.Stop()
        $ErrorActionPreference = $prevEap
        if ($hasNativePref) { $PSNativeCommandUseErrorActionPreference = $prevNativePref }
    }

    $ms = [int]$sw.ElapsedMilliseconds
    if ($exitCode -eq 0) {
        [PSCustomObject]@{ ok = $true; label = $label; ms = $ms } | ConvertTo-Json -Compress
        $global:LASTEXITCODE = 0
        return
    }

    # 失敗時剝除 ANSI 色碼與純空白尾行，將完整 log 寫入暫存檔並只回傳精簡摘要
    $ansiRegex = [regex]'\x1b\[[0-9;?]*[ -/]*[@-~]'
    $cleanLines = @($rawLines | ForEach-Object { $ansiRegex.Replace("$_", '').TrimEnd() } | Where-Object { $_ -ne '' })

    $safeLabel = ($label -replace '[^a-zA-Z0-9_-]', '_')
    if ([string]::IsNullOrWhiteSpace($safeLabel)) { $safeLabel = 'check' }
    $logPath = Join-Path ([System.IO.Path]::GetTempPath()) "verifyj_${safeLabel}_$PID.log"
    try {
        [System.IO.File]::WriteAllLines($logPath, [string[]]$cleanLines, [System.Text.UTF8Encoding]::new($false))
    } catch {
        $logPath = ""
    }

    $total = $cleanLines.Count
    $header = [PSCustomObject]@{
        ok    = $false
        label = $label
        code  = $exitCode
        ms    = $ms
        lines = $total
        log   = $logPath
    } | ConvertTo-Json -Compress

    Write-Output $header
    if ($total -le $maxLines) {
        $cleanLines | ForEach-Object { Write-Output $_ }
    } else {
        $headCount = [math]::Floor($maxLines / 2)
        $tailCount = $maxLines - $headCount
        $omitted = $total - $maxLines
        $cleanLines[0..($headCount - 1)] | ForEach-Object { Write-Output $_ }
        Write-Output "... ($omitted lines omitted; full log: $logPath) ..."
        $cleanLines[($total - $tailCount)..($total - 1)] | ForEach-Object { Write-Output $_ }
    }

    $global:LASTEXITCODE = $exitCode
}




