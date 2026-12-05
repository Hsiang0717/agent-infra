use crate::config::SafetyGuardConfig;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyVerdict {
    /// `"deny"` or `"ask"`
    pub decision: &'static str,
    pub rule: &'static str,
    pub reason: String,
}

// ─── Shell Command Splitting & Tokenizing ────────────────────────────────────

fn split_shell_segments(cmd: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c == '\'' && !in_double {
            in_single = !in_single;
            cur.push(c);
            i += 1;
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            cur.push(c);
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if c == ';' || c == '\n' {
                if !cur.trim().is_empty() {
                    segments.push(cur.trim().to_string());
                }
                cur.clear();
                i += 1;
                continue;
            }
            if (c == '&' && i + 1 < chars.len() && chars[i + 1] == '&')
                || (c == '|' && i + 1 < chars.len() && chars[i + 1] == '|')
            {
                if !cur.trim().is_empty() {
                    segments.push(cur.trim().to_string());
                }
                cur.clear();
                i += 2;
                continue;
            }
            if c == '|' {
                if !cur.trim().is_empty() {
                    segments.push(cur.trim().to_string());
                }
                cur.clear();
                i += 1;
                continue;
            }
        }
        cur.push(c);
        i += 1;
    }

    if !cur.trim().is_empty() {
        segments.push(cur.trim().to_string());
    }
    segments
}

