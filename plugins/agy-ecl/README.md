# agy-ecl: External Cognitive Layer Plugin

`agy-ecl` is an agent-native cognitive infrastructure plugin that shifts discovery and invariant resolution from read-time brute-force search to write-time causal clusters.

---

## Features

1. **Causal Closure Modeling**: Groups code by operational side-effects rather than directory mirroring.
2. **Deterministic AST Synchronization**: Uses `ast-grep` to keep `#L{start}-{end}` coordinates synchronized with 0 Token cost.
3. **Three-Tier Progressive Disclosure**: Enforces L0 (Index) ➔ L1 (Domain) ➔ L2 (Surgical Slice) reading protocol to eliminate context pollution.
4. **Institutional Memory Loop**: Anchors defensive invariants and lessons learned directly inside the relevant code clusters.

---

## Ledger Structure

```
.agent/
└── ecl.yaml              # Single-file Causal & Invariant Ledger (queried via rg / PreInvocation hook)
```

---

## Commands & Skills

- `/ecl-bootstrap [src_dir]`: Scans codebase (delegated to `self` subagent) and initializes `.agent/ecl.yaml` with LLM-enriched causal clusters.
- `/ecl-sync`: Recalibrates physical line numbers (`#L{start}-{end}`) in `.agent/ecl.yaml` using `ast-grep` with zero token cost.
- `/ecl-learn [incident_summary]`: Distills bug fix lessons into non-negotiable architectural invariants in relevant cluster rules.
