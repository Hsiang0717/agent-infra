mod config;
mod invariants;
mod posture;
mod safety;
mod sanitizer;
mod telemetry;
mod verification;
mod watchdog;

pub use config::*;
pub use invariants::*;
pub use posture::*;
pub use safety::*;
pub use sanitizer::*;
pub use telemetry::*;
pub use verification::*;
pub use watchdog::*;

use serde::{Deserialize, Serialize};
use std::env;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

// ─── Data Structures ─────────────────────────────────────────────────────────

#[allow(dead_code)]
#[derive(Deserialize, Debug, Default)]
struct HookInput {
    #[serde(rename = "conversationId")]
    conversation_id: Option<String>,
    #[serde(rename = "rootConversationId")]
    root_conversation_id: Option<String>,
    #[serde(rename = "transcriptPath")]
    transcript_path: Option<String>,
    #[serde(rename = "modelName")]
    model_name: Option<String>,
    #[serde(rename = "workspacePaths")]
    workspace_paths: Option<Vec<String>>,
    #[serde(rename = "invocationNum")]
    invocation_num: Option<u64>,
    #[serde(rename = "initialNumSteps")]
    initial_num_steps: Option<u64>,
    #[serde(rename = "hookEventName")]
    hook_event_name: Option<String>,
    cwd: Option<String>,
}

#[derive(Serialize, Debug)]
struct HookOutput {
    #[serde(rename = "injectSteps")]
    inject_steps: Vec<InjectStep>,
}

#[derive(Serialize, Debug)]
struct SystemMessagePayload {
    #[serde(rename = "systemMessage")]
    system_message: String,
}

#[derive(Serialize, Debug)]
struct InjectStep {
    #[serde(rename = "systemMessage")]
    system_message: SystemMessagePayload,
}

fn build_hook_output(message: String) -> HookOutput {
    HookOutput {
        inject_steps: vec![InjectStep {
            system_message: SystemMessagePayload {
                system_message: message,
            },
        }],
    }
}

fn resolve_workspace_root(input: &HookInput) -> Option<&Path> {
    input
        .workspace_paths
        .as_ref()
        .and_then(|v| v.first())
        .filter(|s| !s.is_empty())
        .map(Path::new)
        .or_else(|| input.cwd.as_deref().filter(|s| !s.is_empty()).map(Path::new))
}

fn emit_hook_message(message: String) {
    let output = build_hook_output(message);
    if let Ok(json_str) = serde_json::to_string(&output) {
        println!("{}", json_str);
    } else {
        emit_empty_response();
    }
}

fn should_run_pre_invocation_memory_fallback(input: &HookInput) -> bool {
    // invocationNum resets to 1 on each new user turn; gate by initialNumSteps <= 2
    // so legacy fallback only triggers on the opening turn of a brand-new session.
    input.invocation_num.unwrap_or(0) <= 1 && input.initial_num_steps.unwrap_or(0) <= 2
}

fn handle_session_start(input: &HookInput) {
    let started = Instant::now();
    let ws_root = resolve_workspace_root(input);
    let (base_cfg, _) = load_config(ws_root);
    let cfg = base_cfg.resolve_for_model(input.model_name.as_deref());
    let mut parts = Vec::new();
    let mut fired_rules: Vec<&'static str> = Vec::new();

    if cfg.memory_radar.enabled {
        if let Some(mem_hint) = probe_project_memory_with_config(ws_root, &cfg.memory_radar) {
            if !mem_hint.trim().is_empty() {
                parts.push(mem_hint);
                fired_rules.push("memory_radar");
            }
        }
    }

    if cfg.verify_radar.enabled {
        if let Some(verify_hint) = probe_verify_harness(ws_root, &cfg.verify_radar) {
            if !verify_hint.trim().is_empty() {
                parts.push(verify_hint);
                fired_rules.push("verify_radar");
            }
        }
    }

    if parts.is_empty() {
        emit_empty_response();
    } else {
        let elapsed_ms = started.elapsed().as_millis() as u64;
        for rule in fired_rules {
            record_event(&cfg.telemetry, "SessionStart", rule, "inject", elapsed_ms);
        }
        emit_hook_message(parts.join(" "));
    }
}

fn handle_pre_command_hook() {
    let started = Instant::now();
    let mut raw_stdin = String::new();
    if io::stdin().read_to_string(&mut raw_stdin).is_ok() {
        let cleaned = raw_stdin.trim().trim_start_matches('\u{feff}');
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(cleaned) {
            let ws_root = val
                .get("workspacePaths")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .or_else(|| val.get("cwd").and_then(|v| v.as_str()))
                .map(Path::new);
            let (cfg, _) = load_config(ws_root);

            if let Some(cmd_line) = val
                .get("toolCall")
                .and_then(|tc| tc.get("args"))
                .and_then(|args| {
                    args.get("CommandLine")
                        .or_else(|| args.get("command"))
                        .and_then(|v| v.as_str())
                })
            {
                if let Some(reason) = check_command_anti_bypass(cmd_line, &cfg.anti_bypass) {
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    record_event(&cfg.telemetry, "PreToolUse", "anti_bypass", "deny", elapsed_ms);
                    let resp = serde_json::json!({
                        "decision": "deny",
                        "reason": reason
                    });
                    println!("{}", resp);
                    return;
                }

                if let Some(verdict) = check_command_safety(cmd_line, ws_root, &cfg.safety_guard) {
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    record_event(
                        &cfg.telemetry,
                        "PreToolUse",
                        verdict.rule,
                        verdict.decision,
                        elapsed_ms,
                    );
                    let resp = serde_json::json!({
                        "decision": verdict.decision,
                        "reason": verdict.reason
                    });
                    println!("{}", resp);
                    return;
                }
            }
        }
    }
    println!("{{\"decision\":\"allow\"}}");
}

