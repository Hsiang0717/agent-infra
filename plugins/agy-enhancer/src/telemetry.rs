use crate::config::TelemetryConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const TELEMETRY_ENV_OVERRIDE: &str = "AGY_ENHANCER_TELEMETRY_PATH";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TelemetryEvent {
    pub ts: u64,
    pub event: String,
    pub rule: String,
    pub action: String,
    pub ms: u64,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct RuleStatRow {
    pub rule: String,
    pub action: String,
    pub count: u64,
    pub pct: f64,
    pub avg_ms: f64,
    pub max_ms: u64,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct TelemetrySummary {
    pub days: u64,
    pub path: String,
    pub total_events: u64,
    pub by_action: BTreeMap<String, u64>,
    pub rows: Vec<RuleStatRow>,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn default_telemetry_path() -> Option<PathBuf> {
    if let Ok(override_path) = env::var(TELEMETRY_ENV_OVERRIDE) {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = env::var("USERPROFILE").or_else(|_| env::var("HOME")).ok()?;
    Some(
        PathBuf::from(home)
            .join(".gemini")
            .join("config")
            .join("plugins")
            .join("agy-enhancer")
            .join("telemetry.jsonl"),
    )
}

fn rotated_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".1");
    PathBuf::from(os)
}

pub fn record_event(cfg: &TelemetryConfig, event: &str, rule: &str, action: &str, ms: u64) {
    if !cfg.enabled {
        return;
    }
    let Some(path) = default_telemetry_path() else {
        return;
    };
    record_event_to_path(&path, cfg.max_file_bytes, event, rule, action, ms);
}

pub fn record_event_to_path(
    path: &Path,
    max_file_bytes: u64,
    event: &str,
    rule: &str,
    action: &str,
    ms: u64,
) {
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }

    if max_file_bytes > 0 {
        if let Ok(meta) = fs::metadata(path) {
            if meta.len() >= max_file_bytes {
                let backup = rotated_path(path);
                let _ = fs::remove_file(&backup);
                let _ = fs::rename(path, &backup);
            }
        }
    }

    let entry = TelemetryEvent {
        ts: now_unix_secs(),
        event: event.to_string(),
        rule: rule.to_string(),
        action: action.to_string(),
        ms,
    };

    let Ok(line) = serde_json::to_string(&entry) else {
        return;
    };

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", line);
    }
}

fn read_events_from_file(path: &Path, cutoff_ts: u64, out: &mut Vec<TelemetryEvent>) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<TelemetryEvent>(trimmed) {
            if ev.ts >= cutoff_ts {
                out.push(ev);
            }
        }
    }
}

pub fn compute_stats_from_path(path: &Path, days: u64, now_ts: u64) -> TelemetrySummary {
    let cutoff = if days == 0 {
        0
    } else {
        now_ts.saturating_sub(days.saturating_mul(86_400))
    };

    let mut events = Vec::new();
    let backup = rotated_path(path);
    if backup.is_file() {
        read_events_from_file(&backup, cutoff, &mut events);
    }
    if path.is_file() {
        read_events_from_file(path, cutoff, &mut events);
    }

    let total = events.len() as u64;
    let mut by_action: BTreeMap<String, u64> = BTreeMap::new();
    let mut grouped: BTreeMap<(String, String), (u64, u64, u64)> = BTreeMap::new();

    for ev in events {
        *by_action.entry(ev.action.clone()).or_insert(0) += 1;
        let entry = grouped.entry((ev.rule, ev.action)).or_insert((0, 0, 0));
        entry.0 += 1;
        entry.1 += ev.ms;
        if ev.ms > entry.2 {
            entry.2 = ev.ms;
        }
    }

    let mut rows: Vec<RuleStatRow> = grouped
        .into_iter()
        .map(|((rule, action), (count, sum_ms, max_ms))| RuleStatRow {
            rule,
            action,
            count,
            pct: if total > 0 {
                (count as f64 * 100.0) / total as f64
            } else {
                0.0
            },
            avg_ms: if count > 0 {
                sum_ms as f64 / count as f64
            } else {
                0.0
            },
            max_ms,
        })
        .collect();

    rows.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.rule.cmp(&b.rule))
            .then_with(|| a.action.cmp(&b.action))
    });

    TelemetrySummary {
        days,
        path: path.display().to_string(),
        total_events: total,
        by_action,
        rows,
    }
}

