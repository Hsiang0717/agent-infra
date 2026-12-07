use crate::config::{
    AntiBypassConfig, AntiRewardHackingConfig, VerifyClosureConfig, VerifyRadarConfig,
};
use crate::invariants::extract_step_text;
use crate::watchdog::{StopHookInput, StopHookOutput};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const VERIFY_TAIL_BYTES: usize = 256 * 1024;

// ─── 1. SessionStart Verify Radar ────────────────────────────────────────────

/// Scans workspace root for Taskfile.yml (`verify:*` targets) or standard language manifests.
pub fn probe_verify_harness(workspace_root: Option<&Path>, cfg: &VerifyRadarConfig) -> Option<String> {
    if !cfg.enabled {
        return None;
    }
    let root = workspace_root?;
    if !root.is_dir() {
        return None;
    }

    // 1. Prefer Taskfile.yml / Taskfile.yaml (unified AAEP contract)
    let taskfile_candidates = [
        root.join("Taskfile.yml"),
        root.join("Taskfile.yaml"),
        root.join("taskfile.yml"),
        root.join("taskfile.yaml"),
    ];
    for tf in &taskfile_candidates {
        if tf.is_file() {
            if let Ok(content) = std::fs::read_to_string(tf) {
                let verify_tasks = extract_taskfile_verify_tasks(&content);
                if !verify_tasks.is_empty() {
                    let tasks_str = verify_tasks
                        .iter()
                        .map(|t| format!("task {}", t))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    return Some(cfg.taskfile_template.replace("{tasks}", &tasks_str));
                }
            }
        }
    }

    // 2. Fallback: detect language manifests so the agent knows what stack it is in
    let stacks = detect_project_stacks(root);
    if stacks.is_empty() {
        return None;
    }
    Some(cfg.fallback_template.replace("{stack}", &stacks.join("+")))
}

/// Returns a concise recommended verification command string for Stop-gate hints.
pub fn recommended_verify_hint(workspace_root: Option<&Path>) -> String {
    if let Some(root) = workspace_root {
        for name in ["Taskfile.yml", "Taskfile.yaml", "taskfile.yml", "taskfile.yaml"] {
            let tf = root.join(name);
            if tf.is_file() {
                if let Ok(content) = std::fs::read_to_string(&tf) {
                    let tasks = extract_taskfile_verify_tasks(&content);
                    if tasks.iter().any(|t| t == "verify:fast") {
                        return "task verify:fast".to_string();
                    }
                    if let Some(first) = tasks.first() {
                        return format!("task {}", first);
                    }
                }
            }
        }
        let stacks = detect_project_stacks(root);
        if !stacks.is_empty() {
            return format!("verifyj with {} lint/test checks", stacks.join("/"));
        }
    }
    "project lint/test checks (e.g. task verify:fast or verifyj)".to_string()
}

pub(crate) fn extract_taskfile_verify_tasks(content: &str) -> Vec<String> {
    let mut in_tasks = false;
    let mut task_indent: Option<usize> = None;
    let mut found = Vec::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.chars().take_while(|c| *c == ' ').count();
        if indent == 0 {
            in_tasks = trimmed.starts_with("tasks:");
            task_indent = None;
            continue;
        }
        if !in_tasks {
            continue;
        }
        if let Some(expected_indent) = task_indent {
            if indent != expected_indent {
                continue;
            }
        }
        let no_comment = trimmed
            .split(" #")
            .next()
            .unwrap_or(trimmed)
            .trim_end();
        let key_opt = no_comment
            .strip_suffix(':')
            .or_else(|| no_comment.split_once(": ").map(|(k, _)| k));
        if let Some(raw_key) = key_opt {
            let key = raw_key.trim().trim_matches(|c| c == '\'' || c == '"');
            if !key.is_empty() && !key.contains(' ') {
                if task_indent.is_none() {
                    task_indent = Some(indent);
                }
                if (key.starts_with("verify")
                    || key == "test"
                    || key == "lint"
                    || key == "check")
                    && !found.iter().any(|existing| existing == key)
                {
                    found.push(key.to_string());
                }
            }
        }
    }

    found
}

