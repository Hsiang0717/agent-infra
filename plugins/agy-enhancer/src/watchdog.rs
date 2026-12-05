use crate::config::TaskWatchdogConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Maximum tail window read from transcript.jsonl when evaluating a Stop event (256 KB).
const WATCHDOG_TAIL_BYTES: usize = 256 * 1024;

// ─── Stop Hook I/O Contract ──────────────────────────────────────────────────

#[allow(dead_code)]
#[derive(Deserialize, Debug, Default)]
pub struct StopHookInput {
    #[serde(rename = "conversationId")]
    pub conversation_id: Option<String>,
    #[serde(rename = "rootConversationId")]
    pub root_conversation_id: Option<String>,
    #[serde(rename = "transcriptPath")]
    pub transcript_path: Option<String>,
    #[serde(rename = "workspacePaths")]
    pub workspace_paths: Option<Vec<String>>,
    #[serde(rename = "modelName")]
    pub model_name: Option<String>,
    #[serde(rename = "hookEventName")]
    pub hook_event_name: Option<String>,
    #[serde(rename = "executionNum")]
    pub execution_num: Option<u64>,
    #[serde(rename = "terminationReason")]
    pub termination_reason: Option<String>,
    pub error: Option<String>,
    #[serde(rename = "fullyIdle")]
    pub fully_idle: Option<bool>,
    #[serde(rename = "continuationActive")]
    pub continuation_active: Option<bool>,
    pub cwd: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct StopHookOutput {
    pub decision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl StopHookOutput {
    pub fn allow() -> Self {
        Self {
            decision: "allow".to_string(),
            reason: None,
        }
    }

    pub fn continue_with(reason: String) -> Self {
        Self {
            decision: "continue".to_string(),
            reason: Some(reason),
        }
    }
}

// ─── Transcript Parsing Structures ───────────────────────────────────────────

#[derive(Deserialize, Debug)]
struct WatchdogStep {
    source: Option<String>,
    #[serde(rename = "type")]
    step_type: Option<String>,
    status: Option<String>,
    content: Option<Value>,
    tool_calls: Option<Vec<ToolCallEntry>>,
}

#[derive(Deserialize, Debug)]
struct ToolCallEntry {
    name: Option<String>,
    args: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug)]
enum TrackedCall {
    RunCommand { is_daemon: bool, has_timeout: bool },
    ManageTask { action: String, task_id: Option<String> },
    Schedule,
    SubagentOrWorkflow,
    Other,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum WatchdogVerdict {
    Allow(&'static str),
    Continue {
        trigger: &'static str,
        flagged_tasks: Vec<String>,
    },
}

// ─── Argument & Content Helpers ──────────────────────────────────────────────

fn parse_arg_string(args: Option<&serde_json::Map<String, Value>>, key: &str) -> Option<String> {
    let val = args?.get(key)?;
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            if let Ok(inner) = serde_json::from_str::<String>(trimmed) {
                Some(inner)
            } else {
                Some(trimmed.trim_matches('"').to_string())
            }
        }
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_arg_bool(args: Option<&serde_json::Map<String, Value>>, key: &str) -> bool {
    match parse_arg_string(args, key) {
        Some(s) => s.trim().eq_ignore_ascii_case("true"),
        None => false,
    }
}

fn parse_arg_u64(args: Option<&serde_json::Map<String, Value>>, key: &str) -> Option<u64> {
    parse_arg_string(args, key)?.trim().parse::<u64>().ok()
}

fn extract_content_str(content: Option<&Value>) -> &str {
    content.and_then(|v| v.as_str()).unwrap_or("")
}

fn extract_task_id_from_bg_output(content: &str) -> Option<String> {
    const MARKER: &str = "with task id: ";
    let idx = content.find(MARKER)?;
    let rest = &content[idx + MARKER.len()..];
    let id = rest.lines().next()?.trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

fn extract_task_id_from_status_output(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Task:") {
            let id = rest.trim();
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

fn is_system_message_wakeup(step: &WatchdogStep) -> bool {
    step.source.as_deref() == Some("SYSTEM")
        && step.step_type.as_deref() == Some("SYSTEM_MESSAGE")
        && extract_content_str(step.content.as_ref()).contains("[Message]")
}

fn is_finished_result_wakeup(content: &str) -> bool {
    content.contains("finished with result:")
}

// ─── Core Transcript Analysis ────────────────────────────────────────────────

fn read_tail_steps(path: &Path) -> Vec<WatchdogStep> {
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

    let chunk_start = file_len.saturating_sub(WATCHDOG_TAIL_BYTES as u64);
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
            if let Ok(step) = serde_json::from_str::<WatchdogStep>(line_str.trim()) {
                steps.push(step);
            }
        }
    }

    steps
}

/// Inspects the current turn inside `transcript.jsonl` to determine whether the agent
/// is about to go idle while leaving an unmonitored background task behind.
pub fn analyze_transcript_for_stop_watchdog(path: &Path) -> WatchdogVerdict {
    let steps = read_tail_steps(path);
    if steps.is_empty() {
        return WatchdogVerdict::Allow("empty_or_unreadable_transcript");
    }

    // Locate the start of the current turn (most recent USER_INPUT or SYSTEM [Message] wakeup).
    let mut turn_start_idx = 0usize;
    let mut woken_by_running_or_timer = false;

    for (idx, step) in steps.iter().enumerate().rev() {
        if step.step_type.as_deref() == Some("USER_INPUT") {
            turn_start_idx = idx;
            break;
        }
        if is_system_message_wakeup(step) {
            let content = extract_content_str(step.content.as_ref());
            woken_by_running_or_timer = !is_finished_result_wakeup(content);
            turn_start_idx = idx;
            break;
        }
    }

    let turn_steps = &steps[turn_start_idx..];

    let mut pending_calls: VecDeque<TrackedCall> = VecDeque::new();
    let mut has_active_schedule = false;
    let mut has_guarded_bg_command = false;
    let mut has_unguarded_bg_command = false;
    let mut checked_running_task = false;
    let mut has_subagent_or_workflow = false;
    let mut flagged_tasks: BTreeSet<String> = BTreeSet::new();
    let mut killed_tasks: BTreeSet<String> = BTreeSet::new();

    for step in turn_steps {
        match step.step_type.as_deref() {
            Some("PLANNER_RESPONSE") => {
                if let Some(calls) = &step.tool_calls {
                    for call in calls {
                        let name = call.name.as_deref().unwrap_or("");
                        let args = call.args.as_ref();
                        let tracked = match name {
                            "run_command" => TrackedCall::RunCommand {
                                is_daemon: parse_arg_bool(args, "IsDaemon"),
                                has_timeout: parse_arg_u64(args, "NotificationTimeoutSeconds")
                                    .unwrap_or(0)
                                    > 0,
                            },
                            "manage_task" => TrackedCall::ManageTask {
                                action: parse_arg_string(args, "Action")
                                    .unwrap_or_default()
                                    .to_ascii_lowercase(),
                                task_id: parse_arg_string(args, "TaskId"),
                            },
                            "schedule" => TrackedCall::Schedule,
                            "invoke_subagent" | "run_workflow" => TrackedCall::SubagentOrWorkflow,
                            _ => TrackedCall::Other,
                        };
                        pending_calls.push_back(tracked);
                    }
                }
            }
            Some("GENERIC") if step.source.as_deref() == Some("MODEL") => {
                let content = extract_content_str(step.content.as_ref());
                if let Some(call) = pending_calls.pop_front() {
                    match call {
                        TrackedCall::RunCommand {
                            is_daemon,
                            has_timeout,
                        } => {
                            let went_bg = step.status.as_deref() == Some("RUNNING")
                                || content.contains("Tool is running as a background task");
                            if went_bg && !is_daemon {
                                if has_timeout {
                                    has_guarded_bg_command = true;
                                } else {
                                    has_unguarded_bg_command = true;
                                    if let Some(id) = extract_task_id_from_bg_output(content) {
                                        flagged_tasks.insert(id);
                                    }
                                }
                            }
                        }
                        TrackedCall::ManageTask { action, task_id } => match action.as_str() {
                            "status" => {
                                if content.contains("Status: RUNNING") {
                                    checked_running_task = true;
                                    if let Some(id) =
                                        task_id.or_else(|| extract_task_id_from_status_output(content))
                                    {
                                        flagged_tasks.insert(id);
                                    }
                                }
                            }
                            "list" => {
                                if content.contains("RUNNING") {
                                    checked_running_task = true;
                                }
                            }
                            "kill" => {
                                if let Some(id) = task_id {
                                    killed_tasks.insert(id);
                                }
                            }
                            _ => {}
                        },
                        TrackedCall::Schedule => {
                            if !content.contains("Wait cancelled") {
                                has_active_schedule = true;
                            }
                        }
                        TrackedCall::SubagentOrWorkflow => {
                            has_subagent_or_workflow = true;
                        }
                        TrackedCall::Other => {}
                    }
                }
            }
            _ => {}
        }
    }

    // Fail-safe for any trailing tool calls whose GENERIC result was not flushed yet.
    for call in pending_calls {
        match call {
            TrackedCall::Schedule => has_active_schedule = true,
            TrackedCall::RunCommand {
                is_daemon: false,
                has_timeout: true,
            } => has_guarded_bg_command = true,
            TrackedCall::SubagentOrWorkflow => has_subagent_or_workflow = true,
            _ => {}
        }
    }

    // Prune tasks that were explicitly killed later in the same turn.
    for killed in &killed_tasks {
        flagged_tasks.remove(killed);
    }

    if has_active_schedule {
        return WatchdogVerdict::Allow("active_schedule_present");
    }

    if checked_running_task && (!killed_tasks.is_empty() && flagged_tasks.is_empty()) {
        // The checked running task was explicitly killed in this turn.
        return WatchdogVerdict::Allow("checked_task_killed");
    }

    if checked_running_task {
        return WatchdogVerdict::Continue {
            trigger: "checked_running_without_schedule",
            flagged_tasks: flagged_tasks.into_iter().collect(),
        };
    }

    if has_unguarded_bg_command {
        if !killed_tasks.is_empty() && flagged_tasks.is_empty() {
            return WatchdogVerdict::Allow("unguarded_task_killed");
        }
        return WatchdogVerdict::Continue {
            trigger: "unguarded_background_command",
            flagged_tasks: flagged_tasks.into_iter().collect(),
        };
    }

    if woken_by_running_or_timer && !has_guarded_bg_command && !has_subagent_or_workflow {
        return WatchdogVerdict::Continue {
            trigger: "wakeup_without_reschedule",
            flagged_tasks: flagged_tasks.into_iter().collect(),
        };
    }

    WatchdogVerdict::Allow("no_watchdog_gap")
}

// ─── Full Stop Hook Gate ─────────────────────────────────────────────────────

pub fn evaluate_stop_hook(input: &StopHookInput, cfg: &TaskWatchdogConfig) -> (StopHookOutput, WatchdogVerdict) {
    if !cfg.enabled {
        return (StopHookOutput::allow(), WatchdogVerdict::Allow("disabled"));
    }

    if input.termination_reason.as_deref() != Some("NO_TOOL_CALL") {
        return (
            StopHookOutput::allow(),
            WatchdogVerdict::Allow("non_normal_termination"),
        );
    }

    if input.fully_idle != Some(false) {
        return (StopHookOutput::allow(), WatchdogVerdict::Allow("fully_idle"));
    }

    if input.continuation_active == Some(true) {
        return (
            StopHookOutput::allow(),
            WatchdogVerdict::Allow("continuation_already_active"),
        );
    }

    let Some(path_str) = input.transcript_path.as_deref().filter(|s| !s.is_empty()) else {
        return (
            StopHookOutput::allow(),
            WatchdogVerdict::Allow("missing_transcript_path"),
        );
    };

    let verdict = analyze_transcript_for_stop_watchdog(Path::new(path_str));
    match &verdict {
        WatchdogVerdict::Allow(_) => (StopHookOutput::allow(), verdict),
        WatchdogVerdict::Continue {
            trigger,
            flagged_tasks,
        } => {
            let reason = format_watchdog_reason(&cfg.message, trigger, flagged_tasks);
            (StopHookOutput::continue_with(reason), verdict)
        }
    }
}

fn format_watchdog_reason(template: &str, trigger: &str, flagged_tasks: &[String]) -> String {
    let task_hint = if flagged_tasks.is_empty() {
        String::new()
    } else {
        format!(" (tasks: {})", flagged_tasks.join(", "))
    };
    let trigger_summary = match trigger {
        "checked_running_without_schedule" => {
            "manage_task showed RUNNING task(s) with no follow-up schedule set"
        }
        "unguarded_background_command" => {
            "non-daemon background run_command has no NotificationTimeoutSeconds or schedule"
        }
        "wakeup_without_reschedule" => {
            "woken by timer/timeout while background task(s) remain running with no next schedule"
        }
        _ => "background task(s) remain running without an active watchdog",
    };

    template
        .replace("{trigger}", trigger_summary)
        .replace("{tasks}", &task_hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn write_temp_transcript(name: &str, lines: &[&str]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "agy_enhancer_watchdog_{}_{}.jsonl",
            name,
            std::process::id()
        ));
        let mut f = File::create(&path).expect("create temp transcript");
        for line in lines {
            writeln!(f, "{}", line).expect("write line");
        }
        path
    }

    fn base_stop_input(path: &Path) -> StopHookInput {
        StopHookInput {
            transcript_path: Some(path.to_string_lossy().to_string()),
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(false),
            continuation_active: Some(false),
            ..Default::default()
        }
    }

    #[test]
    fn allows_when_fully_idle_true() {
        let cfg = TaskWatchdogConfig::default();
        let input = StopHookInput {
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(true),
            continuation_active: Some(false),
            ..Default::default()
        };
        let (out, verdict) = evaluate_stop_hook(&input, &cfg);
        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("fully_idle"));
    }

