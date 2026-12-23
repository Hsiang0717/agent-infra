use std::path::Path;
use std::process::Command;

const DEFAULT_MODEL: &str = "gemini-helium-high";
const DEFAULT_MODEL_ENV: &str = "AGY_HANDOFF_DEFAULT_MODEL";

#[derive(Debug, Clone)]
pub struct CommandOptions<'a> {
    pub handoff_path: &'a Path,
    pub model: &'a str,
    pub project_id: Option<&'a str>,
    pub mode: Option<&'a str>,
}

/// Loads the `agy` executable path and optional default model override from env.
pub fn resolve_model_from_env(explicit_model: Option<&str>) -> String {
    let agy_exe = std::env::var("ANTIGRAVITY_AGENTAPI_EXE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "agy".to_string());

    let env_override = std::env::var(DEFAULT_MODEL_ENV).ok();
    explicit_model
        .map(|s| normalize_model_id(s, &agy_exe))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| resolve_default_model(env_override.as_deref(), &agy_exe))
}

/// Resolves the default model, honoring `AGY_HANDOFF_DEFAULT_MODEL` before
/// falling back to `DEFAULT_MODEL`.
pub fn resolve_default_model(env_override: Option<&str>, agy_exe: &str) -> String {
    env_override
        .map(|s| normalize_model_id(s, agy_exe))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string())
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

/// Converts friendly display names (e.g. "Gemini Neon (High)") to CLI slug IDs
/// via `<agy_exe> models`. Slug-shaped inputs skip the subprocess call and pass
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

/// Formats a standalone `agy` command (no shell wrapper or terminal coupling)
/// that interactively starts a new session from the saved handoff file.
pub fn format_agy_command(opts: &CommandOptions<'_>) -> String {
    let mut parts = vec!["agy".to_string()];

    let model = opts.model.trim();
    if !model.is_empty() {
        parts.push("--model".to_string());
        parts.push(quote_if_needed(model));
    }

    if let Some(pid) = opts.project_id.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push("--project".to_string());
        parts.push(quote_if_needed(pid));
    }

    if let Some(mode) = opts.mode.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push("--mode".to_string());
        parts.push(quote_if_needed(mode));
    }

    let normalized_path = opts.handoff_path.to_string_lossy().replace('\\', "/");
    let prompt = format!(
        "Read and execute the handoff at {}",
        normalized_path.replace('"', "\\\"")
    );
    parts.push("-i".to_string());
    parts.push(format!("\"{}\"", prompt));

    parts.join(" ")
}

fn quote_if_needed(value: &str) -> String {
    if value
        .chars()
        .any(|c| c.is_whitespace() || c == '(' || c == ')' || c == '"')
    {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                (
                    "gemini-4-neon-high".to_string(),
                    "Gemini Neon (High)".to_string()
                ),
                (
                    "gemini-helium-high".to_string(),
                    "Gemini Helium (High)".to_string()
                ),
                (
                    "gemini-pro-orchestrator-neon".to_string(),
                    "Orchestrator (Neon)".to_string()
                ),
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
        assert_eq!(
            normalize_model_id("gemini-4-carbon-high", missing_exe),
            "gemini-4-carbon-high"
        );
        assert_eq!(
            normalize_model_id("  claude-opus-5-5-high  ", missing_exe),
            "claude-opus-5-5-high"
        );
        assert_eq!(
            normalize_model_id("  Gemini Helium (High)  ", missing_exe),
            "Gemini Helium (High)"
        );
        assert_eq!(normalize_model_id("   ", missing_exe), "");
    }

    #[test]
    fn test_resolve_default_model() {
        let missing_exe = "nonexistent-agy-exe-for-unit-test";
        assert_eq!(resolve_default_model(None, missing_exe), DEFAULT_MODEL);
        assert_eq!(
            resolve_default_model(Some("   "), missing_exe),
            DEFAULT_MODEL
        );
        assert_eq!(
            resolve_default_model(Some("  claude-opus-5-5-high "), missing_exe),
            "claude-opus-5-5-high"
        );
        assert_eq!(
            resolve_default_model(Some("Gemini Neon (High)"), missing_exe),
            "Gemini Neon (High)"
        );
    }

    #[test]
    fn test_format_agy_command_minimal() {
        let cmd = format_agy_command(&CommandOptions {
            handoff_path: Path::new(r"C:\Users\dev\.gemini\antigravity-cli\handoffs\latest.md"),
            model: "gemini-helium-high",
            project_id: None,
            mode: None,
        });
        assert_eq!(
            cmd,
            r#"agy --model gemini-helium-high -i "Read and execute the handoff at C:/Users/dev/.gemini/antigravity-cli/handoffs/latest.md""#
        );
    }

    #[test]
    fn test_format_agy_command_with_optional_flags_and_quotes() {
        let cmd = format_agy_command(&CommandOptions {
            handoff_path: Path::new("/tmp/handoffs/20261223_demo.md"),
            model: "Gemini Neon (High)",
            project_id: Some("my project"),
            mode: Some("auto"),
        });
        assert_eq!(
            cmd,
            r#"agy --model "Gemini Neon (High)" --project "my project" --mode auto -i "Read and execute the handoff at /tmp/handoffs/20261223_demo.md""#
        );
    }
}
