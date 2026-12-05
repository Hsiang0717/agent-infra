---
name: verify-harness
description: >-
  Design, bootstrap, or audit an Agent-First Verification Harness for any project
  (Python, TypeScript/JS, Rust, Go, or polyglot). Generates a standardized Taskfile.yml
  (verify:fast, verify:scope, verify:full, verify:smoke), low-noise fail-fast runners,
  custom ast-grep remediation lints, and anti-reward-hacking guardrails.
---

# Verification Harness Blueprint (`verify-harness`)

Use this skill when bootstrapping verification for a new project, retrofitting a legacy repo so an AI agent can verify changes autonomously, or fixing noisy/flaky/mock-heavy test suites.

---

## 1. Core Contract: Unified 4-Entrypoint `Taskfile.yml`

Every project—regardless of language—exposes the same 4 verification entrypoints at repo root via `Taskfile.yml`:

| Command | Latency Budget | Purpose |
| :--- | :--- | :--- |
| `task verify:fast` | **< 5s** | Inner loop after every code edit: static lint + typecheck + fail-fast unit tests. |
| `task verify:scope -- <target>` | **< 3s** | Targeted single-file / single-module / single-test verification (`{{.CLI_ARGS}}`). |
| `task verify:full` | **< 60s** | Pre-commit / closure gate: full test suite + build + structural/arch lint (`ast-grep scan`). |
| `task verify:smoke` | **Project-dependent** | Ground truth probe: real CLI / server / GUI execution + cleanup (no mock-only proof). |

### Context-Efficient Backpressure Rules
1. **Silent success, focused failure**: Wrap noisy commands with `verifyj <label> <cmd...>` (Windows `pwsh` AgentHelpers) or quiet flags (`-q`, `--reporter=dot`). Never flood the context window with hundreds of passing lines.
2. **Fail-fast in inner loops**: Use `pytest -x`, `vitest run --bail=1`, `jest --bail`, `go test -failfast`, or `cargo test --no-fail-fast` omitted so the agent fixes one root cause at a time.
3. **Zero interactive watch modes**: Always pass non-interactive / CI flags (`vitest run`, `CI=true`, `--no-watch`).
4. **Deterministic cleanup**: Every `verify:smoke` that starts a server or process MUST tear it down in a `finally`/`defer` block (`killp` or PID cleanup).

---

## 2. Polyglot Toolchain Matrix (Tier 0 → Tier 1 → Tier 2)

Choose the stack(s) present in the repo. For polyglot repos, create namespaced sub-tasks (`verify:fast:py`, `verify:fast:ts`, `verify:fast:rs`) and aggregate them under `verify:fast` / `verify:full`.

### Python (`uv`)
- **Tier 0 (Static)**: `uvx ruff check .` + `uvx ty check` (or `uv run pyright`)
- **Tier 1 (Fast Test)**: `uv run pytest -q -x --tb=short -m "not slow"`
- **Tier 1 (Scope)**: `uvx ruff check {{.CLI_ARGS}}` + `uv run pytest -q -x --tb=short {{.CLI_ARGS}}`
- **Tier 1 (Full)**: `uvx ruff check .` + `uv run pytest -q --tb=short` + `ast-grep scan` (if `sgconfig.yml` exists)
- **Tier 2 (Smoke)**: Execute real entrypoint (`uv run python -m <pkg> --help` or start app + `pingj` + `killp`).

### TypeScript / JavaScript (`pnpm`)
- **Tier 0 (Static)**: `pnpm exec biome check .` (or `oxlint` / `eslint --max-warnings=0`) + `pnpm exec tsc --noEmit`
- **Tier 1 (Fast Test)**: `pnpm exec vitest run --bail=1 --reporter=dot` (or `jest --bail --silent`)
- **Tier 1 (Scope)**: `pnpm exec tsc --noEmit` + `pnpm exec vitest run --bail=1 {{.CLI_ARGS}}`
- **Tier 1 (Full)**: lint + `tsc --noEmit` + full tests + `pnpm build` + `ast-grep scan`
- **Tier 2 (Smoke)**: Build/start preview server, verify HTTP health (`pingj`) or `/browser` console/network check, then kill server.

### Rust (`cargo`)
- **Tier 0 (Static)**: `cargo check --all-targets` / `cargo clippy --all-targets -- -D warnings`
- **Tier 1 (Fast Test)**: `cargo test -q --lib`
- **Tier 1 (Scope)**: `cargo test -q {{.CLI_ARGS}}`
- **Tier 1 (Full)**: `cargo clippy --all-targets -- -D warnings` + `cargo test -q` + `ast-grep scan`
- **Tier 2 (Smoke)**: Run compiled binary against real fixture inputs and assert exit code + stdout/stderr contract.