fn handle_stop_hook(raw_cleaned: &str) {
    let started = Instant::now();
    let input: StopHookInput = match serde_json::from_str(raw_cleaned) {
        Ok(inp) => inp,
        Err(_) => {
            println!("{{\"decision\":\"allow\"}}");
            return;
        }
    };

    let ws_root = input
        .workspace_paths
        .as_ref()
        .and_then(|v| v.first())
        .filter(|s| !s.is_empty())
        .map(Path::new)
        .or_else(|| input.cwd.as_deref().filter(|s| !s.is_empty()).map(Path::new));

    let (base_cfg, _) = load_config(ws_root);
    let (watchdog_out, _) = evaluate_stop_hook(&input, &base_cfg.task_watchdog);
    if watchdog_out.decision == "continue" {
        let elapsed_ms = started.elapsed().as_millis() as u64;
        record_event(
            &base_cfg.telemetry,
            "Stop",
            "task_watchdog",
            "continue",
            elapsed_ms,
        );
        if let Ok(json_str) = serde_json::to_string(&watchdog_out) {
            println!("{}", json_str);
            return;
        }
    }

    let (closure_out, _) = evaluate_verify_closure_stop(&input, ws_root, &base_cfg.verify_closure);
    if closure_out.decision == "continue" {
        let elapsed_ms = started.elapsed().as_millis() as u64;
        record_event(
            &base_cfg.telemetry,
            "Stop",
            "verify_closure",
            "continue",
            elapsed_ms,
        );
    }
    if let Ok(json_str) = serde_json::to_string(&closure_out) {
        println!("{}", json_str);
    } else {
        println!("{{\"decision\":\"allow\"}}");
    }
}