    #[test]
    fn allows_when_continuation_already_active() {
        let cfg = TaskWatchdogConfig::default();
        let input = StopHookInput {
            termination_reason: Some("NO_TOOL_CALL".to_string()),
            fully_idle: Some(false),
            continuation_active: Some(true),
            ..Default::default()
        };
        let (out, verdict) = evaluate_stop_hook(&input, &cfg);
        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("continuation_already_active"));
    }

    #[test]
    fn continues_when_checked_running_without_schedule() {
        let path = write_temp_transcript(
            "checked_running",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"check status"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"manage_task","args":{"Action":"\"status\"","TaskId":"\"conv/task-42\""}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Task: conv/task-42\nStatus: RUNNING\nLog output:\ncompiling..."}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Still running, I will wait."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "continue");
        assert!(out.reason.as_deref().unwrap_or("").contains("conv/task-42"));
        assert_eq!(
            verdict,
            WatchdogVerdict::Continue {
                trigger: "checked_running_without_schedule",
                flagged_tasks: vec!["conv/task-42".to_string()],
            }
        );
    }

    #[test]
    fn allows_when_checked_running_then_scheduled() {
        let path = write_temp_transcript(
            "checked_then_scheduled",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"check status"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"manage_task","args":{"Action":"\"status\"","TaskId":"\"conv/task-42\""}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Task: conv/task-42\nStatus: RUNNING"}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"schedule","args":{"DurationSeconds":"60","Prompt":"\"Check task-42\"","TimerCondition":"\"conv/task-42\""}}]}"#,
                r#"{"step_index":5,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Scheduled timer task-45"}"#,
                r#"{"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Scheduled next check in 60s."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("active_schedule_present"));
    }

    #[test]
    fn continues_on_unguarded_background_run_command() {
        let path = write_temp_transcript(
            "unguarded_bg",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"run build"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"cargo build --release\"","WaitMsBeforeAsync":"5000"}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"RUNNING","content":"Tool is running as a background task with task id: conv/task-9\nLog output:\nCompiling..."}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Build started in background."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "continue");
        assert_eq!(
            verdict,
            WatchdogVerdict::Continue {
                trigger: "unguarded_background_command",
                flagged_tasks: vec!["conv/task-9".to_string()],
            }
        );
    }

    #[test]
    fn allows_guarded_background_run_command_with_timeout() {
        let path = write_temp_transcript(
            "guarded_bg",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"run build"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"cargo build --release\"","WaitMsBeforeAsync":"5000","NotificationTimeoutSeconds":"120"}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"RUNNING","content":"Tool is running as a background task with task id: conv/task-9"}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Build running with 120s timeout."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("no_watchdog_gap"));
    }

    #[test]
    fn allows_intentional_daemon_run_command() {
        let path = write_temp_transcript(
            "daemon_bg",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"start dev server"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"pnpm dev\"","IsDaemon":"true","WaitMsBeforeAsync":"500"}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"RUNNING","content":"Tool is running as a background task with task id: conv/task-10"}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Dev server started."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("no_watchdog_gap"));
    }

    #[test]
    fn continues_on_timer_wakeup_without_reschedule() {
        let path = write_temp_transcript(
            "timer_wakeup",
            &[
                r#"{"step_index":1,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-05T05:00:00Z sender=conv/task-50 priority=MESSAGE_PRIORITY_HIGH content=Task id \"conv/task-9\" is still running.\n</SYSTEM_MESSAGE>"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Okay, still running."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "continue");
        assert_eq!(
            verdict,
            WatchdogVerdict::Continue {
                trigger: "wakeup_without_reschedule",
                flagged_tasks: vec![],
            }
        );
    }

    #[test]
    fn allows_unrelated_user_turn_while_older_daemon_runs() {
        let path = write_temp_transcript(
            "unrelated_turn",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"start server"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"pnpm dev\"","WaitMsBeforeAsync":"500"}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"RUNNING","content":"Tool is running as a background task with task id: conv/task-1"}"#,
                r#"{"step_index":4,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"what does fn foo do?"}"#,
                r#"{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"foo adds two numbers."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("no_watchdog_gap"));
    }

    #[test]
    fn allows_when_checked_task_was_killed_in_same_turn() {
        let path = write_temp_transcript(
            "checked_and_killed",
            &[
                r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"stop stuck build"}"#,
                r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"manage_task","args":{"Action":"\"status\"","TaskId":"\"conv/task-7\""}}]}"#,
                r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Task: conv/task-7\nStatus: RUNNING"}"#,
                r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"manage_task","args":{"Action":"\"kill\"","TaskId":"\"conv/task-7\""}}]}"#,
                r#"{"step_index":5,"source":"MODEL","type":"GENERIC","status":"DONE","content":"Killed task conv/task-7"}"#,
                r#"{"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"Killed the stuck build."}"#,
            ],
        );

        let cfg = TaskWatchdogConfig::default();
        let (out, verdict) = evaluate_stop_hook(&base_stop_input(&path), &cfg);
        let _ = std::fs::remove_file(&path);

        assert_eq!(out.decision, "allow");
        assert_eq!(verdict, WatchdogVerdict::Allow("checked_task_killed"));
    }
}
