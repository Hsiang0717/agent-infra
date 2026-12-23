"""Reusable 4-stage anti-bloat pipeline for `run_workflow`.

Each stage executes in a fresh, isolated agent conversation and passes only a
structured 5-section Handoff JSON payload to the next stage:
  Discover -> Plan -> Implement -> Verify (with optional fresh Fix loop)

Usage via `run_workflow`:
  run_workflow(
      ScriptPath="<path>/handoff_pipeline/workflow.py",
      Description="Handoff pipeline: <task>",
      Args={
          "goal": "Describe the task and acceptance criteria",
          "scope": "Optional directory/module hint",
          "verify_cmd": "Optional explicit verification command",
          "dry_run": False,
          "max_fix_rounds": 1,
      },
  )
"""

import json

_args = args if "args" in globals() and isinstance(args, dict) else {}

goal = str(_args.get("goal", "")).strip()
if not goal:
    raise ValueError("args.goal is required and must be a non-empty string.")

scope_hint = str(_args.get("scope", "")).strip()
verify_cmd = str(_args.get("verify_cmd", "")).strip()
dry_run = bool(_args.get("dry_run", False))
max_fix_rounds = max(int(_args.get("max_fix_rounds", 1)), 0)

discover_model = str(_args.get("discover_model", "flash")).strip() or "flash"
plan_model = str(_args.get("plan_model", "inherit")).strip() or "inherit"
implement_model = str(_args.get("implement_model", "inherit")).strip() or "inherit"
verify_model = str(_args.get("verify_model", "flash")).strip() or "flash"

max_tokens = _args.get("max_tokens", 1_500_000)
max_agents = _args.get("max_agents", 6)
max_seconds = _args.get("max_seconds", 900)

HANDOFF_SCHEMA = {
    "type": "object",
    "properties": {
        "goal": {"type": "string", "description": "Restated target outcome and acceptance criteria."},
        "causal_context": {
            "type": "string",
            "description": "Root cause, key constraints, and design rationale discovered so far.",
        },
        "ruled_out_traps": {
            "type": "array",
            "items": {"type": "string"},
            "description": "Failed or rejected approaches (with reasons) the next stage must not repeat.",
        },
        "state_snapshot": {
            "type": "object",
            "properties": {
                "branch": {"type": "string"},
                "modified_files": {"type": "array", "items": {"type": "string"}},
                "verification_status": {"type": "string"},
            },
            "required": ["branch", "modified_files", "verification_status"],
        },
        "priority_files": {
            "type": "array",
            "items": {"type": "string"},
            "description": "Exact coordinates as '<path> (L<start>-L<end>): <what to inspect>'.",
        },
        "next_actions": {
            "type": "array",
            "items": {"type": "string"},
            "description": "Concrete, ordered actions for the next stage.",
        },
    },
    "required": [
        "goal",
        "causal_context",
        "ruled_out_traps",
        "state_snapshot",
        "priority_files",
        "next_actions",
    ],
}

VERIFY_SCHEMA = {
    "type": "object",
    "properties": {
        "passed": {"type": "boolean"},
        "summary": {"type": "string"},
        "issues": {"type": "array", "items": {"type": "string"}},
        "handoff": HANDOFF_SCHEMA,
    },
    "required": ["passed", "summary", "issues", "handoff"],
}


def fmt_handoff(data):
    return json.dumps(data, ensure_ascii=False, indent=2)