// ─── Main Entry Point ────────────────────────────────────────────────────────

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut force_session_start = false;
    let mut force_stop = false;

    if args.len() > 1 {
        let cmd = &args[1];
        match cmd.as_str() {
            "--session-start" => {
                force_session_start = true;
            }
            "--stop" => {
                force_stop = true;
            }
            "--pre-edit" => {
                handle_pre_edit_hook(args.get(2).map(|s| s.as_str()));
                return;
            }
            "--pre-command" => {
                handle_pre_command_hook();
                return;
            }
            "--help" | "-h" => {
                println!("agy-enhancer v0.5.0 (Agent-Native Runtime Enhancer Core)");
                println!("Usage:");
                println!("  agy-enhancer                   Run as PreInvocation hook (reads stdin)");
                println!("  agy-enhancer --session-start   Run as SessionStart hook (reads stdin, emits memory & verify radar)");
                println!("  agy-enhancer --stop            Run as Stop hook (reads stdin, guards background tasks & unverified edits)");
                println!("  agy-enhancer --pre-edit        Run as PreToolUse edit_file/write_file sanitizer & secret/integrity guard");
                println!("  agy-enhancer --pre-command     Run as PreToolUse run_command anti-bypass & safety guard");
                println!("  agy-enhancer --stats [days] [--json]  Show local hook intervention telemetry (default: 7 days, 0 = all)");
                println!("  agy-enhancer --config          Print currently resolved configuration");
                println!("  agy-enhancer --probe <file> [model]   Probe token counts and invariants from transcript file");
                println!("  agy-enhancer --probe-stop <file>      Simulate Stop watchdog verdict (fullyIdle=false) on transcript");
                println!("  agy-enhancer --simulate <num> [model] Simulate semantic message for token count");
                println!("  agy-enhancer --memory [dir]    Inspect project epistemic memory radar");
                println!("  agy-enhancer --verify [dir]    Inspect project verification harness radar");
                println!("  agy-enhancer --version         Show version");
                return;
            }
            "--version" | "-v" => {
                println!("agy-enhancer 0.5.0");
                return;
            }
            "--stats" => {
                let mut days: u64 = 7;
                let mut as_json = false;
                for arg in args.iter().skip(2) {
                    if arg == "--json" {
                        as_json = true;
                    } else if let Ok(parsed) = arg.parse::<u64>() {
                        days = parsed;
                    }
                }
                let summary = compute_stats(days);
                if as_json {
                    if let Ok(json) = serde_json::to_string_pretty(&summary) {
                        println!("{}", json);
                    }
                } else {
                    print!("{}", format_stats_table(&summary));
                }
                return;
            }
            "--config" => {
                let (cfg, path) = load_config(None);
                println!("Resolved Config Source: {}", path.map(|p| p.display().to_string()).unwrap_or_else(|| "Built-in Defaults".to_string()));
                if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                    println!("{}", json);
                }
                return;
            }
            "--probe" => {
                if let Some(path_str) = args.get(2) {
                    let p = Path::new(path_str);
                    let (base_cfg, cfg_path) = load_config(None);
                    let model_opt = args.get(3).map(|s| s.as_str());
                    let cfg = base_cfg.resolve_for_model(model_opt);
                    let (used, output) = probe_transcript_tokens(p);
                    let msg = build_semantic_message(used, &cfg);
                    println!("Config Source   : {}", cfg_path.map(|p| p.display().to_string()).unwrap_or_else(|| "Defaults".to_string()));
                    if let Some(m) = model_opt {
                        println!("Model Profile   : {}", m);
                    }
                    println!("Transcript Path : {}", path_str);
                    println!("Total Used      : {} tokens ({})", used, human_format(used));
                    println!("Last Output     : {} tokens ({})", output, human_format(output));
                    println!("Limit           : {} tokens ({})", cfg.context_limit, human_format(cfg.context_limit));
                    println!("Message         : {}", msg);
                    if cfg.slice_invariants.enabled {
                        if let Some(hint) = probe_recent_read_invariants_with_config(p, &cfg.slice_invariants) {
                            println!("Target Invariant: {}", hint);
                        }
                    }
                } else {
                    eprintln!("Error: missing transcript path for --probe");
                }
                return;
            }
            "--probe-stop" => {
                if let Some(path_str) = args.get(2) {
                    let (cfg, _) = load_config(None);
                    let sim_input = StopHookInput {
                        transcript_path: Some(path_str.clone()),
                        termination_reason: Some("NO_TOOL_CALL".to_string()),
                        fully_idle: Some(false),
                        continuation_active: Some(false),
                        ..Default::default()
                    };
                    let (output, verdict) = evaluate_stop_hook(&sim_input, &cfg.task_watchdog);
                    println!("Transcript Path : {}", path_str);
                    println!("Watchdog Enabled: {}", cfg.task_watchdog.enabled);
                    println!("Verdict         : {:?}", verdict);
                    if let Ok(json) = serde_json::to_string_pretty(&output) {
                        println!("Hook Output     :\n{}", json);
                    }
                } else {
                    eprintln!("Error: missing transcript path for --probe-stop");
                }
                return;
            }
            "--simulate" => {
                if let Some(tokens_str) = args.get(2) {
                    let tokens: u64 = tokens_str.parse().unwrap_or(0);
                    let (base_cfg, _) = load_config(None);
                    let model_opt = args.get(3).map(|s| s.as_str());
                    let cfg = base_cfg.resolve_for_model(model_opt);
                    let msg = build_semantic_message(tokens, &cfg);
                    println!("Simulated Tokens: {}", tokens);
                    if let Some(m) = model_opt {
                        println!("Model Profile   : {}", m);
                    }
                    println!("Limit           : {} tokens", cfg.context_limit);
                    println!("Message: {}", msg);
                } else {
                    eprintln!("Error: missing token count for --simulate");
                }
                return;
            }
            "--memory" => {
                let target_dir = args.get(2).map(PathBuf::from).unwrap_or_else(|| {
                    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                });
                let (cfg, _) = load_config(Some(&target_dir));
                let hint = probe_project_memory_with_config(Some(&target_dir), &cfg.memory_radar);
                println!("Inspecting Project Memory at: {}", target_dir.display());
                if let Some(h) = hint {
                    println!("Memory Radar Output: {}", h);
                } else {
                    println!("Memory Radar Output: (None - .agents/memory/ directory not present)");
                }
                return;
            }
            "--verify" => {
                let target_dir = args.get(2).map(PathBuf::from).unwrap_or_else(|| {
                    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                });
                let (cfg, _) = load_config(Some(&target_dir));
                let hint = probe_verify_harness(Some(&target_dir), &cfg.verify_radar);
                println!("Inspecting Verification Harness at: {}", target_dir.display());
                if let Some(h) = hint {
                    println!("Verify Radar Output: {}", h);
                } else {
                    println!("Verify Radar Output: (None - no Taskfile.yml or known language manifest detected)");
                }
                return;
            }
            _ => {}
        }
    }

    // Standard Hook Execution via Stdin
    let mut raw_stdin = String::new();
    if io::stdin().read_to_string(&mut raw_stdin).is_err() {
        if force_stop {
            println!("{{\"decision\":\"allow\"}}");
        } else {
            emit_empty_response();
        }
        return;
    }

    let cleaned = raw_stdin.trim().trim_start_matches('\u{feff}');
    if cleaned.is_empty() {
        if force_stop {
            println!("{{\"decision\":\"allow\"}}");
        } else {
            emit_empty_response();
        }
        return;
    }

    if force_stop {
        handle_stop_hook(cleaned);
        return;
    }

    let input: HookInput = match serde_json::from_str(cleaned) {
        Ok(inp) => inp,
        Err(_) => {
            emit_empty_response();
            return;
        }
    };

    if input.hook_event_name.as_deref() == Some("Stop") {
        handle_stop_hook(cleaned);
        return;
    }

    if force_session_start || input.hook_event_name.as_deref() == Some("SessionStart") {
        handle_session_start(&input);
        return;
    }

    let transcript_path = match input.transcript_path.as_deref() {
        Some(p) if !p.is_empty() => Path::new(p),
        _ => {
            emit_empty_response();
            return;
        }
    };

    let started = Instant::now();
    let ws_root = resolve_workspace_root(&input);

    let (base_cfg, _) = load_config(ws_root);
    let cfg = base_cfg.resolve_for_model(input.model_name.as_deref());
    let (used_tokens, _) = probe_transcript_tokens(transcript_path);
    let mut parts = Vec::new();
    let mut fired_rules: Vec<(&'static str, &'static str)> = Vec::new();

    let posture_msg = build_semantic_message(used_tokens, &cfg);
    if !posture_msg.trim().is_empty() {
        let limit = if cfg.context_limit == 0 {
            DEFAULT_CONTEXT_LIMIT_TOKENS
        } else {
            cfg.context_limit
        };
        let used_pct = ((used_tokens as f64 / limit as f64) * 100.0).clamp(0.0, 100.0);
        let tier = classify_tier(used_pct, &cfg.thresholds);
        let tier_marker = match tier {
            ContextTier::Critical => "[Context Posture: CRITICAL]",
            ContextTier::Tight => "[Context Posture: TIGHT]",
            ContextTier::Nominal => "[Context Posture: NOMINAL]",
        };
        let cooldown = if cfg.posture_cooldown_turns == 0 {
            None
        } else {
            Some(cfg.posture_cooldown_turns)
        };
        if !has_recent_ephemeral_marker(transcript_path, tier_marker, cooldown) {
            parts.push(posture_msg);
            fired_rules.push(("context_posture", "inject"));
        }
    }

    if cfg.slice_invariants.enabled {
        if let Some(hint) = probe_recent_read_invariants_with_config(transcript_path, &cfg.slice_invariants) {
            if !hint.trim().is_empty() {
                parts.push(hint);
                fired_rules.push(("slice_invariants", "inject"));
            }
        }
    }

    if cfg.anti_reward_hacking.enabled {
        if let Some(guard_msg) = probe_recent_reward_hacking(transcript_path, &cfg.anti_reward_hacking) {
            if !guard_msg.trim().is_empty() {
                parts.push(guard_msg);
                fired_rules.push(("anti_reward_hacking", "warn"));
            }
        }
    }

    // SessionStart handles normal memory radar awakening once per session.
    // Keep a first-session-turn-only fallback for legacy hooks.json setups without SessionStart.
    if cfg.memory_radar.enabled
        && should_run_pre_invocation_memory_fallback(&input)
        && !has_recent_ephemeral_marker(transcript_path, "[Project Memory:", None)
    {
        if let Some(mem_hint) = probe_project_memory_with_config(ws_root, &cfg.memory_radar) {
            if !mem_hint.trim().is_empty() {
                parts.push(mem_hint);
                fired_rules.push(("memory_radar", "inject"));
            }
        }
    }

    if parts.is_empty() {
        emit_empty_response();
        return;
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    for (rule, action) in fired_rules {
        record_event(&cfg.telemetry, "PreInvocation", rule, action, elapsed_ms);
    }

    emit_hook_message(parts.join(" "));
}

