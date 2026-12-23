use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const DEFAULT_TITLE: &str = "Session Handoff";
const DEFAULT_RELAY_MODEL: &str = "gemini-helium-high";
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
        .map(normalize_model_id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_MODEL.to_string());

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

/// Converts friendly display names (e.g. "Gemini Neon (High)") to CreateConversation slug IDs.
/// Unknown strings pass through unchanged so new CLI model IDs continue to work verbatim.
pub fn normalize_model_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let key = trimmed.to_ascii_lowercase();
    let mapped = match key.as_str() {
        "gemini neon (high)" => "gemini-4-neon-high",
        "gemini neon (xhigh)" => "gemini-4-neon-xhigh",
        "gemini neon (medium)" => "gemini-4-neon-medium",
        "gemini neon (low)" => "gemini-4-neon-low",
        "gemini carbon (high)" => "gemini-4-carbon-high",
        "gemini carbon (medium)" => "gemini-4-carbon-medium",
        "gemini carbon (low)" => "gemini-4-carbon-low",
        "gemini helium (high)" => "gemini-helium-high",
        "gemini helium (xhigh)" => "gemini-helium-xhigh",
        "gemini helium (medium)" => "gemini-helium-medium",
        "gemini helium (low)" => "gemini-helium-low",
        "gemini hydrogen (high)" => "gemini-4-hydrogen-high",
        "gemini hydrogen (xhigh)" => "gemini-4-hydrogen-xhigh",
        "gemini hydrogen (medium)" => "gemini-4-hydrogen-medium",
        "gemini hydrogen (low)" => "gemini-4-hydrogen-low",
        "orchestrator (neon)" => "gemini-pro-orchestrator-neon",
        "orchestrator (carbon)" => "gemini-pro-orchestrator",
        _ => return trimmed.to_string(),
    };
    mapped.to_string()
}

pub fn extract_title_from_handoff(content: &str) -> String {
    for line in content.lines() {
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
    fn test_normalize_model_id() {
        assert_eq!(normalize_model_id("Gemini Helium (High)"), "gemini-helium-high");
        assert_eq!(normalize_model_id("gemini neon (xhigh)"), "gemini-4-neon-xhigh");
        assert_eq!(normalize_model_id("Orchestrator (Neon)"), "gemini-pro-orchestrator-neon");
        assert_eq!(normalize_model_id("Orchestrator (Carbon)"), "gemini-pro-orchestrator");
        assert_eq!(normalize_model_id("gemini-4-carbon-high"), "gemini-4-carbon-high");
        assert_eq!(normalize_model_id("claude-opus-5-5-high"), "claude-opus-5-5-high");
        assert_eq!(normalize_model_id("   "), "");
    }
}
