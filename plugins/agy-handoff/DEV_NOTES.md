# `agy-handoff` Developer Notes

## 1. Source of Truth vs. Deployed Paths
- **Repo source (always edit & build here)**: `agent-infra/plugins/agy-handoff/`
- **Deployed CLI binaries**: `~/.gemini/antigravity-cli/bin/handoff.exe` and `agy-handoff.exe`
- **Deployed plugin directory (no `src/` or `target/` allowed)**: `~/.gemini/config/plugins/agy-handoff/`
  - `plugin.json`
  - `skills/handoff/SKILL.md`
  - `workflows/handoff_pipeline/{workflow.py, workflow.json, README.md}`
- **Deploy command**:
  ```powershell
  pwsh -NoProfile -ExecutionPolicy Bypass -File plugins/agy-handoff/install.ps1 -Build
  ```
  *(Pass without `-Build` when only updating `SKILL.md` or `workflows/`.)*
  `install.ps1` automatically prunes stale `Cargo.toml`, `Cargo.lock`, `.gitignore`, `src/`, and `target/` from the global plugin directory.

## 2. Critical API Asymmetry (Verified 2026-12-23)
Do **not** assume both Antigravity orchestration surfaces accept the same model strings:

| Surface | Accepted `model` values | Rejected example |
| :--- | :--- | :--- |
| `ConversationService/CreateConversation` (`handoff --relay --model`) | **CLI slug IDs** from `agy models` (e.g. `gemini-helium-high`, `gemini-4-neon-high`, `gemini-4-carbon-high`, `gemini-pro-orchestrator-neon`) | `"Gemini Helium (High)"` → `400 Bad Request` |
| `run_workflow` `agent(model=...)` | **Tier aliases** (`inherit`, `flash_lite`, `flash`, `pro`) **or Display Names** (e.g. `"Gemini Helium (High)"`, `"Gemini Neon (High)"`) | `"gemini-4-hydrogen-low"` → `agent: invalid model` |

## 3. Relay & Safety Invariants (`src/relay.rs`, `src/main.rs`)
1. **Persist & copy before relay**: `--save` (`~/.gemini/antigravity-cli/handoffs/`) and clipboard write always execute **before** calling `CreateConversation`, so any API or env failure leaves the handoff intact for manual `Ctrl+V` or `handoff --last`.
2. **UTF-8 stdin transport**: `relay.rs` pipes JSON to `curl.exe --data-binary @-` with `--fail-with-body`, avoiding Windows command-line length/escaping limits.
3. **Context inheritance**: Calls `GetConversation` on `ANTIGRAVITY_CONVERSATION_ID` to inherit `metadata.projectId` (and `environmentId` when present), falling back to `ANTIGRAVITY_PROJECT_ID`.
4. **Herdr auto-open (`--open`)**: When `HC_TERMINAL_SOCKET` is set, spawns `hc run --bg --no-parent --outlive-parent --no-notify --name relay-<shortid> --cwd <cwd> <agy_exe> --conversation <new-id>`.
5. **Single-writer invariant**: Once `--relay` succeeds, the outgoing session must stop modifying files or running git mutations.

## 4. Model-Churn Future-Proofing Backlog (Next Task)
Currently `src/relay.rs` has a hardcoded `DEFAULT_RELAY_MODEL` (`"gemini-helium-high"`) and a hardcoded display-name → slug `match` table in `normalize_model_id`. Unknown slugs already pass through verbatim.

Recommended minimal follow-up refactor (zero recompile on future model launches):
1. **Env override for default model**: Read `AGY_HANDOFF_DEFAULT_MODEL` first before falling back to `DEFAULT_RELAY_MODEL` (normalized via the resolver below).
2. **Dynamic `agy models` lookup**: In `normalize_model_id`, only invoke `<agy_exe> models` when the input does **not** look like a slug (e.g. contains whitespace or parentheses), parse `<slug>\t<Display Name>` lines case-insensitively, and return the matching slug; fall back to the raw input on failure. Remove the hardcoded match table.
3. **Keep `SKILL.md` role-tiered**: Define Light / Standard / Complex / Architecture tiers and note "run `agy models` if unsure of the exact current slug".
4. **Unit tests**: Add parser tests for `<slug>\t<Display Name>` output (including header line `"Fetching available models..."` and extra whitespace/CRLF) plus env-override behavior.

## 5. Verification Harness
```powershell
task verify:full
```
Runs strict clippy (`-D warnings`) and unit tests for both `agy-enhancer` and `agy-handoff`, JSON manifest checks, and PowerShell syntax checks (including `plugins/agy-handoff/install.ps1`).