pub fn compute_stats(days: u64) -> TelemetrySummary {
    let path = default_telemetry_path().unwrap_or_else(|| PathBuf::from("telemetry.jsonl"));
    compute_stats_from_path(&path, days, now_unix_secs())
}

pub fn format_stats_table(summary: &TelemetrySummary) -> String {
    let window = if summary.days == 0 {
        "all time".to_string()
    } else {
        format!("last {}d", summary.days)
    };
    let mut out = String::new();
    out.push_str(&format!(
        "agy-enhancer telemetry ({}) — {} intervention(s)\n",
        window, summary.total_events
    ));
    out.push_str(&format!("Log file: {}\n", summary.path));

    if summary.total_events == 0 {
        out.push_str("No hook interventions recorded in this window.\n");
        return out;
    }

    let action_parts: Vec<String> = summary
        .by_action
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect();
    out.push_str(&format!("Actions : {}\n\n", action_parts.join(", ")));

    out.push_str(&format!(
        "{:<24} {:<10} {:>6} {:>7} {:>8} {:>8}\n",
        "RULE", "ACTION", "COUNT", "SHARE", "AVG_MS", "MAX_MS"
    ));
    out.push_str(&format!("{}\n", "-".repeat(69)));
    for row in &summary.rows {
        out.push_str(&format!(
            "{:<24} {:<10} {:>6} {:>6.1}% {:>8.1} {:>8}\n",
            row.rule, row.action, row.count, row.pct, row.avg_ms, row.max_ms
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_and_compute_stats_with_rotation() {
        let dir = std::env::temp_dir().join(format!(
            "agy_enhancer_telemetry_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("telemetry.jsonl");

        record_event_to_path(&log_path, 120, "PreToolUse", "anti_bypass", "deny", 14);
        record_event_to_path(&log_path, 120, "PreToolUse", "sanitizer", "rewrite", 6);
        record_event_to_path(&log_path, 120, "PreInvocation", "context_posture", "inject", 9);

        // With 120 byte rotation threshold, backup .1 should exist and both files are read
        assert!(rotated_path(&log_path).is_file());

        let summary = compute_stats_from_path(&log_path, 7, now_unix_secs() + 1);
        assert_eq!(summary.total_events, 3);
        assert_eq!(summary.by_action.get("deny"), Some(&1));
        assert_eq!(summary.by_action.get("rewrite"), Some(&1));
        assert_eq!(summary.by_action.get("inject"), Some(&1));

        let table = format_stats_table(&summary);
        assert!(table.contains("anti_bypass"));
        assert!(table.contains("sanitizer"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_stats_window_filtering() {
        let dir = std::env::temp_dir().join(format!(
            "agy_enhancer_telemetry_window_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("telemetry.jsonl");

        let old_ev = TelemetryEvent {
            ts: 1_000_000,
            event: "PreToolUse".to_string(),
            rule: "anti_bypass".to_string(),
            action: "deny".to_string(),
            ms: 5,
        };
        let fresh_ev = TelemetryEvent {
            ts: 2_000_000,
            event: "Stop".to_string(),
            rule: "verify_closure".to_string(),
            action: "continue".to_string(),
            ms: 12,
        };
        let payload = format!(
            "{}\n{}\n",
            serde_json::to_string(&old_ev).unwrap(),
            serde_json::to_string(&fresh_ev).unwrap()
        );
        fs::write(&log_path, payload).unwrap();

        let summary_7d = compute_stats_from_path(&log_path, 7, 2_000_100);
        assert_eq!(summary_7d.total_events, 1);
        assert_eq!(summary_7d.rows[0].rule, "verify_closure");

        let summary_all = compute_stats_from_path(&log_path, 0, 2_000_100);
        assert_eq!(summary_all.total_events, 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
