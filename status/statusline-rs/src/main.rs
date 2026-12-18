use serde::Deserialize;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

// ─── ANSI Palette & Constants ────────────────────────────────────────────────
const R: &str = "\x1b[0m";
const B: &str = "\x1b[1m";

const FG_GRAY: &str = "\x1b[38;2;125;135;145m";
const FG_DIM_GRAY: &str = "\x1b[38;2;75;85;95m";
const FG_BRIGHT_WHITE: &str = "\x1b[38;2;240;240;240m";
const FG_SAGE: &str = "\x1b[38;2;145;175;155m";
const FG_OAT: &str = "\x1b[38;2;215;185;145m";
const FG_FOG_BLUE: &str = "\x1b[38;2;140;170;195m";
const FG_DUSTY_ROSE: &str = "\x1b[38;2;195;155;170m";
const FG_TERRACOTTA: &str = "\x1b[38;2;205;130;120m";
const FG_MUTED_CYAN: &str = "\x1b[38;2;135;175;180m";
const FG_LAVENDER: &str = "\x1b[38;2;175;160;190m";

// ─── Data Structures ─────────────────────────────────────────────────────────
#[allow(dead_code)]
#[derive(Deserialize, Default, Debug)]
struct WorkspaceInfo {
    current_dir: Option<String>,
    project_dir: Option<String>,
}

#[allow(dead_code)]
#[derive(Deserialize, Default, Debug)]
struct VimState {
    mode: Option<String>,
}

#[allow(dead_code)]
#[derive(Deserialize, Default, Debug)]
struct CostInfo {
    total_usd: Option<f64>,
    subagent_usd: Option<f64>,
    estimated: Option<bool>,
}

#[allow(dead_code)]
#[derive(Deserialize, Default, Debug)]
struct AgentInfo {
    name: Option<String>,
}

#[allow(dead_code)]
#[derive(Deserialize, Default, Debug)]
struct Payload {
    agent_state: Option<String>,
    terminal_width: Option<u16>,
    context_window: Option<ContextWindow>,
    sandbox: Option<Sandbox>,
    artifact_count: Option<u32>,
    subagents: Option<serde_json::Value>,
    task_count: Option<u32>,
    model: Option<Model>,
    cwd: Option<String>,
    workspace: Option<WorkspaceInfo>,
    plan_tier: Option<String>,
    email: Option<String>,
    quota: Option<Quotas>,
    nerdfont: Option<bool>,
    classic: Option<bool>,
    theme: Option<String>,
    session_id: Option<String>,
    conversation_id: Option<String>,
    cycle_mode: Option<String>,
    tool_confirmation_pending: Option<bool>,
    pending_input_count: Option<u32>,
    vim: Option<VimState>,
    cost: Option<CostInfo>,
    agent: Option<AgentInfo>,
}

#[derive(Deserialize, Default, Debug)]
struct CurrentUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

impl CurrentUsage {
    fn total_context_tokens(&self) -> u64 {
        self.input_tokens.unwrap_or(0)
            + self.cache_creation_input_tokens.unwrap_or(0)
            + self.cache_read_input_tokens.unwrap_or(0)
            + self.output_tokens.unwrap_or(0)
    }
}

#[derive(Deserialize, Default, Debug)]
struct ContextWindow {
    used_percentage: Option<f64>,
    #[allow(dead_code)]
    remaining_percentage: Option<f64>,
    context_window_size: Option<u64>,
    current_usage: Option<CurrentUsage>,
}

#[derive(Debug, PartialEq)]
struct ContextMetrics {
    used_pct: f64,
    used_tokens: u64,
    effective_limit: u64,
    raw_limit: u64,
    is_estimated: bool,
}

fn parse_auto_compact_override(raw: &str, raw_window_size: u64) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    let computed = if let Some(pct_str) = s.strip_suffix('%') {
        let pct = pct_str.trim().parse::<f64>().ok()?;
        if !pct.is_finite() || pct <= 0.0 || pct > 100.0 || raw_window_size == 0 {
            return None;
        }
        ((raw_window_size as f64) * (pct / 100.0)).round() as u64
    } else if let Some(k_str) = s.strip_suffix(['k', 'K']) {
        let val = k_str.trim().parse::<f64>().ok()?;
        if !val.is_finite() || val <= 0.0 {
            return None;
        }
        (val * 1_000.0).round() as u64
    } else if let Some(m_str) = s.strip_suffix(['m', 'M']) {
        let val = m_str.trim().parse::<f64>().ok()?;
        if !val.is_finite() || val <= 0.0 {
            return None;
        }
        (val * 1_000_000.0).round() as u64
    } else {
        let val = s.parse::<f64>().ok()?;
        if !val.is_finite() || val <= 0.0 {
            return None;
        }
        if val <= 1.0 && s.contains('.') {
            if raw_window_size == 0 {
                return None;
            }
            ((raw_window_size as f64) * val).round() as u64
        } else if val > 1.0 {
            val.round() as u64
        } else {
            return None;
        }
    };

    if computed == 0 {
        return None;
    }
    if raw_window_size > 0 {
        Some(computed.clamp(1, raw_window_size))
    } else {
        Some(computed)
    }
}

fn resolve_context_metrics(
    ctx: Option<&ContextWindow>,
    env_override: Option<&str>,
) -> ContextMetrics {
    let used_pct = ctx
        .and_then(|c| c.used_percentage)
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);
    let raw_limit = ctx.and_then(|c| c.context_window_size).unwrap_or(0);

    let actual_used = ctx
        .and_then(|c| c.current_usage.as_ref())
        .map(CurrentUsage::total_context_tokens)
        .filter(|&t| t > 0)
        .map(|t| if raw_limit > 0 { t.min(raw_limit) } else { t });

    let override_limit =
        env_override.and_then(|raw| parse_auto_compact_override(raw, raw_limit));

    let inferred_limit = if let (Some(used), true) = (actual_used, used_pct >= 1.0) {
        let mut inferred = ((used as f64) / (used_pct / 100.0)).round() as u64;
        if raw_limit > 0 {
            inferred = inferred.min(raw_limit);
        }
        if raw_limit > 0 && inferred >= ((raw_limit as f64) * 0.95).round() as u64 {
            Some(raw_limit)
        } else if inferred >= 10_000 {
            Some(((inferred + 500) / 1_000) * 1_000)
        } else if inferred > 0 {
            Some(inferred)
        } else {
            None
        }
    } else {
        None
    };

    let effective_limit = match (override_limit, inferred_limit) {
        (Some(ov), Some(inf)) => {
            let rel_diff = ((ov as f64) - (inf as f64)).abs() / (ov.max(1) as f64);
            if rel_diff <= 0.12 { ov } else { inf }
        }
        (Some(ov), None) => ov,
        (None, Some(inf)) => inf,
        (None, None) => raw_limit,
    };

    let (used_tokens, is_estimated) = match actual_used {
        Some(used) => (used, false),
        None if effective_limit > 0 => (
            ((effective_limit as f64) * used_pct / 100.0).round() as u64,
            true,
        ),
        None => (0, true),
    };

    ContextMetrics {
        used_pct,
        used_tokens,
        effective_limit,
        raw_limit,
        is_estimated,
    }
}

#[derive(Deserialize, Default, Debug)]
struct Sandbox {
    enabled: Option<bool>,
    allow_network: Option<bool>,
}

#[derive(Deserialize, Default, Debug)]
struct Model {
    id: Option<String>,
    display_name: Option<String>,
    effort: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelPool {
    Argon,
    Carbon,
    Gemini,
    ThirdParty,
}

impl ModelPool {
    fn tag(self) -> &'static str {
        match self {
            ModelPool::Argon => "ARG",
            ModelPool::Carbon => "CRB",
            ModelPool::Gemini => "GEM",
            ModelPool::ThirdParty => "3P",
        }
    }

    fn color(self) -> &'static str {
        match self {
            ModelPool::Argon => FG_LAVENDER,
            ModelPool::Carbon => FG_DUSTY_ROSE,
            ModelPool::Gemini => FG_FOG_BLUE,
            ModelPool::ThirdParty => FG_OAT,
        }
    }
}

