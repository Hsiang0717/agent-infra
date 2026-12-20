---
trigger: always_on
description: "Enforce Windows pwsh environment, agent-native CLI tools (rg, fd, jq, lsj, outline), and autonomous helper bootstrap protocol"
---

# CLI Toolchain & Agent-Native Environment Protocol

- **Shell Scope:** Local Windows runs PowerShell 7 (`pwsh`): use PowerShell syntax (`$env:VAR = "value"`, `Get-Command`), never Bash (`export`, `which`); on PowerShell 5.1 fallback, chain with `;` + `$LASTEXITCODE`. In remote/Linux sessions, use POSIX syntax while keeping the native-tool boundaries below.
- **Native Tools First (Zero Raw Dumps):**
  - **Discovery:** `lsj [path]`, `topj [count] [path]`, `fd [pattern]`. Never `Get-ChildItem`, `dir`, `ls`, or `tree`.
  - **Read & Search:** `read_file` (`outline <file>` first on large files) and `rg -n <pattern> <path>` (always pass explicit `<path>` so `rg` never blocks on stdin). Never `cat`, `type`, `Get-Content`, or `Select-String`.
  - **VCS:** `git status -s`.
- **Agent-Native Helpers (`AgentHelpers` pwsh module):**
  - `lsj [path]` / `topj [count] [path]` / `outline <file>`: Compact directory JSON, large-file radar (auto-excludes `.git`/`node_modules`/`.venv`), and structural code outline.
  - `verifyj <label> <cmd...>`: 1-line JSON on pass; ANSI-stripped error excerpt + full log path on fail (preserves `$LASTEXITCODE`). Prefer `task verify:fast|scope|full|smoke` when `Taskfile.yml` exists.
  - `pingj [url]` / `portj <port>` / `psj [name] [top]` / `killp <target>`: Compact JSON HTTP probe, port owner, memory-ranked process list, and quiet kill.
  - `start-gui <path> [args] [workdir]`: Launch GUI apps into active desktop (`WinSta0\Default`).
- **Missing Helper Bootstrap:** If any helper raises `CommandNotFoundException`, NEVER degrade to `Get-ChildItem`/`dir`/`tree` — run `Import-Module AgentHelpers` (or re-install via `<agent-infra>\profile\install-module.ps1 -Copy`) and retry.