fn emit_empty_response() {
    println!("{{\"injectSteps\":[]}}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn test_human_format() {
        assert_eq!(human_format(500), "500");
        assert_eq!(human_format(1_500), "1.5K");
        assert_eq!(human_format(50_629), "50.6K");
        assert_eq!(human_format(256_000), "256.0K");
        assert_eq!(human_format(1_048_576), "1.0M");
    }

    #[test]
    fn test_tier_classification_defaults() {
        let thresholds = ThresholdConfig::default();
        assert_eq!(classify_tier(0.0, &thresholds), ContextTier::Nominal);
        assert_eq!(classify_tier(59.9, &thresholds), ContextTier::Nominal);
        assert_eq!(classify_tier(60.0, &thresholds), ContextTier::Tight);
        assert_eq!(classify_tier(84.9, &thresholds), ContextTier::Tight);
        assert_eq!(classify_tier(85.0, &thresholds), ContextTier::Critical);
        assert_eq!(classify_tier(100.0, &thresholds), ContextTier::Critical);
    }

    #[test]
    fn test_tier_classification_custom_thresholds() {
        let thresholds = ThresholdConfig {
            tight: 0.50,
            critical: 0.80,
        };
        assert_eq!(classify_tier(49.0, &thresholds), ContextTier::Nominal);
        assert_eq!(classify_tier(50.0, &thresholds), ContextTier::Tight);
        assert_eq!(classify_tier(79.0, &thresholds), ContextTier::Tight);
        assert_eq!(classify_tier(80.0, &thresholds), ContextTier::Critical);
    }

    #[test]
    fn test_template_interpolation() {
        let template = "[Context: {tier}] {pct} ({used}/{limit}) - {remain} left";
        let res = interpolate_template(template, ContextTier::Nominal, 20.0, 51_200, 256_000);
        assert_eq!(res, "[Context: NOMINAL] 20.0% (51.2K/256.0K) - 204.8K left");
    }

    #[test]
    fn test_semantic_message_content() {
        let cfg = MonitorConfig::default();
        let nom = build_semantic_message(25_000, &cfg);
        assert!(nom.is_empty());

        let tight = build_semantic_message(140_000, &cfg);
        assert!(tight.contains("TIGHT"));
        assert!(!tight.contains("%"));

        let crit = build_semantic_message(180_000, &cfg);
        assert!(crit.contains("CRITICAL"));
        assert!(crit.contains("subagents"));
        assert!(!crit.contains("/compact"));
        assert!(!crit.contains("/handoff"));
        assert!(!crit.contains("%"));
    }

    #[test]
    fn test_probe_transcript_tokens() {
        use std::io::Write;
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join(format!("test_transcript_{}.jsonl", std::process::id()));

        let sample_lines = r#"{"type":"USER_INPUT","content":"hello"}
{"type":"PLANNER_RESPONSE","input_tokens":1200,"output_tokens":150,"cache_read_tokens":5000}
{"type":"TOOL_CALL","name":"run_command"}
{"type":"PLANNER_RESPONSE","input_tokens":3000,"output_tokens":200,"cache_read_tokens":20000}
{"type":"TOOL_RESULT","content":"success"}
"#;

        {
            let mut f = File::create(&test_file).unwrap();
            f.write_all(sample_lines.as_bytes()).unwrap();
        }

        let (used, output) = probe_transcript_tokens(&test_file);
        let _ = std::fs::remove_file(&test_file);

        assert_eq!(used, 23_000);
        assert_eq!(output, 200);
    }

    #[test]
    fn test_normalize_file_crlf() {
        let temp_dir = std::env::temp_dir();
        let toml_file = temp_dir.join(format!("test_crlf_{}.toml", std::process::id()));
        let bat_file = temp_dir.join(format!("test_crlf_{}.bat", std::process::id()));
        let bom_file = temp_dir.join(format!("test_bom_{}.txt", std::process::id()));

        std::fs::write(&toml_file, "a = 1\r\nb = 2\r\n").unwrap();
        std::fs::write(&bat_file, "@echo off\r\necho hi\r\n").unwrap();
        // UTF-8 BOM + CRLF
        let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
        bom_bytes.extend_from_slice("hello\r\nworld\r\n".as_bytes());
        std::fs::write(&bom_file, &bom_bytes).unwrap();

        assert!(normalize_file_crlf_if_needed(&toml_file));
        assert_eq!(std::fs::read_to_string(&toml_file).unwrap(), "a = 1\nb = 2\n");
        // Second call returns false when already LF
        assert!(!normalize_file_crlf_if_needed(&toml_file));

        // .bat files must retain CRLF
        assert!(!normalize_file_crlf_if_needed(&bat_file));
        assert_eq!(std::fs::read_to_string(&bat_file).unwrap(), "@echo off\r\necho hi\r\n");

        // BOM file must be stripped of BOM and normalized to LF
        assert!(normalize_file_crlf_if_needed(&bom_file));
        let bom_content = std::fs::read(&bom_file).unwrap();
        assert!(!bom_content.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(std::str::from_utf8(&bom_content).unwrap(), "hello\nworld\n");

        let _ = std::fs::remove_file(&toml_file);
        let _ = std::fs::remove_file(&bat_file);
        let _ = std::fs::remove_file(&bom_file);
    }

    #[test]
    fn test_strip_line_prefix_patterns() {
        // read_file style
        assert_eq!(strip_line_prefix_from_line("30:     let cleaned = text;"), Some("    let cleaned = text;"));
        assert_eq!(strip_line_prefix_from_line("1: # Title"), Some("# Title"));
        assert_eq!(strip_line_prefix_from_line("415: fn handle_pre_edit_hook() {"), Some("fn handle_pre_edit_hook() {"));
        assert_eq!(strip_line_prefix_from_line("31:"), Some(""));
        assert_eq!(strip_line_prefix_from_line("31: "), Some(""));

        // rg -n style
        assert_eq!(strip_line_prefix_from_line("30:let cleaned = text;"), Some("let cleaned = text;"));

        // pipe / outline styles
        assert_eq!(strip_line_prefix_from_line("30 |     let cleaned = text;"), Some("    let cleaned = text;"));
        assert_eq!(strip_line_prefix_from_line("30 │     let cleaned = text;"), Some("    let cleaned = text;"));
        assert_eq!(strip_line_prefix_from_line("L30:     let cleaned = text;"), Some("    let cleaned = text;"));

        // Non-line-number text should return None
        assert_eq!(strip_line_prefix_from_line("let x = 1;"), None);
        assert_eq!(strip_line_prefix_from_line("404 Not Found"), None);
        assert_eq!(strip_line_prefix_from_line("HTTP/1.1 200 OK"), None);
    }

    #[test]
    fn test_strip_line_number_prefixes_multiline() {
        let dirty = "30:     let x = 1;\n31: \n32:     let y = 2;\n";
        let (cleaned, modified) = strip_line_number_prefixes(dirty);
        assert!(modified);
        assert_eq!(cleaned, "    let x = 1;\n\n    let y = 2;\n");
    }

    #[test]
    fn test_sanitize_edit_target_verbatim_untouched() {
        let file_content = "10: this is actual line number in file\n20: next line\n";
        let target = "10: this is actual line number in file";
        // Since verbatim matches, it MUST NOT alter target
        assert_eq!(sanitize_edit_target(target, file_content), None);
    }

    #[test]
    fn test_sanitize_edit_target_fixes_read_file_artifacts() {
        let file_content = "fn compute() {\n    let a = 10;\n    let b = 20;\n    a + b\n}\n";
        let dirty_target = "2:     let a = 10;\n3:     let b = 20;";
        let sanitized = sanitize_edit_target(dirty_target, file_content);
        assert_eq!(sanitized, Some("    let a = 10;\n    let b = 20;".to_string()));
    }

    #[test]
    fn test_sanitize_edit_target_unmatched_returns_none() {
        let file_content = "fn compute() {\n    let a = 10;\n}\n";
        let dirty_target = "2:     let totally_different = 999;";
        assert_eq!(sanitize_edit_target(dirty_target, file_content), None);
    }

    #[test]
    fn test_sanitize_replacement_handling() {
        let dirty_rep = "2:     let a = 100;\n3:     let b = 200;";
        assert_eq!(
            sanitize_replacement_if_dirty(dirty_rep),
            Some("    let a = 100;\n    let b = 200;".to_string())
        );

        let clean_rep = "    let a = 100;\n    let b = 200;";
        assert_eq!(sanitize_replacement_if_dirty(clean_rep), None);
    }

    #[test]
    fn test_sanitize_edit_target_blank_line_gap_in_file() {
        let file_content = "import json\n\nfrom fastapi import APIRouter\nfrom fastapi.responses import StreamingResponse\n";
        let missing_blank_target = "import json\nfrom fastapi import APIRouter\nfrom fastapi.responses import StreamingResponse";
        let aligned = sanitize_edit_target(missing_blank_target, file_content);
        assert_eq!(
            aligned,
            Some("import json\n\nfrom fastapi import APIRouter\nfrom fastapi.responses import StreamingResponse".to_string())
        );
    }

    #[test]
    fn test_sanitize_edit_target_blank_line_gap_in_target() {
        let file_content = "import json\nfrom fastapi import APIRouter\n";
        let extra_blank_target = "import json\n\nfrom fastapi import APIRouter";
        let aligned = sanitize_edit_target(extra_blank_target, file_content);
        assert_eq!(
            aligned,
            Some("import json\nfrom fastapi import APIRouter".to_string())
        );
    }

    #[test]
    fn test_sanitize_edit_target_multiple_blank_gaps_ambiguous() {
        let file_content = "def foo():\n    let a = 1;\n\n    let b = 2;\n\ndef bar():\n    let a = 1;\n\n    let b = 2;\n";
        let target = "    let a = 1;\n    let b = 2;";
        assert_eq!(sanitize_edit_target(target, file_content), None);
    }

    #[test]
    fn test_sanitize_edit_target_crlf_blank_line_tolerance() {
        let file_content = "import json\r\n\r\nfrom fastapi import APIRouter\r\n";
        let target = "import json\nfrom fastapi import APIRouter";
        let aligned = sanitize_edit_target(target, file_content);
        assert_eq!(
            aligned,
            Some("import json\r\n\r\nfrom fastapi import APIRouter".to_string())
        );
    }

    #[test]
    fn test_sanitize_edits_array_mixed_clean_and_dirty() {
        let file_content = "import json\n\nfrom fastapi import APIRouter\n\nfn compute() {\n    let a = 10;\n    let b = 20;\n    a + b\n}\n\nfn footer() -> &'static str {\n    \"ok\"\n}\n";
        let edits = vec![
            // Clean verbatim hunk must remain untouched
            serde_json::json!({
                "Target": "fn footer() -> &'static str {\n    \"ok\"\n}",
                "Replacement": "fn footer() -> &'static str {\n    \"done\"\n}"
            }),
            // Dirty read_file line-number prefixes in both Target and Replacement
            serde_json::json!({
                "Target": "6:     let a = 10;\n7:     let b = 20;",
                "Replacement": "6:     let a = 100;\n7:     let b = 200;"
            }),
            // Missing blank line in Target
            serde_json::json!({
                "Target": "import json\nfrom fastapi import APIRouter",
                "Replacement": "import json\nimport os\n\nfrom fastapi import APIRouter"
            }),
        ];

        let sanitized = sanitize_edits_array(&edits, file_content)
            .expect("Should sanitize dirty hunks in Edits array");
        assert_eq!(sanitized.len(), 3);
        assert_eq!(sanitized[0], edits[0]);
        assert_eq!(
            sanitized[1]["Target"],
            serde_json::Value::String("    let a = 10;\n    let b = 20;".to_string())
        );
        assert_eq!(
            sanitized[1]["Replacement"],
            serde_json::Value::String("    let a = 100;\n    let b = 200;".to_string())
        );
        assert_eq!(
            sanitized[2]["Target"],
            serde_json::Value::String("import json\n\nfrom fastapi import APIRouter".to_string())
        );
    }

    #[test]
    fn test_sanitize_edits_array_all_clean_returns_none() {
        let file_content = "let x = 1;\nlet y = 2;\n";
        let edits = vec![
            serde_json::json!({"Target": "let x = 1;", "Replacement": "let x = 10;"}),
            serde_json::json!({"Target": "let y = 2;", "Replacement": ""}),
        ];
        assert_eq!(sanitize_edits_array(&edits, file_content), None);
    }

    #[test]
    fn test_sanitize_edits_array_trailing_ws_with_empty_replacement() {
        let file_content = "fn demo() {\n    let x = 42;   \n    return x;\n}\n";
        let edits = vec![serde_json::json!({
            "Target": "    let x = 42;\n    return x;",
            "Replacement": ""
        })];
        let sanitized = sanitize_edits_array(&edits, file_content)
            .expect("Should align trailing whitespace in Edits hunk");
        assert_eq!(
            sanitized[0]["Target"],
            serde_json::Value::String("    let x = 42;   \n    return x;".to_string())
        );
        assert_eq!(
            sanitized[0]["Replacement"],
            serde_json::Value::String(String::new())
        );
    }

    #[test]
    fn test_slice_invariants_denoised_default_and_opt_in() {
        let content = "Showing lines 56-62 of 322\n56:    - Use spatial directional anchors\n57:    - [geo label] is transparent\n58:    - ONLY when a label sits directly on top of a solid line\n59:    - CRITICAL SYNTAX GUARD: NEVER put midway or sloped inside a standalone \\\\node at (...)!\n60:    - Angle Arcs: ALWAYS specify explicit physical units\n61: 3. Language & Character Set Discipline:\n62:    - ALL node labels, annotations ($A$, $B$, \\\\theta)";

        // Default config is tabs-only: markdown 3-space lists and \\ paths do not trigger noise
        assert_eq!(SliceInvariants::detect_from_read_output(content), None);

        // Opt-in config still supports odd indents and double backslashes if explicitly enabled
        let opt_in = SliceInvariantsConfig {
            detect_odd_indents: true,
            detect_double_backslashes: true,
            ..SliceInvariantsConfig::default()
        };
        let inv = SliceInvariants::detect_from_read_output_with_config(content, &opt_in)
            .expect("Should detect invariants when opted in");
        assert_eq!(inv.odd_indents, vec![3]);
        assert!(inv.has_double_backslashes);
        assert!(!inv.has_tabs);
        let hint = inv.format_hint();
        assert!(hint.contains("3-space indent"));
        assert!(hint.contains(r"\\ escape"));
    }

    #[test]
    fn test_slice_invariants_standard_clean_code() {
        let py_content = "Showing lines 10-15 of 100\n10: def compute_total(items):\n11:     total = 0\n12:     for item in items:\n13:         total += item.price\n14:     return total\n";
        assert_eq!(SliceInvariants::detect_from_read_output(py_content), None);

        let ts_content = "Showing lines 1-6 of 50\n1: /**\n2:  * Standard JSDoc comment with 1-space before star\n3:  */\n4: export function add(a: number, b: number): number {\n5:   return a + b;\n6: }\n";
        assert_eq!(SliceInvariants::detect_from_read_output(ts_content), None);
    }

    #[test]
    fn test_slice_invariants_tabs_and_trailing_ws_auto_healed() {
        let tab_content = "Showing lines 1-2 of 10\n1:\tfunc main() {\n2:\t\tprintln(\"hello\")\n";
        let inv = SliceInvariants::detect_from_read_output(tab_content).expect("Should detect tabs");
        assert!(inv.has_tabs);
        assert!(inv.format_hint().contains(r"tab (\t) indent"));

        // Trailing whitespace alone does not nag the LLM (handled silently by sanitizer.rs)
        let trailing_content = "Showing lines 1-2 of 10\n1:     line with trailing space   \n2:     normal line\n";
        assert_eq!(SliceInvariants::detect_from_read_output(trailing_content), None);

        // Verify sanitizer.rs auto-heals multi-line targets spanning lines with trailing whitespace
        let file_with_trailing = "fn demo() {\n    let x = 42;   \n    return x;\n}\n";
        assert_eq!(
            sanitize_edit_target("    let x = 42;\n    return x;", file_with_trailing),
            Some("    let x = 42;   \n    return x;".to_string())
        );
    }

    #[test]
    fn test_parallel_read_invariants_and_ephemeral_cooldown() {
        use std::io::Write;
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join(format!("test_parallel_inv_{}.jsonl", std::process::id()));

        let sample_lines = r#"{"type":"USER_INPUT","content":"check files"}
{"type":"EPHEMERAL_MESSAGE","content":"[Project Memory: active (.agents/memory/pitfalls.md - 12 entries; query via rg)]"}
{"type":"PLANNER_RESPONSE","input_tokens":1000,"output_tokens":100}
{"type":"GENERIC","content":"Showing lines 1-2 of 10\n1:\tfunc main() {\n2:\t\treturn\n"}
{"type":"GENERIC","content":"Showing lines 1-2 of 10\n1: def clean_python():\n2:     return True\n"}
"#;
        {
            let mut f = File::create(&test_file).unwrap();
            f.write_all(sample_lines.as_bytes()).unwrap();
        }

        // Should detect tab invariant from first GENERIC step even though second GENERIC step is clean
        let hint = probe_recent_read_invariants(&test_file).expect("Should merge parallel read_file invariants");
        assert!(hint.contains(r"tab (\t) indent"));

        // Should detect recent [Project Memory: marker in the 64KB chunk (both EPHEMERAL_MESSAGE & SYSTEM_MESSAGE)
        assert!(has_recent_ephemeral_marker(&test_file, "[Project Memory:", None));
        assert!(!has_recent_ephemeral_marker(&test_file, "[Context Posture: CRITICAL]", Some(5)));

        let sys_msg_file = temp_dir.join(format!("test_sys_msg_{}.jsonl", std::process::id()));
        let sys_lines = r#"{"type":"USER_INPUT","content":"check files"}
{"type":"SYSTEM_MESSAGE","content":{"systemMessage":"[Project Memory: active (.agents/memory/pitfalls.md - 5 entries; query via rg)]"}}
{"type":"PLANNER_RESPONSE","input_tokens":1000,"output_tokens":100}
{"type":"GENERIC","content":"Showing lines 1-2 of 10\n1:\tfunc main() {\n2:\t\treturn\n"}
{"type":"SYSTEM_MESSAGE","content":"[Context Posture: TIGHT]"}
"#;
        {
            let mut f = File::create(&sys_msg_file).unwrap();
            f.write_all(sys_lines.as_bytes()).unwrap();
        }

        // SYSTEM_MESSAGE should be skipped during recent read_file invariant scanning
        let sys_inv = probe_recent_read_invariants(&sys_msg_file).expect("Should skip SYSTEM_MESSAGE to find read_file");
        assert!(sys_inv.contains(r"tab (\t) indent"));
        // Cooldown detector must match both string and object SYSTEM_MESSAGE forms
        assert!(has_recent_ephemeral_marker(&sys_msg_file, "[Project Memory:", None));
        assert!(has_recent_ephemeral_marker(&sys_msg_file, "[Context Posture: TIGHT]", Some(5)));

        let _ = std::fs::remove_file(&test_file);
        let _ = std::fs::remove_file(&sys_msg_file);
    }

    #[test]
    fn test_hook_output_uses_system_message_contract() {
        let out = build_hook_output("[Project Memory: active]".to_string());
        let json = serde_json::to_string(&out).expect("HookOutput should serialize");
        assert_eq!(
            json,
            r#"{"injectSteps":[{"systemMessage":{"systemMessage":"[Project Memory: active]"}}]}"#
        );
        assert!(!json.contains("ephemeralMessage"));
    }

    #[test]
    fn test_pre_invocation_memory_fallback_gated_to_first_session_turn() {
        let opening_turn = HookInput {
            invocation_num: Some(1),
            initial_num_steps: Some(1),
            ..Default::default()
        };
        assert!(should_run_pre_invocation_memory_fallback(&opening_turn));

        // Subsequent user turns reset invocationNum=1, but initialNumSteps grows
        let later_user_turn = HookInput {
            invocation_num: Some(1),
            initial_num_steps: Some(42),
            ..Default::default()
        };
        assert!(!should_run_pre_invocation_memory_fallback(&later_user_turn));

        let mid_turn = HookInput {
            invocation_num: Some(2),
            initial_num_steps: Some(1),
            ..Default::default()
        };
        assert!(!should_run_pre_invocation_memory_fallback(&mid_turn));
    }

    #[test]
    fn test_probe_project_memory_cases() {
        let temp_dir = env::temp_dir().join(format!("test_mem_radar_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        // Case 1: No .agents/memory dir -> None
        assert_eq!(probe_project_memory(Some(&temp_dir)), None);

        // Case 2: .agents/memory exists but empty
        let mem_dir = temp_dir.join(".agents").join("memory");
        std::fs::create_dir_all(&mem_dir).unwrap();
        let hint_ready = probe_project_memory(Some(&temp_dir)).expect("Should return ready hint");
        assert!(hint_ready.contains("Project Memory: ready"));

        // Case 2b: pitfalls.md has only Format template line -> still ready, NOT 1 entry
        let pitfalls = mem_dir.join("pitfalls.md");
        std::fs::write(
            &pitfalls,
            "# Pitfalls\n\n## Format:\n- **`[Tag/Domain]`**: Summary ➔ Fix (`YYYY-MM-DD`).\n\n## Verified Traps\n",
        )
        .unwrap();
        let hint_template_only =
            probe_project_memory(Some(&temp_dir)).expect("Should return ready hint for template-only file");
        assert!(hint_template_only.contains("Project Memory: ready"));

        // Case 3: pitfalls.md exists with Format example + 2 real entries -> counts 2, NOT 3
        std::fs::write(
            &pitfalls,
            "# Pitfalls\n\n## Format:\n- **`[Tag/Domain]`**: Summary ➔ Fix (`YYYY-MM-DD`).\n\n## Verified Traps\n\n- [Windows]: CRLF issue ➔ Normalize file\n- [Git]: Avoid rebase -i ➔ Soft reset\n",
        )
        .unwrap();
        let hint_active = probe_project_memory(Some(&temp_dir)).expect("Should return active hint");
        assert!(hint_active.contains("Project Memory: active"));
        assert!(hint_active.contains("2 entries"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_model_profile_resolution_and_json_config() {
        let raw_json = include_str!("../config.json");
        let base_cfg: MonitorConfig = serde_json::from_str(raw_json).expect("config.json should deserialize cleanly");

        // Unmatched or missing model retains base defaults (200k / 0.55 / 0.80)
        let default_resolved = base_cfg.resolve_for_model(Some("Gemini 3.8 Flash"));
        assert_eq!(default_resolved.context_limit, 200_000);
        assert!(build_semantic_message(105_000, &default_resolved).is_empty());
        assert!(build_semantic_message(115_000, &default_resolved).contains("TIGHT"));
        assert!(build_semantic_message(165_000, &default_resolved).contains("CRITICAL"));

        // Orchestrator precedes Neon/Carbon so "Orchestrator (Neon)" resolves to orchestrator (280k / 0.57 / 0.82)
        let orch_resolved = base_cfg.resolve_for_model(Some("Orchestrator (Neon)"));
        assert_eq!(orch_resolved.context_limit, 280_000);
        assert!(build_semantic_message(150_000, &orch_resolved).is_empty());
        assert!(build_semantic_message(165_000, &orch_resolved).contains("TIGHT"));
        assert!(build_semantic_message(235_000, &orch_resolved).contains("CRITICAL"));

        // Neon resolves to 250k / 0.56 / 0.82 (warns well below ~256K compaction ceiling)
        let neon_resolved = base_cfg.resolve_for_model(Some("Gemini 4 Neon (High)"));
        assert_eq!(neon_resolved.context_limit, 250_000);
        assert!(build_semantic_message(130_000, &neon_resolved).is_empty());
        assert!(build_semantic_message(145_000, &neon_resolved).contains("TIGHT"));
        assert!(build_semantic_message(210_000, &neon_resolved).contains("CRITICAL"));

        // Carbon resolves to 200k / 0.55 / 0.80 (tight budget for highest-cost deep reasoning)
        let carbon_resolved = base_cfg.resolve_for_model(Some("Gemini 4 Carbon (High)"));
        assert_eq!(carbon_resolved.context_limit, 200_000);
        assert!(build_semantic_message(165_000, &carbon_resolved).contains("CRITICAL"));

        // Helium resolves to 250k / 0.60 / 0.84 (efficient executor with disciplined reads)
        let helium_resolved = base_cfg.resolve_for_model(Some("Gemini Helium (High)"));
        assert_eq!(helium_resolved.context_limit, 250_000);
        assert!(build_semantic_message(145_000, &helium_resolved).is_empty());
        assert!(build_semantic_message(155_000, &helium_resolved).contains("TIGHT"));
        assert!(build_semantic_message(215_000, &helium_resolved).contains("CRITICAL"));

        // Hydrogen model matches case-insensitively and shifts to compact 180k / 0.55 / 0.80 posture
        let hydrogen_resolved = base_cfg.resolve_for_model(Some("Gemini 4 Hydrogen (High)"));
        assert_eq!(hydrogen_resolved.context_limit, 180_000);
        assert!(build_semantic_message(95_000, &hydrogen_resolved).is_empty());
        let tight_msg = build_semantic_message(105_000, &hydrogen_resolved);
        assert!(tight_msg.contains("TIGHT"));
        let crit_msg = build_semantic_message(150_000, &hydrogen_resolved);
        assert!(crit_msg.contains("CRITICAL"));
        assert!(!crit_msg.contains("converge directly"));
        // Unoverridden fields remain intact
        assert!(hydrogen_resolved.memory_radar.enabled);
        assert!(hydrogen_resolved.slice_invariants.enabled);

        // Claude 5.5 resolves to 200k / 0.55 / 0.80
        let claude_resolved = base_cfg.resolve_for_model(Some("Claude Opus 5.5 (High)"));
        assert_eq!(claude_resolved.context_limit, 200_000);
        assert!(build_semantic_message(165_000, &claude_resolved).contains("CRITICAL"));
    }
}
