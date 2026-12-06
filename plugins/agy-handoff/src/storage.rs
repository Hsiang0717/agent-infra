use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ARCHIVE_FILES: usize = 20;
const LATEST_FILENAME: &str = "latest.md";

pub struct SavedHandoff {
    pub archive_path: PathBuf,
    pub latest_path: PathBuf,
}

pub fn handoffs_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("handoffs")
}

pub fn save_handoff(
    app_data_dir: &Path,
    content: &str,
    project_hint: Option<&str>,
) -> Result<SavedHandoff, String> {
    let dir = handoffs_dir(app_data_dir);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create handoffs directory {}: {}", dir.display(), e))?;

    let slug = sanitize_project_slug(project_hint);
    let stamp = utc_timestamp_string(SystemTime::now());
    let archive_path = unique_archive_path(&dir, &stamp, &slug);
    let latest_path = dir.join(LATEST_FILENAME);

    fs::write(&archive_path, content)
        .map_err(|e| format!("Failed to write {}: {}", archive_path.display(), e))?;
    fs::write(&latest_path, content)
        .map_err(|e| format!("Failed to write {}: {}", latest_path.display(), e))?;

    let _ = prune_old_archives(&dir, MAX_ARCHIVE_FILES);

    Ok(SavedHandoff {
        archive_path,
        latest_path,
    })
}

pub fn load_latest_handoff(app_data_dir: &Path) -> Result<(PathBuf, String), String> {
    let dir = handoffs_dir(app_data_dir);
    let latest_path = dir.join(LATEST_FILENAME);
    if latest_path.is_file() {
        let content = fs::read_to_string(&latest_path)
            .map_err(|e| format!("Failed to read {}: {}", latest_path.display(), e))?;
        return Ok((latest_path, content));
    }

    // Fallback: newest timestamped archive if latest.md is missing
    if let Ok(mut archives) = list_archive_files(&dir) {
        archives.sort();
        if let Some(newest) = archives.pop() {
            let content = fs::read_to_string(&newest)
                .map_err(|e| format!("Failed to read {}: {}", newest.display(), e))?;
            return Ok((newest, content));
        }
    }

    Err(format!(
        "No saved handoff found in {}. Run `/handoff` (or `agy-handoff --stdin --save`) first.",
        dir.display()
    ))
}

pub fn infer_project_name_from_cwd() -> Option<String> {
    std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
}

fn sanitize_project_slug(project_hint: Option<&str>) -> String {
    let raw = project_hint.unwrap_or("").trim();
    let mut slug = String::with_capacity(raw.len().min(40));
    let mut prev_sep = false;

    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !slug.is_empty() && !prev_sep {
            slug.push('-');
            prev_sep = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }

    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "session".to_string()
    } else {
        trimmed.to_string()
    }
}

fn unique_archive_path(dir: &Path, stamp: &str, slug: &str) -> PathBuf {
    let base = dir.join(format!("{}_{}.md", stamp, slug));
    if !base.exists() {
        return base;
    }
    for idx in 1..=999 {
        let candidate = dir.join(format!("{}_{}_{}.md", stamp, slug, idx));
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

fn list_archive_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == LATEST_FILENAME || !name.ends_with(".md") {
            continue;
        }
        files.push(path);
    }
    Ok(files)
}

fn prune_old_archives(dir: &Path, max_keep: usize) -> std::io::Result<()> {
    let mut files = list_archive_files(dir)?;
    if files.len() <= max_keep {
        return Ok(());
    }
    // Filenames begin with YYYYMMDD_HHMMSS_, so lexicographical sort orders oldest first.
    files.sort();
    let to_remove = files.len() - max_keep;
    for path in files.into_iter().take(to_remove) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// Formats a SystemTime as UTC `YYYYMMDD_HHMMSS` using Howard Hinnant's civil-from-days algorithm.
fn utc_timestamp_string(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        year, m, d, hour, minute, second
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "agy_handoff_test_{}_{}_{}",
            tag,
            std::process::id(),
            nanos
        ))
    }

    #[test]
    fn test_sanitize_project_slug() {
        assert_eq!(sanitize_project_slug(Some("agent-infra")), "agent-infra");
        assert_eq!(sanitize_project_slug(Some("My App 2.0!")), "my-app-20");
        assert_eq!(sanitize_project_slug(Some("技能開發")), "session");
        assert_eq!(sanitize_project_slug(None), "session");
    }

    #[test]
    fn test_utc_timestamp_string_known_epoch() {
        assert_eq!(utc_timestamp_string(UNIX_EPOCH), "19700101_000000");
        // 2026-01-01T00:00:00Z = 1767225600
        let t = UNIX_EPOCH + Duration::from_secs(1_767_225_600);
        assert_eq!(utc_timestamp_string(t), "20260101_000000");
    }

    #[test]
    fn test_save_load_and_prune_archives() {
        let root = temp_test_dir("save_load");
        let saved1 = save_handoff(&root, "# Handoff 1", Some("agent-infra")).unwrap();
        assert!(saved1.archive_path.is_file());
        assert!(saved1.latest_path.is_file());
        assert_eq!(fs::read_to_string(&saved1.latest_path).unwrap(), "# Handoff 1");

        let saved2 = save_handoff(&root, "# Handoff 2", Some("agent-infra")).unwrap();
        assert_ne!(saved1.archive_path, saved2.archive_path);

        let (loaded_path, loaded_content) = load_latest_handoff(&root).unwrap();
        assert_eq!(loaded_path, saved2.latest_path);
        assert_eq!(loaded_content, "# Handoff 2");

        // Verify pruning keeps at most MAX_ARCHIVE_FILES archives plus latest.md
        let dir = handoffs_dir(&root);
        for i in 0..(MAX_ARCHIVE_FILES + 5) {
            let p = dir.join(format!("20200101_0000{:02}_old.md", i));
            fs::write(p, "old").unwrap();
        }
        prune_old_archives(&dir, MAX_ARCHIVE_FILES).unwrap();
        let remaining = list_archive_files(&dir).unwrap();
        assert_eq!(remaining.len(), MAX_ARCHIVE_FILES);
        assert!(saved2.latest_path.is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_load_latest_falls_back_when_latest_missing() {
        let root = temp_test_dir("fallback");
        let saved = save_handoff(&root, "# Backup content", Some("demo")).unwrap();
        fs::remove_file(&saved.latest_path).unwrap();

        let (loaded_path, loaded_content) = load_latest_handoff(&root).unwrap();
        assert_eq!(loaded_path, saved.archive_path);
        assert_eq!(loaded_content, "# Backup content");

        let _ = fs::remove_dir_all(&root);
    }
}