fn classify_preferred_pools(model_id: &str, model_disp: &str) -> [ModelPool; 4] {
    let id_lower = model_id.to_lowercase();
    let disp_lower = model_disp.to_lowercase();
    let has = |needle: &str| id_lower.contains(needle) || disp_lower.contains(needle);

    if has("argon") || has("g1-pro") {
        [
            ModelPool::Argon,
            ModelPool::Gemini,
            ModelPool::Carbon,
            ModelPool::ThirdParty,
        ]
    } else if has("carbon") {
        [
            ModelPool::Carbon,
            ModelPool::Gemini,
            ModelPool::Argon,
            ModelPool::ThirdParty,
        ]
    } else if has("gemini")
        || has("neon")
        || has("hydrogen")
        || has("orchestrator")
        || has("flash")
    {
        [
            ModelPool::Gemini,
            ModelPool::Argon,
            ModelPool::Carbon,
            ModelPool::ThirdParty,
        ]
    } else if !id_lower.is_empty() || !disp_lower.is_empty() {
        [
            ModelPool::ThirdParty,
            ModelPool::Gemini,
            ModelPool::Argon,
            ModelPool::Carbon,
        ]
    } else {
        [
            ModelPool::Gemini,
            ModelPool::Argon,
            ModelPool::Carbon,
            ModelPool::ThirdParty,
        ]
    }
}

#[derive(Deserialize, Default, Debug)]
struct Quotas {
    #[serde(flatten)]
    buckets: std::collections::HashMap<String, QuotaItem>,
}

impl Quotas {
    fn find_bucket(
        &self,
        exact_keys: &[&str],
        predicate: impl Fn(&str) -> bool,
    ) -> Option<&QuotaItem> {
        for key in exact_keys {
            if let Some(item) = self.buckets.get(*key) {
                if item.is_usable() {
                    return Some(item);
                }
            }
        }
        let mut keys: Vec<&String> = self.buckets.keys().collect();
        keys.sort_unstable();
        for key in keys {
            let lower = key.to_lowercase();
            if predicate(&lower) {
                if let Some(item) = self.buckets.get(key) {
                    if item.is_usable() {
                        return Some(item);
                    }
                }
            }
        }
        None
    }

    fn get_pool_quotas(&self, pool: ModelPool) -> (Option<&QuotaItem>, Option<&QuotaItem>) {
        match pool {
            ModelPool::Argon => (
                self.find_bucket(
                    &["gemini-argon-wtu-5h", "gemini-argon-5h", "argon-5h"],
                    |k| k.contains("argon") && k.ends_with("5h"),
                ),
                self.find_bucket(
                    &["gemini-argon-wtu-weekly", "gemini-argon-weekly", "argon-weekly"],
                    |k| k.contains("argon") && (k.ends_with("weekly") || k.ends_with("7d")),
                ),
            ),
            ModelPool::Carbon => (
                self.find_bucket(
                    &["gemini-carbon-wtu-5h", "gemini-carbon-5h", "carbon-5h"],
                    |k| k.contains("carbon") && k.ends_with("5h"),
                ),
                self.find_bucket(
                    &["gemini-carbon-wtu-weekly", "gemini-carbon-weekly", "carbon-weekly"],
                    |k| k.contains("carbon") && (k.ends_with("weekly") || k.ends_with("7d")),
                ),
            ),
            ModelPool::Gemini => (
                self.find_bucket(&["gemini-5h"], |k| {
                    k.starts_with("gemini")
                        && !k.contains("argon")
                        && !k.contains("carbon")
                        && k.ends_with("5h")
                }),
                self.find_bucket(&["gemini-weekly"], |k| {
                    k.starts_with("gemini")
                        && !k.contains("argon")
                        && !k.contains("carbon")
                        && (k.ends_with("weekly") || k.ends_with("7d"))
                }),
            ),
            ModelPool::ThirdParty => (
                self.find_bucket(&["3p-5h"], |k| {
                    !k.contains("gemini")
                        && !k.contains("argon")
                        && !k.contains("carbon")
                        && k.ends_with("5h")
                }),
                self.find_bucket(&["3p-weekly"], |k| {
                    !k.contains("gemini")
                        && !k.contains("argon")
                        && !k.contains("carbon")
                        && (k.ends_with("weekly") || k.ends_with("7d"))
                }),
            ),
        }
    }

    fn has_pool(&self, pool: ModelPool) -> bool {
        let (q_5h, q_wk) = self.get_pool_quotas(pool);
        q_5h.is_some_and(QuotaItem::is_usable) || q_wk.is_some_and(QuotaItem::is_usable)
    }
}

#[derive(Deserialize, Default, Debug)]
struct QuotaItem {
    remaining_fraction: Option<f64>,
    remaining_amount: Option<f64>,
    reset_in_seconds: Option<i64>,
    disabled: Option<bool>,
}

impl QuotaItem {
    fn is_usable(&self) -> bool {
        self.disabled != Some(true)
            && (self.remaining_fraction.is_some()
                || self.remaining_amount.is_some_and(|a| a.is_finite() && a >= 0.0))
    }
}

// ─── Logger ──────────────────────────────────────────────────────────────────
fn log_diagnostic(msg: &str) {
    if let Ok(temp) = env::var("TEMP") {
        let log_path = PathBuf::from(temp).join("antigravity-statusline.log");
        let now = chrono_or_fallback();
        let pid = std::process::id();
        let line = format!("[{}] [PID {}] {}\r\n", now, pid, msg);
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

fn chrono_or_fallback() -> String {
    // Windows timestamp without chrono dependency
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
        )
    }
}

// ─── Win32 Non-Blocking Stdin Reader ─────────────────────────────────────────
fn read_stdin_safely() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
        use windows_sys::Win32::System::Pipes::PeekNamedPipe;

        unsafe {
            let h_stdin = GetStdHandle(STD_INPUT_HANDLE);
            if !h_stdin.is_null() && h_stdin != -1isize as _ {
                let mut avail: u32 = 0;
                let mut got_bytes = false;
                for _ in 0..12 {
                    if PeekNamedPipe(h_stdin, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut avail, std::ptr::null_mut()) != 0 {
                        if avail > 0 {
                            got_bytes = true;
                            break;
                        }
                    } else {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }

                if got_bytes {
                    let mut buffer = String::new();
                    if io::stdin().read_to_string(&mut buffer).is_ok() {
                        return buffer;
                    }
                } else if avail == 0 {
                    // No data in pipe buffer
                    return String::new();
                }
            }
        }
    }

    let mut buf = String::new();
    let _ = io::stdin().read_to_string(&mut buf);
    buf
}

// ─── Probes: Git & Power ─────────────────────────────────────────────────────
fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut curr = start;
    loop {
        let candidate = curr.join(".git");
        if candidate.is_dir() {
            return Some(candidate);
        }
        if candidate.is_file() {
            if let Ok(content) = fs::read_to_string(&candidate) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if let Some(target) = trimmed.strip_prefix("gitdir:") {
                        let p = target.trim();
                        let target_path = if Path::new(p).is_relative() {
                            curr.join(p)
                        } else {
                            PathBuf::from(p)
                        };
                        if target_path.is_dir() {
                            return Some(target_path);
                        }
                    }
                }
            }
        }
        match curr.parent() {
            Some(parent) if parent != curr => curr = parent,
            _ => break,
        }
    }
    None
}

fn get_git_branch(cwd: &str) -> String {
    let start_path = if cwd.is_empty() {
        env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        PathBuf::from(cwd)
    };

    if let Some(git_dir) = find_git_dir(&start_path) {
        let head_path = git_dir.join("HEAD");
        if let Ok(head_content) = fs::read_to_string(head_path) {
            let trimmed = head_content.trim();
            if let Some(branch) = trimmed.strip_prefix("ref: refs/heads/") {
                return branch.trim().to_string();
            }
            if trimmed.len() >= 7 {
                return trimmed[..7].to_string();
            }
        }
    }
    String::new()
}

struct PowerInfo {
    percent: u8,
    is_ac: bool,
}

fn get_power_status() -> Option<PowerInfo> {
    if env::var("ANTIGRAVITY_STATUS_NO_POWER").unwrap_or_default() == "1" {
        return None;
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        unsafe {
            let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
            if GetSystemPowerStatus(&mut status) != 0 && status.BatteryLifePercent <= 100 {
                return Some(PowerInfo {
                    percent: status.BatteryLifePercent,
                    is_ac: status.ACLineStatus == 1,
                });
            }
        }
    }
    None
}

// ─── Formatters & Layout ─────────────────────────────────────────────────────
fn human_format(num: u64) -> String {
    if num == 0 {
        return "0".to_string();
    }
    if num >= 1_000_000 {
        let val = (num as f64) / 1_000_000.0;
        return format!("{:.1}M", val);
    }
    if num >= 1_000 {
        let val = (num as f64) / 1_000.0;
        return format!("{:.1}K", val);
    }
    num.to_string()
}