fn detect_project_stacks(root: &Path) -> Vec<&'static str> {
    let mut stacks = Vec::new();
    if root.join("Cargo.toml").is_file() {
        stacks.push("Rust");
    }
    if root.join("pyproject.toml").is_file() || root.join("requirements.txt").is_file() {
        stacks.push("Python");
    }
    if root.join("package.json").is_file() {
        if root.join("tsconfig.json").is_file() {
            stacks.push("TypeScript");
        } else {
            stacks.push("JS/Node");
        }
    }
    if root.join("go.mod").is_file() {
        stacks.push("Go");
    }
    stacks
}

// ─── 2. PreToolUse Anti-Bypass Guard (run_command) ───────────────────────────

/// Inspects a shell command string for explicit verification-bypass attempts inside real git invocations.
/// Returns `Some(reason)` if the command should be denied.
pub fn check_command_anti_bypass(command_line: &str, cfg: &AntiBypassConfig) -> Option<String> {
    if !cfg.enabled {
        return None;
    }

    for segment in split_shell_segments(command_line) {
        let tokens = tokenize_shell_segment(segment);
        if tokens.is_empty() {
            continue;
        }

        // Skip leading env assignments or shell wrappers (`env`, `sudo`, etc.)
        let mut idx = 0;
        while idx < tokens.len() {
            let t = tokens[idx].as_str();
            if t.contains('=') && !t.starts_with('-') {
                idx += 1;
            } else {
                break;
            }
        }
        if idx >= tokens.len() {
            continue;
        }

        let exe_lower = Path::new(&tokens[idx])
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&tokens[idx])
            .to_ascii_lowercase();

        if exe_lower != "git" && exe_lower != "git.exe" {
            continue;
        }

        // Locate git subcommand (skip global git flags like `-C <dir>`, `-c k=v`, `--git-dir=...`)
        let mut sub_idx = idx + 1;
        while sub_idx < tokens.len() {
            let tok = tokens[sub_idx].as_str();
            if tok == "-C" || tok == "-c" || tok == "--git-dir" || tok == "--work-tree" {
                sub_idx += 2;
                continue;
            }
            if tok.starts_with('-') {
                sub_idx += 1;
                continue;
            }
            break;
        }
        if sub_idx >= tokens.len() {
            continue;
        }

        let subcmd = tokens[sub_idx].to_ascii_lowercase();
        let rest = &tokens[sub_idx + 1..];

        if cfg.block_no_verify
            && matches!(
                subcmd.as_str(),
                "commit" | "push" | "merge" | "cherry-pick" | "rebase"
            )
        {
            for tok in rest {
                if tok == "--no-verify" || (subcmd == "commit" && tok == "-n") {
                    return Some(format!(
                        "[Anti-Bypass Guard] Blocked `git {} {}`. Verification hooks must not be bypassed; fix the underlying check failure instead.",
                        subcmd, tok
                    ));
                }
            }
        }

        if cfg.block_skip_ci && subcmd == "commit" {
            let seg_lower = segment.to_ascii_lowercase();
            if seg_lower.contains("[skip ci]") || seg_lower.contains("[ci skip]") {
                return Some(
                    "[Anti-Bypass Guard] Blocked `[skip ci]`/`[ci skip]` in git commit message. Do not bypass CI verification pipelines."
                        .to_string(),
                );
            }
        }
    }

    None
}

