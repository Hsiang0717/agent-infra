# agy-enhancer (Agent 執行期增強旗艦套件 / AAEP Runtime Suite)

為 Google Antigravity CLI 打造的頂級旗艦增強套件，集結 **AAEP 自主工程協議大腦**、**Agent-Native CLI 工具鏈規則（含自愈安裝）** 與 **< 1ms Rust 原生神經中樞**。一鍵安裝即可讓 Agent 具備動態姿態調度、排版不變量感知、專案實證記憶雷達、工具調用自愈修復與環境自動配置能力。

---

## 套件結構組成 (Components)

* **Rules (2 組內建硬規則)**：
  * `rules/AAEP.md`：**自主工程代理協議 (AAEP)** 四階段生命週期（事實查證、先抽後建、外科編輯、實證閉環與記憶蒸餾）。
  * `rules/CLI_TOOLCHAIN.md`：**Windows pwsh 工具鏈與自愈安裝協議**（優先使用 `lsj` / `topj` / `outline`，遭遇未安裝時主動執行環境自愈安裝，絕不低效降級）。
* **Hooks (1 組原生 Rust 二進位中樞)**：
  * `SessionStart` (`--session-start`)：於對話開局以官方 `systemMessage` 格式單次喚醒 `[Project Memory]`，避免長對話跨越 64KB 視窗重複刷屏。
  * `PreInvocation`：反向解析 Transcript，以 `systemMessage` 注入 `[Context Posture]` 與 `[Target Invariant]`（並僅於新會話首輪 `initialNumSteps <= 2 && invocationNum <= 1` 保留舊配置回退）。
  * `PreToolUse` (`edit_file`)：CRLF 實體正規化、行號前綴過濾、空行容錯與 `overwrite` 參數修復（同時支援單區塊 `Target`/`Replacement` 與 `1.5.22+` 多區塊 `Edits` 陣列）。
  * `Stop` (`--stop`)：背景任務睡前安檢（Task Watchdog），僅在 `NO_TOOL_CALL`、`fullyIdle == false` 且 `continuationActive == false` 時反向掃描本回合 Transcript，精準攔截未設 `schedule` / `NotificationTimeoutSeconds` 即休眠的失聯風險（不碰 `PreToolUse` 權限、對日常短指令零延遲）。

---

## 核心四大增強模組

1. **Context Posture Governance（模型感知零噪音工作記憶體調度與近因重錨定）**：
   * 透過 Hook `stdin` 傳入的 `transcriptPath` 與 `modelName`，以反向區塊 Seek（`SeekFrom::Start`）只掃描檔案末尾，並支援依模型套用 `model_profiles`（例如對 Gemini 4 Hydrogen 自動切換至 `300k` 預算與非催促型 Posture 訊息）。
   * 解析出最新一輪 `PLANNER_RESPONSE` 的權威計數：`input_tokens` 與 `cache_read_tokens`。
   * 以預設 **200k tokens**（可依 `model_profiles` 動態覆寫）為最佳注意力基準，動態執行「平時靜默 ＋ 長文本近因重錨定（Recency Re-Anchoring）」：
     - **NOMINAL**（`< 60%` / 預設 `< 120k`）：**完全靜默（Zero Noise）**，不輸出任何冗餘標籤，避免日常回合產生注意力疲勞。
     - **TIGHT**（預設 `60% ~ 85%`）：注入 `[Context Posture: TIGHT]` 近因重錨定，提醒使用 `outline`/`rg` 精準切片、將跨檔檢索委派給 `research` subagent，並在修復失敗時追查跨模組因果鏈而非重複局部微調。
     - **CRITICAL**（預設 `>= 85%`）：注入 `[Context Posture: CRITICAL]` 啟動嚴格 Context Firewall，將剩餘探索、Log 排查或獨立子任務全面委派給 `research`/`self` subagent，主對話僅執行 `rg` 錨點編輯並推進驗證閉環（絕不催促使用者 `/compact` 或 `/handoff`）。
   * **零數字干擾**：計算全留在 Rust 底層，絕不向 LLM 洩漏數字雜訊。
2. **Epistemic Memory Radar（專案實證記憶雷達 — `SessionStart` 單次開局喚醒）**：
   * 自動探測當前 Workspace 是否包含 `.agents/memory/`（如 `pitfalls.md`）。
   * 掛載於 **`SessionStart` Hook**（每個 Session 只觸發一次，零常規回合磁碟 I/O 並徹底消除 64KB 視窗滾出後的重複刷屏；同時於 `PreInvocation` 保留 `invocationNum <= 1` 舊版 `hooks.json` 相容回退）：
     - 若偵測到條目：以 `systemMessage` 注入 `[Project Memory: active (.agents/memory/pitfalls.md - N entries; query via rg)]`。
     - 若目錄存在但尚未沉澱：注入 `[Project Memory: ready (...; distill non-obvious traps)]`。
     - 若專案未啟用 memory 目錄，則保持完全靜默（Zero Noise）。
3. **Target Invariant Detector（多檔平行讀取支援與排版不變量感知）**：
   * 當前一回合執行了 `read_file`（支援同一回合平行讀取多個檔案合併掃描），Hook 自動分析讀取切片中的微觀排版特徵：
     - **非典型縮排**：探測奇數空格（如 3 格、5 格，自動排除 ` * ` 多行註解星號行）或 Tab 縮排，防止模型慣性套用 4 格縮排。
     - **跳脫字元**：探測程式碼中的雙反斜線（`\\` 如 LaTeX 或正則），提醒模型在 JSON 工具呼叫中加倍跳脫（`\\\\`）。
     - （註：行尾空白已交由 `PreToolUse` 無感自愈對齊，不再拋出警告消耗模型注意力。）
   * 輸出如 `[Target Invariant: 3-space indent; \\ escape; match verbatim]`，達成零失誤編輯。
