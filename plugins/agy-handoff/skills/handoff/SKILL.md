---
name: handoff
description: Synthesizes and packages the current session trajectory into a high-density handoff prompt, writes it to the system clipboard, saves a durable copy under ~/.gemini/antigravity-cli/handoffs/, and prints a ready-to-run `agy` command for manual launch.
---

# Session Handoff Skill (`/handoff`)

Execute this skill when the user invokes `/handoff` or requests handing off the current conversation session to a new session.

> **Scope note**: `/handoff` is for **user-assisted** cross-session handoff (clipboard prompt + ready-to-run `agy` command; zero terminal/Herdr lock-in). For **agent-driven** autonomous multi-stage continuation without opening a new main session, use `run_workflow` (`handoff_pipeline`).

## Core Workflow

1. **Git & Workspace Snapshot (Ground-Truth Anchoring)**:
   Before writing the handoff prompt, run a fast Git probe to capture actual disk state rather than relying on memory:
   ```powershell
   git branch --show-current; git status -s; git log -n 3 --oneline
   ```
   - **Verified Milestone (Safe Checkpoint)**: If completed work passes syntax/verification gates on a topic branch (never commit directly on `main`/`master`), create an atomic Conventional Commit first so the incoming session has a clean rollback anchor.
   - **In-Flight / Unverified WIP (Preserve Working Tree)**: If edits are mid-flight or failing compilation, **do NOT force a broken commit**. Leave them in the working tree and explicitly record all modified/untracked files (`git status -s`) in the handoff prompt so the incoming agent does not accidentally discard or `git checkout --` them.

2. **High-Density Context Synthesis (Zero Chronological Fluff)**:
   Synthesize a tailored, high-signal handoff prompt covering five mandatory sections (omit narrative chat history; retain only causal conclusions and exact coordinates):
   - **Goal & Core Objective**: The primary problem and target acceptance criteria.
   - **Causal Context & Ruled-Out Traps (Why & Pitfalls)**: Why the current design/approach was chosen, plus **approaches already tried and ruled out** (with root causes) so the incoming agent never repeats failed loops.
   - **Current State & Git Snapshot**: Active branch, latest commit SHA, empirical verification status (what compiles/passes vs. current failing errors), and exact uncommitted WIP files.
   - **Files & Line Ranges to Read First**: Concrete file paths with exact line coordinates (e.g. `src/session.rs (L45-L90)`) and what to inspect in each, enabling zero-search startup.
   - **Immediate Next Action**: The exact first command to run or specific function/line range to modify upon starting the new session.

3. **Persist, Copy & Generate `agy` Launch Command (UTF-8 & Single-Quoted Here-String)**:
   Always enforce UTF-8 pipe encoding and wrap the payload in a **single-quoted Here-String (`@' ... '@`)** piped into `handoff --stdin --save --model <chosen-model-slug>` (or `agy-handoff`).
   - Copies the **pure handoff prompt** to the clipboard so the user can paste it directly into any open session (`Ctrl+V`).
   - `--save` writes both a timestamped archive (`~/.gemini/antigravity-cli/handoffs/<UTC>_<project>.md`, auto-pruned to the latest 20 files) and `latest.md` without polluting the project Git working tree, and prints a standalone `Command: agy --model <slug> -i "Read and execute the handoff at <path>"` line.
   - **Model selection for the printed `agy` command**: Unless the user explicitly names a model, choose by role tier based on Section 5 ("Immediate Next Steps") and pass `--model <slug>` (run `agy models` if unsure of the exact current slug; display names are also resolved dynamically via `agy models`, and `AGY_HANDOFF_DEFAULT_MODEL` overrides the CLI fallback default):
     - **Light** (trivial reads, doc tweaks, running existing tests, quick verification) → e.g. `gemini-helium-low` or `gemini-helium-medium`
     - **Standard** (routine implementation, surgical fixes, iterative coding/testing) → e.g. `gemini-helium-high` *(CLI fallback default)*
     - **Complex** (cross-module design, multi-file refactor, tricky debugging) → e.g. `gemini-4-neon-high`
     - **Architecture / Deep Audit** (long-horizon design, security-critical review, stuck root-cause) → e.g. `gemini-4-carbon-high`
     - **Orchestrator** (mixed planner+executor continuation in one window) → e.g. `gemini-pro-orchestrator-neon` (or `gemini-pro-orchestrator`)
   - Optionally pass `--mode <accept-edits|auto|plan>` or `--project-id <id>` when requested so the printed `agy` command includes them.
   - **CRITICAL**: Never use double-quoted `@" ... "@`, which silently expands and corrupts `$variables` and `$(...)` subexpressions inside code snippets.
   - *Tip*: Manual `handoff` with no arguments copies only the latest raw `PLANNER_RESPONSE` to the clipboard without creating a file. To restore the latest saved handoff and reprint its `agy` command later, run `handoff --last`.

   ```powershell
   [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
   $OutputEncoding = [System.Text.Encoding]::UTF8
   @'
   # [Session Handoff] <Concise Task Title>

   ## 1. Goal & Core Objective
   - <Target outcome and acceptance criteria>

   ## 2. Causal Context & Ruled-Out Traps (Do Not Repeat)
   - **Why current approach**: <Key architectural constraint or root cause discovered>
   - **Ruled-out / Failed attempts**: <What failed and why — prevent regression loops>

   ## 3. Current State & Git Snapshot
   - **Branch & HEAD**: `<branch>` @ `<commit-sha>` (`<commit-subject>`)
   - **Working Tree (`git status -s`)**: <Clean OR list of uncommitted WIP files — DO NOT discard>
   - **Verification Status**: <Commands run, passing baseline, and any active error/failing test>

   ## 4. Priority Files to Read First (Zero-Search Coordinates)
   - `<path/to/file>` (Lines `<start>-<end>`): <Why to read / key symbol or state>

   ## 5. Immediate Next Steps
   1. <Exact first command or surgical edit to execute immediately>
   2. <Subsequent verification step>
   '@ | handoff --stdin --save --model <chosen-model-slug>
   ```

4. **Response Protocol (Strict Context Protection)**:
   - **NEVER output the full handoff prompt in the chat response.** The pure handoff prompt is already in the clipboard and saved on disk; printing it in chat bloats and pollutes the context window.
   - Output only a concise confirmation:
     - Saved file path reported by `handoff` (as a clickable `file://` link), character count, and a brief 1-sentence summary of the Git branch/WIP state and immediate next step.
     - Both launch options clearly: `Ctrl+V` for the pure handoff prompt already in the clipboard, **and** the exact single-line `agy ... -i "..."` command printed by `handoff` (with a 1-clause rationale for the chosen model).