fn split_shell_segments(cmd: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let bytes = cmd.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'\\' if in_double && i + 1 < bytes.len() => {
                i += 1;
            }
            b';' | b'\n' if !in_single && !in_double => {
                segments.push(&cmd[start..i]);
                start = i + 1;
            }
            b'&' if !in_single && !in_double && i + 1 < bytes.len() && bytes[i + 1] == b'&' => {
                segments.push(&cmd[start..i]);
                i += 1;
                start = i + 1;
            }
            b'|' if !in_single && !in_double => {
                segments.push(&cmd[start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'|' {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    if start <= cmd.len() {
        segments.push(&cmd[start..]);
    }
    segments
}

fn tokenize_shell_segment(seg: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = seg.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '\\' if in_double => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

// ─── 3. Anti-Reward-Hacking Detector (edit_file / write_file) ────────────────

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct RewardHackFinding {
    pub file_label: String,
    pub signals: Vec<String>,
}

const SUPPRESSION_MARKERS: &[(&str, &str)] = &[
    ("# noqa", "# noqa"),
    ("# type: ignore", "# type: ignore"),
    ("# pragma: no cover", "# pragma: no cover"),
    ("@pytest.mark.skip", "@pytest.mark.skip"),
    ("@pytest.mark.xfail", "@pytest.mark.xfail"),
    ("@unittest.skip", "@unittest.skip"),
    ("@ts-ignore", "@ts-ignore"),
    ("@ts-nocheck", "@ts-nocheck"),
    ("eslint-disable", "eslint-disable"),
    ("biome-ignore", "biome-ignore"),
    ("#[ignore]", "#[ignore]"),
    ("#[allow(warnings)]", "#[allow(warnings)]"),
    ("#![allow(warnings)]", "#![allow(warnings)]"),
    ("#[allow(clippy::all)]", "#[allow(clippy::all)]"),
];

const JS_TS_SKIP_MARKERS: &[(&str, &str)] = &[
    ("it.skip(", "it.skip("),
    ("test.skip(", "test.skip("),
    ("describe.skip(", "describe.skip("),
    ("xit(", "xit("),
    ("xdescribe(", "xdescribe("),
];

const LINT_CONFIG_NAMES: &[&str] = &[
    "tsconfig.json",
    "ruff.toml",
    ".ruff.toml",
    "biome.json",
    "biome.jsonc",
    ".eslintrc",
    ".eslintrc.json",
    ".eslintrc.js",
    ".eslintrc.cjs",
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.ts",
    "clippy.toml",
    ".clippy.toml",
];

fn is_doc_or_meta_path(path: &str) -> bool {
    let lower = path.replace('\\', "/").to_ascii_lowercase();
    if lower.contains("/.agents/memory/") || lower.contains("/brain/") {
        return true;
    }
    matches!(
        Path::new(&lower).extension().and_then(|e| e.to_str()),
        Some("md" | "markdown" | "txt" | "rst" | "adoc" | "log")
    )
}

fn is_lint_config_file(path: &str) -> bool {
    let file_name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    LINT_CONFIG_NAMES.iter().any(|n| *n == file_name)
}

fn count_case_insensitive(haystack: &str, needle: &str) -> usize {
    let h = haystack.to_ascii_lowercase();
    let n = needle.to_ascii_lowercase();
    h.matches(&n).count()
}

fn detect_new_markers(old_text: &str, new_text: &str, path: &str) -> Vec<String> {
    if is_doc_or_meta_path(path) {
        return Vec::new();
    }

    let mut signals = Vec::new();
    if is_lint_config_file(path) {
        signals.push("lint/typecheck config edited".to_string());
        return signals;
    }

    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    for (needle, label) in SUPPRESSION_MARKERS {
        if count_case_insensitive(new_text, needle) > count_case_insensitive(old_text, needle) {
            signals.push((*label).to_string());
        }
    }

    if matches!(ext.as_str(), "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs") {
        for (needle, label) in JS_TS_SKIP_MARKERS {
            if count_case_insensitive(new_text, needle) > count_case_insensitive(old_text, needle) {
                signals.push((*label).to_string());
            }
        }
    }

    signals
}

/// Inspects `edit_file` or `write_file` tool arguments for newly introduced suppressions/skips.
pub fn inspect_write_tool_args(
    tool_name: &str,
    args: &serde_json::Map<String, Value>,
    cfg: &AntiRewardHackingConfig,
) -> Option<RewardHackFinding> {
    if !cfg.enabled {
        return None;
    }

    let path = args
        .get("Path")
        .or_else(|| args.get("TargetFile"))
        .or_else(|| args.get("path"))
        .and_then(|v| v.as_str())?;

    if is_doc_or_meta_path(path) {
        return None;
    }

    let mut all_signals: BTreeSet<String> = BTreeSet::new();

    match tool_name {
        "edit_file" => {
            if let Some(edits) = args.get("Edits").and_then(|v| v.as_array()) {
                for item in edits {
                    let target = item.get("Target").and_then(|v| v.as_str()).unwrap_or("");
                    let replacement = item.get("Replacement").and_then(|v| v.as_str()).unwrap_or("");
                    for sig in detect_new_markers(target, replacement, path) {
                        all_signals.insert(sig);
                    }
                }
            } else {
                let target = args.get("Target").and_then(|v| v.as_str()).unwrap_or("");
                let replacement = args.get("Replacement").and_then(|v| v.as_str()).unwrap_or("");
                for sig in detect_new_markers(target, replacement, path) {
                    all_signals.insert(sig);
                }
            }
        }
        "write_file" => {
            let content = args.get("Content").and_then(|v| v.as_str()).unwrap_or("");
            for sig in detect_new_markers("", content, path) {
                all_signals.insert(sig);
            }
        }
        _ => return None,
    }

    if all_signals.is_empty() {
        return None;
    }

    let file_label = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string();

    Some(RewardHackFinding {
        file_label,
        signals: all_signals.into_iter().collect(),
    })
}

pub fn format_reward_hack_warning(finding: &RewardHackFinding) -> String {
    format!(
        "[Verification Guard] Detected newly added suppression/skip or lint-config change in `{}` ({}). Fix the root cause instead of silencing checks; if genuinely unavoidable, state the exact reason explicitly.",
        finding.file_label,
        finding.signals.join(", ")
    )
}

/// Scans the most recent `PLANNER_RESPONSE` step in `transcript.jsonl` for advisory-mode
/// anti-reward-hacking warnings (injected at `PreInvocation`, deduplicated by `[Verification Guard]`).
pub fn probe_recent_reward_hacking(
    transcript_path: &Path,
    cfg: &AntiRewardHackingConfig,
) -> Option<String> {
    if !cfg.enabled || cfg.mode.eq_ignore_ascii_case("strict") {
        return None;
    }

    let steps = read_tail_steps(transcript_path);
    if steps.is_empty() {
        return None;
    }

    // Walk backward from the end; stop at the latest PLANNER_RESPONSE that emitted tool calls.
    // If a `[Verification Guard]` system message already appeared after it, do not re-emit.
    for step in steps.iter().rev() {
        if matches!(
            step.step_type.as_deref(),
            Some("SYSTEM_MESSAGE") | Some("EPHEMERAL_MESSAGE")
        ) {
            if let Some(content) = extract_step_text(step.content.as_ref()) {
                if content.contains("[Verification Guard]") {
                    return None;
                }
            }
        }
        if step.step_type.as_deref() == Some("USER_INPUT") {
            return None;
        }
        if step.step_type.as_deref() == Some("PLANNER_RESPONSE") {
            if let Some(calls) = &step.tool_calls {
                let mut findings = Vec::new();
                for call in calls {
                    let name = call.name.as_deref().unwrap_or("");
                    if matches!(name, "edit_file" | "write_file") {
                        if let Some(args) = call.args.as_ref() {
                            if let Some(finding) = inspect_write_tool_args(name, args, cfg) {
                                findings.push(finding);
                            }
                        }
                    }
                }
                if let Some(first) = findings.first() {
                    return Some(format_reward_hack_warning(first));
                }
            }
            // Only inspect the immediately preceding planner response
            return None;
        }
    }

    None
}

// ─── 4. Stop Hook Verification Closure Gate ──────────────────────────────────

#[derive(Deserialize, Debug)]
struct VerifyStep {
    source: Option<String>,
    #[serde(rename = "type")]
    step_type: Option<String>,
    content: Option<Value>,
    tool_calls: Option<Vec<VerifyToolCall>>,
}

#[derive(Deserialize, Debug)]
struct VerifyToolCall {
    name: Option<String>,
    args: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum ClosureVerdict {
    Allow(&'static str),
    Continue { edited_files: Vec<String> },
}

fn read_tail_steps(path: &Path) -> Vec<VerifyStep> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let file_len = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => return Vec::new(),
    };
    if file_len == 0 {
        return Vec::new();
    }

    let chunk_start = file_len.saturating_sub(VERIFY_TAIL_BYTES as u64);
    let read_len = (file_len - chunk_start) as usize;
    if file.seek(SeekFrom::Start(chunk_start)).is_err() {
        return Vec::new();
    }
    let mut buf = vec![0u8; read_len];
    if file.read_exact(&mut buf).is_err() {
        return Vec::new();
    }

    let mut lines: Vec<&[u8]> = buf.split(|&b| b == b'\n').collect();
    if chunk_start > 0 && !lines.is_empty() {
        lines.remove(0);
    }

    let mut steps = Vec::new();
    for line in lines {
        if line.is_empty() || line.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        if let Ok(line_str) = std::str::from_utf8(line) {
            if let Ok(step) = serde_json::from_str::<VerifyStep>(line_str.trim()) {
                steps.push(step);
            }
        }
    }
    steps
}

fn is_source_file_for_closure(path: &str) -> bool {
    if is_doc_or_meta_path(path) {
        return false;
    }
    let lower_name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        lower_name.as_str(),
        "taskfile.yml" | "taskfile.yaml" | "dockerfile" | "makefile"
    ) {
        return true;
    }
    matches!(
        Path::new(&lower_name).extension().and_then(|e| e.to_str()),
        Some(
            "rs" | "py"
                | "pyi"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "mjs"
                | "cjs"
                | "go"
                | "java"
                | "kt"
                | "cs"
                | "c"
                | "cpp"
                | "cc"
                | "h"
                | "hpp"
                | "ps1"
                | "psm1"
                | "psd1"
                | "sh"
                | "bash"
                | "rb"
                | "php"
                | "swift"
                | "scala"
                | "sql"
                | "vue"
                | "svelte"
                | "css"
                | "scss"
                | "html"
                | "toml"
        )
    )
}

/// Returns true if a `run_command` command line consists exclusively of read-only discovery/VCS-status queries.
pub(crate) fn is_pure_inspection_command(command_line: &str) -> bool {
    let segments: Vec<&str> = split_shell_segments(command_line)
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() {
        return true;
    }

    for seg in segments {
        let tokens = tokenize_shell_segment(seg);
        if tokens.is_empty() {
            continue;
        }
        let exe = Path::new(&tokens[0])
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&tokens[0])
            .to_ascii_lowercase();

        let is_read_only = match exe.as_str() {
            "lsj" | "topj" | "outline" | "rg" | "fd" | "psj" | "portj" | "pwd" => true,
            "git" | "git.exe" => {
                let sub = tokens.get(1).map(|s| s.to_ascii_lowercase());
                matches!(
                    sub.as_deref(),
                    Some("status" | "diff" | "log" | "branch" | "show" | "rev-parse")
                )
            }
            _ => false,
        };

        if !is_read_only {
            return false;
        }
    }

    true
}

/// Checks whether the current turn edited source files and never ran a verification/execution command afterward.
pub fn analyze_transcript_for_verify_closure(path: &Path) -> ClosureVerdict {
    analyze_transcript_for_verify_closure_with_bg(path, false)
}

fn analyze_transcript_for_verify_closure_with_bg(
    path: &Path,
    has_background_tasks: bool,
) -> ClosureVerdict {
    let steps = read_tail_steps(path);
    if steps.is_empty() {
        return ClosureVerdict::Allow("empty_or_unreadable_transcript");
    }

    // Locate start of current turn (most recent USER_INPUT)
    let mut turn_start_idx = 0usize;
    for (idx, step) in steps.iter().enumerate().rev() {
        if step.step_type.as_deref() == Some("USER_INPUT") {
            turn_start_idx = idx;
            break;
        }
        if step.source.as_deref() == Some("SYSTEM")
            && step.step_type.as_deref() == Some("SYSTEM_MESSAGE")
            && extract_step_text(step.content.as_ref())
                .as_deref()
                .unwrap_or("")
                .contains("[Message]")
        {
            turn_start_idx = idx;
            break;
        }
    }

    let turn_steps = &steps[turn_start_idx..];
    let mut edited_files: BTreeSet<String> = BTreeSet::new();
    let mut last_edit_seq: Option<usize> = None;
    let mut last_verify_cmd_seq: Option<usize> = None;
    let mut has_pending_async_wait = false;
    let mut seq = 0usize;

    for step in turn_steps {
        if step.step_type.as_deref() != Some("PLANNER_RESPONSE") {
            continue;
        }
        let Some(calls) = &step.tool_calls else {
            continue;
        };
        for call in calls {
            seq += 1;
            let name = call.name.as_deref().unwrap_or("");
            let args = call.args.as_ref();
            match name {
                "edit_file" | "write_file" => {
                    if let Some(p) = args.and_then(|a| {
                        a.get("Path")
                            .or_else(|| a.get("TargetFile"))
                            .or_else(|| a.get("path"))
                            .and_then(|v| v.as_str())
                    }) {
                        if is_source_file_for_closure(p) {
                            let label = Path::new(p)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(p)
                                .to_string();
                            edited_files.insert(label);
                            last_edit_seq = Some(seq);
                        }
                    }
                }
                "run_command" => {
                    let cmd = args
                        .and_then(|a| a.get("CommandLine").and_then(|v| v.as_str()))
                        .unwrap_or("");
                    if !is_pure_inspection_command(cmd) {
                        last_verify_cmd_seq = Some(seq);
                    }
                }
                "invoke_subagent" | "run_workflow" | "schedule" => {
                    has_pending_async_wait = true;
                }
                _ => {}
            }
        }
    }

    if has_background_tasks && has_pending_async_wait {
        return ClosureVerdict::Allow("background_tasks_running");
    }

    let Some(edit_seq) = last_edit_seq else {
        return ClosureVerdict::Allow("no_source_edits");
    };

    if let Some(cmd_seq) = last_verify_cmd_seq {
        if cmd_seq > edit_seq {
            return ClosureVerdict::Allow("verified_after_edit");
        }
    }

    ClosureVerdict::Continue {
        edited_files: edited_files.into_iter().collect(),
    }
}

pub fn evaluate_verify_closure_stop(
    input: &StopHookInput,
    workspace_root: Option<&Path>,
    cfg: &VerifyClosureConfig,
) -> (StopHookOutput, ClosureVerdict) {
    if !cfg.enabled {
        return (StopHookOutput::allow(), ClosureVerdict::Allow("disabled"));
    }

    if input.termination_reason.as_deref() != Some("NO_TOOL_CALL") {
        return (
            StopHookOutput::allow(),
            ClosureVerdict::Allow("non_normal_termination"),
        );
    }

    // One-shot guarantee: never loop if a Stop hook already triggered continuation this turn.
    if input.continuation_active == Some(true) {
        return (
            StopHookOutput::allow(),
            ClosureVerdict::Allow("continuation_already_active"),
        );
    }

    let Some(path_str) = input.transcript_path.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StopHookOutput::allow(),
            ClosureVerdict::Allow("missing_transcript_path"),
        );
    };

    let has_background_tasks = input.fully_idle == Some(false);
    let verdict =
        analyze_transcript_for_verify_closure_with_bg(Path::new(path_str), has_background_tasks);
    match &verdict {
        ClosureVerdict::Allow(_) => (StopHookOutput::allow(), verdict),
        ClosureVerdict::Continue { edited_files } => {
            let files_str = edited_files.join(", ");
            let hint = recommended_verify_hint(workspace_root);
            let reason = cfg
                .message
                .replace("{files}", &files_str)
                .replace("{hint}", &hint);
            (StopHookOutput::continue_with(reason), verdict)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_extract_taskfile_verify_tasks() {
        let yaml = r#"
version: '3'
tasks:
  verify:fast:
    desc: fast
    cmds:
      - echo hi
  verify:full:
    desc: full
  build:
    desc: build
  verify:smoke:
    desc: smoke
"#;
        let tasks = extract_taskfile_verify_tasks(yaml);
        assert_eq!(tasks, vec!["verify:fast", "verify:full", "verify:smoke"]);
    }

    #[test]
    fn test_anti_bypass_blocks_git_no_verify_but_allows_search() {
        let cfg = AntiBypassConfig::default();
        assert!(check_command_anti_bypass("git commit --no-verify -m 'x'", &cfg).is_some());
        assert!(check_command_anti_bypass("git -C repo commit -n -m 'x'", &cfg).is_some());
        assert!(check_command_anti_bypass("git push --no-verify origin feat", &cfg).is_some());
        assert!(check_command_anti_bypass("git commit -m 'fix [skip ci]'", &cfg).is_some());

        // Zero false positives on search/test/status commands referencing the flag text
        assert!(check_command_anti_bypass("rg -n '--no-verify' plugins/", &cfg).is_none());
        assert!(check_command_anti_bypass("git log -n 5 --oneline", &cfg).is_none());
        assert!(check_command_anti_bypass("git commit -m 'feat: add check'", &cfg).is_none());
        assert!(check_command_anti_bypass("cargo test --no-fail-fast", &cfg).is_none());
    }

    #[test]
    fn test_anti_reward_hacking_delta_only() {
        let cfg = AntiRewardHackingConfig::default();

        // Existing `# noqa` in Target context should NOT trigger
        let mut args = serde_json::Map::new();
        args.insert("Path".into(), Value::String("src/app.py".into()));
        args.insert("Target".into(), Value::String("import os  # noqa\nx = 1".into()));
        args.insert("Replacement".into(), Value::String("import os  # noqa\nx = 2".into()));
        assert!(inspect_write_tool_args("edit_file", &args, &cfg).is_none());

        // Newly added `# noqa` SHOULD trigger
        let mut args2 = serde_json::Map::new();
        args2.insert("Path".into(), Value::String("src/app.py".into()));
        args2.insert("Target".into(), Value::String("x = 1".into()));
        args2.insert("Replacement".into(), Value::String("x = 2  # noqa: F841".into()));
        let finding = inspect_write_tool_args("edit_file", &args2, &cfg).unwrap();
        assert_eq!(finding.file_label, "app.py");
        assert!(finding.signals.contains(&"# noqa".to_string()));

        // Markdown docs mentioning `@ts-ignore` must NOT trigger
        let mut doc_args = serde_json::Map::new();
        doc_args.insert("Path".into(), Value::String("docs/guide.md".into()));
        doc_args.insert("Content".into(), Value::String("Never add @ts-ignore".into()));
        assert!(inspect_write_tool_args("write_file", &doc_args, &cfg).is_none());

        // Routine Rust `#[allow(dead_code)]` must NOT trigger, whereas `#[ignore]` SHOULD
        let mut rs_ok = serde_json::Map::new();
        rs_ok.insert("Path".into(), Value::String("src/lib.rs".into()));
        rs_ok.insert("Target".into(), Value::String("struct Foo;".into()));
        rs_ok.insert("Replacement".into(), Value::String("#[allow(dead_code)]\nstruct Foo;".into()));
        assert!(inspect_write_tool_args("edit_file", &rs_ok, &cfg).is_none());

        let mut rs_skip = serde_json::Map::new();
        rs_skip.insert("Path".into(), Value::String("src/lib.rs".into()));
        rs_skip.insert("Target".into(), Value::String("#[test]".into()));
        rs_skip.insert("Replacement".into(), Value::String("#[test]\n#[ignore]".into()));
        assert!(inspect_write_tool_args("edit_file", &rs_skip, &cfg).is_some());
    }

    #[test]
    fn test_is_pure_inspection_command() {
        assert!(is_pure_inspection_command("git status -s"));
        assert!(is_pure_inspection_command("git status -s; git diff --stat"));
        assert!(is_pure_inspection_command("rg -n foo src/"));
        assert!(!is_pure_inspection_command("task verify:fast"));
        assert!(!is_pure_inspection_command("cargo test -q"));
        assert!(!is_pure_inspection_command("git status -s; uv run pytest -x"));
    }

    #[test]
    fn test_verify_closure_detects_unverified_edit_and_respects_continuation() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("verify_closure_test_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"fix bug"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"src/app.py","Target":"a","Replacement":"b"}}]}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"run_command","args":{"CommandLine":"git status -s"}}]}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let cfg = VerifyClosureConfig::default();
        let input = StopHookInput {
            transcript_path: Some(transcript.to_string_lossy().to_string()),
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(true),
            continuation_active: Some(false),
            ..Default::default()
        };

        // First stop: edited src/app.py and only ran `git status -s` -> should continue
        let (out1, v1) = evaluate_verify_closure_stop(&input, None, &cfg);
        assert_eq!(out1.decision, "continue");
        assert!(matches!(v1, ClosureVerdict::Continue { .. }));

        // Second stop (continuationActive=true): MUST allow (one-shot)
        let input_cont = StopHookInput {
            continuation_active: Some(true),
            ..input
        };
        let (out2, v2) = evaluate_verify_closure_stop(&input_cont, None, &cfg);
        assert_eq!(out2.decision, "allow");
        assert_eq!(v2, ClosureVerdict::Allow("continuation_already_active"));

        let _ = std::fs::remove_file(&transcript);
    }

    #[test]
    fn test_verify_closure_allows_after_test_command() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("verify_closure_ok_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"fix bug"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"src/app.py","Target":"a","Replacement":"b"}}]}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"run_command","args":{"CommandLine":"task verify:fast"}}]}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let verdict = analyze_transcript_for_verify_closure(&transcript);
        let _ = std::fs::remove_file(&transcript);
        assert_eq!(verdict, ClosureVerdict::Allow("verified_after_edit"));
    }

    #[test]
    fn test_verify_closure_ignores_markdown_only_edits() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("verify_closure_md_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"update readme"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"README.md","Target":"a","Replacement":"b"}}]}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let verdict = analyze_transcript_for_verify_closure(&transcript);
        let _ = std::fs::remove_file(&transcript);
        assert_eq!(verdict, ClosureVerdict::Allow("no_source_edits"));
    }

    #[test]
    fn test_reward_hacking_dedup_handles_structured_system_message() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("reward_dedup_struct_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"fix lint"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"src/app.py","Target":"x = 1","Replacement":"x = 1  # noqa"}}]}"#, "\n",
            r#"{"type":"SYSTEM_MESSAGE","content":{"systemMessage":"[Verification Guard] Advisory..."}}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let cfg = AntiRewardHackingConfig::default();
        let hint = probe_recent_reward_hacking(&transcript, &cfg);
        let _ = std::fs::remove_file(&transcript);
        assert!(
            hint.is_none(),
            "Structured SYSTEM_MESSAGE containing [Verification Guard] must suppress duplicate warning"
        );
    }

    #[test]
    fn test_verify_closure_catches_unverified_edit_while_daemon_running() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("verify_closure_daemon_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"fix bug while dev server runs"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"src/app.py","Target":"a","Replacement":"b"}}]}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let cfg = VerifyClosureConfig::default();
        let input = StopHookInput {
            transcript_path: Some(transcript.to_string_lossy().to_string()),
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(false),
            continuation_active: Some(false),
            ..Default::default()
        };

        let (out, verdict) = evaluate_verify_closure_stop(&input, None, &cfg);
        let _ = std::fs::remove_file(&transcript);
        assert_eq!(out.decision, "continue");
        assert!(matches!(verdict, ClosureVerdict::Continue { .. }));
    }

    #[test]
    fn test_verify_closure_allows_pending_subagent_while_not_idle() {
        let temp_dir = std::env::temp_dir();
        let transcript = temp_dir.join(format!("verify_closure_subagent_{}.jsonl", std::process::id()));

        let lines = concat!(
            r#"{"type":"USER_INPUT","content":"edit and delegate verification"}"#, "\n",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"src/app.py","Target":"a","Replacement":"b"}},{"name":"invoke_subagent","args":{"TypeName":"research","Role":"Verifier","Prompt":"check"}}]}"#, "\n"
        );
        {
            let mut f = File::create(&transcript).unwrap();
            f.write_all(lines.as_bytes()).unwrap();
        }

        let cfg = VerifyClosureConfig::default();
        let input = StopHookInput {
            transcript_path: Some(transcript.to_string_lossy().to_string()),
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(false),
            continuation_active: Some(false),
            ..Default::default()
        };

        let (out, verdict) = evaluate_verify_closure_stop(&input, None, &cfg);
        let _ = std::fs::remove_file(&transcript);
        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, ClosureVerdict::Allow("background_tasks_running"));
    }
}
