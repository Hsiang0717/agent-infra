use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const DEFAULT_TITLE: &str = "Session Handoff";
const DEFAULT_RELAY_MODEL: &str = "gemini-helium-high";
const DEFAULT_MODEL_ENV: &str = "AGY_HANDOFF_DEFAULT_MODEL";
const MAX_TITLE_CHARS: usize = 80;

#[derive(Debug, Default, Clone)]
pub struct RelayOptions {
    pub open_terminal: bool,
    pub model: Option<String>,
    pub title: Option<String>,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RelayConfig {
    pub ls_address: String,
    pub csrf_token: String,
    pub conversation_id: Option<String>,
    pub env_project_id: Option<String>,
    pub default_model: Option<String>,
    pub agy_exe: String,
    pub has_herdr: bool,
}

#[derive(Debug, Clone)]
pub struct RelayResult {
    pub conversation_id: String,
    pub title: String,
    pub model: String,
    pub project_id: Option<String>,
    pub resume_command: String,
    pub opened_terminal: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConversationMeta {
    #[serde(rename = "projectId")]
    project_id: Option<String>,
    #[serde(rename = "environmentId")]
    environment_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GetConversationResponse {
    metadata: Option<ConversationMeta>,
}

#[derive(Debug, Deserialize)]
struct CreatedConversation {
    id: String,
}

#[derive(Debug, Deserialize)]
struct CreateConversationResponse {
    conversation: CreatedConversation,
}

pub fn load_config_from_env() -> Result<RelayConfig, String> {
    let ls_address = std::env::var("ANTIGRAVITY_LS_ADDRESS")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "ANTIGRAVITY_LS_ADDRESS is not set. Run --relay from inside an active Antigravity session (or paste from clipboard / run `handoff --last`).".to_string()
        })?;

    let csrf_token = std::env::var("ANTIGRAVITY_CSRF_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "ANTIGRAVITY_CSRF_TOKEN is not set. Cannot authenticate with ConversationService."
                .to_string()
        })?;

    let conversation_id = std::env::var("ANTIGRAVITY_CONVERSATION_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let env_project_id = std::env::var("ANTIGRAVITY_PROJECT_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let default_model = std::env::var(DEFAULT_MODEL_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let agy_exe = std::env::var("ANTIGRAVITY_AGENTAPI_EXE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "agy".to_string());

    let has_herdr = std::env::var("HC_TERMINAL_SOCKET")
        .ok()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    Ok(RelayConfig {
        ls_address,
        csrf_token,
        conversation_id,
        env_project_id,
        default_model,
        agy_exe,
        has_herdr,
    })
}

pub fn relay_handoff(
    content: &str,
    opts: &RelayOptions,
    cfg: &RelayConfig,
) -> Result<RelayResult, String> {
    if content.trim().is_empty() {
        return Err("Cannot relay an empty handoff prompt.".to_string());
    }

    let (inherited_project, inherited_env) = resolve_context_ids(opts, cfg);
    let project_id = opts
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(inherited_project)
        .or_else(|| cfg.env_project_id.clone());

    let title = opts
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| extract_title_from_handoff(content));

    let resolved_model = opts
        .model
        .as_deref()
        .map(|s| normalize_model_id(s, &cfg.agy_exe))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| resolve_default_model(cfg.default_model.as_deref(), &cfg.agy_exe));

    let payload = build_create_payload(
        content,
        &title,
        project_id.as_deref(),
        inherited_env.as_deref(),
        Some(&resolved_model),
    );

    let body = serde_json::to_string(&payload)
        .map_err(|e| format!("Failed to serialize CreateConversation payload: {}", e))?;

    let raw = post_conversation_api(cfg, "CreateConversation", &body)?;
    let parsed: CreateConversationResponse = serde_json::from_str(&raw)
        .map_err(|e| format!("Unexpected CreateConversation response ({}): {}", e, raw))?;

    let new_id = parsed.conversation.id;
    let resume_command = format!("{} --conversation {}", quote_cmd_if_needed(&cfg.agy_exe), new_id);

    let opened_terminal = if opts.open_terminal && cfg.has_herdr {
        Some(open_herdr_terminal(&cfg.agy_exe, &new_id)?)
    } else {
        None
    };

    Ok(RelayResult {
        conversation_id: new_id,
        title,
        model: resolved_model,
        project_id,
        resume_command,
        opened_terminal,
    })
}

fn resolve_context_ids(opts: &RelayOptions, cfg: &RelayConfig) -> (Option<String>, Option<String>) {
    if opts.project_id.is_some() {
        return (None, None);
    }
    let Some(ref cid) = cfg.conversation_id else {
        return (None, None);
    };
    let Ok(body) = serde_json::to_string(&json!({ "conversationId": cid })) else {
        return (None, None);
    };
    let Ok(raw) = post_conversation_api(cfg, "GetConversation", &body) else {
        return (None, None);
    };
    let Ok(parsed) = serde_json::from_str::<GetConversationResponse>(&raw) else {
        return (None, None);
    };
    match parsed.metadata {
        Some(meta) => (
            meta.project_id.filter(|s| !s.trim().is_empty()),
            meta.environment_id.filter(|s| !s.trim().is_empty()),
        ),
        None => (None, None),
    }
}

pub fn build_create_payload(
    content: &str,
    title: &str,
    project_id: Option<&str>,
    environment_id: Option<&str>,
    model: Option<&str>,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("title".to_string(), Value::String(title.to_string()));
    obj.insert("tags".to_string(), json!(["handoff"]));
    obj.insert("prompt".to_string(), json!([{ "text": content }]));

    if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("projectId".to_string(), Value::String(pid.to_string()));
        if let Some(eid) = environment_id.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("environmentId".to_string(), Value::String(eid.to_string()));
        }
    }

    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("model".to_string(), Value::String(m.to_string()));
    }

    Value::Object(obj)
}

