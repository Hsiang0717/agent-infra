use serde::{Deserialize, Serialize};
use std::env;
use std::path::{Path, PathBuf};

/// Default context window limit: 200k tokens.
pub const DEFAULT_CONTEXT_LIMIT_TOKENS: u64 = 200_000;
pub const DEFAULT_TIGHT_THRESHOLD: f64 = 0.60;
pub const DEFAULT_CRITICAL_THRESHOLD: f64 = 0.85;

// ─── Configuration Structures ───────────────────────────────────────────────

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct MemoryRadarConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_memory_active_template")]
    pub active_template: String,
    #[serde(default = "default_memory_files_template")]
    pub files_template: String,
    #[serde(default = "default_memory_ready_template")]
    pub ready_template: String,
}

impl Default for MemoryRadarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            active_template: default_memory_active_template(),
            files_template: default_memory_files_template(),
            ready_template: default_memory_ready_template(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_false() -> bool {
    false
}

fn default_slice_cooldown_turns() -> usize {
    15
}

fn default_posture_cooldown_turns() -> usize {
    25
}

fn default_telemetry_max_bytes() -> u64 {
    2 * 1024 * 1024
}

fn default_memory_active_template() -> String {
    "[Project Memory: active (.agents/memory/pitfalls.md - {count} entries; query via rg, never dump full file)]".to_string()
}

fn default_memory_files_template() -> String {
    "[Project Memory: active (.agents/memory/ - {count} files; query via rg, never dump full files)]".to_string()
}

fn default_memory_ready_template() -> String {
    "[Project Memory: ready (.agents/memory/pitfalls.md; distill non-obvious traps)]".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SliceInvariantsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub detect_tabs: bool,
    #[serde(default = "default_false")]
    pub detect_odd_indents: bool,
    #[serde(default = "default_false")]
    pub detect_double_backslashes: bool,
    #[serde(default = "default_slice_cooldown_turns")]
    pub cooldown_turns: usize,
    #[serde(default = "default_slice_invariants_template")]
    pub template: String,
}

impl Default for SliceInvariantsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            detect_tabs: true,
            detect_odd_indents: false,
            detect_double_backslashes: false,
            cooldown_turns: default_slice_cooldown_turns(),
            template: default_slice_invariants_template(),
        }
    }
}

pub fn default_slice_invariants_template() -> String {
    "[Target Invariant: {details} — match verbatim in edit_file]".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct TaskWatchdogConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_task_watchdog_message")]
    pub message: String,
}

impl Default for TaskWatchdogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            message: default_task_watchdog_message(),
        }
    }
}

pub fn default_task_watchdog_message() -> String {
    "[Task Watchdog] {trigger}{tasks}. Before going idle: if follow-up monitoring is needed, call `schedule` (with DurationSeconds and TimerCondition) or verify via `manage_task`; if this task is an intentional daemon or needs no further tracking, confirm and finish.".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct VerifyRadarConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_verify_taskfile_template")]
    pub taskfile_template: String,
    #[serde(default = "default_verify_fallback_template")]
    pub fallback_template: String,
}

impl Default for VerifyRadarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            taskfile_template: default_verify_taskfile_template(),
            fallback_template: default_verify_fallback_template(),
        }
    }
}

fn default_verify_taskfile_template() -> String {
    "[Verify Harness: Taskfile.yml ({tasks}); run fast checks during edits and full checks before closure]".to_string()
}

fn default_verify_fallback_template() -> String {
    "[Verify Harness: {stack} project (no Taskfile.yml); wrap checks with verifyj or invoke verify-harness skill to standardize]".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct AntiBypassConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub block_no_verify: bool,
    #[serde(default = "default_true")]
    pub block_skip_ci: bool,
}

impl Default for AntiBypassConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            block_no_verify: true,
            block_skip_ci: true,
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct AntiRewardHackingConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `"advisory"` (default soft warning at PreInvocation) or `"strict"` (hard deny at PreToolUse).
    #[serde(default = "default_advisory_mode")]
    pub mode: String,
}

impl Default for AntiRewardHackingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: default_advisory_mode(),
        }
    }
}

fn default_advisory_mode() -> String {
    "advisory".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct VerifyClosureConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_verify_closure_message")]
    pub message: String,
}

