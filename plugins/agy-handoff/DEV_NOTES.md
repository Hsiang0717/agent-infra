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

## 4. Model Resolution Design (Zero-Recompile Future-Proofing)
1. **Env override for default model**: `load_config_from_env()` reads `AGY_HANDOFF_DEFAULT_MODEL` before `resolve_default_model()` falls back to `DEFAULT_RELAY_MODEL` (`"gemini-helium-high"`).
2. **Dynamic `agy models` lookup**: `normalize_model_id(raw, agy_exe)` invokes `<agy_exe> models` **only** when the trimmed input looks like a display name (contains whitespace or parentheses). Slug-shaped inputs skip the subprocess and pass through verbatim. `parse_agy_models_output()` parses `<slug>\t<Display Name>` lines case-insensitively (skipping headers like `"Fetching available models..."` and tolerating CRLF/extra whitespace), and lookup failures fall back to the trimmed raw input.
3. **Role-tiered `SKILL.md`**: Defines Light / Standard / Complex / Architecture / Orchestrator tiers with current slug examples and instructs querying `agy models` when unsure.
4. **Unit tests**: Cover `parse_agy_models_output` (header, CRLF, whitespace, malformed lines), case-insensitive display-name matching, slug passthrough / missing-CLI fallback, and `resolve_default_model`.

## 5. Verification Harness
```powershell
task verify:full
```
Runs strict clippy (`-D warnings`) and unit tests for both `agy-enhancer` and `agy-handoff`, JSON manifest checks, and PowerShell syntax checks (including `plugins/agy-handoff/install.ps1`).