fn format_reset_time(seconds: i64, compact: bool) -> String {
    if seconds <= 0 {
        return String::new();
    }
    let days = seconds / 86400;
    let rem = seconds % 86400;
    let hours = rem / 3600;
    let rem = rem % 3600;
    let mins = rem / 60;

    if compact {
        if days > 0 {
            if hours > 0 {
                return format!("{}d{}h", days, hours);
            }
            return format!("{}d", days);
        }
        if hours > 0 {
            if mins > 0 {
                return format!("{}h{}m", hours, mins);
            }
            return format!("{}h", hours);
        }
        if mins > 0 {
            return format!("{}m", mins);
        }
        "<1m".to_string()
    } else {
        if days > 0 {
            if hours > 0 {
                return format!("{}d {}h", days, hours);
            }
            return format!("{}d", days);
        }
        if hours > 0 {
            if mins > 0 {
                return format!("{}h {}m", hours, mins);
            }
            return format!("{}h", hours);
        }
        if mins > 0 {
            return format!("{}m", mins);
        }
        "<1m".to_string()
    }
}

fn truncate_string(s: &str, max_len: usize) -> String {
    if max_len == 0 {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_len {
        return s.to_string();
    }
    if max_len <= 3 {
        return chars.iter().take(max_len).collect();
    }
    let prefix: String = chars.iter().take(max_len - 3).collect();
    format!("{}...", prefix)
}

fn format_effort_label(effort: &str) -> String {
    let trimmed = effort.trim();
    match trimmed.to_lowercase().as_str() {
        "low" => "Low".to_string(),
        "medium" => "Medium".to_string(),
        "high" => "High".to_string(),
        "xhigh" | "extra_high" | "extra-high" => "XHigh".to_string(),
        "max" => "Max".to_string(),
        "extra" => "Extra".to_string(),
        _ => {
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

fn has_effort_in_display(disp_lower: &str, effort_lower: &str) -> bool {
    disp_lower.contains(effort_lower)
        || (matches!(effort_lower, "xhigh" | "extra_high" | "extra-high")
            && (disp_lower.contains("(extra)")
                || disp_lower.contains("extra high")
                || disp_lower.contains("xhigh")))
        || (effort_lower == "extra"
            && (disp_lower.contains("xhigh") || disp_lower.contains("extra high")))
}

fn format_model_name(display_name: &str, effort: &str, max_len: usize) -> String {
    let display_trimmed = display_name.trim();
    let effort_trimmed = effort.trim();
    if display_trimmed.is_empty() {
        return String::new();
    }

    let disp_lower = display_trimmed.to_lowercase();
    let effort_lower = effort_trimmed.to_lowercase();
    let mut candidate = if !effort_trimmed.is_empty() && !has_effort_in_display(&disp_lower, &effort_lower) {
        format!("{} ({})", display_trimmed, format_effort_label(effort_trimmed))
    } else {
        display_trimmed.to_string()
    };

    if candidate.chars().count() <= max_len {
        return candidate;
    }

    if candidate.contains(" (Medium)") {
        candidate = candidate.replacen(" (Medium)", " (Med)", 1);
    } else if candidate.contains(" (medium)") {
        candidate = candidate.replacen(" (medium)", " (Med)", 1);
    }
    if candidate.chars().count() <= max_len {
        return candidate;
    }

    if let Some(rest) = candidate.strip_prefix("Orchestrator ") {
        candidate = format!("Orch {}", rest);
    } else if let Some(rest) = candidate.strip_prefix("Gemini ") {
        candidate = format!("Gem {}", rest);
    }
    if candidate.chars().count() <= max_len {
        return candidate;
    }

    if candidate.ends_with(')') {
        if let Some(idx) = candidate.rfind(" (") {
            let suffix = &candidate[idx..];
            let suffix_len = suffix.chars().count();
            let base = &candidate[..idx];
            let base_budget = max_len.saturating_sub(suffix_len);
            if base_budget >= 9 {
                return format!("{}{}", truncate_string(base, base_budget), suffix);
            }
        }
    }

    truncate_string(&candidate, max_len)
}

fn visible_len(s: &str) -> usize {
    let mut len = 0;
    let mut in_escape = false;
    for c in s.chars() {
        if c == '\x1b' {
            in_escape = true;
            continue;
        }
        if in_escape {
            if c == 'm' {
                in_escape = false;
            }
            continue;
        }

        let u = c as u32;
        if (0xfe00..=0xfe0f).contains(&u) {
            continue;
        }
        if (0x4e00..=0x9fff).contains(&u)
            || (0x3000..=0x303f).contains(&u)
            || (0xff00..=0xffef).contains(&u)
            || u == 0x231b
            || (0x1f000..=0x1faff).contains(&u)
            || (0x1f300..=0x1f9ff).contains(&u)
        {
            len += 2;
        } else {
            len += 1;
        }
    }
    len
}

fn strip_separator(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut in_esc = false;

    // Phase 1: skip leading whitespace and ANSI sequences before separator
    while i < chars.len() {
        let c = chars[i];
        if c == '\x1b' {
            in_esc = true;
            i += 1;
            continue;
        }
        if in_esc {
            if c == 'm' {
                in_esc = false;
            }
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        break;
    }

    // Phase 2: check if current char is a separator char
    if i < chars.len() && (chars[i] == '|' || chars[i] == '/' || chars[i] == '·' || chars[i] == '╱') {
        i += 1;

        // Phase 3: skip trailing whitespace and ANSI sequences after separator
        in_esc = false;
        while i < chars.len() {
            let c = chars[i];
            if c == '\x1b' {
                in_esc = true;
                i += 1;
                continue;
            }
            if in_esc {
                if c == 'm' {
                    in_esc = false;
                }
                i += 1;
                continue;
            }
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            break;
        }
        return chars[i..].iter().collect();
    }

    s.to_string()
}

fn has_separator(s: &str) -> bool {
    let mut in_esc = false;
    for c in s.chars() {
        if c == '\x1b' {
            in_esc = true;
            continue;
        }
        if in_esc {
            if c == 'm' {
                in_esc = false;
            }
            continue;
        }
        if c.is_whitespace() {
            continue;
        }
        return c == '|' || c == '/' || c == '·' || c == '╱';
    }
    false
}

fn format_flex_wrap_line(
    left_items: &[String],
    right_items: &[String],
    total_width: usize,
    dot_sep: &str,
) -> Vec<String> {
    let max_content = total_width.saturating_sub(4).max(1);

    let mut left_str = String::new();
    let mut is_first_left = true;
    for item in left_items {
        if !item.is_empty() && visible_len(item) > 0 {
            if is_first_left {
                left_str.push_str(&strip_separator(item));
                is_first_left = false;
            } else {
                left_str.push_str(item);
            }
        }
    }

    let mut right_str = String::new();
    for item in right_items {
        if !item.is_empty() && visible_len(item) > 0 {
            right_str.push_str(item);
        }
    }

    let left_vis = visible_len(&left_str);
    let right_vis = visible_len(&right_str);
    let min_gap = if !left_str.is_empty() && !right_str.is_empty() { 1 } else { 0 };

    if left_vis + right_vis + min_gap <= max_content {
        let pad = max_content.saturating_sub(left_vis + right_vis);
        let spaces = " ".repeat(pad);
        return vec![format!(
            "{}│{} {}{}{}{} │{}",
            FG_GRAY, R, left_str, spaces, right_str, FG_GRAY, R
        )];
    }

    // Wrap mode: flatten items into a single sequential flow
    let mut all_items = Vec::new();
    for item in left_items {
        if !item.is_empty() && visible_len(item) > 0 {
            all_items.push(item.clone());
        }
    }
    let mut is_first_right = true;
    for item in right_items {
        if !item.is_empty() && visible_len(item) > 0 {
            let mut proc = item.clone();
            if is_first_right {
                if !has_separator(&proc) {
                    proc = format!("{}{}", dot_sep, proc);
                }
                is_first_right = false;
            }
            all_items.push(proc);
        }
    }

    let mut lines = Vec::new();
    let mut cur_items = Vec::new();
    let mut cur_vis = 0;

    for item in all_items {
        let is_first = cur_items.is_empty();
        let mut proc_item = if is_first { strip_separator(&item) } else { item };
        let mut item_vis = visible_len(&proc_item);

        if item_vis > max_content {
            proc_item = truncate_string(&proc_item, max_content);
            item_vis = visible_len(&proc_item);
        }

        if cur_vis + item_vis <= max_content {
            cur_items.push(proc_item);
            cur_vis += item_vis;
        } else {
            if !cur_items.is_empty() {
                let pad = max_content.saturating_sub(cur_vis);
                let spaces = " ".repeat(pad);
                let line_content = cur_items.join("");
                lines.push(format!(
                    "{}│{} {}{}{} │{}",
                    FG_GRAY, R, line_content, spaces, FG_GRAY, R
                ));
            }
            let mut stripped = strip_separator(&proc_item);
            let mut stripped_vis = visible_len(&stripped);
            if stripped_vis > max_content {
                stripped = truncate_string(&stripped, max_content);
                stripped_vis = visible_len(&stripped);
            }
            cur_vis = stripped_vis;
            cur_items = vec![stripped];
        }
    }

    if !cur_items.is_empty() {
        let pad = max_content.saturating_sub(cur_vis);
        let spaces = " ".repeat(pad);
        let line_content = cur_items.join("");
        lines.push(format!(
            "{}│{} {}{}{} │{}",
            FG_GRAY, R, line_content, spaces, FG_GRAY, R
        ));
    }

    lines
}

fn build_context_bar(used_pct: f64, classic: bool) -> String {
    let bar_len = 10;
    let pct_int = used_pct.floor() as usize;
    let filled = (pct_int * bar_len) / 100;
    let remainder = (pct_int * bar_len) % 100;

    let fill_color = if pct_int >= 90 {
        FG_TERRACOTTA
    } else if pct_int >= 60 {
        FG_OAT
    } else {
        FG_MUTED_CYAN
    };

    let icon = if classic { "ctx" } else { "󱍏" };
    let pct_fmt = format!("{:.1}%", used_pct);

    let mut bar = String::new();
    if classic {
        for i in 0..bar_len {
            if i < filled {
                bar.push('#');
            } else if i == filled && remainder >= 50 {
                bar.push('+');
            } else {
                bar.push('-');
            }
        }
        format!(
            "{}{}{} [{}{}{}] {}{}{}{}",
            FG_OAT, icon, R, fill_color, bar, R, FG_BRIGHT_WHITE, B, pct_fmt, R
        )
    } else {
        for i in 0..bar_len {
            if i < filled {
                bar.push_str(&format!("{}█{}", fill_color, R));
            } else if i == filled {
                if remainder >= 75 {
                    bar.push_str(&format!("{}▓{}{}", fill_color, R, FG_DIM_GRAY));
                } else if remainder >= 50 {
                    bar.push_str(&format!("{}▒{}{}", fill_color, R, FG_DIM_GRAY));
                } else {
                    bar.push_str(&format!("{}░{}{}", fill_color, R, FG_DIM_GRAY));
                }
            } else {
                bar.push_str(&format!("{}░{}", FG_DIM_GRAY, R));
            }
        }
        format!(
            "{}{} {}{} {}{}{}{}",
            FG_OAT, icon, R, bar, FG_BRIGHT_WHITE, B, pct_fmt, R
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_quota_bar(
    val: f64,
    pool_badge: Option<(&str, &str)>,
    label: &str,
    bar_color: &str,
    reset_sec: i64,
    target_bar_len: usize,
    compact: bool,
    classic: bool,
) -> String {
    let sep = if classic {
        format!("{} · {}", FG_GRAY, R)
    } else {
        format!("{} | {}", FG_GRAY, R)
    };

    let prefix_str = if let Some((p_tag, p_color)) = pool_badge {
        format!("{}{}{}{} ", p_color, B, p_tag, R)
    } else {
        String::new()
    };

    if val < 0.0 {
        let mut bar = String::new();
        for _ in 0..target_bar_len {
            if classic {
                bar.push('·');
            } else {
                bar.push('░');
            }
        }
        return format!(
            "{}{}{}{}{}{} {}{}{} N/A{}",
            sep, prefix_str, FG_BRIGHT_WHITE, B, label, R, FG_GRAY, bar, R, R
        );
    }

    let val_int = val.floor() as usize;
    let text_color = if val_int < 20 {
        FG_TERRACOTTA
    } else if val_int < 50 {
        FG_OAT
    } else {
        FG_SAGE
    };

    let filled = (val_int * target_bar_len) / 100;
    let remainder = (val_int * target_bar_len) % 100;

    let mut bar = String::new();
    if classic {
        for i in 0..target_bar_len {
            if i < filled {
                bar.push('█');
            } else if i == filled {
                if remainder >= 75 {
                    bar.push('▓');
                } else if remainder >= 50 {
                    bar.push('▒');
                } else if remainder >= 25 {
                    bar.push('░');
                } else {
                    bar.push('·');
                }
            } else {
                bar.push('·');
            }
        }
    } else {
        for i in 0..target_bar_len {
            if i < filled {
                bar.push_str(&format!("{}█{}", bar_color, R));
            } else if i == filled {
                if remainder >= 75 {
                    bar.push_str(&format!("{}▓{}{}", bar_color, R, FG_DIM_GRAY));
                } else if remainder >= 50 {
                    bar.push_str(&format!("{}▒{}{}", bar_color, R, FG_DIM_GRAY));
                } else if remainder >= 25 {
                    bar.push_str(&format!("{}░{}{}", bar_color, R, FG_DIM_GRAY));
                } else {
                    bar.push_str(&format!("{}░{}", FG_DIM_GRAY, R));
                }
            } else {
                bar.push_str(&format!("{}░{}", FG_DIM_GRAY, R));
            }
        }
    }

    let val_fmt = if compact {
        format!("{}", val_int)
    } else {
        format!("{:.1}", val)
    };

    let reset_str = if reset_sec > 0 {
        let t = format_reset_time(reset_sec, compact);
        if !t.is_empty() {
            if classic {
                format!(" {}~{}{}", FG_GRAY, t, R)
            } else if compact {
                format!(" {}󰔟{}{}{}", FG_GRAY, FG_BRIGHT_WHITE, t, R)
            } else {
                format!(" {}󰔟 {}{}{}", FG_GRAY, FG_BRIGHT_WHITE, t, R)
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    if classic {
        format!(
            "{}{}{}{}{}{} {}{}{} {}{}%{}{}",
            sep, prefix_str, FG_BRIGHT_WHITE, B, label, R, bar_color, bar, R, text_color, val_fmt, R, reset_str
        )
    } else {
        format!(
            "{}{}{}{}{}{} {} {}{}%{}{}",
            sep, prefix_str, FG_BRIGHT_WHITE, B, label, R, bar, text_color, val_fmt, R, reset_str
        )
    }
}

fn build_counted_quota(
    amount: f64,
    pool_badge: Option<(&str, &str)>,
    label: &str,
    reset_sec: i64,
    compact: bool,
    classic: bool,
) -> String {
    let sep = if classic {
        format!("{} · {}", FG_GRAY, R)
    } else {
        format!("{} | {}", FG_GRAY, R)
    };

    let prefix_str = if let Some((p_tag, p_color)) = pool_badge {
        format!("{}{}{}{} ", p_color, B, p_tag, R)
    } else {
        String::new()
    };

    let amt_str = if amount.fract().abs() < 1e-6 {
        format!("{}", amount.round() as u64)
    } else {
        format!("{:.1}", amount)
    };
    let text_color = if amount <= 0.0 {
        FG_TERRACOTTA
    } else if amount < 5.0 {
        FG_OAT
    } else {
        FG_SAGE
    };

    let reset_str = if reset_sec > 0 {
        let t = format_reset_time(reset_sec, compact);
        if !t.is_empty() {
            if classic {
                format!(" {}~{}{}", FG_GRAY, t, R)
            } else if compact {
                format!(" {}󰔟{}{}{}", FG_GRAY, FG_BRIGHT_WHITE, t, R)
            } else {
                format!(" {}󰔟 {}{}{}", FG_GRAY, FG_BRIGHT_WHITE, t, R)
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    format!(
        "{}{}{}{}{}{} {}{} left{}{}",
        sep, prefix_str, FG_BRIGHT_WHITE, B, label, R, text_color, amt_str, R, reset_str
    )
}

/// Returns `(running, total)` subagent counts.
/// Legacy arrays without `status` fields or numeric counts treat all entries as running.
fn summarize_subagents(val: Option<&serde_json::Value>) -> (u32, u32) {
    match val {
        Some(serde_json::Value::Array(arr)) => {
            let total = arr.len() as u32;
            if total == 0 {
                return (0, 0);
            }
            let has_status_field = arr
                .iter()
                .any(|item| item.get("status").and_then(|s| s.as_str()).is_some());
            if !has_status_field {
                return (total, total);
            }
            let running = arr
                .iter()
                .filter(|item| {
                    item.get("status")
                        .and_then(|s| s.as_str())
                        .is_some_and(|st| st.eq_ignore_ascii_case("running"))
                })
                .count() as u32;
            (running, total)
        }
        Some(serde_json::Value::Number(n)) => {
            let count = n.as_u64().unwrap_or(0) as u32;
            (count, count)
        }
        _ => (0, 0),
    }
}

fn format_cycle_mode_badge(mode: Option<&str>) -> String {
    let Some(raw) = mode.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    match raw.to_lowercase().as_str() {
        "plan" => format!(" {}[PLAN]{}", FG_LAVENDER, R),
        "auto" => format!(" {}[AUTO]{}", FG_SAGE, R),
        "accept-edits" => format!(" {}[EDITS]{}", FG_OAT, R),
        "default" => String::new(),
        other => format!(" {}[{}]{}", FG_MUTED_CYAN, other.to_uppercase(), R),
    }
}

fn format_cost_badge(cost: Option<&CostInfo>) -> String {
    let Some(c) = cost else {
        return String::new();
    };
    let Some(total) = c.total_usd else {
        return String::new();
    };
    if !total.is_finite() || total <= 0.0 {
        return String::new();
    }
    let approx = if c.estimated == Some(true) { "~" } else { "" };
    format!("{}{}${:.2}{}", FG_OAT, approx, total, R)
}

// ─── Main Entry Point ────────────────────────────────────────────────────────
fn main() {
    let args: Vec<String> = env::args().collect();

    // Check legend flag
    if args.iter().any(|a| a == "--legend" || a == "-l" || a == "legend") {
        println!("Antigravity Statusline v{} Legend", env!("CARGO_PKG_VERSION"));
        println!("READY           Agent is idle");
        println!("THINKING        Agent is reasoning");
        println!("WORKING         Agent is executing");
        println!("TOOL            Tool call is active");
        println!("REVIEW / ERROR  Agent awaiting review or encountered an error");
        println!("CTX             Context window usage");
        println!("GEM/ARG/CRB/3P  Model pool category (Gemini / Argon / Carbon / Claude & GPT)");
        println!("5H / 7D         Quota remaining and cooldown reset timer");
        println!("SES             Current conversation session ID");
        return;
    }

    let raw_input = read_stdin_safely();
    let cleaned_input = raw_input.trim().trim_start_matches('\u{feff}');

    let payload: Payload = if !cleaned_input.is_empty() {
        match serde_json::from_str(cleaned_input) {
            Ok(p) => p,
            Err(e) => {
                log_diagnostic(&format!("JSON deserialization error: {}", e));
                Payload::default()
            }
        }
    } else {
        Payload::default()
    };

    let use_classic = args.iter().any(|a| {
        a == "--classic" || a == "--no-nerdfont" || a == "--compatibility"
    }) || payload.classic.unwrap_or(false)
        || payload.nerdfont == Some(false)
        || payload.theme.as_deref() == Some("classic");

    let dot_l1 = if use_classic {
        format!("{} ╱ {}", FG_GRAY, R)
    } else {
        format!("{} | {}", FG_GRAY, R)
    };
    let dot_l2 = if use_classic {
        format!("{} · {}", FG_GRAY, R)
    } else {
        format!("{} | {}", FG_GRAY, R)
    };

    let cols = payload.terminal_width.unwrap_or(80).clamp(20, 400) as usize;
    let width = cols;

    let (max_user_len, max_model_len, max_branch_len): (usize, usize, usize) = if cols < 65 {
        (12, 14, 14)
    } else if cols < 85 {
        (18, 22, 18)
    } else if cols < 110 {
        (24, 28, 25)
    } else {
        (35, 35, 30)
    };

    // State
    let raw_state = payload.agent_state.as_deref().unwrap_or("idle");
    let state_icon = match raw_state {
        "idle" => if use_classic { "●" } else { "" },
        "thinking" => if use_classic { "◆" } else { "󰟷" },
        "working" => if use_classic { "⚙" } else { "" },
        "tool_use" => if use_classic { "🔧" } else { "" },
        "reviewing" => if use_classic { "◈" } else { "󰍉" },
        "error" => if use_classic { "!" } else { "󰅚" },
        "authenticating" => if use_classic { "…" } else { "󰌆" },
        "initializing" => if use_classic { "…" } else { "󰑐" },
        _ => if use_classic { "⏳" } else { "" },
    };

    let mut state_display = match raw_state {
        "idle" => format!("{}{}{} READY{}", FG_SAGE, B, state_icon, R),
        "thinking" => format!("{}{}{} THINKING{}", FG_OAT, B, state_icon, R),
        "working" => format!("{}{}{} WORKING{}", FG_FOG_BLUE, B, state_icon, R),
        "tool_use" => format!("{}{}{} TOOL{}", FG_DUSTY_ROSE, B, state_icon, R),
        "reviewing" => format!("{}{}{} REVIEW{}", FG_LAVENDER, B, state_icon, R),
        "error" => format!("{}{}{} ERROR{}", FG_TERRACOTTA, B, state_icon, R),
        "authenticating" => format!("{}{}{} AUTH{}", FG_OAT, B, state_icon, R),
        "initializing" => format!("{}{}{} INIT{}", FG_MUTED_CYAN, B, state_icon, R),
        s => format!("{}{}{} {}{}", FG_BRIGHT_WHITE, B, state_icon, s.to_uppercase(), R),
    };

    let mode_badge = format_cycle_mode_badge(payload.cycle_mode.as_deref());
    if !mode_badge.is_empty() {
        state_display.push_str(&mode_badge);
    }
    if payload.tool_confirmation_pending == Some(true) && raw_state != "reviewing" {
        state_display.push_str(&format!(" {}[CONFIRM]{}", FG_OAT, R));
    }
    if let Some(pending) = payload.pending_input_count.filter(|&n| n > 0) {
        state_display.push_str(&format!(" {}+{}{}", FG_MUTED_CYAN, pending, R));
    }
    if let Some(vim_mode) = payload
        .vim
        .as_ref()
        .and_then(|v| v.mode.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        state_display.push_str(&format!(" {}[{}]{}", FG_OAT, vim_mode.to_uppercase(), R));
    }
    if let Some(agent_name) = payload
        .agent
        .as_ref()
        .and_then(|a| a.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
    {
        state_display.push_str(&format!(
            " {}@{}{}",
            FG_MUTED_CYAN,
            truncate_string(agent_name, 14),
            R
        ));
    }

    // Git Branch
    let cwd = payload
        .cwd
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            payload
                .workspace
                .as_ref()
                .and_then(|w| w.current_dir.as_deref().or(w.project_dir.as_deref()))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("");
    let branch = get_git_branch(cwd);
    let vcs_fmt = if !branch.is_empty() {
        let trunc_b = truncate_string(&branch, max_branch_len);
        if use_classic {
            format!("{}{}{}{}", dot_l1, FG_MUTED_CYAN, trunc_b, R)
        } else {
            let icon_vcs = "";
            format!("{}{}{}{} {}{}", dot_l1, FG_MUTED_CYAN, icon_vcs, R, trunc_b, R)
        }
    } else {
        String::new()
    };

    // Model
    let model_id = payload
        .model
        .as_ref()
        .and_then(|m| m.id.as_deref())
        .unwrap_or("");
    let model_disp = payload
        .model
        .as_ref()
        .and_then(|m| m.display_name.clone().or_else(|| m.id.clone()))
        .unwrap_or_default();
    let model_effort = payload
        .model
        .as_ref()
        .and_then(|m| m.effort.as_deref())
        .unwrap_or("");
    let disp_formatted = format_model_name(&model_disp, model_effort, max_model_len);
    let model_fmt = if !disp_formatted.is_empty() {
        let icon_model = if use_classic { "" } else { " " };
        format!("{}{}{}{}{}", dot_l1, FG_LAVENDER, icon_model, disp_formatted, R)
    } else {
        String::new()
    };

    // Account / Plan tier
    let plan = payload.plan_tier.as_deref().unwrap_or("");
    let email = payload.email.as_deref().unwrap_or("");
    let user_fmt = if !plan.is_empty() || !email.is_empty() {
        let user_info = if !plan.is_empty() && !email.is_empty() {
            format!("{} ({})", plan, email)
        } else if !plan.is_empty() {
            plan.to_string()
        } else {
            email.to_string()
        };
        let trunc_u = truncate_string(&user_info, max_user_len);
        if use_classic {
            format!("{}{}{}{}", dot_l1, FG_GRAY, trunc_u, R)
        } else {
            let icon_email = "󰇮 ";
            format!("{}{}{}{}{}", dot_l1, FG_GRAY, icon_email, trunc_u, R)
        }
    } else {
        String::new()
    };

    // Context Window (aligned with active auto-compaction ceiling)
    let compact_override_env = env::var("AGY_CLI_AUTO_COMPACT_OVERRIDE").ok();
    let ctx_metrics = resolve_context_metrics(
        payload.context_window.as_ref(),
        compact_override_env.as_deref(),
    );
    let ctx_bar = build_context_bar(ctx_metrics.used_pct, use_classic);

    let tok_details_wide = if ctx_metrics.effective_limit > 0 && cols >= 65 {
        let approx = if ctx_metrics.is_estimated { "~" } else { "" };
        if ctx_metrics.raw_limit > 0 && ctx_metrics.effective_limit < ctx_metrics.raw_limit {
            if cols >= 90 {
                format!(
                    "{}{}{}{}{} / {} {}({}){}",
                    FG_GRAY,
                    approx,
                    FG_BRIGHT_WHITE,
                    human_format(ctx_metrics.used_tokens),
                    R,
                    human_format(ctx_metrics.effective_limit),
                    FG_GRAY,
                    human_format(ctx_metrics.raw_limit),
                    R
                )
            } else {
                format!(
                    "{}{}{}{}{} / {} tokens{}",
                    FG_GRAY,
                    approx,
                    FG_BRIGHT_WHITE,
                    human_format(ctx_metrics.used_tokens),
                    R,
                    human_format(ctx_metrics.effective_limit),
                    R
                )
            }
        } else {
            format!(
                "{}{}{}{}{} / {} tokens{}",
                FG_GRAY,
                approx,
                FG_BRIGHT_WHITE,
                human_format(ctx_metrics.used_tokens),
                R,
                human_format(ctx_metrics.effective_limit),
                R
            )
        }
    } else {
        String::new()
    };

    // Session ID
    let session_raw = payload
        .session_id
        .as_deref()
        .or(payload.conversation_id.as_deref())
        .unwrap_or("");
    let session_fmt = if !session_raw.is_empty() {
        let disp_id = if cols >= 120 {
            session_raw.to_string()
        } else {
            session_raw.chars().take(8).collect::<String>()
        };
        if use_classic {
            format!("{}ses: {}{}{}", FG_GRAY, FG_OAT, disp_id, R)
        } else {
            let icon_ses = "󰆍 ";
            format!("{}{}{}{}{}", FG_GRAY, icon_ses, FG_OAT, disp_id, R)
        }
    } else {
        String::new()
    };

    // Quotas (Classified by Model Pool: Argon / Carbon / Gemini / 3P)
    let preferred_pools = classify_preferred_pools(model_id, &model_disp);

    let active_pool = payload.quota.as_ref().and_then(|q| {
        preferred_pools
            .iter()
            .copied()
            .find(|&pool| q.has_pool(pool))
    });

    let (active_5h, active_wk) = match (payload.quota.as_ref(), active_pool) {
        (Some(q), Some(pool)) => q.get_pool_quotas(pool),
        _ => (None, None),
    };

    let pool_badge = active_pool.map(|p| (p.tag(), p.color()));

    let is_compact_bars = cols < 95;
    let q_bar_len = if cols < 95 { 5 } else { 8 };

    let q_5h_fmt = if let Some(q) = active_5h {
        let reset_sec = q.reset_in_seconds.unwrap_or(0);
        if let Some(frac) = q.remaining_fraction {
            let val = (frac * 100.0).clamp(0.0, 100.0);
            build_quota_bar(
                val,
                pool_badge,
                "5H",
                FG_MUTED_CYAN,
                reset_sec,
                q_bar_len,
                is_compact_bars,
                use_classic,
            )
        } else if let Some(amount) = q.remaining_amount.filter(|a| a.is_finite() && *a >= 0.0) {
            build_counted_quota(
                amount,
                pool_badge,
                "5H",
                reset_sec,
                is_compact_bars,
                use_classic,
            )
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let q_wk_fmt = if cols < 75 && !q_5h_fmt.is_empty() {
        String::new()
    } else if let Some(q) = active_wk {
        let reset_sec = q.reset_in_seconds.unwrap_or(0);
        let wk_badge = if q_5h_fmt.is_empty() { pool_badge } else { None };
        if let Some(frac) = q.remaining_fraction {
            let val = (frac * 100.0).clamp(0.0, 100.0);
            build_quota_bar(
                val,
                wk_badge,
                "7D",
                FG_DUSTY_ROSE,
                reset_sec,
                q_bar_len,
                is_compact_bars,
                use_classic,
            )
        } else if let Some(amount) = q.remaining_amount.filter(|a| a.is_finite() && *a >= 0.0) {
            build_counted_quota(
                amount,
                wk_badge,
                "7D",
                reset_sec,
                is_compact_bars,
                use_classic,
            )
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // Power
    let power_fmt = if let Some(power) = get_power_status() {
        if power.is_ac {
            let icon_ac = if use_classic { "AC" } else { "󰚥 AC" };
            format!("{}{}{}{}", dot_l2, FG_SAGE, icon_ac, R)
        } else {
            let icon_bat = if use_classic { "BAT" } else { "🔋" };
            format!("{}{}{}{}: {}%{}", dot_l2, FG_OAT, icon_bat, R, power.percent, R)
        }
    } else {
        String::new()
    };

    // Sandbox
    let sb_fmt = if let Some(ref sb) = payload.sandbox {
        if sb.enabled.unwrap_or(false) {
            let net = sb.allow_network.unwrap_or(false);
            if use_classic {
                format!("{}sandbox {}{}", FG_SAGE, if net { "net" } else { "on" }, R)
            } else {
                let icon_sb = if net { "󰒙" } else { "󰴴" };
                format!("{}{} {}{}", FG_SAGE, icon_sb, if net { "net" } else { "on" }, R)
            }
        } else if use_classic {
            format!("{}sandbox off{}", FG_GRAY, R)
        } else {
            let icon_off = "󰦜";
            format!("{}{} off{}", FG_TERRACOTTA, icon_off, R)
        }
    } else if use_classic {
        format!("{}sandbox off{}", FG_GRAY, R)
    } else {
        let icon_off = "󰦜";
        format!("{}{} off{}", FG_TERRACOTTA, icon_off, R)
    };

    // Artifacts, Subagents, Tasks
    let item_sep = if cols < 90 { " ".to_string() } else { dot_l2.clone() };

    let artifacts = payload.artifact_count.unwrap_or(0);
    let art_fmt = if artifacts > 0 {
        if use_classic {
            let label = if cols < 90 { "art:" } else { "artifacts " };
            format!("{}{}{}{}{}{}", item_sep, FG_GRAY, label, FG_BRIGHT_WHITE, artifacts, R)
        } else {
            let icon_art = "";
            format!("{}{}{}{} {}{}{}{}", item_sep, FG_FOG_BLUE, icon_art, R, FG_BRIGHT_WHITE, B, artifacts, R)
        }
    } else {
        String::new()
    };

    let (sub_running, sub_total) = summarize_subagents(payload.subagents.as_ref());
    let sub_fmt = if sub_total > 0 {
        let count_str = if sub_running == 0 {
            format!("{}✓", sub_total)
        } else if sub_running < sub_total {
            format!("{}/{}", sub_running, sub_total)
        } else {
            format!("{}", sub_running)
        };
        let active_icon_color = if sub_running > 0 { FG_MUTED_CYAN } else { FG_GRAY };
        let active_val_color = if sub_running > 0 { FG_BRIGHT_WHITE } else { FG_GRAY };
        if use_classic {
            let label = if cols < 90 { "sub:" } else { "subagents " };
            format!("{}{}{}{}{}{}", item_sep, FG_GRAY, label, active_val_color, count_str, R)
        } else {
            let icon_sub = "󱙺";
            let weight = if sub_running > 0 { B } else { "" };
            format!(
                "{}{}{}{} {}{}{}{}",
                item_sep, active_icon_color, icon_sub, R, active_val_color, weight, count_str, R
            )
        }
    } else {
        String::new()
    };

    let tasks = payload.task_count.unwrap_or(0);
    let task_fmt = if tasks > 0 {
        if use_classic {
            let label = if cols < 90 { "task:" } else { "tasks " };
            format!("{}{}{}{}{}{}", item_sep, FG_GRAY, label, FG_BRIGHT_WHITE, tasks, R)
        } else {
            let icon_task = "";
            format!("{}{}{}{} {}{}{}{}", item_sep, FG_DUSTY_ROSE, icon_task, R, FG_BRIGHT_WHITE, B, tasks, R)
        }
    } else {
        String::new()
    };

    let cost_badge = format_cost_badge(payload.cost.as_ref());
    let cost_fmt = if !cost_badge.is_empty() {
        format!("{}{}", item_sep, cost_badge)
    } else {
        String::new()
    };

    // Assemble Rows
    let l1_left = vec![state_display, model_fmt, vcs_fmt];
    let l1_right = vec![user_fmt];

    let l2_left = vec![ctx_bar];
    let mut l2_right = Vec::new();
    if !tok_details_wide.is_empty() {
        l2_right.push(tok_details_wide);
    }
    if !session_fmt.is_empty() {
        let item = if l2_right.is_empty() {
            session_fmt
        } else {
            format!("{}{}", dot_l2, session_fmt)
        };
        l2_right.push(item);
    }

    let mut l3_left = Vec::new();
    if !q_5h_fmt.is_empty() { l3_left.push(q_5h_fmt); }
    if !q_wk_fmt.is_empty() { l3_left.push(q_wk_fmt); }
    if !power_fmt.is_empty() { l3_left.push(power_fmt); }

    let mut l3_right = vec![sb_fmt];
    if !art_fmt.is_empty() { l3_right.push(art_fmt); }
    if !sub_fmt.is_empty() { l3_right.push(sub_fmt); }
    if !task_fmt.is_empty() { l3_right.push(task_fmt); }
    if !cost_fmt.is_empty() { l3_right.push(cost_fmt); }

    let title = if width < 40 { " Status " } else if width < 70 { " Antigravity " } else { " Antigravity Dashboard " };
    let border_dash_len = width.saturating_sub(4 + visible_len(title));
    let top_border = format!(
        "{}╭─{}{}{}─{}╮{}",
        FG_GRAY, R, title, FG_GRAY, "─".repeat(border_dash_len), R
    );
    let bot_border = format!(
        "{}╰─{}─╯{}",
        FG_GRAY, "─".repeat(width.saturating_sub(4)), R
    );

    let row1 = format_flex_wrap_line(&l1_left, &l1_right, width, &dot_l1).join("\n");
    let row2 = format_flex_wrap_line(&l2_left, &l2_right, width, &dot_l2).join("\n");
    let row3 = format_flex_wrap_line(&l3_left, &l3_right, width, &dot_l2).join("\n");

    println!("{}\n{}\n{}\n{}\n{}", top_border, row1, row2, row3, bot_border);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn q_item(frac: f64, reset: i64) -> QuotaItem {
        QuotaItem {
            remaining_fraction: Some(frac),
            remaining_amount: None,
            reset_in_seconds: Some(reset),
            disabled: None,
        }
    }

    fn q_disabled(frac: f64) -> QuotaItem {
        QuotaItem {
            remaining_fraction: Some(frac),
            remaining_amount: None,
            reset_in_seconds: Some(100),
            disabled: Some(true),
        }
    }

    fn q_counted(amount: f64, reset: i64) -> QuotaItem {
        QuotaItem {
            remaining_fraction: None,
            remaining_amount: Some(amount),
            reset_in_seconds: Some(reset),
            disabled: None,
        }
    }

    #[test]
    fn test_classify_preferred_pools() {
        assert_eq!(
            classify_preferred_pools("Orchestrator (Neon)", "Orchestrator (Neon)"),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-pro-orchestrator-neon", ""),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("Orchestrator (Argon)", "Orchestrator (Argon)"),
            [
                ModelPool::Argon,
                ModelPool::Gemini,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-pro-orchestrator-g1-pro", ""),
            [
                ModelPool::Argon,
                ModelPool::Gemini,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("Orchestrator (Carbon)", "Orchestrator (Carbon)"),
            [
                ModelPool::Carbon,
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)"),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-4-argon-high", "Gemini 4 Argon (High)"),
            [
                ModelPool::Argon,
                ModelPool::Gemini,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-4-carbon-high", "Gemini 4 Carbon (High)"),
            [
                ModelPool::Carbon,
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("gemini-3.8-flash-high", "Gemini 3.8 Flash (High)"),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("claude-opus-5-5-high", "Claude Opus 5.5 (High)"),
            [
                ModelPool::ThirdParty,
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon
            ]
        );
        assert_eq!(
            classify_preferred_pools("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)"),
            [
                ModelPool::ThirdParty,
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon
            ]
        );
        assert_eq!(
            classify_preferred_pools("gpt-oss-120b-medium", "GPT-OSS 120B (Medium)"),
            [
                ModelPool::ThirdParty,
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon
            ]
        );
        assert_eq!(
            classify_preferred_pools("Orchestrator (Krypton)", "Orchestrator (Krypton)"),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
        assert_eq!(
            classify_preferred_pools("", ""),
            [
                ModelPool::Gemini,
                ModelPool::Argon,
                ModelPool::Carbon,
                ModelPool::ThirdParty
            ]
        );
    }

    #[test]
    fn test_quota_pool_resolution_and_disabled() {
        let mut buckets = HashMap::new();
        buckets.insert("gemini-5h".to_string(), q_item(0.80, 14000));
        buckets.insert("gemini-weekly".to_string(), q_item(0.92, 439200));
        buckets.insert("3p-5h".to_string(), q_item(1.0, 18000));
        buckets.insert("3p-weekly".to_string(), q_item(1.0, 604800));
        buckets.insert("gemini-argon-wtu-weekly".to_string(), q_item(0.99, 439200));
        let quotas = Quotas { buckets };

        // Neon Orchestrator resolves to Gemini pool
        let neon_prefs = classify_preferred_pools("Orchestrator (Neon)", "Orchestrator (Neon)");
        let neon_pool = neon_prefs.iter().copied().find(|&p| quotas.has_pool(p));
        assert_eq!(neon_pool, Some(ModelPool::Gemini));

        // Carbon without dedicated bucket falls back to Gemini pool
        let carbon_prefs =
            classify_preferred_pools("Orchestrator (Carbon)", "Orchestrator (Carbon)");
        let carbon_pool = carbon_prefs.iter().copied().find(|&p| quotas.has_pool(p));
        assert_eq!(carbon_pool, Some(ModelPool::Gemini));

        // Argon resolves to Argon pool
        let argon_prefs =
            classify_preferred_pools("gemini-pro-orchestrator-g1-pro", "Orchestrator (Argon)");
        let argon_pool = argon_prefs.iter().copied().find(|&p| quotas.has_pool(p));
        assert_eq!(argon_pool, Some(ModelPool::Argon));

        // Carbon with dedicated bucket resolves to Carbon, and Gemini still ignores carbon/argon
        let mut carbon_buckets = HashMap::new();
        carbon_buckets.insert("gemini-carbon-wtu-weekly".to_string(), q_item(0.55, 200000));
        carbon_buckets.insert("gemini-argon-wtu-weekly".to_string(), q_item(0.99, 439200));
        carbon_buckets.insert("gemini-custom-5h".to_string(), q_item(0.75, 10000));
        let quotas_carbon = Quotas {
            buckets: carbon_buckets,
        };
        assert_eq!(
            carbon_prefs
                .iter()
                .copied()
                .find(|&p| quotas_carbon.has_pool(p)),
            Some(ModelPool::Carbon)
        );
        let (gem_5h, gem_wk) = quotas_carbon.get_pool_quotas(ModelPool::Gemini);
        assert_eq!(gem_5h.and_then(|q| q.remaining_fraction), Some(0.75));
        assert!(gem_wk.is_none());

        // Ultra plan: Argon absent -> falls back to Gemini
        let mut ultra_buckets = HashMap::new();
        ultra_buckets.insert("gemini-5h".to_string(), q_item(0.88, 10000));
        ultra_buckets.insert("gemini-weekly".to_string(), q_item(0.95, 300000));
        let quotas_ultra = Quotas {
            buckets: ultra_buckets,
        };
        assert_eq!(
            argon_prefs
                .iter()
                .copied()
                .find(|&p| quotas_ultra.has_pool(p)),
            Some(ModelPool::Gemini)
        );

        // Disabled bucket is skipped
        let mut disabled_buckets = HashMap::new();
        disabled_buckets.insert("gemini-5h".to_string(), q_disabled(0.10));
        disabled_buckets.insert("gemini-weekly".to_string(), q_disabled(0.20));
        disabled_buckets.insert("3p-5h".to_string(), q_item(1.0, 18000));
        let quotas_dis = Quotas {
            buckets: disabled_buckets,
        };
        assert!(!quotas_dis.has_pool(ModelPool::Gemini));
        assert_eq!(
            neon_prefs.iter().copied().find(|&p| quotas_dis.has_pool(p)),
            Some(ModelPool::ThirdParty)
        );
    }

    #[test]
    fn test_format_model_name_compaction_and_effort() {
        // Deduplication and capitalization
        assert_eq!(
            format_model_name("Gemini 4 Hydrogen (XHigh)", "xhigh", 28),
            "Gemini 4 Hydrogen (XHigh)"
        );
        assert_eq!(
            format_model_name("Gemini 4 Hydrogen (Extra)", "xhigh", 28),
            "Gemini 4 Hydrogen (Extra)"
        );
        assert_eq!(
            format_model_name("Gemini 4 Hydrogen", "xhigh", 28),
            "Gemini 4 Hydrogen (XHigh)"
        );
        assert_eq!(
            format_model_name("Orchestrator (Neon)", "", 28),
            "Orchestrator (Neon)"
        );

        // Medium width (cols = 80 -> max_model_len = 22)
        assert_eq!(
            format_model_name("Gemini 4 Hydrogen (XHigh)", "xhigh", 22),
            "Gem 4 Hydrogen (XHigh)"
        );
        assert_eq!(
            format_model_name("Gemini 4 Neon (XHigh)", "xhigh", 22),
            "Gemini 4 Neon (XHigh)"
        );
        assert_eq!(
            format_model_name("Orchestrator (Carbon)", "", 22),
            "Orchestrator (Carbon)"
        );
        assert_eq!(
            format_model_name("Claude Sonnet 5.5 (High)", "high", 22),
            "Claude Sonne... (High)"
        );
        assert_eq!(
            format_model_name("Claude Opus 5.5 (Medium)", "medium", 22),
            "Claude Opus 5.5 (Med)"
        );

        // Narrow width (cols < 65 -> max_model_len = 14)
        assert_eq!(
            format_model_name("Orchestrator (Neon)", "", 14),
            "Orch (Neon)"
        );
        assert_eq!(
            format_model_name("Orchestrator (Carbon)", "", 14),
            "Orch (Carbon)"
        );
        assert_eq!(
            format_model_name("Gemini 4 Hydrogen (XHigh)", "xhigh", 14),
            "Gem 4 Hydro..."
        );
    }

    #[test]
    fn test_parse_auto_compact_override() {
        let raw_1m = 1_048_576;
        assert_eq!(parse_auto_compact_override("400K", raw_1m), Some(400_000));
        assert_eq!(parse_auto_compact_override("250k", raw_1m), Some(250_000));
        assert_eq!(parse_auto_compact_override("0.5M", raw_1m), Some(500_000));
        assert_eq!(parse_auto_compact_override("400000", raw_1m), Some(400_000));
        assert_eq!(parse_auto_compact_override("40%", raw_1m), Some(419_430));
        assert_eq!(parse_auto_compact_override("0.4", raw_1m), Some(419_430));
        assert_eq!(parse_auto_compact_override("2M", raw_1m), Some(raw_1m));
        assert_eq!(parse_auto_compact_override("", raw_1m), None);
        assert_eq!(parse_auto_compact_override("0%", raw_1m), None);
        assert_eq!(parse_auto_compact_override("150%", raw_1m), None);
        assert_eq!(parse_auto_compact_override("40%", 0), None);
    }

    #[test]
    fn test_resolve_context_metrics_compaction_alignment() {
        let raw_1m = 1_048_576;

        // 1. Before first turn (no current_usage), with 400K override
        let cw_empty = ContextWindow {
            used_percentage: Some(0.0),
            remaining_percentage: Some(100.0),
            context_window_size: Some(raw_1m),
            current_usage: None,
        };
        let m = resolve_context_metrics(Some(&cw_empty), Some("400K"));
        assert_eq!(m.effective_limit, 400_000);
        assert_eq!(m.raw_limit, raw_1m);
        assert_eq!(m.used_tokens, 0);
        assert!(m.is_estimated);

        // 2. Active turn with current_usage + matching 400K override -> exact tokens & zero jitter
        let cw_active = ContextWindow {
            used_percentage: Some(25.0),
            remaining_percentage: Some(75.0),
            context_window_size: Some(raw_1m),
            current_usage: Some(CurrentUsage {
                input_tokens: Some(20_000),
                output_tokens: Some(500),
                cache_creation_input_tokens: Some(0),
                cache_read_input_tokens: Some(79_500),
            }),
        };
        let m = resolve_context_metrics(Some(&cw_active), Some("400K"));
        assert_eq!(m.used_tokens, 100_000);
        assert_eq!(m.effective_limit, 400_000);
        assert!(!m.is_estimated);

        // 3. No env override, but Antigravity uses a 250K compaction ceiling (100K / 250K = 40%)
        let cw_server_default = ContextWindow {
            used_percentage: Some(40.0),
            remaining_percentage: Some(60.0),
            context_window_size: Some(raw_1m),
            current_usage: Some(CurrentUsage {
                input_tokens: Some(30_000),
                output_tokens: Some(1_000),
                cache_creation_input_tokens: Some(0),
                cache_read_input_tokens: Some(69_000),
            }),
        };
        let m = resolve_context_metrics(Some(&cw_server_default), None);
        assert_eq!(m.used_tokens, 100_000);
        assert_eq!(m.effective_limit, 250_000);
        assert!(!m.is_estimated);

        // 4. Env override is 400K, but Antigravity actually uses 60% (~629K) -> inferred wins
        let cw_custom_pct = ContextWindow {
            used_percentage: Some(50.0),
            remaining_percentage: Some(50.0),
            context_window_size: Some(raw_1m),
            current_usage: Some(CurrentUsage {
                input_tokens: Some(100_000),
                output_tokens: Some(500),
                cache_creation_input_tokens: Some(0),
                cache_read_input_tokens: Some(214_000),
            }),
        };
        let m = resolve_context_metrics(Some(&cw_custom_pct), Some("400K"));
        assert_eq!(m.used_tokens, 314_500);
        assert_eq!(m.effective_limit, 629_000);
        assert!(!m.is_estimated);

        // 5. Legacy payload without current_usage, with percentage override 50%
        let cw_legacy = ContextWindow {
            used_percentage: Some(50.0),
            remaining_percentage: Some(50.0),
            context_window_size: Some(raw_1m),
            current_usage: None,
        };
        let m = resolve_context_metrics(Some(&cw_legacy), Some("50%"));
        assert_eq!(m.effective_limit, 524_288);
        assert_eq!(m.used_tokens, 262_144);
        assert!(m.is_estimated);
    }

    #[test]
    fn test_counted_quota_bucket_support() {
        let mut buckets = HashMap::new();
        buckets.insert("gemini-5h".to_string(), q_counted(12.0, 3600));
        let quotas = Quotas { buckets };
        assert!(quotas.has_pool(ModelPool::Gemini));
        let (q5, _) = quotas.get_pool_quotas(ModelPool::Gemini);
        assert_eq!(q5.and_then(|q| q.remaining_amount), Some(12.0));
        let rendered = build_counted_quota(12.0, Some(("GEM", FG_FOG_BLUE)), "5H", 3600, false, true);
        assert!(rendered.contains("12 left"));
        assert!(rendered.contains("GEM"));
    }

    #[test]
    fn test_summarize_subagents_status_awareness() {
        let mixed = serde_json::json!([
            {"name": "a", "role": "research", "status": "running"},
            {"name": "b", "role": "audit", "status": "completed"},
            {"name": "c", "role": "test", "status": "completed"}
        ]);
        assert_eq!(summarize_subagents(Some(&mixed)), (1, 3));

        let all_done = serde_json::json!([
            {"name": "a", "role": "research", "status": "completed"}
        ]);
        assert_eq!(summarize_subagents(Some(&all_done)), (0, 1));

        let legacy_arr = serde_json::json!(["sub1", "sub2"]);
        assert_eq!(summarize_subagents(Some(&legacy_arr)), (2, 2));

        let legacy_num = serde_json::json!(4);
        assert_eq!(summarize_subagents(Some(&legacy_num)), (4, 4));
        assert_eq!(summarize_subagents(None), (0, 0));
    }

    #[test]
    fn test_cycle_mode_cost_and_effort_symmetry() {
        assert!(format_cycle_mode_badge(Some("plan")).contains("[PLAN]"));
        assert!(format_cycle_mode_badge(Some("auto")).contains("[AUTO]"));
        assert!(format_cycle_mode_badge(Some("accept-edits")).contains("[EDITS]"));
        assert!(format_cycle_mode_badge(Some("default")).is_empty());
        assert!(format_cycle_mode_badge(None).is_empty());

        let cost = CostInfo {
            total_usd: Some(0.4213),
            subagent_usd: Some(0.0),
            estimated: Some(true),
        };
        assert!(format_cost_badge(Some(&cost)).contains("~$0.42"));
        assert!(format_cost_badge(None).is_empty());

        assert!(has_effort_in_display("gemini 4 neon (xhigh)", "extra"));
        assert!(has_effort_in_display("gemini 4 neon (extra)", "xhigh"));
    }
}
