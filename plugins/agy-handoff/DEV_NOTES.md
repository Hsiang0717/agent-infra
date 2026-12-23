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

## 2. Responsibility Boundary
- **Agent-driven autonomous continuation**: Use `run_workflow` (`workflows/handoff_pipeline/workflow.py`). Native lifecycle, model tiering, waiting, and result aggregation without spawning external terminals or Herdr panes.
- **User-assisted cross-session handoff (`/handoff`)**: `agy-handoff` has zero terminal/Herdr/API coupling. It saves the handoff markdown under `~/.gemini/antigravity-cli/handoffs/`, copies the **pure handoff prompt** to the clipboard, and prints a standalone `agy --model <slug> -i "Read and execute the handoff at <path>"` command so the user can choose `Ctrl+V` or run the command in any terminal.

## 3. Critical API Asymmetry (Verified 2026-12-23)
Do **not** assume both Antigravity surfaces accept the same model strings:

| Surface | Accepted `model` values | Rejected example |
| :--- | :--- | :--- |
| `agy --model` CLI | **CLI slug IDs** from `agy models` (e.g. `gemini-helium-high`, `gemini-4-neon-high`, `gemini-4-carbon-high`, `gemini-pro-orchestrator-neon`) | `"Gemini Helium (High)"` |
| `run_workflow` `agent(model=...)` | **Tier aliases** (`inherit`, `flash_lite`, `flash`, `pro`) **or Display Names** (e.g. `"Gemini Helium (High)"`, `"Gemini Neon (High)"`) | `"gemini-4-hydrogen-low"` → `agent: invalid model` |

## 4. Model Resolution & Command Formatting (`src/model.rs`)
1. **Env override for default model**: `resolve_model_from_env()` reads `AGY_HANDOFF_DEFAULT_MODEL` before `resolve_default_model()` falls back to `DEFAULT_MODEL` (`"gemini-helium-high"`).
2. **Dynamic `agy models` lookup**: `normalize_model_id(raw, agy_exe)` invokes `<agy_exe> models` **only** when the trimmed input looks like a display name (contains whitespace or parentheses). Slug-shaped inputs skip the subprocess and pass through verbatim. `parse_agy_models_output()` parses `<slug>\t<Display Name>` lines case-insensitively (skipping headers like `"Fetching available models..."` and tolerating CRLF/extra whitespace), and lookup failures fall back to the trimmed raw input.
3. **Standalone `agy` command**: `format_agy_command()` emits forward-slash paths inside `-i "Read and execute the handoff at <path>"` (no `cd`, no shell wrapper, no Windows argv length limit from inline prompt text). Optional `--mode` and `--project-id` flags pass straight through as `agy --mode` and `agy --project`.
4. **Role-tiered `SKILL.md`**: Defines Light / Standard / Complex / Architecture / Orchestrator tiers with current slug examples and instructs querying `agy models` when unsure.

## 5. Verification Harness
```powershell
task verify:full
```
Runs strict clippy (`-D warnings`) and unit tests for both `agy-enhancer` and `agy-handoff`, JSON manifest checks, and PowerShell syntax checks (including `plugins/agy-handoff/install.ps1`).