4. **PreToolUse Active Interception & Self-Healing（編輯攔截與自愈修復）**：
   * 掛載於 `PreToolUse` (`edit_file`)，主動執行安全檢查：
     - **CRLF 物理正規化**：將目標檔案統一把關為乾淨換行。
     - **行號前綴自動剝除**：自動清除模型意外複製的 `12: ` 檢視行號。
     - **空白行容錯比對**：消除空行差異導致的比對失敗。
     - **參數重寫覆蓋（`overwrite`）**：直接在工具調用前修正單區塊 `Target`/`Replacement` 或 `1.5.22+` 多區塊 `Edits` 陣列，拯救潛在失敗。
5. **Task Watchdog（`Stop` Hook 精準背景任務睡前安檢）**：
   * 掛載於 `Stop` Hook（僅在 Turn 準備結束時執行，對平常工具呼叫零延遲、零權限副作用）。
   * 採四層防誤觸閘門：`terminationReason == "NO_TOOL_CALL"`、`fullyIdle == false`、`continuationActive == false`（每回合最多攔一次，杜絕死循環），再掃描當前 Turn 的 Transcript：
     - **自動放行**：已設 `schedule`、剛啟動含 `NotificationTimeoutSeconds` 的指令、刻意 `IsDaemon: true`、啟動 Subagent/Workflow、已 `kill` 該任務，或僅為無關問答回合。
     - **精準攔截（`decision: "continue"`）**：`manage_task(status/list)` 看到 `RUNNING` 卻未掛 `schedule`、啟動非 Daemon 背景指令漏設 `NotificationTimeoutSeconds` 且未排程，或被計時/超時通知喚醒後未重設下一次檢查點。

---

## 建置與安裝

### 1. 本地編譯與部署

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File .\plugins\agy-enhancer\install.ps1 -Build
```

### 2. 全域安裝（套用至所有 Antigravity 專案）

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File .\plugins\agy-enhancer\install.ps1 -Global
```

---

## 自訂配置 (`config.json`)

支援熱讀取配置，修改後下一輪對話立即生效，無需重新編譯：

* **本機配置**：`plugins/agy-enhancer/config.json`
* **全域配置**：`~/.gemini/config/plugins/agy-enhancer/config.json`
* **專案覆寫**：`.agents/enhancer.json`

```json
{
  "context_limit": 200000,
  "thresholds": {
    "tight": 0.60,
    "critical": 0.85
  },
  "messages": {
    "nominal": "",
    "tight": "[Context Posture: TIGHT] Protect working memory: use outline/rg slices, delegate broad audits to research subagent or run_workflow, and trace causal chains rather than repeating local edits.",
    "critical": "[Context Posture: CRITICAL] Working memory near ceiling. Offload remaining discovery, log forensics, or bulk fan-out to research/self subagents or run_workflow; keep primary reads rg-anchored and suppress verbose CLI output."
  },
  "memory_radar": {
    "enabled": true
  },
  "model_profiles": [
    { "match_pattern": "orchestrator", "context_limit": 350000, "thresholds": { "tight": 0.65, "critical": 0.88 } },
    { "match_pattern": "neon",         "context_limit": 400000, "thresholds": { "tight": 0.65, "critical": 0.88 } },
    { "match_pattern": "carbon",       "context_limit": 350000, "thresholds": { "tight": 0.65, "critical": 0.88 } },
    { "match_pattern": "hydrogen",     "context_limit": 300000, "thresholds": { "tight": 0.65, "critical": 0.88 } },
    { "match_pattern": "claude",       "context_limit": 300000, "thresholds": { "tight": 0.65, "critical": 0.85 } }
  ]
}
```

`model_profiles` 依陣列順序採 **first-match（不分大小寫子字串比對 `modelName`）** 覆寫（`orchestrator` 置於 `neon`/`carbon` 之前以精準區分 `Orchestrator (Neon)`），未指定的欄位沿用頂層預設值；支援覆寫 `context_limit`、`thresholds`（`tight`/`critical`）、`messages`（`nominal`/`tight`/`critical`）與 `slice_invariants_enabled`。

---

## 命令列手動診斷

```powershell
# 檢視幫助
.\plugins\agy-enhancer\bin\agy-enhancer.exe --help

# 檢視當前載入之配置
.\plugins\agy-enhancer\bin\agy-enhancer.exe --config

# 探測 Transcript 與代碼不變量（可選帶入模型名稱）
.\plugins\agy-enhancer\bin\agy-enhancer.exe --probe "C:\path\to\transcript.jsonl"
.\plugins\agy-enhancer\bin\agy-enhancer.exe --probe "C:\path\to\transcript.jsonl" "Gemini 4 Hydrogen"

# 模擬 Stop Task Watchdog 判定（假設 fullyIdle=false）
.\plugins\agy-enhancer\bin\agy-enhancer.exe --probe-stop "C:\path\to\transcript.jsonl"

# 探測專案 Memory 狀態
.\plugins\agy-enhancer\bin\agy-enhancer.exe --memory "."

# 模擬 Token 水位姿態（預設 / 指定模型）
.\plugins\agy-enhancer\bin\agy-enhancer.exe --simulate 50000
.\plugins\agy-enhancer\bin\agy-enhancer.exe --simulate 200000 "Gemini 4 Hydrogen"
.\plugins\agy-enhancer\bin\agy-enhancer.exe --simulate 270000 "Gemini 4 Hydrogen"
```
