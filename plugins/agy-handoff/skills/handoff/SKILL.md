---
name: handoff
description: Synthesizes and packages the current session trajectory into a high-density handoff prompt, writes it to the system clipboard, saves a durable copy under ~/.gemini/antigravity-cli/handoffs/, and automatically relays into a fresh conversation.
---

# Session Handoff Skill (`/handoff`)

Execute this skill when the user invokes `/handoff` or requests handing off the current conversation session to a new session.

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

3. **Persist, Copy & Auto-Relay (UTF-8 & Single-Quoted Here-String)**:
   Always enforce UTF-8 pipe encoding and wrap the payload in a **single-quoted Here-String (`@' ... '@`)** piped into `handoff --stdin --save --relay --open` (or `agy-handoff --stdin --save --relay --open`).
   - `--save` writes both a timestamped archive (`~/.gemini/antigravity-cli/handoffs/<UTC>_<project>.md`, auto-pruned to the latest 20 files) and `latest.md` without polluting the project Git working tree, so accidentally overwriting the clipboard never loses the handoff.
   - `--relay` calls `ConversationService/CreateConversation` to immediately create a new conversation seeded with the handoff prompt (inheriting `projectId` and deriving the title from the first `# ` heading, tagged `handoff`). Clipboard write and `--save` **always execute before `--relay`**, so any API error leaves the handoff intact for manual `Ctrl+V` or `handoff --last`.
   - `--open` automatically opens an independent visible `agy --conversation <new-id>` terminal when running inside Herdr (`HC_TERMINAL_SOCKET` set, `--no-parent --outlive-parent`); outside Herdr it prints the exact `agy --conversation <new-id>` resume command.
   - **Automatic next-session model selection (always pass `--model`)**: Never leave `--model` to legacy server default `"flash"`. Unless the user explicitly names a model, choose by role tier based on Section 5 ("Immediate Next Steps") and pass `--model <slug>` (run `agy models` if unsure of the exact current slug; display names are also resolved dynamically via `agy models` by `handoff.exe`, and `AGY_HANDOFF_DEFAULT_MODEL` overrides the CLI fallback default):
     - **Light** (trivial reads, doc tweaks, running existing tests, quick verification) → e.g. `gemini-helium-low` or `gemini-helium-medium`
     - **Standard** (routine implementation, surgical fixes, iterative coding/testing) → e.g. `gemini-helium-high` *(CLI fallback default)*
     - **Complex** (cross-module design, multi-file refactor, tricky debugging) → e.g. `gemini-4-neon-high`
     - **Architecture / Deep Audit** (long-horizon design, security-critical review, stuck root-cause) → e.g. `gemini-4-carbon-high`
     - **Orchestrator** (mixed planner+executor continuation in one window) → e.g. `gemini-pro-orchestrator-neon` (or `gemini-pro-orchestrator`)
   - **Single-writer invariant**: Once `--relay` succeeds, do **NOT** make any further file edits or git operations in this session, so the outgoing and incoming agents never race on the working tree.
   - **CRITICAL**: Never use double-quoted `@" ... "@`, which silently expands and corrupts `$variables` and `$(...)` subexpressions inside code snippets.
   - *Tip*: Manual `handoff` with no arguments still copies only the latest raw `PLANNER_RESPONSE` to the clipboard without creating a file. To re-copy or re-relay the latest saved handoff later, run `handoff --last` or `handoff --last --relay --open`.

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
   '@ | handoff --stdin --save --relay --open --model <chosen-model-slug>
   ```
   *(If the user explicitly asks for clipboard-only / manual paste without opening a new conversation, omit `--relay --open`.)*

4. **Response Protocol (Strict Context Protection)**:
   - **NEVER output the full handoff prompt in the chat response.** The content is already in the clipboard, saved on disk, and sent to the relayed conversation; printing it in chat bloats and pollutes the context window.
   - Output only a concise confirmation (2 to 3 sentences):
     - Saved file path reported by `handoff` (as a clickable `file://` link), character count, and—when relayed—the new conversation ID, **selected model + 1-clause rationale**, resume command (`agy --conversation <id>`), and Herdr terminal name (if opened).
     - A brief 1-sentence summary of the Git branch/WIP state and immediate next step.
     - If `--relay` was skipped or failed, note that the handoff is ready in the clipboard (`Ctrl+V` or `handoff --last` / `handoff --last --relay --open`).
