# agy-enhancer `v0.5.0` (Agent 執行期增強旗艦套件 / AAEP Runtime Suite)

為 Google Antigravity CLI 打造的頂級旗艦增強套件，集結 **AAEP 自主工程協議大腦**、**Agent-Native CLI 工具鏈規則**、**內建按需專家技能（`verify-harness`、`intent-align`）** 與 **< 1ms Rust 原生零噪音神經中樞**。一鍵安裝即可讓 Agent 具備降噪版動態姿態調度、專案記憶與驗證雷達、編輯自愈、防作弊與安全底線護欄、結案驗證閉環，以及可量測的本地 Telemetry。

---

## 套件結構組成 (Components)

* **Rules（內建硬規則）**：
  * `rules/AAEP.md`：**自主工程代理協議 (AAEP)** 四階段生命週期（事實查證、設計克制與 `Intent-to-Spec Gate` 意圖對齊閘門、先抽後建、外科手術編輯、實證驗證階梯與 Anti-Reward-Hacking 誠信閘門）。
  * `rules/CLI_TOOLCHAIN.md`：**精簡版 Windows pwsh 工具鏈規範**（優先使用 `lsj` / `topj` / `outline` / `verifyj` / `rg` / `fd`，並在缺少 Helper 時自動自愈載入）。
* **Skills（按需專家技能）**：
  * `skills/verify-harness/SKILL.md`：為任意語言專案（Python/`uv`、TS/`pnpm`、Rust/`cargo`、Go、Polyglot）設計或審計 Agent-First 驗證 Harness，建立標準 `Taskfile.yml`（`verify:fast|scope|full|smoke`）、低噪音 `verifyj` 包裝與 `ast-grep` 規則。
  * `skills/intent-align/SKILL.md`：深度跨領域需求翻譯與規格對齊技能；遇抽象感覺流或高重工開放式需求時，先接地既有專案約束，將模糊描述轉譯為領域術語＋具象體感、提供對比光譜選搭，並將鎖定規格無縫接力給 AAEP 實作與驗證階段。
* **Hooks（原生 Rust 二進位中樞 — 覆蓋全生命週期）**：
  * `SessionStart` (`--session-start`)：開局單次喚醒 `[Project Memory]` 與 `[Verify Harness]` 雷達，其餘回合零磁碟 I/O。
  * `PreInvocation`：反向掃描 Transcript，低噪音注入 `[Context Posture]`、`[Target Invariant]`（預設僅偵測真 `\t` 縮排）與 `[Verification Guard]`（`anti_reward_hacking` 軟警示）。
  * `PreToolUse` (`edit_file|write_file` / `--pre-edit`)：執行 Delta-only 真金鑰寫入硬攔截（`deny`）、選配 Strict 模式反作弊檢查，以及 `edit_file` 的 CRLF/BOM 實體正規化、行號剝除、空行容錯與 `overwrite` 自愈修復（同時支援單區塊與 `Edits` 多區塊陣列）。
  * `PreToolUse` (`run_command` / `--pre-command`)：執行防繞過檢查（`--no-verify`、`[skip ci]`）、機密檔暫存與強推主分支硬攔截（`deny`），以及破壞性指令人工確認閘門（`ask`）。
  * `Stop` (`--stop`)：依序執行互斥的 **Task Watchdog**（`fullyIdle == false`）與 **Verify Closure Gate**（`fullyIdle != false`，防止改完程式碼未執行驗證即收尾），皆受 `continuationActive` 單次保護杜絕死循環。

---

## 核心增強模組（v0.5.0）

1. **Context Posture Governance（降噪版模型感知工作記憶體調度）**：
   * 以反向 64KB Seek 讀取最新 `PLANNER_RESPONSE` 的 `input_tokens + cache_read_tokens`，並依 `model_profiles`（first-match）套用不同模型的上下文上限。
   * 未匹配 `model_profiles` 時預設 **NOMINAL**（`< 55%`，靜默）、**TIGHT**（`55% ~ 80%`）、**CRITICAL**（`>= 80%`）；內建 `model_profiles`（`orchestrator` / `neon` / `helium` / `carbon` / `hydrogen` / `claude`）採分模型水位（`180K ~ 280K`、`55%~60% / 80%~84%`），皆受 `posture_cooldown_turns`（預設 **`25` 步**）節流，避免長對話反覆刷屏。
2. **SessionStart 雙雷達（Project Memory + Verify Harness）**：
   * **Epistemic Memory Radar**：偵測 `.agents/memory/`（如 `pitfalls.md`）並於開局單次喚醒，提醒按需用 `rg` 查詢。
   * **Verify Harness Radar**：偵測專案根目錄 `Taskfile.yml` 的 `verify:*` 任務；若無 `Taskfile.yml` 則自動辨識技術棧（Rust / Node / Python / Go）提示搭配 `verifyj` 或 `verify-harness` 技能（不擅自建立檔案）。