/// Resolves the default relay model, honoring `AGY_HANDOFF_DEFAULT_MODEL` before
/// falling back to `DEFAULT_RELAY_MODEL`.
pub fn resolve_default_model(env_override: Option<&str>, agy_exe: &str) -> String {
    env_override
        .map(|s| normalize_model_id(s, agy_exe))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_MODEL.to_string())
}

/// Parses `<slug>\t<Display Name>` lines emitted by `agy models`, skipping
/// headers/blank lines and handling CRLF and extra surrounding whitespace.
pub fn parse_agy_models_output(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .filter_map(|line| {
            let (slug, display) = line.split_once('\t')?;
            let slug = slug.trim();
            let display = display.trim();
            if slug.is_empty() || display.is_empty() {
                return None;
            }
            Some((slug.to_string(), display.to_string()))
        })
        .collect()
}

fn looks_like_display_name(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_whitespace() || c == '(' || c == ')')
}

fn match_display_name(models: &[(String, String)], display_name: &str) -> Option<String> {
    models
        .iter()
        .find(|(_, display)| display.eq_ignore_ascii_case(display_name))
        .map(|(slug, _)| slug.clone())
}

fn lookup_model_slug_from_cli(display_name: &str, agy_exe: &str) -> Option<String> {
    let output = Command::new(agy_exe).arg("models").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let models = parse_agy_models_output(&stdout);
    match_display_name(&models, display_name)
}

/// Converts friendly display names (e.g. "Gemini Neon (High)") to CreateConversation
/// slug IDs via `<agy_exe> models`. Slug-shaped inputs skip the subprocess call and pass
/// through verbatim; lookup failures also fall back to the trimmed input.
pub fn normalize_model_id(raw: &str, agy_exe: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if !looks_like_display_name(trimmed) {
        return trimmed.to_string();
    }

    lookup_model_slug_from_cli(trimmed, agy_exe).unwrap_or_else(|| trimmed.to_string())
}

pub fn extract_title_from_handoff(content: &str) -> String {
    for line in content.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let cleaned = rest
                .trim()
                .strip_prefix("[Session Handoff]")
                .unwrap_or(rest.trim())
                .trim();
            if !cleaned.is_empty() {
                let truncated: String = cleaned.chars().take(MAX_TITLE_CHARS).collect();
                return truncated;
            }
        }
    }
    DEFAULT_TITLE.to_string()
}

fn post_conversation_api(cfg: &RelayConfig, method: &str, json_body: &str) -> Result<String, String> {
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let url = format!(
        "http://{}/product.v1.ConversationService/{}",
        cfg.ls_address.trim_end_matches('/'),
        method
    );
    let token_header = format!("x-antigravity-csrf-token: {}", cfg.csrf_token);

    let mut child = Command::new(curl_bin)
        .args([
            "-sS",
            "--fail-with-body",
            "--max-time",
            "15",
            "-X",
            "POST",
            &url,
            "-H",
            "Content-Type: application/json",
            "-H",
            "Connect-Protocol-Version: 1",
            "-H",
            &token_header,
            "--data-binary",
            "@-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to execute {} for {}: {}", curl_bin, method, e))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(json_body.as_bytes())
            .map_err(|e| format!("Failed to write request body to {}: {}", curl_bin, e))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for {}: {}", curl_bin, e))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let detail = if !stdout.is_empty() { stdout } else { stderr };
        return Err(format!("ConversationService/{} failed: {}", method, detail));
    }

    Ok(stdout)
}