async def run_pipeline(budget_scope):
    scope_line = f"Scope hint: {scope_hint}" if scope_hint else "Scope hint: auto-detect from repo"
    verify_line = (
        f"Preferred verification command: {verify_cmd}"
        if verify_cmd
        else "Preferred verification command: detect from project config (Taskfile, Cargo, package.json, pytest, etc.)"
    )

    phase("Discover")
    discover_prompt = f"""Discover context for the task (STRICTLY READ-ONLY — do not edit files).
Goal: {goal}
{scope_line}
{verify_line}

Inspect git branch/status and locate the exact files, callers, tests, and constraints.
Return a concise 5-section handoff JSON with exact line coordinates so the Plan stage can start with zero re-searching.
Do NOT paste large code blocks."""
    discovery = await agent(
        discover_prompt,
        schema=HANDOFF_SCHEMA,
        role="Discover context",
        model=discover_model,
    )
    log(f"Discover done | tokens={tokens_used(budget_scope)['total_tokens']}")

    phase("Plan")
    plan_prompt = f"""Create a minimal, surgical execution plan from the Discovery handoff (STRICTLY READ-ONLY — do not edit files).
{verify_line}

Input Handoff JSON:
{fmt_handoff(discovery)}

Output a refined 5-section handoff JSON where `next_actions` contains exact ordered edits and verification commands.
Carry forward all valid `ruled_out_traps` and `priority_files`."""
    plan = await agent(
        plan_prompt,
        schema=HANDOFF_SCHEMA,
        role="Plan minimal edits",
        model=plan_model,
    )
    log(f"Plan done | tokens={tokens_used(budget_scope)['total_tokens']}")

    if dry_run:
        return {
            "status": "dry_run",
            "passed": None,
            "summary": "Dry run completed after Discover and Plan; no files edited.",
            "tokens": tokens_used(budget_scope),
            "handoff": plan,
        }

    phase("Implement")
    implement_prompt = f"""Execute the surgical edits specified in the Plan handoff.
- Stay strictly within scope; avoid drive-by refactors.
- Run quick static checks relevant to your edits before finishing.
- Update `state_snapshot` using live `git branch --show-current` and `git status -s`.
- Record any failed attempts in `ruled_out_traps`.

Input Handoff JSON:
{fmt_handoff(plan)}

Return the updated 5-section handoff JSON for the Verify stage."""
    current_handoff = await agent(
        implement_prompt,
        schema=HANDOFF_SCHEMA,
        role="Implement changes",
        model=implement_model,
    )
    log(f"Implement done | tokens={tokens_used(budget_scope)['total_tokens']}")

    verification = None
    for attempt in range(max_fix_rounds + 1):
        phase(f"Verify #{attempt + 1}")
        verify_prompt = f"""Verify the changes against the goal (DO NOT edit source files).
Goal: {goal}
{verify_line}

Input Handoff JSON:
{fmt_handoff(current_handoff)}

Run the real verification command(s) and inspect `git diff --stat`.
- If everything passes and meets acceptance criteria, set `passed: true` and `issues: []`.
- Otherwise, set `passed: false`, list concrete root-cause `issues`, and put exact fix coordinates in `handoff`."""
        verification = await agent(
            verify_prompt,
            schema=VERIFY_SCHEMA,
            role=f"Verify changes #{attempt + 1}",
            model=verify_model,
        )
        log(
            f"Verify #{attempt + 1} passed={verification['passed']} "
            f"| tokens={tokens_used(budget_scope)['total_tokens']}"
        )

        if verification["passed"] or attempt >= max_fix_rounds:
            break

        phase(f"Fix #{attempt + 1}")
        fix_prompt = f"""Fix ONLY the verification issues listed below in a clean, minimal diff.
Issues:
{json.dumps(verification['issues'], ensure_ascii=False, indent=2)}

Input Handoff JSON:
{fmt_handoff(verification['handoff'])}

Record what failed and why in `ruled_out_traps`, run a quick local check, and return the updated handoff JSON."""
        current_handoff = await agent(
            fix_prompt,
            schema=HANDOFF_SCHEMA,
            role=f"Fix issues #{attempt + 1}",
            model=implement_model,
        )
        log(f"Fix #{attempt + 1} done | tokens={tokens_used(budget_scope)['total_tokens']}")

    return {
        "status": "passed" if verification["passed"] else "failed",
        "passed": verification["passed"],
        "summary": verification["summary"],
        "issues": verification["issues"],
        "tokens": tokens_used(budget_scope),
        "handoff": verification["handoff"],
    }


try:
    result = await with_budget(
        run_pipeline,
        max_tokens=max_tokens,
        max_agents=max_agents,
        max_seconds=max_seconds,
    )
    print(json.dumps(result, ensure_ascii=False, indent=2))
except BudgetExceeded as exc:
    log(f"Pipeline stopped by budget: {exc}")
    print(
        json.dumps(
            {
                "status": "budget_exceeded",
                "passed": False,
                "summary": str(exc),
                "tokens": tokens_used(),
            },
            ensure_ascii=False,
            indent=2,
        )
    )