3. **Target Invariant Detector（v0.5.0 降噪版）**：
   * 預設**僅偵測真實 Tab (`\t`) 縮排**並內建 `cooldown_turns: 15` 去重，徹底消除 Markdown 奇數縮排與 Windows `\\` 路徑的歷史誤報（仍保留 `detect_odd_indents` / `detect_double_backslashes` 供需要時於 `config.json` 手動開啟）。
4. **PreToolUse Self-Healing Sanitizer（零噪音背景自愈）**：
   * 在 `edit_file` 執行前無感正規化目標檔 CRLF/BOM（註：會就地改寫目標檔行尾，自動跳過 `.bat`/`.cmd` 與二進位檔）、剝除複製誤帶的行號前綴、容錯空行差異並透過 `overwrite` 重寫參數，全程 0 提示干擾。
5. **Verification Integrity & Closure Guards（驗證誠信與結案閉環）**：
   * **Anti-Bypass (`--pre-command`, `deny`)**：硬擋 `git commit/push/merge/cherry-pick/rebase --no-verify`、`git commit -n`、`[skip ci]` / `[ci skip]`（精準排除 `rg` 或 `git log -n`）。
   * **Anti-Reward-Hacking (`advisory` 預設 / 可選 `strict`)**：僅掃描新增 delta，偵測新加入的 `# noqa`、`# type: ignore`、`@ts-ignore`、`eslint-disable`、`#[ignore]`、`pytest.mark.skip`、`it.skip(` 或放鬆 lint 設定。
   * **Verify Closure (`--stop`, one-shot `continue`)**：若本回合修改了原始碼且最後一次修改後尚未執行任何非只讀驗證指令，於收尾前提醒補跑對應驗證指令。
6. **Zero-Noise Safety Guardrails（安全底線防火牆 — 平常 0 噪音）**：
   * **硬攔截（`deny`）**：
     - `--pre-edit`：僅掃新增 delta，阻擋寫入高確信度私鑰/金鑰（PEM Private Key、AWS `AKIA...`、GitHub `ghp_`/`github_pat_`、Anthropic/OpenAI `sk-ant-api`/`sk-proj-`、Google `AIza...`、Slack `xoxb-`/`xoxp-`），自動忽略 placeholder 與 `.env.example`。
     - `--pre-command`：阻擋 `git add` 機密檔（`.env`、`.env.local/.prod`、`*.pem`、`*.key`、`id_rsa`、`credentials.json` 等，放行 `.env.example`/`.sample`/`.template`）與 `git push --force`/`-f` 推向 `main`/`master`。
   * **人工確認閘門（`ask`）**：
     - 全倉破壞性 Git（`git reset --hard`、`git checkout/restore .`、無指定子路徑的 `git clean -f`、非主分支的 `git push --force`；放行局部路徑回滾與 `--force-with-lease`）。
     - 跨出 workspace 或指向根目錄/家目錄/`..` 的遞迴強制刪除（`rm -rf` / `Remove-Item -Recurse -Force`；放行專案內安全子目錄清理）。
     - 破壞性 SQL 與基礎設施指令（`DROP DATABASE/SCHEMA/TABLE`、`TRUNCATE TABLE`、`terraform destroy`、`kubectl delete namespace`、`docker volume/system prune`；自動排除 `rg`/`grep`/`git`/`echo`）。
7. **Task Watchdog（`--stop` 背景任務睡前安檢）**：
   * 當 `fullyIdle == false` 且 `NO_TOOL_CALL` 時，檢查是否留下 `RUNNING` 背景任務或未設定 `NotificationTimeoutSeconds` / `schedule` 即準備休眠，精準提醒一次。
8. **Local Hook Telemetry & `--stats`（零隱私風險後台可視化）**：
   * 平常 `allow` 零寫入；僅於 Hook 實際介入時 append 一行 `{ts, event, rule, action, ms}` 至 `~/.gemini/config/plugins/agy-enhancer/telemetry.jsonl`（預設 2MB 自動輪轉 `.1`，絕不記錄程式碼、路徑或指令參數；支援環境變數 `AGY_ENHANCER_TELEMETRY_PATH` 覆寫以便隔離測試）。

---

## 執行期 Hook 訊號索引 (Runtime Hook Signals)

所有動態訊號均採**自解釋設計**（僅於觸發當下注入，平時 0 `always_on` Token 成本）：

| 訊號標籤 | 觸發時機 | 動作 | 對應模組 |
| :--- | :--- | :---: | :--- |
| `[Project Memory: active\|ready ...]` | `SessionStart` | `inject` | `invariants.rs` |
| `[Verify Harness: ...]` | `SessionStart` | `inject` | `verification.rs` |
| `[Context Posture: TIGHT\|CRITICAL]` | `PreInvocation` | `inject` (25-turn cooldown) | `posture.rs` |
| `[Target Invariant: ...]` | `PreInvocation` | `inject` (15-turn cooldown) | `invariants.rs` |
| `[Verification Guard]` | `PreInvocation` / `--pre-edit` (`strict`) | `warn` / `deny` | `verification.rs` / `sanitizer.rs` |
| `[Anti-Bypass Guard]` | `--pre-command` | `deny` | `verification.rs` |
| `[Safety Guard]` | `--pre-edit` / `--pre-command` | `deny` / `ask` | `safety.rs` / `sanitizer.rs` |
| `[Task Watchdog]` | `Stop` | `continue` (one-shot) | `watchdog.rs` |
| `[Verification Gate]` | `Stop` | `continue` (one-shot) | `verification.rs` |