impl Default for VerifyClosureConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            message: default_verify_closure_message(),
        }
    }
}

pub fn default_verify_closure_message() -> String {
    "[Verification Gate] Source files were modified ({files}) with no verification command run after the last edit. Run `{hint}` before finishing, or explain concisely why verification is not applicable.".to_string()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct TelemetryConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_telemetry_max_bytes")]
    pub max_file_bytes: u64,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_file_bytes: default_telemetry_max_bytes(),
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SafetyGuardConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub block_secret_writes: bool,
    #[serde(default = "default_true")]
    pub block_secret_staging: bool,
    #[serde(default = "default_true")]
    pub block_force_push_main: bool,
    #[serde(default = "default_true")]
    pub ask_destructive_commands: bool,
}

impl Default for SafetyGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            block_secret_writes: true,
            block_secret_staging: true,
            block_force_push_main: true,
            ask_destructive_commands: true,
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
pub struct PartialThresholdConfig {
    #[serde(default)]
    pub tight: Option<f64>,
    #[serde(default)]
    pub critical: Option<f64>,
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
pub struct PartialMessagesConfig {
    #[serde(default)]
    pub nominal: Option<String>,
    #[serde(default)]
    pub tight: Option<String>,
    #[serde(default)]
    pub critical: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct ModelProfileConfig {
    pub match_pattern: String,
    #[serde(default)]
    pub context_limit: Option<u64>,
    #[serde(default)]
    pub thresholds: Option<PartialThresholdConfig>,
    #[serde(default)]
    pub messages: Option<PartialMessagesConfig>,
    #[serde(default)]
    pub slice_invariants_enabled: Option<bool>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct MonitorConfig {
    #[serde(default = "default_context_limit")]
    pub context_limit: u64,
    #[serde(default = "default_posture_cooldown_turns")]
    pub posture_cooldown_turns: usize,
    #[serde(default)]
    pub thresholds: ThresholdConfig,
    #[serde(default)]
    pub messages: MessagesConfig,
    #[serde(default)]
    pub memory_radar: MemoryRadarConfig,
    #[serde(default)]
    pub slice_invariants: SliceInvariantsConfig,
    #[serde(default)]
    pub task_watchdog: TaskWatchdogConfig,
    #[serde(default)]
    pub verify_radar: VerifyRadarConfig,
    #[serde(default)]
    pub anti_bypass: AntiBypassConfig,
    #[serde(default)]
    pub anti_reward_hacking: AntiRewardHackingConfig,
    #[serde(default)]
    pub verify_closure: VerifyClosureConfig,
    #[serde(default)]
    pub telemetry: TelemetryConfig,
    #[serde(default)]
    pub safety_guard: SafetyGuardConfig,
    #[serde(default)]
    pub model_profiles: Vec<ModelProfileConfig>,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            context_limit: default_context_limit(),
            posture_cooldown_turns: default_posture_cooldown_turns(),
            thresholds: ThresholdConfig::default(),
            messages: MessagesConfig::default(),
            memory_radar: MemoryRadarConfig::default(),
            slice_invariants: SliceInvariantsConfig::default(),
            task_watchdog: TaskWatchdogConfig::default(),
            verify_radar: VerifyRadarConfig::default(),
            anti_bypass: AntiBypassConfig::default(),
            anti_reward_hacking: AntiRewardHackingConfig::default(),
            verify_closure: VerifyClosureConfig::default(),
            telemetry: TelemetryConfig::default(),
            safety_guard: SafetyGuardConfig::default(),
            model_profiles: Vec::new(),
        }
    }
}

impl MonitorConfig {
    /// Returns a config copy with the first matching `model_profiles` entry applied.
    pub fn resolve_for_model(&self, model_name: Option<&str>) -> Self {
        let Some(raw_name) = model_name else {
            return self.clone();
        };
        let needle_target = raw_name.trim().to_lowercase();
        if needle_target.is_empty() {
            return self.clone();
        }

        let Some(profile) = self.model_profiles.iter().find(|p| {
            let pat = p.match_pattern.trim().to_lowercase();
            !pat.is_empty() && needle_target.contains(&pat)
        }) else {
            return self.clone();
        };

        let mut resolved = self.clone();
        if let Some(limit) = profile.context_limit {
            resolved.context_limit = limit;
        }
        if let Some(ref th) = profile.thresholds {
            if let Some(tight) = th.tight {
                resolved.thresholds.tight = tight;
            }
            if let Some(critical) = th.critical {
                resolved.thresholds.critical = critical;
            }
        }
        if let Some(ref msgs) = profile.messages {
            if let Some(ref nominal) = msgs.nominal {
                resolved.messages.nominal = nominal.clone();
            }
            if let Some(ref tight) = msgs.tight {
                resolved.messages.tight = tight.clone();
            }
            if let Some(ref critical) = msgs.critical {
                resolved.messages.critical = critical.clone();
            }
        }
        if let Some(enabled) = profile.slice_invariants_enabled {
            resolved.slice_invariants.enabled = enabled;
        }
        resolved
    }
}

fn default_context_limit() -> u64 {
    DEFAULT_CONTEXT_LIMIT_TOKENS
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct ThresholdConfig {
    #[serde(default = "default_tight_threshold")]
    pub tight: f64,
    #[serde(default = "default_critical_threshold")]
    pub critical: f64,
}

impl Default for ThresholdConfig {
    fn default() -> Self {
        Self {
            tight: DEFAULT_TIGHT_THRESHOLD,
            critical: DEFAULT_CRITICAL_THRESHOLD,
        }
    }
}

fn default_tight_threshold() -> f64 {
    DEFAULT_TIGHT_THRESHOLD
}

fn default_critical_threshold() -> f64 {
    DEFAULT_CRITICAL_THRESHOLD
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct MessagesConfig {
    #[serde(default = "default_nominal_message")]
    pub nominal: String,
    #[serde(default = "default_tight_message")]
    pub tight: String,
    #[serde(default = "default_critical_message")]
    pub critical: String,
}

impl Default for MessagesConfig {
    fn default() -> Self {
        Self {
            nominal: default_nominal_message(),
            tight: default_tight_message(),
            critical: default_critical_message(),
        }
    }
}

fn default_nominal_message() -> String {
    String::new()
}

fn default_tight_message() -> String {
    "[Context Posture: TIGHT] Protect working memory: use outline/rg slices, delegate broad audits to research subagent or run_workflow, and trace causal chains rather than repeating local edits.".to_string()
}

fn default_critical_message() -> String {
    "[Context Posture: CRITICAL] Working memory near ceiling. Offload remaining discovery, log forensics, or bulk fan-out to research/self subagents or run_workflow; keep primary reads rg-anchored and suppress verbose CLI output.".to_string()
}

// ─── Config Discovery & Loading ─────────────────────────────────────────────

pub fn load_config(workspace_root: Option<&Path>) -> (MonitorConfig, Option<PathBuf>) {
    let mut candidates = Vec::new();

    // 1. Workspace override (.agents/enhancer.json, .agents/context-monitor.json, etc.)
    if let Some(ws) = workspace_root {
        candidates.push(ws.join(".agents").join("enhancer.json"));
        candidates.push(ws.join(".agents").join("enhancer").join("config.json"));
        candidates.push(ws.join(".agents").join("context-monitor.json"));
        candidates.push(ws.join(".agents").join("context-monitor").join("config.json"));
        candidates.push(ws.join("plugins").join("agy-enhancer").join("config.json"));
        candidates.push(ws.join("plugins").join("agy-context-monitor").join("config.json"));
        candidates.push(ws.join("enhancer.json"));
        candidates.push(ws.join("context-monitor.json"));
    }

    // 2. Local plugin directory (adjacent to binary or in plugin root)
    if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join("config.json"));
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("config.json"));
            }
        }
    }

    // 3. Global user configuration (~/.gemini/config/plugins/agy-enhancer/config.json, fallback to agy-context-monitor)
    if let Ok(home) = env::var("USERPROFILE").or_else(|_| env::var("HOME")) {
        let global_base = PathBuf::from(home).join(".gemini").join("config").join("plugins");
        candidates.push(global_base.join("agy-enhancer").join("config.json"));
        candidates.push(global_base.join("agy-context-monitor").join("config.json"));
    }

    for path in candidates {
        if path.is_file() {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let cleaned = content.trim().trim_start_matches('\u{feff}');
                if let Ok(cfg) = serde_json::from_str::<MonitorConfig>(cleaned) {
                    return (cfg, Some(path));
                }
            }
        }
    }

    (MonitorConfig::default(), None)
}
