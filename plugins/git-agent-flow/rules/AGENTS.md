# Git Engineering & Conventional Commit Protocol (AAEP Edition)

This protocol governs version control operations, branch lifecycles, and commit hygiene under the Autonomous Agent Engineering Protocol (AAEP).

## 1. Branch Protection & Semantic Isolation (Strict Guardrail)
- **Zero Direct Commits on Main**: `main` and `master` represent production ground truth. Direct commits or unstaged experiments on main/master are strictly forbidden.
- **Autonomous Branch-Off**: Before modifying code or staging commits, empirically check current branch (`git branch --show-current`) and working tree (`git status -s`). If on `main` or `master`:
  - When clean, branch off immediately to a dedicated semantic topic branch (`git checkout -b <type>/<short-description>`; types: `feat/*`, `fix/*`, `refactor/*`, `perf/*`, `docs/*`, `chore/*`).
  - When pre-existing uncommitted user edits are already present on `main`/`master` (or the user explicitly asks for an in-place edit), confirm before switching branches so in-progress work is never displaced silently.
- **Short-Lived Topic Branches**: Scope branches strictly to the active task boundary; rebase against upstream (`git fetch && git rebase origin/main`) to maintain clean linear history.

## 2. Diff Hygiene & Atomic Conventional Commits
- **Minimal Diff & Secret Hygiene**: Never bundle unrelated modules, speculative refactoring, bulk formatting, `.env`/credentials, or temporary scratch files into commits.
- **Empirical Style Alignment**: Inspect `git log -n 5 --oneline` to match repository convention (`<type>(<scope>): <imperative-subject>` vs `<type>: <imperative-subject>`), using standard types (`feat`, `fix`, `refactor`, `perf`, `docs`, `test`, `chore`).
- **Pre-Commit Verification & Clean Closure**: Verify syntax/AST validity before staging (`git add <files>` ➔ `git commit -m "..."`), then confirm clean working tree via `git status -s`.

## 3. Linear History & Non-Interactive Consolidation
- **Zero Interactive Rebase**: Never execute interactive `git rebase -i` or `git commit` without `-m` in autonomous sessions (prevents TTY editor hanging).
- **Soft-Reset Consolidation**: To squash fragmented WIP commits before merging, rebase onto `origin/main` first or reset strictly to the branch fork point (`git reset --soft $(git merge-base HEAD origin/main)`) and re-commit atomically—never run `git reset --soft origin/main` on an un-rebased branch (doing so stages inverse deletions of newer upstream commits).