---

## 建置、驗證與安裝

```powershell
# 1. 執行倉庫完整驗證（strict clippy -D warnings + 單元測試 + JSON/PS1 檢查）
task verify:full

# 2. 本地編譯 release binary 並部署至 plugins/agy-enhancer/bin/
pwsh -NoProfile -ExecutionPolicy Bypass -File .\plugins\agy-enhancer\install.ps1 -Build

# 3. 執行黑箱煙霧測試（SessionStart / Anti-Bypass / Safety Guard / Telemetry Stats）
task verify:smoke

# 4. 全域安裝（同步 binary、rules、skills、自動合併新 config 區段、安裝 AgentHelpers 模組，並非破壞式設定預設 AGY_CLI_AUTO_COMPACT_OVERRIDE=280K）
pwsh -NoProfile -ExecutionPolicy Bypass -File .\plugins\agy-enhancer\install.ps1 -Global
#    （選配覆寫自動壓縮閾值：-AutoCompactOverride 250K；或略過環境變數設定：-SkipAutoCompactEnv）
```

---

## 自訂配置 (`config.json`)

支援熱讀取配置，修改後下一輪對話立即生效，無需重新編譯（載入順序：專案 `.agents/enhancer.json` ➔ 外掛目錄 ➔ 全域 `~/.gemini/config/plugins/agy-enhancer/config.json`）：

```json
{
  "context_limit": 200000,
  "posture_cooldown_turns": 25,
  "thresholds": { "tight": 0.55, "critical": 0.80 },
  "memory_radar": { "enabled": true },
  "slice_invariants": {
    "enabled": true,
    "detect_tabs": true,
    "detect_odd_indents": false,
    "detect_double_backslashes": false,
    "cooldown_turns": 15
  },
  "task_watchdog": { "enabled": true },
  "verify_radar": { "enabled": true },
  "anti_bypass": { "enabled": true, "block_no_verify": true, "block_skip_ci": true },
  "anti_reward_hacking": { "enabled": true, "mode": "advisory" },
  "verify_closure": { "enabled": true },
  "telemetry": { "enabled": true, "max_file_bytes": 2097152 },
  "safety_guard": {
    "enabled": true,
    "block_secret_writes": true,
    "block_secret_staging": true,
    "block_force_push_main": true,
    "ask_destructive_commands": true
  },
  "model_profiles": [
    { "match_pattern": "orchestrator", "context_limit": 280000, "thresholds": { "tight": 0.57, "critical": 0.82 } },
    { "match_pattern": "neon",         "context_limit": 250000, "thresholds": { "tight": 0.56, "critical": 0.82 } },
    { "match_pattern": "carbon",       "context_limit": 200000, "thresholds": { "tight": 0.55, "critical": 0.80 } },
    { "match_pattern": "helium",       "context_limit": 250000, "thresholds": { "tight": 0.60, "critical": 0.84 } },
    { "match_pattern": "hydrogen",     "context_limit": 180000, "thresholds": { "tight": 0.55, "critical": 0.80 } },
    { "match_pattern": "claude",       "context_limit": 200000, "thresholds": { "tight": 0.55, "critical": 0.80 } }
  ]
}
```

---

## 命令列手動診斷與統計

```powershell
# 查看近 7 天 Hook 介入統計（0 = 全部，支援 --json）
.\plugins\agy-enhancer\bin\agy-enhancer.exe --stats 7
.\plugins\agy-enhancer\bin\agy-enhancer.exe --stats 0 --json

# 檢視版本、幫助與當前生效配置
.\plugins\agy-enhancer\bin\agy-enhancer.exe --version
.\plugins\agy-enhancer\bin\agy-enhancer.exe --help
.\plugins\agy-enhancer\bin\agy-enhancer.exe --config

# 探測專案 Memory 與 Verification Harness 雷達
.\plugins\agy-enhancer\bin\agy-enhancer.exe --memory "."
.\plugins\agy-enhancer\bin\agy-enhancer.exe --verify "."

# 探測 Transcript 水位、縮排不變量與 Stop Watchdog 判定
.\plugins\agy-enhancer\bin\agy-enhancer.exe --probe "C:\path\to\transcript.jsonl"
.\plugins\agy-enhancer\bin\agy-enhancer.exe --probe-stop "C:\path\to\transcript.jsonl"

# 模擬 Token 水位姿態
.\plugins\agy-enhancer\bin\agy-enhancer.exe --simulate 270000 "Gemini 4 Hydrogen"
```
