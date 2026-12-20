---
name: agent-infra
description: Antigravity (AGY) Agent 模組化基礎設施，包含自主工程代理協議、系統提示詞、全域規則、外掛套件、Agent-Native CLI 工具鏈與 Rust 原生狀態列。
version: 0.5.0
author: Hsiang0717
license: MIT
---

# Agent Infra (AGY 基礎設施)

本專案提供 Antigravity (AGY) Agent 的模組化基礎設施，包含自主工程代理協議（AAEP）、系統提示詞、全域環境硬規則、功能外掛套件（Plugins）、Agent-Native CLI 工具鏈與原生高效能狀態列。

## 📂 專案架構

* **[agents/](agents/)**: Agent 系統提示詞（System Prompts）與自主工程生命週期準則。
  * [GEMINI.md](agents/GEMINI.md): *(已棄用封存)* 早期獨立系統提示詞版本；現行 **自主工程代理協議 (AAEP)** 唯一權威來源已整併至 [plugins/agy-enhancer/rules/AAEP.md](plugins/agy-enhancer/rules/AAEP.md)（請勿與 `agy-enhancer` 同時載入）。
  * [Karpathy.md](agents/Karpathy.md): 通用 LLM 編碼行為準則（Claude / Karpathy 風格）。
* **[rules/](rules/)**: 全域與環境硬規則（`trigger: always_on`）。
  * [python_uv.md](rules/python_uv.md): 系統 Python 與 `uv` 工具鏈強制規範。（註：CLI 工具鏈規範已全面整併至 [agy-enhancer](plugins/agy-enhancer/rules/CLI_TOOLCHAIN.md) 旗艦外掛中，避免全域雙重載入）。
  * [local_cli_inventory.md](rules/local_cli_inventory.md): 本機已安裝 CLI 工具清單與環境慣例總表（`pnpm`、`cargo`、`docker`、`colab`、`gcloud` 等，避免與 `CLI_TOOLCHAIN.md` / `git-agent-flow` / `python_uv.md` 重複）。
* **[docs/](docs/)**: 設計哲學與架構演進文檔。
  * [GEMINI_DESIGN_RATIONALE.md](docs/GEMINI_DESIGN_RATIONALE.md): **GEMINI.md 設計哲學與架構演進全紀錄**。詳細記錄為何拋棄「防守拘束器」、Context 經濟學、多模態閉環與各極端情境決策邊界，供後續迭代延續理念。
* **[plugins/](plugins/)**: 外掛整合套件（Antigravity Plugins）。
  * [agy-enhancer](plugins/agy-enhancer/) (`v0.5.0`): 旗艦執行期增強與安全驗證核心（`SessionStart` / `PreInvocation` / `PreToolUse` / `Stop`），整合 AAEP 協議（含 `Intent-to-Spec Gate`）、精簡版 CLI 工具鏈、內建專家技能（`verify-harness`、`intent-align`）、降噪版 Context Posture / Tab 縮排感知、專案記憶與驗證雷達、防作弊與結案驗證閘門、零噪音機密與破壞性指令護欄，以及本地 Telemetry (`--stats`)。
  * [agy-ecl](plugins/agy-ecl/): 外部認知層（External Cognitive Layer），以單檔 `.agent/ecl.yaml` 與 `ast-grep` 維護跨模組因果鏈與架構不變量護盾。
  * [agy-handoff](plugins/agy-handoff/): Rust 原生開發的高密度 Session 軌跡交接外掛，自動打包當前上下文並寫入系統剪貼簿。
  * [git-agent-flow](plugins/git-agent-flow/): AAEP 原生輕量化 Conventional Commit 與分支保護工作流外掛，強制 main 主幹保護、專案風格自適應探測、非交互式歷史整頓與 `/smart-commit` 原生 Git 意圖聚類提交。
  * [harness-optimizer](plugins/harness-optimizer/): 遞迴式程式碼、演算法、Prompt 與評估 Harness 優化外掛（靈感源自 Google Research Harness2），具備前置審計防呆門禁、黑箱資料集隔離、複合損失函數、語意梯度突變與雙層 Subagent Context 防火牆隔離訓練架構。
  * [agy-visual-flow](plugins/agy-visual-flow/): AI-Native 多模態視覺感知與確定性 RPA 工具（支援 ViT Tile 最佳化縮放、雙層網格 A1..D4 / 1..9、768x768 時序膠卷與零延遲物理擊發），專供 Agent 進行 UI/UX 驗證閉環。
* **[Taskfile.yml](Taskfile.yml) & [scripts/verify.ps1](scripts/verify.ps1)**: 倉庫自身 Dogfooding 之統一驗證入口（`task verify:fast`、`task verify:scope -- <filter>`、`task verify:full`、`task verify:smoke`），搭配 `verifyj` 執行低噪音 Fail-Fast 靜態檢查、單元測試與黑箱煙霧測試。
* **[profile/](profile/)**: Agent-Native CLI 工具鏈與 PowerShell Profile 擴充（`AgentHelpers v1.1.0`）。
  * [README.md](profile/README.md): 外部相依清單（winget）、原生 CLI 分工矩陣與 Helper 說明（含 `verifyj`、`lsj`、`topj`、`outline`、`pingj`、`portj`、`psj`、`killp`、`start-gui`）。
  * 提供 `AgentHelpers.ps1` 與模組化包裝（`.psd1` / `.psm1`），支援宣告式 Dot-source 引用與標準 PowerShell 模組 Auto-loading 雙安裝架構。
* **[pwsh/](pwsh/)**: PowerShell 原生三層智慧預測引擎 (`smart-hub` Rust + SQLite + `ICommandPredictor`) 與 PSReadLine 調校。
  * [README.md](pwsh/README.md): 原生浮動 `ListView` 三層即時預測 (`[★ Smart]` / `[● Local]` / `[○ Global]`)、上下文感知右方向鍵（單字/整行補全）、`Alt+Backspace` 即時刪錯說明。
  * [install.ps1](pwsh/install.ps1): 一鍵編譯部署 `smart-hub.exe` 與 `SmartHub.Predictor.dll` 至 `~/.antigravity/` 並配置 `$PROFILE`。
* **[status/](status/)**: 狀態列遙測儀表板。
  * [statusline-rs](status/statusline-rs/): Rust 原生高效能低延遲狀態列（冷啟動 < 20ms），具備固定 3 行自適應防跳動儀表板（Zero-Jitter Dashboard）、按需延遲載入（Lazy Loading）與 Morandi 莫蘭迪低飽和配色。
  * [install.ps1](status/install.ps1): 一鍵編譯與部署 `statusline.exe` 至 `~/.antigravity/`。
  * [install.md](status/install.md): 狀態列安裝、設定與參數說明指南。