### Go (`go`)
- **Tier 0 (Static)**: `go vet ./...` (+ `golangci-lint run --fast` if installed)
- **Tier 1 (Fast Test)**: `go test -failfast -short ./...`
- **Tier 1 (Scope)**: `go test -failfast {{.CLI_ARGS}}`
- **Tier 1 (Full)**: `go vet ./...` + `go test -race ./...` + `go build ./...`

---

## 3. Starter `Taskfile.yml` Template (Windows `pwsh` + Cross-Platform Friendly)

```yaml
version: '3'

# Note: `task` executes commands through its built-in POSIX shell (`mvdan/sh`), even on Windows.
# For multi-step PowerShell logic (e.g. calling `verifyj`), put the logic in `scripts/verify.ps1`
# and invoke it via `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/verify.ps1 -Mode <mode>`
# to avoid shell-quoting conflicts.
tasks:
  verify:fast:
    desc: "Fast inner-loop check (<5s): lint, typecheck, fail-fast unit tests"
    cmds:
      - echo "Replace with stack-specific Tier 0 + Tier 1 fast checks"

  verify:scope:
    desc: "Scoped verification for a single file or test target: task verify:scope -- <target>"
    preconditions:
      - sh: 'test -n "{{.CLI_ARGS}}"'
        msg: "Pass a target after -- (e.g. task verify:scope -- tests/foo_test.py)"
    cmds:
      - echo "Scoped target: {{.CLI_ARGS}}"

  verify:full:
    desc: "Pre-commit / closure gate: full tests, build, and structural lint"
    cmds:
      - task: verify:fast
      # Add full test suite, build, and `ast-grep scan` here

  verify:smoke:
    desc: "Ground-truth runtime smoke probe (real CLI/API/GUI execution + cleanup)"
    cmds:
      - echo "Replace with real runtime probe"
```

---

## 4. Custom Structural Lints with Remediation Instructions (`ast-grep`)

When an agent repeats an architectural mistake twice (layer violation, forbidden API, suppression spam), convert it into an `ast-grep` rule whose `message` embeds an explicit **Remediation Instruction** telling the agent *how* to fix it cleanly.

```yaml
# sgconfig.yml
ruleDirs:
  - .agents/lint-rules
```

```yaml
# .agents/lint-rules/no-suppression-spam.yml (Example for TypeScript)
id: no-ts-ignore-bypass
language: TypeScript
severity: error
rule:
  kind: comment
  regex: "@ts-(ignore|nocheck)"
message: >-
  Type-check suppression (@ts-ignore / @ts-nocheck) is forbidden.
  Remediation: Fix the underlying type contract or narrow with a proper type guard.
  If a third-party type definition is genuinely broken, add a local .d.ts declaration instead of suppressing checks.
```

---

## 5. Test Design & Anti-Reward-Hacking Checklist

Before considering a project's test suite "agent-ready":
1. **No Tautological / Over-Mocked Tests**:
   - Pure functions/parsers/state machines → fast Unit Tests covering edge cases & invalid inputs.
   - Module boundaries (DB, filesystem, HTTP, IPC, CLI) → Integration/Contract Tests using real lightweight doubles (in-memory SQLite, temp dirs, local HTTP servers), not mocked internal collaborators.
2. **Fail-First Regression Rule**:
   - Every bug fix adds a minimal regression test that reproduces the failure *before* the fix is applied.
3. **Anti-Reward-Hacking Invariants**:
   - Never weaken existing assertions (e.g., changing exact equality to truthy/non-null) just to pass a run.
   - Never add `skip`/`xfail`/`#[ignore]` or silence linters (`# noqa`, `# type: ignore`, `@ts-ignore`, `eslint-disable`) without an explicit, justified architectural reason.
   - Never relax `tsconfig.json`, `ruff.toml`, `Cargo.toml` lints, or coverage thresholds to hide a failure.

---

## 6. Execution Workflow When Invoked

1. **Inspect** repo root (`lsj`) and detect language manifests (`pyproject.toml`, `package.json`, `Cargo.toml`, `go.mod`, existing `Taskfile.yml`, CI workflows).
2. **Audit** existing lint/test/build commands and identify gaps (missing fast inner loop, noisy logs, missing fail-fast, missing smoke probe, missing structural rules).
3. **Propose & Generate** minimal `Taskfile.yml` (+ optional `sgconfig.yml` / smoke script) aligned with the project's actual toolchain—never invent uninstalled tools without checking `Get-Command`.
4. **Verify Empirically**: Run `task verify:fast` and `task verify:full` directly to prove every generated task executes cleanly and returns low-noise output.