fn open_herdr_terminal(agy_exe: &str, conversation_id: &str) -> Result<String, String> {
    let short_id: String = conversation_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let name = if short_id.is_empty() {
        "relay".to_string()
    } else {
        format!("relay-{}", short_id.to_lowercase())
    };

    let cwd = std::env::current_dir()
        .map_err(|e| format!("Failed to determine current working directory: {}", e))?;

    let output = Command::new("hc")
        .args([
            "run",
            "--bg",
            "--no-parent",
            "--outlive-parent",
            "--no-notify",
            "--name",
            &name,
            "--cwd",
        ])
        .arg(&cwd)
        .args([agy_exe, "--conversation", conversation_id])
        .output()
        .map_err(|e| {
            format!(
                "Failed to spawn Herdr terminal via `hc` (conversation {} was still created; run `agy --conversation {}`): {}",
                conversation_id, conversation_id, e
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!(
            "`hc run` failed (conversation {} was still created; run `agy --conversation {}`): {}",
            conversation_id, conversation_id, detail
        ));
    }

    Ok(name)
}

fn quote_cmd_if_needed(exe: &str) -> String {
    if exe.contains(' ') {
        format!("\"{}\"", exe)
    } else {
        exe.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_title_from_handoff() {
        assert_eq!(
            extract_title_from_handoff("# [Session Handoff] Refactor Auth Flow\n\n## 1. Goal"),
            "Refactor Auth Flow"
        );
        assert_eq!(
            extract_title_from_handoff("# Fix clipboard UTF-8\nbody"),
            "Fix clipboard UTF-8"
        );
        assert_eq!(
            extract_title_from_handoff("\u{feff}# [Session Handoff] BOM Title\n\nbody"),
            "BOM Title"
        );
        assert_eq!(extract_title_from_handoff("plain text only"), DEFAULT_TITLE);
    }

    #[test]
    fn test_build_create_payload_omits_optional_fields_when_unset() {
        let payload = build_create_payload("hello", "Next Task", None, Some("env-1"), None);
        let obj = payload.as_object().unwrap();
        assert_eq!(obj.get("title").unwrap(), "Next Task");
        assert_eq!(obj.get("tags").unwrap(), &json!(["handoff"]));
        assert_eq!(obj.get("prompt").unwrap(), &json!([{ "text": "hello" }]));
        assert!(!obj.contains_key("projectId"));
        // environmentId must only be sent when projectId is present
        assert!(!obj.contains_key("environmentId"));
        assert!(!obj.contains_key("model"));
    }

    #[test]
    fn test_build_create_payload_includes_project_env_and_model() {
        let payload = build_create_payload(
            "handoff body",
            "Auth",
            Some("proj-1"),
            Some("env-2"),
            Some("gemini-helium-high"),
        );
        let obj = payload.as_object().unwrap();
        assert_eq!(obj.get("projectId").unwrap(), "proj-1");
        assert_eq!(obj.get("environmentId").unwrap(), "env-2");
        assert_eq!(obj.get("model").unwrap(), "gemini-helium-high");
    }

    #[test]
    fn test_extract_title_truncates_long_heading() {
        let long_heading = format!("# [Session Handoff] {}", "a".repeat(120));
        assert_eq!(extract_title_from_handoff(&long_heading).chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn test_parse_agy_models_output() {
        let sample = concat!(
            "Fetching available models...\r\n",
            "\r\n",
            "  gemini-4-neon-high \t  Gemini Neon (High)  \r\n",
            "gemini-helium-high\tGemini Helium (High)\n",
            "gemini-pro-orchestrator-neon\tOrchestrator (Neon)\n",
            "malformed-line-without-tab\n",
            "\tMissing Slug\n",
            "missing-display\t   \n",
        );

        let parsed = parse_agy_models_output(sample);
        assert_eq!(
            parsed,
            vec![
                ("gemini-4-neon-high".to_string(), "Gemini Neon (High)".to_string()),
                ("gemini-helium-high".to_string(), "Gemini Helium (High)".to_string()),
                ("gemini-pro-orchestrator-neon".to_string(), "Orchestrator (Neon)".to_string()),
            ]
        );
        assert_eq!(
            match_display_name(&parsed, "gemini neon (high)"),
            Some("gemini-4-neon-high".to_string())
        );
        assert_eq!(
            match_display_name(&parsed, "ORCHESTRATOR (NEON)"),
            Some("gemini-pro-orchestrator-neon".to_string())
        );
        assert_eq!(match_display_name(&parsed, "Unknown Model (Low)"), None);
    }

    #[test]
    fn test_normalize_model_id_passthrough_and_fallback() {
        let missing_exe = "nonexistent-agy-exe-for-unit-test";
        // Slug inputs skip subprocess invocation and pass through trimmed
        assert_eq!(normalize_model_id("gemini-4-carbon-high", missing_exe), "gemini-4-carbon-high");
        assert_eq!(normalize_model_id("  claude-opus-5-5-high  ", missing_exe), "claude-opus-5-5-high");
        // Display-name inputs fall back to trimmed raw text if CLI lookup fails
        assert_eq!(normalize_model_id("  Gemini Helium (High)  ", missing_exe), "Gemini Helium (High)");
        assert_eq!(normalize_model_id("   ", missing_exe), "");
    }

    #[test]
    fn test_resolve_default_model() {
        let missing_exe = "nonexistent-agy-exe-for-unit-test";
        assert_eq!(resolve_default_model(None, missing_exe), DEFAULT_RELAY_MODEL);
        assert_eq!(resolve_default_model(Some("   "), missing_exe), DEFAULT_RELAY_MODEL);
        assert_eq!(
            resolve_default_model(Some("  claude-opus-5-5-high "), missing_exe),
            "claude-opus-5-5-high"
        );
        assert_eq!(
            resolve_default_model(Some("Gemini Neon (High)"), missing_exe),
            "Gemini Neon (High)"
        );
    }
}
