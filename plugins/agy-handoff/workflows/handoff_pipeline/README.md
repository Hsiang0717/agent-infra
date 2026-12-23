# Handoff Pipeline (`run_workflow` Template)

Reusable 4-stage pipeline that keeps the parent conversation clean by spawning
fresh agents for each stage and passing only a structured **5-section Handoff JSON**
(`goal`, `causal_context`, `ruled_out_traps`, `state_snapshot`, `priority_files`, `next_actions`):

`Discover (flash, read-only) → Plan → Implement → Verify (flash, read-only) [→ Fix → Verify]`

## Usage

Ask the agent to invoke `run_workflow` with `ScriptPath` pointing to `workflow.py`:

```python
run_workflow(
    ScriptPath=r"C:\Users\Administrator\.gemini\config\plugins\agy-handoff\workflows\handoff_pipeline\workflow.py",
    Description="Handoff pipeline: <short goal>",
    Args={
        "goal": "<What to achieve and acceptance criteria>",
        "scope": "src/",
        "verify_cmd": "task verify:full",
        "dry_run": False,
        "max_fix_rounds": 1,
    },
)
```

Or via slash command in chat:
- `/run-workflow 用 handoff_pipeline 執行：<任務目標>（dry_run=true 可先只跑調研與規劃）`

## Model Selection

`run_workflow` rejects CLI slug IDs (such as `gemini-4-hydrogen-low`) and accepts:
- **Tier aliases**: `inherit`, `flash_lite`, `flash`, `pro`
- **Display names**:
  - `Gemini Neon (Low | Medium | High | XHigh)`
  - `Gemini Carbon (Low | Medium | High)`
  - `Gemini Helium (Low | Medium | High | XHigh)`
  - `Gemini Hydrogen (Low | Medium | High | XHigh)`
  - `Orchestrator (Neon | Carbon)`

### Recommended Presets

- **Daily balanced** (mirrors Orchestrator across isolated stages):
  `discover_model="Gemini Helium (Low)"`, `plan_model="Gemini Neon (High)"`, `implement_model="Gemini Helium (High)"`, `verify_model="Gemini Helium (Low)"`
- **High-complexity / refactor / security**:
  `discover_model="Gemini Helium (Medium)"`, `plan_model="Gemini Carbon (High)"`, `implement_model="Gemini Neon (High)"`, `verify_model="Gemini Helium (Medium)"`
- **Fast low-cost batch**:
  `discover_model="Gemini Helium (Low)"`, `plan_model="Gemini Helium (Low)"`, `implement_model="Gemini Helium (Medium)"`, `verify_model="Gemini Helium (Low)"`

## Notes
- `max_tokens` counts `total_tokens` (`input + output + cache_read_tokens`), paired with `max_agents` and `max_seconds`.
- On `max_fix_rounds = 1` (default), a single failed verification spawns a fresh Fix agent followed by one re-verification. Raise `max_agents` if you increase `max_fix_rounds` beyond `1` (4 base stages + `2 * max_fix_rounds`).
- For user-assisted interactive handoff across separate main sessions, use `/handoff` (`handoff --stdin --save --model <slug>`), which copies the pure prompt to the clipboard and prints a standalone `agy ... -i "..."` command.