fn tokenize_segment(seg: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;

    for c in seg.chars() {
        if c == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if c.is_whitespace() && !in_single && !in_double {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn leading_cmd_name(tokens: &[String]) -> Option<String> {
    let first = tokens.first()?;
    let base = first
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(first)
        .to_lowercase();
    Some(base.strip_suffix(".exe").unwrap_or(&base).to_string())
}

// ─── Secret Write Guard (--pre-edit, delta-only, deny) ───────────────────────

fn is_safe_env_template_path(path: &str) -> bool {
    let lower = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    matches!(
        lower.as_str(),
        ".env.example"
            | ".env.sample"
            | ".env.template"
            | ".env.dist"
            | ".env.schema"
            | ".env.defaults"
            | ".env.default"
    )
}

fn is_placeholder_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    const MARKERS: &[&str] = &[
        "example",
        "dummy",
        "placeholder",
        "your_",
        "your-",
        "<your",
        "redacted",
        "changeme",
        "replace_me",
        "test_key",
        "fake_key",
        "mock_",
        "xxxx",
        "00000000",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

fn has_bounded_prefixed_token<F>(line: &str, prefix: &str, min_tail_len: usize, valid_char: F) -> bool
where
    F: Fn(char) -> bool,
{
    let mut search_from = 0;
    while let Some(rel_idx) = line[search_from..].find(prefix) {
        let start = search_from + rel_idx;
        let boundary_ok = if start == 0 {
            true
        } else {
            line[..start]
                .chars()
                .next_back()
                .map(|c| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(true)
        };

        let tail_start = start + prefix.len();
        if boundary_ok && tail_start < line.len() {
            let tail = &line[tail_start..];
            let mut count = 0usize;
            let mut end_boundary_ok = true;
            for ch in tail.chars() {
                if valid_char(ch) {
                    count += 1;
                } else {
                    if ch.is_ascii_alphanumeric() {
                        end_boundary_ok = false;
                    }
                    break;
                }
            }
            if count >= min_tail_len && end_boundary_ok {
                return true;
            }
        }
        search_from = tail_start;
    }
    false
}

fn detect_secret_in_line(line: &str) -> Option<&'static str> {
    if is_placeholder_line(line) {
        return None;
    }

    // PEM private key header (split literals so this source file never self-triggers)
    if let Some(pos) = line.find("-----BEGIN ") {
        let rest = &line[pos + 11..];
        if rest.contains("PRIVATE KEY-----") || rest.contains("PGP PRIVATE KEY BLOCK-----") {
            return Some("Private key PEM block");
        }
    }

    // AWS Access Key ID: AKIA + 16 uppercase alnum
    if has_bounded_prefixed_token(line, "AKIA", 16, |c| {
        c.is_ascii_uppercase() || c.is_ascii_digit()
    }) {
        return Some("AWS Access Key ID (AKIA...)");
    }

    // GitHub personal access tokens
    if has_bounded_prefixed_token(line, "ghp_", 30, |c| c.is_ascii_alphanumeric()) {
        return Some("GitHub Personal Access Token (ghp_...)");
    }
    if has_bounded_prefixed_token(line, "github_pat_", 40, |c| {
        c.is_ascii_alphanumeric() || c == '_'
    }) {
        return Some("GitHub Fine-Grained PAT (github_pat_...)");
    }

    // Anthropic / OpenAI project API keys
    if has_bounded_prefixed_token(line, "sk-ant-api", 20, |c| {
        c.is_ascii_alphanumeric() || c == '_' || c == '-'
    }) {
        return Some("Anthropic API key (sk-ant-api...)");
    }
    if has_bounded_prefixed_token(line, "sk-proj-", 20, |c| {
        c.is_ascii_alphanumeric() || c == '_' || c == '-'
    }) {
        return Some("OpenAI project API key (sk-proj-...)");
    }

    // Google API key: AIza + 35 chars
    if has_bounded_prefixed_token(line, "AIza", 35, |c| {
        c.is_ascii_alphanumeric() || c == '_' || c == '-'
    }) {
        return Some("Google API key (AIza...)");
    }

    // Slack bot/user token
    if has_bounded_prefixed_token(line, "xoxb-", 20, |c| {
        c.is_ascii_alphanumeric() || c == '-'
    }) || has_bounded_prefixed_token(line, "xoxp-", 20, |c| {
        c.is_ascii_alphanumeric() || c == '-'
    }) {
        return Some("Slack API token (xoxb-/xoxp-...)");
    }

    None
}

fn scan_added_lines_for_secret(target: Option<&str>, replacement: &str) -> Option<&'static str> {
    let old_lines: HashSet<&str> = target
        .map(|t| t.lines().map(|l| l.trim()).collect())
        .unwrap_or_default();

    for line in replacement.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || old_lines.contains(trimmed) {
            continue;
        }
        if let Some(kind) = detect_secret_in_line(trimmed) {
            return Some(kind);
        }
    }
    None
}

pub fn check_edit_secret_writes(
    tool_name: &str,
    args: &serde_json::Map<String, serde_json::Value>,
    cfg: &SafetyGuardConfig,
) -> Option<SafetyVerdict> {
    if !cfg.enabled || !cfg.block_secret_writes {
        return None;
    }

    let path = args
        .get("Path")
        .or_else(|| args.get("TargetFile"))
        .or_else(|| args.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if is_safe_env_template_path(path) {
        return None;
    }

    let detected = if tool_name == "write_file" {
        let content = args.get("Content").and_then(|v| v.as_str()).unwrap_or("");
        scan_added_lines_for_secret(None, content)
    } else if let Some(edits) = args.get("Edits").and_then(|v| v.as_array()) {
        edits.iter().find_map(|item| {
            let obj = item.as_object()?;
            let target = obj.get("Target").and_then(|v| v.as_str());
            let rep = obj.get("Replacement").and_then(|v| v.as_str())?;
            scan_added_lines_for_secret(target, rep)
        })
    } else {
        let target = args.get("Target").and_then(|v| v.as_str());
        let rep = args.get("Replacement").and_then(|v| v.as_str()).unwrap_or("");
        scan_added_lines_for_secret(target, rep)
    };

    detected.map(|kind| SafetyVerdict {
        decision: "deny",
        rule: "safety_secret_write",
        reason: format!(
            "[Safety Guard] Blocked writing suspected live secret ({}) into `{}`. Store credentials in environment variables or an untracked secret manager, never in source files.",
            kind,
            if path.is_empty() { "target file" } else { path }
        ),
    })
}

// ─── Command Safety Guard (--pre-command, deny + ask) ────────────────────────

fn is_sensitive_filename(raw_arg: &str) -> bool {
    let cleaned = raw_arg.trim().trim_matches(['"', '\'']);
    if cleaned.is_empty() || cleaned.starts_with('-') {
        return false;
    }
    let base = cleaned
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(cleaned)
        .to_lowercase();

    if is_safe_env_template_path(&base) {
        return false;
    }

    if base == ".env" || base.starts_with(".env.") {
        return true;
    }
    if base.ends_with(".pem")
        || base.ends_with(".key")
        || base.ends_with(".p12")
        || base.ends_with(".pfx")
    {
        return true;
    }
    matches!(
        base.as_str(),
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "credentials.json"
            | "service-account.json"
            | ".npmrc"
            | ".pypirc"
    )
}

fn find_git_subcommand(tokens: &[String]) -> Option<(usize, String)> {
    let mut i = 1usize;
    while i < tokens.len() {
        let t = &tokens[i];
        if matches!(
            t.as_str(),
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace"
        ) {
            i += 2;
            continue;
        }
        if t.starts_with('-') {
            i += 1;
            continue;
        }
        return Some((i, t.to_lowercase()));
    }
    None
}

fn is_main_branch_ref(arg: &str) -> bool {
    let trimmed = arg.trim().trim_start_matches('+');
    let target = trimmed.rsplit(':').next().unwrap_or(trimmed);
    let normalized = target
        .strip_prefix("refs/heads/")
        .or_else(|| target.strip_prefix("origin/"))
        .unwrap_or(target);
    matches!(normalized, "main" | "master")
}

fn check_git_segment(tokens: &[String], cfg: &SafetyGuardConfig) -> Option<SafetyVerdict> {
    let (sub_idx, subcmd) = find_git_subcommand(tokens)?;
    let args = &tokens[sub_idx + 1..];

    // 1. Block staging secret files (`git add .env`, `*.pem`, etc.)
    if cfg.block_secret_staging && subcmd == "add" {
        for arg in args {
            if arg == "--" {
                continue;
            }
            if is_sensitive_filename(arg) {
                return Some(SafetyVerdict {
                    decision: "deny",
                    rule: "safety_secret_stage",
                    reason: format!(
                        "[Safety Guard] Blocked `git add` on sensitive credential file `{}`. Keep secrets out of version control (use `.env.example` for templates).",
                        arg
                    ),
                });
            }
        }
    }

    // 2. Block force-push to main/master; ask for force-push elsewhere
    if subcmd == "push" {
        let has_hard_force = args.iter().any(|a| a == "--force" || a == "-f");
        let has_lease = args.iter().any(|a| a.starts_with("--force-with-lease"));
        if has_hard_force && !has_lease {
            let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
            let targets_main = positional.iter().any(|a| is_main_branch_ref(a));
            if targets_main && cfg.block_force_push_main {
                return Some(SafetyVerdict {
                    decision: "deny",
                    rule: "safety_force_push_main",
                    reason: "[Safety Guard] Blocked `git push --force` to `main`/`master`. Rewriting shared default-branch history is forbidden.".to_string(),
                });
            }
            if cfg.ask_destructive_commands {
                return Some(SafetyVerdict {
                    decision: "ask",
                    rule: "safety_destructive",
                    reason: "[Safety Guard] `git push --force` rewrites remote branch history. Confirm or prefer `--force-with-lease`.".to_string(),
                });
            }
        }
    }

    if !cfg.ask_destructive_commands {
        return None;
    }

    // 3. Destructive git working-tree wipes (ask)
    if subcmd == "reset" && args.iter().any(|a| a == "--hard") {
        return Some(SafetyVerdict {
            decision: "ask",
            rule: "safety_destructive",
            reason: "[Safety Guard] `git reset --hard` permanently discards uncommitted changes. Confirm before proceeding.".to_string(),
        });
    }

    if subcmd == "checkout" || subcmd == "restore" {
        let has_dot = args.iter().any(|a| a == "." || a == "./" || a == ".\\");
        if has_dot {
            return Some(SafetyVerdict {
                decision: "ask",
                rule: "safety_destructive",
                reason: format!(
                    "[Safety Guard] `git {} .` discards all uncommitted working-tree changes across the repository. Confirm before proceeding.",
                    subcmd
                ),
            });
        }
    }

    if subcmd == "clean" {
        let has_force = args.iter().any(|a| {
            a == "--force"
                || (a.starts_with('-') && !a.starts_with("--") && a.chars().skip(1).any(|c| c == 'f'))
        });
        if has_force {
            let paths: Vec<&String> = args
                .iter()
                .filter(|a| !a.starts_with('-') && a.as_str() != "--")
                .collect();
            let wipes_all = paths.is_empty()
                || paths
                    .iter()
                    .any(|p| matches!(p.as_str(), "." | "./" | ".\\" | "/"));
            if wipes_all {
                return Some(SafetyVerdict {
                    decision: "ask",
                    rule: "safety_destructive",
                    reason: "[Safety Guard] `git clean -f` without a targeted subpath permanently deletes untracked files across the repository. Confirm before proceeding.".to_string(),
                });
            }
        }
    }

    None
}

fn normalize_path_for_prefix(p: &str) -> String {
    p.replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

fn is_dangerous_delete_target(raw_target: &str, workspace_root: Option<&Path>) -> bool {
    let t = raw_target.trim().trim_matches(['"', '\'']);
    if t.is_empty() || t.starts_with('-') {
        return false;
    }
    let norm = t.replace('\\', "/");
    let lower = norm.to_lowercase();

    // Root, drive root, home, or parent traversal
    if norm == "/"
        || norm == "."
        || norm == ".."
        || norm.starts_with("../")
        || norm.contains("/../")
        || norm == "~"
        || norm.starts_with("~/")
        || lower.starts_with("$home")
        || lower.starts_with("$env:userprofile")
        || lower.starts_with("%userprofile%")
        || lower.starts_with("$env:systemdrive")
    {
        return true;
    }

    // Drive root like C: or C:/
    let bytes = lower.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &lower[2..];
        if rest.is_empty() || rest == "/" {
            return true;
        }
        // Absolute Windows path: check if outside workspace
        if let Some(ws) = workspace_root {
            let ws_norm = normalize_path_for_prefix(&ws.to_string_lossy());
            let target_norm = normalize_path_for_prefix(t);
            if !ws_norm.is_empty() && target_norm != ws_norm && !target_norm.starts_with(&format!("{}/", ws_norm)) {
                return true;
            }
        }
    } else if norm.starts_with('/') {
        // Absolute POSIX path outside workspace
        if let Some(ws) = workspace_root {
            let ws_norm = normalize_path_for_prefix(&ws.to_string_lossy());
            let target_norm = normalize_path_for_prefix(t);
            if !ws_norm.is_empty() && target_norm != ws_norm && !target_norm.starts_with(&format!("{}/", ws_norm)) {
                return true;
            }
        }
    }

    false
}

fn check_destructive_delete_segment(
    cmd_name: &str,
    tokens: &[String],
    workspace_root: Option<&Path>,
) -> Option<SafetyVerdict> {
    let args = &tokens[1..];
    let is_rm_rf = if cmd_name == "rm" {
        let mut has_r = false;
        let mut has_f = false;
        for a in args {
            let l = a.to_lowercase();
            if l == "--recursive" {
                has_r = true;
            } else if l == "--force" {
                has_f = true;
            } else if l.starts_with('-') && !l.starts_with("--") {
                if l.contains('r') {
                    has_r = true;
                }
                if l.contains('f') {
                    has_f = true;
                }
            }
        }
        has_r && has_f
    } else if matches!(cmd_name, "remove-item" | "ri" | "del" | "rd" | "erase") {
        let has_r = args.iter().any(|a| {
            let l = a.to_lowercase();
            l == "-recurse" || l == "-r"
        });
        let has_f = args.iter().any(|a| {
            let l = a.to_lowercase();
            l == "-force" || l == "-fo"
        });
        has_r && has_f
    } else {
        false
    };

    if !is_rm_rf {
        return None;
    }

    for arg in args {
        if is_dangerous_delete_target(arg, workspace_root) {
            return Some(SafetyVerdict {
                decision: "ask",
                rule: "safety_destructive",
                reason: format!(
                    "[Safety Guard] Recursive forced deletion targets `{}` (outside workspace or root/parent path). Confirm before proceeding.",
                    arg
                ),
            });
        }
    }
    None
}

fn check_destructive_infra_or_sql(
    cmd_name: &str,
    tokens: &[String],
    raw_segment: &str,
) -> Option<SafetyVerdict> {
    // Skip search/read-only/print commands so discussing or grepping SQL never triggers
    if matches!(
        cmd_name,
        "rg" | "grep" | "git" | "echo" | "write-output" | "write-host" | "select-string" | "findstr"
    ) {
        return None;
    }

    if cmd_name == "terraform" && tokens.iter().any(|t| t.eq_ignore_ascii_case("destroy")) {
        return Some(SafetyVerdict {
            decision: "ask",
            rule: "safety_destructive",
            reason: "[Safety Guard] `terraform destroy` tears down managed infrastructure. Confirm before proceeding.".to_string(),
        });
    }

    if cmd_name == "kubectl" {
        let lower_tokens: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
        let has_delete = lower_tokens.iter().any(|t| t == "delete");
        let has_ns = lower_tokens.iter().any(|t| t == "namespace" || t == "ns");
        if has_delete && has_ns {
            return Some(SafetyVerdict {
                decision: "ask",
                rule: "safety_destructive",
                reason: "[Safety Guard] `kubectl delete namespace` removes an entire namespace and its workloads. Confirm before proceeding.".to_string(),
            });
        }
    }

    if cmd_name == "docker" {
        let lower_tokens: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
        let is_vol_prune =
            lower_tokens.windows(2).any(|w| w[0] == "volume" && w[1] == "prune");
        let is_sys_prune_all = lower_tokens
            .windows(2)
            .any(|w| w[0] == "system" && w[1] == "prune")
            && lower_tokens.iter().any(|t| t == "-a" || t == "--all" || t == "--volumes");
        if is_vol_prune || is_sys_prune_all {
            return Some(SafetyVerdict {
                decision: "ask",
                rule: "safety_destructive",
                reason: "[Safety Guard] Destructive Docker prune removes persistent volumes or images. Confirm before proceeding.".to_string(),
            });
        }
    }

    let upper = raw_segment.to_uppercase();
    for sql_op in ["DROP DATABASE", "DROP SCHEMA", "DROP TABLE", "TRUNCATE TABLE"] {
        if upper.contains(sql_op) {
            return Some(SafetyVerdict {
                decision: "ask",
                rule: "safety_destructive",
                reason: format!(
                    "[Safety Guard] Destructive SQL statement (`{}`) detected. Confirm before executing.",
                    sql_op
                ),
            });
        }
    }

    None
}

pub fn check_command_safety(
    cmd_line: &str,
    workspace_root: Option<&Path>,
    cfg: &SafetyGuardConfig,
) -> Option<SafetyVerdict> {
    if !cfg.enabled {
        return None;
    }

    let mut first_ask: Option<SafetyVerdict> = None;

    for seg in split_shell_segments(cmd_line) {
        let tokens = tokenize_segment(&seg);
        let Some(cmd_name) = leading_cmd_name(&tokens) else {
            continue;
        };

        let verdict = if cmd_name == "git" {
            check_git_segment(&tokens, cfg)
        } else if cfg.ask_destructive_commands {
            check_destructive_delete_segment(&cmd_name, &tokens, workspace_root)
                .or_else(|| check_destructive_infra_or_sql(&cmd_name, &tokens, &seg))
        } else {
            None
        };

        if let Some(v) = verdict {
            if v.decision == "deny" {
                return Some(v);
            }
            if first_ask.is_none() {
                first_ask = Some(v);
            }
        }
    }

    first_ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_write_blocks_live_keys_and_allows_placeholders() {
        let cfg = SafetyGuardConfig::default();

        // Synthetic live-shaped AWS key (constructed via concat so file has no literal key)
        let aws_line = format!("AWS_KEY={}{}", "AKIA", "1234567890ABCDEF");
        let mut args = serde_json::Map::new();
        args.insert("Path".into(), serde_json::json!("src/config.ts"));
        args.insert("Target".into(), serde_json::json!("const x = 1;"));
        args.insert("Replacement".into(), serde_json::json!(aws_line));
        let v = check_edit_secret_writes("edit_file", &args, &cfg).expect("should deny AWS key");
        assert_eq!(v.decision, "deny");
        assert_eq!(v.rule, "safety_secret_write");

        // Placeholder line is allowed
        let mut placeholder_args = serde_json::Map::new();
        placeholder_args.insert("Path".into(), serde_json::json!("src/config.ts"));
        placeholder_args.insert(
            "Content".into(),
            serde_json::json!(format!("// example: {}{}", "AKIA", "1234567890ABCDEF")),
        );
        assert!(check_edit_secret_writes("write_file", &placeholder_args, &cfg).is_none());

        // .env.example is allowed
        let mut env_example = serde_json::Map::new();
        env_example.insert("Path".into(), serde_json::json!(".env.example"));
        env_example.insert("Content".into(), serde_json::json!(aws_line));
        assert!(check_edit_secret_writes("write_file", &env_example, &cfg).is_none());

        // Delta-only: if Target already had the line, editing another line does not false-positive
        let pem_line = format!("{}RSA {}", "-----BEGIN ", "PRIVATE KEY-----");
        let mut delta_args = serde_json::Map::new();
        delta_args.insert("Path".into(), serde_json::json!("src/fixture.txt"));
        delta_args.insert(
            "Target".into(),
            serde_json::json!(format!("{}\nold = 1", pem_line)),
        );
        delta_args.insert(
            "Replacement".into(),
            serde_json::json!(format!("{}\nold = 2", pem_line)),
        );
        assert!(check_edit_secret_writes("edit_file", &delta_args, &cfg).is_none());
    }

    #[test]
    fn test_git_secret_staging_and_force_push_main() {
        let cfg = SafetyGuardConfig::default();

        let v1 = check_command_safety("git add .env", None, &cfg).expect("block .env");
        assert_eq!(v1.decision, "deny");
        assert_eq!(v1.rule, "safety_secret_stage");

        let v2 = check_command_safety("git add config/server.pem", None, &cfg).expect("block .pem");
        assert_eq!(v2.decision, "deny");

        // .env.example and rg are allowed
        assert!(check_command_safety("git add .env.example", None, &cfg).is_none());
        assert!(check_command_safety("rg -n \".env\" src/", None, &cfg).is_none());

        // Force push main -> deny
        let v3 = check_command_safety("git push --force origin main", None, &cfg)
            .expect("block force push main");
        assert_eq!(v3.decision, "deny");
        assert_eq!(v3.rule, "safety_force_push_main");

        // Force push topic branch -> ask
        let v4 = check_command_safety("git push -f origin feat/demo", None, &cfg)
            .expect("ask force push topic");
        assert_eq!(v4.decision, "ask");

        // --force-with-lease on topic branch -> allowed
        assert!(check_command_safety("git push --force-with-lease origin feat/demo", None, &cfg).is_none());
    }

    #[test]
    fn test_destructive_commands_ask_and_allow_targeted_ops() {
        let cfg = SafetyGuardConfig::default();
        let ws = Path::new(r"C:\repo\demo");

        // Repo-wide git resets/wipes -> ask
        assert_eq!(
            check_command_safety("git reset --hard HEAD~1", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );
        assert_eq!(
            check_command_safety("git checkout -- .", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );
        assert_eq!(
            check_command_safety("git clean -fd", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );

        // Targeted rollbacks (e.g., harness-optimizer) -> allowed
        assert!(check_command_safety("git checkout -- src/algo.py", Some(ws), &cfg).is_none());
        assert!(check_command_safety("git clean -fd .harness/tmp", Some(ws), &cfg).is_none());

        // Out-of-workspace deletion -> ask; in-workspace deletion -> allowed
        assert_eq!(
            check_command_safety(
                r"Remove-Item -Recurse -Force C:\Users\Administrator\Desktop",
                Some(ws),
                &cfg
            )
            .unwrap()
            .decision,
            "ask"
        );
        assert_eq!(
            check_command_safety("rm -rf ../other-repo", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );
        assert!(
            check_command_safety("Remove-Item -Recurse -Force ./dist", Some(ws), &cfg).is_none()
        );
        assert!(
            check_command_safety(r"Remove-Item -Recurse -Force C:\repo\demo\dist", Some(ws), &cfg)
                .is_none()
        );

        // SQL / infra destructive ops -> ask; rg searching SQL -> allowed
        assert_eq!(
            check_command_safety("psql -c \"DROP TABLE users;\"", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );
        assert!(check_command_safety("rg -n \"DROP TABLE\" migrations/", Some(ws), &cfg).is_none());
        assert_eq!(
            check_command_safety("terraform destroy -auto-approve", Some(ws), &cfg)
                .unwrap()
                .decision,
            "ask"
        );
    }
}
