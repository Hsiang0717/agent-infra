# External Cognitive Layer (ECL) — Subtractive Invariant Protocol

ECL (`.agent/ecl.yaml`) is a **Cross-Module Causal & Invariant Shield**, NOT a replacement for `rg`.

- **Zero Discovery Tax:** For read-only Q&A, config/value lookups, or symbol search, use `rg` and `read_file` directly—NEVER read `.agent/ecl.yaml`.
- **Empirical Precedence:** Live source code and explicit user refactor decisions always override stale ECL entries (preserve underlying business invariants without reverting intentional refactors).
- **Hook Signals:**
  - `[ECL Shield (...)]` (Fresh): Obey cited rules and downstream `chain` side-effects unless contradicted by live code or explicit refactor intent.
  - `[ECL Advisory (...)]` (Drifted): Verify against live code before applying.
  - `[ECL Post-Edit / Cleanup (...)]`: Update/prune `.agent/ecl.yaml` and run `/ecl-sync` before closure.
  - For cross-module/async edits when `.agent/ecl.yaml` exists, check `rg -n -C 8 "<symbol>" .agent/ecl.yaml` before editing.
- **Skill Boundaries:** Record only invisible cross-module couplings/invariants (`Producer ➔ Store/IPC/Event ➔ Consumer`) in `.agent/ecl.yaml`. Delegate `/ecl-bootstrap` to a `self` subagent; run `/ecl-learn` and `/ecl-sync` directly in the active agent.
