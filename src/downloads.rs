use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

use crate::browsing_history::url_diagnostic_fingerprint;
use crate::tabs::{MAX_HISTORY_TITLE_BYTES, MAX_HISTORY_URL_BYTES};

/// Magic header and schema version for the profile-scoped downloads file.
pub const DOWNLOADS_MAGIC: &str = "KITBW_DOWNLOADS";
pub const DOWNLOADS_FORMAT_VERSION: u32 = 1;
/// Maximum accepted downloads file size on disk (`128 KiB`).
pub const MAX_DOWNLOADS_FILE_BYTES: u64 = 128 * 1024;
/// Maximum number of recent downloads retained per profile (`128`).
pub const MAX_DOWNLOADS_ENTRIES: usize = 128;
/// Maximum UTF-8 byte length for a target file path (`1024`).
pub const MAX_DOWNLOAD_PATH_BYTES: usize = 1024;
/// Maximum UTF-8 byte length for a sanitized filename (`240`).
pub const MAX_DOWNLOAD_FILENAME_BYTES: usize = 240;
pub const DOWNLOADS_FILE_NAME: &str = "kitbw_downloads_v1.dat";
pub const DOWNLOADS_TMP_FILE_NAME: &str = "kitbw_downloads_v1.dat.tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStatus {
    /// Waiting for user Save As / collision confirmation before transfer continues or finalizes.
    PromptingSaveAs,
    /// Transfer is actively receiving bytes through WebView2's download pipeline.
    InProgress,
    /// Transfer is paused by the user and may be resumed if `can_resume` is true.
    Paused,
    /// Transfer completed and the destination file was written.
    Completed,
    /// Transfer was explicitly canceled by the user.
    Canceled,
    /// Transfer was interrupted by network/file error, policy, or controller/window teardown.
    Interrupted,
}

impl DownloadStatus {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::PromptingSaveAs => "PROMPTING",
            Self::InProgress => "IN_PROGRESS",
            Self::Paused => "PAUSED",
            Self::Completed => "COMPLETED",
            Self::Canceled => "CANCELED",
            Self::Interrupted => "INTERRUPTED",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "PROMPTING" => Some(Self::PromptingSaveAs),
            "IN_PROGRESS" => Some(Self::InProgress),
            "PAUSED" => Some(Self::Paused),
            "COMPLETED" => Some(Self::Completed),
            "CANCELED" => Some(Self::Canceled),
            "INTERRUPTED" => Some(Self::Interrupted),
            _ => None,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::PromptingSaveAs | Self::InProgress | Self::Paused
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEntry {
    /// Monotonic runtime download identifier (`0` for entries loaded from disk across restarts).
    pub download_id: u64,
    pub file_name: String,
    pub target_path: String,
    /// Privacy-safe 64-bit FNV-1a hex fingerprint of the source URL (so raw download URLs with tokens/queries do not need to be persisted).
    pub url_fingerprint: String,
    pub status: DownloadStatus,
    pub bytes_received: u64,
    /// Total expected bytes (`None` when the server did not provide `Content-Length` or WebView2 reported `<= 0`).
    pub total_bytes: Option<u64>,
    pub interrupt_reason: String,
    pub started_unix_ms: u64,
    pub can_resume: bool,
}

impl DownloadEntry {
    /// Checks whether a completed download's target file still exists on disk as a regular file.
    pub fn completed_file_exists_on_disk(&self) -> bool {
        if self.status != DownloadStatus::Completed || self.target_path.trim().is_empty() {
            return false;
        }
        Path::new(&self.target_path).is_file()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadsLoadOutcome {
    NoDownloadsFile,
    EmptyDownloads,
    Loaded {
        entries: Vec<DownloadEntry>,
        skipped_invalid_entries: usize,
    },
    InvalidOrIncompatible {
        reason: String,
    },
}

pub fn downloads_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(DOWNLOADS_FILE_NAME)
}

pub fn downloads_tmp_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(DOWNLOADS_TMP_FILE_NAME)
}

/// Resolves the default download directory (`<override>` if specified, otherwise the user's Windows `Downloads` folder
/// `%USERPROFILE%\Downloads`, falling back to `<profile_dir>\Downloads` if `%USERPROFILE%` is unavailable).
pub fn resolve_default_downloads_dir(override_dir: Option<&Path>, profile_dir: &Path) -> PathBuf {
    if let Some(ov) = override_dir
        && !ov.as_os_str().is_empty()
    {
        return ov.to_path_buf();
    }
    if let Some(user_profile) = std::env::var_os("USERPROFILE")
        && !user_profile.is_empty()
    {
        let candidate = PathBuf::from(user_profile).join("Downloads");
        if candidate.is_absolute() {
            return candidate;
        }
    }
    profile_dir.join("Downloads")
}

/// Sanitizes an untrusted or suggested filename into a safe Windows base filename.
/// - Strips any directory components (`/` or `\`).
/// - Replaces Windows-forbidden filename characters (`< > : " / \ | ? *` and control chars) with `_`.
/// - Trims trailing dots and spaces (forbidden on Windows).
/// - Rejects or prefixes Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`, `LPT1`..`LPT9`).
/// - Falls back to `"download.bin"` if the resulting name is empty.
pub fn sanitize_download_filename(raw_suggested: &str) -> String {
    let trimmed = raw_suggested.trim();
    // Extract final path segment after any '/' or '\'
    let base_segment = trimmed
        .rsplit(['/', '\\'])
        .find(|seg| !seg.trim().is_empty())
        .unwrap_or(trimmed);

    let mut cleaned = String::with_capacity(base_segment.len().min(MAX_DOWNLOAD_FILENAME_BYTES));
    for ch in base_segment.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }

    // Windows filenames cannot end with spaces or periods, nor be composed solely of dots/underscores/spaces
    let stripped = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches(' ');
    let candidate = if stripped.is_empty() || stripped.chars().all(|c| c == '.' || c == '_') {
        "download.bin".to_string()
    } else {
        stripped.to_string()
    };

    // Check Windows reserved device names (case-insensitive, with or without extension)
    let stem = candidate.split('.').next().unwrap_or(&candidate).trim();
    let is_reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );

    let mut safe_name = if is_reserved {
        format!("_{candidate}")
    } else {
        candidate
    };

    if safe_name.len() > MAX_DOWNLOAD_FILENAME_BYTES {
        // Preserve extension if short
        let (stem_part, ext_part) = match safe_name.rfind('.') {
            Some(dot_idx) if safe_name.len() - dot_idx <= 16 => {
                (&safe_name[..dot_idx], &safe_name[dot_idx..])
            }
            _ => (safe_name.as_str(), ""),
        };
        let max_stem = MAX_DOWNLOAD_FILENAME_BYTES.saturating_sub(ext_part.len());
        let mut end = max_stem.min(stem_part.len());
        while end > 0 && !stem_part.is_char_boundary(end) {
            end -= 1;
        }
        safe_name = format!("{}{}", &stem_part[..end], ext_part);
    }

    if safe_name.is_empty() {
        "download.bin".to_string()
    } else {
        safe_name
    }
}

/// Extracts a suggested filename from WebView2's default `ResultFilePath` or from the download URI,
/// then sanitizes it for Windows.
pub fn derive_suggested_filename(webview_result_path: &str, uri: &str) -> String {
    let from_result = Path::new(webview_result_path.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if !from_result.trim().is_empty() {
        return sanitize_download_filename(from_result);
    }
    let path_without_query = uri.split(['?', '#']).next().unwrap_or(uri);
    let seg = path_without_query
        .rsplit('/')
        .next()
        .unwrap_or("download.bin");
    sanitize_download_filename(seg)
}

/// Computes a non-colliding sibling filename inside `dir` when `file_name` already exists:
/// e.g. `report.txt` -> `report (1).txt` -> `report (2).txt`.
pub fn next_non_colliding_path(dir: &Path, file_name: &str) -> PathBuf {
    let clean_name = sanitize_download_filename(file_name);
    let initial = dir.join(&clean_name);
    if !initial.exists() {
        return initial;
    }
    let (stem, ext) = match clean_name.rfind('.') {
        Some(idx) if idx > 0 => (&clean_name[..idx], &clean_name[idx..]),
        _ => (clean_name.as_str(), ""),
    };
    for n in 1..=9999u32 {
        let candidate_name = format!("{stem} ({n}){ext}");
        let candidate_path = dir.join(candidate_name);
        if !candidate_path.exists() {
            return candidate_path;
        }
    }
    dir.join(format!("{stem}_{}{ext}", std::process::id()))
}

/// Validates that a destination directory can be created/accessed and is writable,
/// and validates the target file path for Save As.
/// Returns `Ok((resolved_full_path, sanitized_file_name, file_already_exists))` or `Err(user_message)`.
pub fn validate_save_as_destination(
    raw_dir_or_full_path: &str,
    default_dir: &Path,
) -> Result<(PathBuf, String, bool), String> {
    let trimmed = raw_dir_or_full_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Destination path cannot be empty.".to_string());
    }
    if trimmed.len() > MAX_DOWNLOAD_PATH_BYTES {
        return Err(format!(
            "Destination path exceeds maximum length ({} > {MAX_DOWNLOAD_PATH_BYTES} bytes).",
            trimmed.len()
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Destination path contains invalid control characters.".to_string());
    }

    let input_path = Path::new(trimmed);
    let (parent_dir, raw_file_name) = if input_path.is_absolute() {
        let Some(fname) = input_path.file_name().and_then(|s| s.to_str()) else {
            return Err("Destination path must include a valid filename.".to_string());
        };
        let parent = input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| "Destination path is missing a parent directory.".to_string())?;
        (parent.to_path_buf(), fname.to_string())
    } else {
        // Relative filename or relative subpath under `default_dir`
        if trimmed.contains(['/', '\\']) {
            let joined = default_dir.join(input_path);
            let Some(fname) = joined.file_name().and_then(|s| s.to_str()) else {
                return Err("Destination path must include a valid filename.".to_string());
            };
            let parent = joined.parent().unwrap_or(default_dir).to_path_buf();
            (parent, fname.to_string())
        } else {
            (default_dir.to_path_buf(), trimmed.to_string())
        }
    };

    // Reject explicitly invalid characters in the user-supplied filename instead of silently mutating a Save As prompt into an unexpected name
    let raw_trimmed_name = raw_file_name.trim();
    if raw_trimmed_name.is_empty()
        || raw_trimmed_name.ends_with(['.', ' '])
        || raw_trimmed_name
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
    {
        return Err(format!(
            "Invalid filename '{raw_trimmed_name}'. Filenames cannot contain < > : \" / \\ | ? * or end with a dot or space."
        ));
    }

    let safe_file_name = sanitize_download_filename(raw_trimmed_name);
    if safe_file_name != raw_trimmed_name {
        return Err(format!(
            "Invalid or reserved Windows filename '{raw_trimmed_name}'. Choose a valid filename such as '{safe_file_name}'."
        ));
    }

    // Verify parent directory exists (or can be created) and is a writable directory
    if let Ok(meta) = fs::metadata(&parent_dir) {
        if !meta.is_dir() {
            return Err(format!(
                "Destination directory '{}' is not a valid folder (it exists as a file).",
                parent_dir.display()
            ));
        }
    } else if let Err(err) = fs::create_dir_all(&parent_dir) {
        return Err(format!(
            "Destination directory '{}' is unavailable and could not be created: {err}",
            parent_dir.display()
        ));
    }

    // Probe write access in the parent directory
    let probe_path = parent_dir.join(format!(
        ".kitbw_dl_probe_{}_{}",
        std::process::id(),
        fnv1a_64(safe_file_name.as_bytes()) & 0xFFFF
    ));
    match OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe_path)
    {
        Ok(mut f) => {
            if let Err(err) = f.write_all(b"ok") {
                drop(f);
                let _ = fs::remove_file(&probe_path);
                return Err(format!(
                    "Destination directory '{}' is not writable: {err}",
                    parent_dir.display()
                ));
            }
            drop(f);
            let _ = fs::remove_file(&probe_path);
        }
        Err(err) => {
            return Err(format!(
                "Destination directory '{}' is not writable: {err}",
                parent_dir.display()
            ));
        }
    }

    let full_target = parent_dir.join(&safe_file_name);
    if let Ok(meta) = fs::metadata(&full_target) {
        if meta.is_dir() {
            return Err(format!(
                "Cannot save to '{}': a folder with that name already exists.",
                full_target.display()
            ));
        }
        return Ok((full_target, safe_file_name, true));
    }

    Ok((full_target, safe_file_name, false))
}

/// Reveals `target_path` in Windows File Explorer (`explorer.exe /select,"<path>"`) WITHOUT opening or executing the file.
/// Returns `Ok(())` if the file exists and `explorer.exe` was spawned, or `Err` if the file no longer exists on disk.
pub fn show_completed_file_in_folder(
    target_path: &Path,
    dry_run_no_spawn: bool,
) -> Result<(), String> {
    let meta = fs::metadata(target_path)
        .map_err(|_| format!("File '{}' no longer exists on disk.", target_path.display()))?;
    if !meta.is_file() {
        return Err(format!(
            "Path '{}' is not a regular file.",
            target_path.display()
        ));
    }
    if dry_run_no_spawn {
        return Ok(());
    }
    let select_arg = format!("/select,{}", target_path.display());
    Command::new("explorer.exe")
        .arg(select_arg)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch Windows Explorer: {e}"))
}

pub fn format_bytes_human(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MIB {
        format!("{:.1} KiB", (bytes as f64) / KIB)
    } else {
        format!("{:.2} MiB", (bytes as f64) / MIB)
    }
}

pub fn format_download_progress_label(entry: &DownloadEntry) -> String {
    let recv_str = format_bytes_human(entry.bytes_received);
    let progress_part = match entry.total_bytes {
        Some(total) if total > 0 => {
            let pct = ((entry.bytes_received as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
            format!("{recv_str} / {} ({pct:.0}%)", format_bytes_human(total))
        }
        _ => recv_str,
    };
    match entry.status {
        DownloadStatus::PromptingSaveAs => format!("Choose destination · {progress_part}"),
        DownloadStatus::InProgress => format!("Downloading · {progress_part}"),
        DownloadStatus::Paused => {
            if entry.can_resume {
                format!("Paused · {progress_part}")
            } else {
                format!("Paused (Cannot resume) · {progress_part}")
            }
        }
        DownloadStatus::Completed => {
            if entry.completed_file_exists_on_disk() {
                format!("Completed · {progress_part}")
            } else {
                format!("Completed (File moved or removed) · {progress_part}")
            }
        }
        DownloadStatus::Canceled => format!("Canceled · {progress_part}"),
        DownloadStatus::Interrupted => {
            if entry.interrupt_reason.is_empty() || entry.interrupt_reason == "NONE" {
                format!("Interrupted · {progress_part}")
            } else {
                format!("Interrupted ({}) · {progress_part}", entry.interrupt_reason)
            }
        }
    }
}

fn sanitize_single_line_field(raw: &str, max_bytes: usize) -> String {
    let filtered: String = raw
        .chars()
        .map(|c| if c.is_control() || c == '\t' { ' ' } else { c })
        .collect();
    let trimmed = filtered.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_string()
}

pub fn serialize_downloads(entries: &[DownloadEntry]) -> String {
    // Only persist terminal or materialized entries; any still-active entry at shutdown is serialized as INTERRUPTED (USER_SHUTDOWN).
    let capped_len = entries.len().min(MAX_DOWNLOADS_ENTRIES);
    let mut body = String::with_capacity(128 + capped_len * 180);
    body.push_str(&format!("{DOWNLOADS_MAGIC}\t{DOWNLOADS_FORMAT_VERSION}\n"));
    body.push_str(&format!("META\t{capped_len}\n"));
    for entry in entries.iter().take(capped_len) {
        let (persisted_status, persisted_reason) = if entry.status.is_active() {
            (
                DownloadStatus::Interrupted,
                if entry.interrupt_reason.is_empty() || entry.interrupt_reason == "NONE" {
                    "USER_SHUTDOWN"
                } else {
                    entry.interrupt_reason.as_str()
                },
            )
        } else {
            (
                entry.status,
                if entry.interrupt_reason.is_empty() {
                    "NONE"
                } else {
                    entry.interrupt_reason.as_str()
                },
            )
        };
        let total_i64: i64 = entry
            .total_bytes
            .and_then(|v| i64::try_from(v).ok())
            .unwrap_or(-1);
        let safe_name = sanitize_single_line_field(&entry.file_name, MAX_DOWNLOAD_FILENAME_BYTES);
        let safe_path = sanitize_single_line_field(&entry.target_path, MAX_DOWNLOAD_PATH_BYTES);
        let safe_fp = sanitize_single_line_field(&entry.url_fingerprint, 32);
        let safe_reason = sanitize_single_line_field(persisted_reason, MAX_HISTORY_TITLE_BYTES);
        body.push_str(&format!(
            "DL\t{}\t{}\t{}\t{total_i64}\t{safe_fp}\t{safe_name}\t{safe_path}\t{safe_reason}\n",
            entry.started_unix_ms,
            persisted_status.as_tag(),
            entry.bytes_received,
        ));
    }
    let checksum = fnv1a_64(body.as_bytes());
    body.push_str(&format!("END\t{checksum:016X}\n"));
    body
}

pub fn save_downloads_atomic(profile_dir: &Path, entries: &[DownloadEntry]) -> Result<(), String> {
    let final_path = downloads_file_path(profile_dir);
    let tmp_path = downloads_tmp_file_path(profile_dir);

    if entries.len() > MAX_DOWNLOADS_ENTRIES {
        return Err(format!(
            "Downloads entry count ({}) exceeds maximum capacity ({MAX_DOWNLOADS_ENTRIES}).",
            entries.len()
        ));
    }

    let serialized = serialize_downloads(entries);
    if serialized.len() as u64 > MAX_DOWNLOADS_FILE_BYTES {
        return Err(format!(
            "Serialized downloads size ({} bytes) exceeds maximum allowed ({MAX_DOWNLOADS_FILE_BYTES} bytes).",
            serialized.len()
        ));
    }

    let write_res = (|| -> Result<(), String> {
        let mut tmp_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| {
                format!(
                    "Unable to save downloads list: failed to open temporary file '{}': {e}",
                    tmp_path.display()
                )
            })?;
        tmp_file.write_all(serialized.as_bytes()).map_err(|e| {
            format!("Unable to save downloads list: failed to write temporary file: {e}")
        })?;
        tmp_file.sync_all().map_err(|e| {
            format!("Unable to save downloads list: failed to flush temporary file: {e}")
        })?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = atomic_replace_file(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

fn atomic_replace_file(src_tmp: &Path, dst_final: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let mut src_wide: Vec<u16> = src_tmp.as_os_str().encode_wide().collect();
    src_wide.push(0);
    let mut dst_wide: Vec<u16> = dst_final.as_os_str().encode_wide().collect();
    dst_wide.push(0);

    unsafe {
        MoveFileExW(
            PCWSTR(src_wide.as_ptr()),
            PCWSTR(dst_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|e| {
            format!(
                "Unable to save downloads list: atomic file replacement failed ('{}' -> '{}'): {e}",
                src_tmp.display(),
                dst_final.display()
            )
        })
    }
}

pub fn load_downloads(profile_dir: &Path) -> DownloadsLoadOutcome {
    let tmp_path = downloads_tmp_file_path(profile_dir);
    if tmp_path.is_file() {
        let _ = fs::remove_file(&tmp_path);
    }

    let final_path = downloads_file_path(profile_dir);
    let meta = match fs::metadata(&final_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return DownloadsLoadOutcome::NoDownloadsFile;
        }
        Err(err) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: format!("metadata_error: {err}"),
            };
        }
    };

    if !meta.is_file() {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "downloads_path_not_a_regular_file".to_string(),
        };
    }

    if meta.len() > MAX_DOWNLOADS_FILE_BYTES {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_downloads_file ({} bytes > {MAX_DOWNLOADS_FILE_BYTES} max)",
                meta.len()
            ),
        };
    }

    let mut file = match File::open(&final_path) {
        Ok(f) => f,
        Err(err) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: format!("open_error: {err}"),
            };
        }
    };

    let mut raw_bytes = Vec::with_capacity(meta.len() as usize);
    if let Err(err) = file.read_to_end(&mut raw_bytes) {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!("read_error: {err}"),
        };
    }

    let content = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_utf8_encoding".to_string(),
            };
        }
    };

    parse_downloads_str(&content)
}

pub fn parse_downloads_str(content: &str) -> DownloadsLoadOutcome {
    if content.len() as u64 > MAX_DOWNLOADS_FILE_BYTES {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_downloads_payload ({} bytes > {MAX_DOWNLOADS_FILE_BYTES} max)",
                content.len()
            ),
        };
    }

    let Some(end_pos) = content.rfind("END\t") else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "missing_end_checksum_record".to_string(),
        };
    };

    let body_part = &content[..end_pos];
    let end_line = content[end_pos..].trim();
    let Some(hex_checksum) = end_line.strip_prefix("END\t") else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_end_record".to_string(),
        };
    };

    let expected_sum = match u64::from_str_radix(hex_checksum.trim(), 16) {
        Ok(v) => v,
        Err(_) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_checksum_hex".to_string(),
            };
        }
    };

    let actual_sum = fnv1a_64(body_part.as_bytes());
    if actual_sum != expected_sum {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "checksum_mismatch (expected {expected_sum:016X}, actual {actual_sum:016X})"
            ),
        };
    }

    let mut lines = body_part.lines();
    let Some(header_line) = lines.next() else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "empty_downloads_file".to_string(),
        };
    };

    let Some((magic, ver_str)) = header_line.split_once('\t') else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_magic_header".to_string(),
        };
    };

    if magic != DOWNLOADS_MAGIC {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!("unrecognized_magic_header '{magic}'"),
        };
    }

    let version = match ver_str.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: format!("invalid_version_number '{ver_str}'"),
            };
        }
    };

    if version != DOWNLOADS_FORMAT_VERSION {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "incompatible_downloads_version (found v{version}, supported v{DOWNLOADS_FORMAT_VERSION})"
            ),
        };
    }

    let Some(meta_line) = lines.next() else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "missing_meta_record".to_string(),
        };
    };

    let mut meta_parts = meta_line.split('\t');
    if meta_parts.next() != Some("META") {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_meta_tag".to_string(),
        };
    }
    let Some(declared_count_s) = meta_parts.next() else {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: "missing_downloads_count".to_string(),
        };
    };
    let declared_count = match declared_count_s.trim().parse::<usize>() {
        Ok(c) => c,
        Err(_) => {
            return DownloadsLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_declared_downloads_count".to_string(),
            };
        }
    };

    if declared_count > MAX_DOWNLOADS_ENTRIES {
        return DownloadsLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "declared_downloads_count_exceeds_bound ({declared_count} > {MAX_DOWNLOADS_ENTRIES})"
            ),
        };
    }

    let mut entries: Vec<DownloadEntry> = Vec::with_capacity(declared_count);
    let mut skipped_invalid = 0usize;

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if entries.len() >= MAX_DOWNLOADS_ENTRIES {
            skipped_invalid += 1;
            continue;
        }
        let mut parts = line.splitn(9, '\t');
        let (
            Some(tag),
            Some(ts_s),
            Some(status_s),
            Some(recv_s),
            Some(total_s),
            Some(fp_s),
            Some(name_s),
            Some(path_s),
            Some(reason_s),
        ) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        )
        else {
            skipped_invalid += 1;
            continue;
        };
        if tag != "DL" {
            skipped_invalid += 1;
            continue;
        }
        let (Ok(started_unix_ms), Some(raw_status), Ok(bytes_received), Ok(total_i64)) = (
            ts_s.trim().parse::<u64>(),
            DownloadStatus::from_tag(status_s),
            recv_s.trim().parse::<u64>(),
            total_s.trim().parse::<i64>(),
        ) else {
            skipped_invalid += 1;
            continue;
        };
        if name_s.trim().is_empty()
            || name_s.len() > MAX_DOWNLOAD_FILENAME_BYTES
            || path_s.len() > MAX_DOWNLOAD_PATH_BYTES
        {
            skipped_invalid += 1;
            continue;
        }
        // Any entry persisted on disk from a previous process run cannot still be InProgress
        let status = if raw_status.is_active() {
            DownloadStatus::Interrupted
        } else {
            raw_status
        };
        let total_bytes = if total_i64 >= 0 {
            Some(total_i64 as u64)
        } else {
            None
        };
        entries.push(DownloadEntry {
            download_id: 0,
            file_name: sanitize_download_filename(name_s),
            target_path: path_s.trim().to_string(),
            url_fingerprint: fp_s.trim().to_string(),
            status,
            bytes_received,
            total_bytes,
            interrupt_reason: reason_s.trim().to_string(),
            started_unix_ms,
            can_resume: false,
        });
    }

    if entries.is_empty() {
        return DownloadsLoadOutcome::EmptyDownloads;
    }

    DownloadsLoadOutcome::Loaded {
        entries,
        skipped_invalid_entries: skipped_invalid,
    }
}

/// On-demand, profile-scoped downloads store.
/// Starts unloaded (`loaded: false`) with zero heap allocations and zero disk I/O on blank window startup
/// until a download starts or the user opens the native Downloads panel (`Ctrl+J` / `↓ Downloads`).
#[derive(Debug, Clone)]
pub struct DownloadStore {
    loaded: bool,
    dirty: bool,
    entries: Vec<DownloadEntry>,
    last_load_error: Option<String>,
}

impl DownloadStore {
    pub fn new_unloaded() -> Self {
        Self {
            loaded: false,
            dirty: false,
            entries: Vec::new(),
            last_load_error: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn entries(&self) -> &[DownloadEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn active_count(&self) -> usize {
        self.entries.iter().filter(|e| e.status.is_active()).count()
    }

    pub fn approx_heap_bytes(&self) -> usize {
        self.entries
            .iter()
            .map(|e| {
                std::mem::size_of::<DownloadEntry>()
                    + e.file_name.capacity()
                    + e.target_path.capacity()
                    + e.url_fingerprint.capacity()
                    + e.interrupt_reason.capacity()
            })
            .sum::<usize>()
            + self.last_load_error.as_ref().map_or(0, |s| s.capacity())
    }

    pub fn ensure_loaded(&mut self, profile_dir: &Path) -> Option<DownloadsLoadOutcome> {
        if self.loaded {
            return None;
        }
        self.loaded = true;
        self.dirty = false;
        let outcome = load_downloads(profile_dir);
        match &outcome {
            DownloadsLoadOutcome::NoDownloadsFile | DownloadsLoadOutcome::EmptyDownloads => {
                self.entries.clear();
                self.last_load_error = None;
            }
            DownloadsLoadOutcome::Loaded { entries, .. } => {
                self.entries.clone_from(entries);
                self.last_load_error = None;
            }
            DownloadsLoadOutcome::InvalidOrIncompatible { reason } => {
                self.entries.clear();
                self.last_load_error = Some(reason.clone());
            }
        }
        Some(outcome)
    }

    pub fn find_index_by_download_id(&self, download_id: u64) -> Option<usize> {
        if download_id == 0 {
            return None;
        }
        self.entries
            .iter()
            .position(|e| e.download_id == download_id)
    }

    /// Inserts a new download entry at index `0` (newest-first), enforcing `MAX_DOWNLOADS_ENTRIES`.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_started_in_memory(
        &mut self,
        profile_dir: &Path,
        download_id: u64,
        raw_uri: &str,
        file_name: &str,
        target_path: &str,
        status: DownloadStatus,
        bytes_received: u64,
        total_bytes: Option<u64>,
        started_unix_ms: u64,
    ) -> usize {
        let _ = self.ensure_loaded(profile_dir);
        let safe_url_trim = if raw_uri.len() > MAX_HISTORY_URL_BYTES {
            &raw_uri[..MAX_HISTORY_URL_BYTES]
        } else {
            raw_uri
        };
        let fp = url_diagnostic_fingerprint(safe_url_trim);
        self.entries.insert(
            0,
            DownloadEntry {
                download_id,
                file_name: sanitize_download_filename(file_name),
                target_path: target_path.to_string(),
                url_fingerprint: fp,
                status,
                bytes_received,
                total_bytes,
                interrupt_reason: "NONE".to_string(),
                started_unix_ms,
                can_resume: false,
            },
        );
        if self.entries.len() > MAX_DOWNLOADS_ENTRIES {
            // Prefer evicting the oldest non-active entry so we never drop a live transfer record
            if let Some(old_pos) = self.entries.iter().rposition(|e| !e.status.is_active()) {
                self.entries.remove(old_pos);
            } else {
                self.entries.truncate(MAX_DOWNLOADS_ENTRIES);
            }
        }
        self.dirty = true;
        0
    }

    pub fn update_target_and_status(
        &mut self,
        download_id: u64,
        file_name: &str,
        target_path: &str,
        status: DownloadStatus,
    ) -> bool {
        let Some(idx) = self.find_index_by_download_id(download_id) else {
            return false;
        };
        self.entries[idx].file_name = sanitize_download_filename(file_name);
        self.entries[idx].target_path = target_path.to_string();
        self.entries[idx].status = status;
        self.dirty = true;
        true
    }

    pub fn update_progress(
        &mut self,
        download_id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
    ) -> bool {
        let Some(idx) = self.find_index_by_download_id(download_id) else {
            return false;
        };
        let entry = &mut self.entries[idx];
        let changed = entry.bytes_received != bytes_received
            || (total_bytes.is_some() && entry.total_bytes != total_bytes);
        entry.bytes_received = bytes_received;
        if total_bytes.is_some() {
            entry.total_bytes = total_bytes;
        }
        changed
    }

    pub fn update_state(
        &mut self,
        download_id: u64,
        status: DownloadStatus,
        bytes_received: u64,
        total_bytes: Option<u64>,
        interrupt_reason: &str,
    ) -> bool {
        let Some(idx) = self.find_index_by_download_id(download_id) else {
            return false;
        };
        let entry = &mut self.entries[idx];
        entry.status = status;
        entry.bytes_received = bytes_received;
        if total_bytes.is_some() {
            entry.total_bytes = total_bytes;
        }
        entry.interrupt_reason = if interrupt_reason.trim().is_empty() {
            "NONE".to_string()
        } else {
            interrupt_reason.trim().to_string()
        };
        self.dirty = true;
        true
    }

    pub fn update_download_can_resume(&mut self, download_id: u64, can_resume: bool) -> bool {
        let Some(idx) = self.find_index_by_download_id(download_id) else {
            return false;
        };
        let entry = &mut self.entries[idx];
        if entry.can_resume == can_resume {
            return false;
        }
        entry.can_resume = can_resume;
        true
    }

    pub fn flush_if_dirty(&mut self, profile_dir: &Path) -> Result<bool, String> {
        if !self.loaded || !self.dirty {
            return Ok(false);
        }
        save_downloads_atomic(profile_dir, &self.entries)?;
        self.dirty = false;
        Ok(true)
    }

    /// Removes the entry at `index` from the recent downloads list and persists atomically.
    /// IMPORTANT: Removing a list entry NEVER deletes the downloaded file on disk.
    /// Rolls back in-memory state if the atomic disk write fails.
    pub fn remove_at_and_save(
        &mut self,
        profile_dir: &Path,
        index: usize,
    ) -> Result<DownloadEntry, String> {
        let _ = self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Selected download entry no longer exists.".to_string());
        }
        if self.entries[index].status.is_active() {
            return Err("Cancel the active download before removing it from the list.".to_string());
        }
        let previous_entries = self.entries.clone();
        let previous_dirty = self.dirty;
        let removed = self.entries.remove(index);
        if let Err(err) = save_downloads_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            self.dirty = previous_dirty;
            return Err(err);
        }
        self.dirty = false;
        Ok(removed)
    }

    /// Clears all non-active (completed, canceled, interrupted) download entries and persists atomically,
    /// leaving all downloaded files on disk untouched.
    pub fn clear_finished_and_save(&mut self, profile_dir: &Path) -> Result<usize, String> {
        let _ = self.ensure_loaded(profile_dir);
        let before = self.entries.len();
        let previous_entries = self.entries.clone();
        let previous_dirty = self.dirty;
        self.entries.retain(|e| e.status.is_active());
        let cleared = before.saturating_sub(self.entries.len());
        if cleared == 0 {
            return Ok(0);
        }
        if let Err(err) = save_downloads_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            self.dirty = previous_dirty;
            return Err(err);
        }
        self.dirty = false;
        Ok(cleared)
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filename_sanitization_collision_and_destination_validation() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_unit_downloads_path_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        // 1. Filename sanitization handles forbidden Windows characters, paths, trailing dots, and reserved names
        assert_eq!(
            sanitize_download_filename("C:\\fakepath\\report:2026*final?.txt"),
            "report_2026_final_.txt"
        );
        assert_eq!(sanitize_download_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_download_filename("   ...   "), "download.bin");
        assert_eq!(
            sanitize_download_filename("Türkçe_日本語_アーカイブ.zip"),
            "Türkçe_日本語_アーカイブ.zip"
        );

        // 2. Collision handling generates (1), (2) without overwriting existing files
        let file1 = tmp_dir.join("payload.bin");
        fs::write(&file1, b"first_payload").expect("write file1");
        let next1 = next_non_colliding_path(&tmp_dir, "payload.bin");
        assert_eq!(
            next1.file_name().and_then(|s| s.to_str()),
            Some("payload (1).bin")
        );

        // 3. Save As validation detects collisions and rejects invalid filenames or unavailable destinations
        let (resolved_path, resolved_name, exists) =
            validate_save_as_destination("payload.bin", &tmp_dir).expect("validate existing");
        assert_eq!(resolved_path, file1);
        assert_eq!(resolved_name, "payload.bin");
        assert!(exists);

        assert!(validate_save_as_destination("bad<name>.txt", &tmp_dir).is_err());
        assert!(validate_save_as_destination("CON.txt", &tmp_dir).is_err());

        // Block a parent directory path with a regular file -> unavailable destination error
        let blocked_dir_path = file1.join("subfile.txt");
        assert!(
            validate_save_as_destination(&blocked_dir_path.to_string_lossy(), &tmp_dir).is_err()
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_downloads_store_persistence_cap_remove_leaves_file_intact_and_failed_write_rollback() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_unit_downloads_store_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let downloaded_file = tmp_dir.join("kept_on_disk.txt");
        fs::write(&downloaded_file, b"important user download content")
            .expect("write downloaded file");

        let mut store = DownloadStore::new_unloaded();
        assert!(!store.is_loaded());

        store.insert_started_in_memory(
            &tmp_dir,
            1,
            "http://127.0.0.1:18923/download/kept_on_disk.txt?secret_token=abc",
            "kept_on_disk.txt",
            &downloaded_file.to_string_lossy(),
            DownloadStatus::InProgress,
            512,
            Some(1024),
            1_700_000_001_000,
        );
        assert!(store.is_loaded());
        assert_eq!(store.active_count(), 1);

        store.update_state(1, DownloadStatus::Completed, 1024, Some(1024), "NONE");
        assert_eq!(store.active_count(), 0);
        assert!(store.entries()[0].completed_file_exists_on_disk());
        assert!(store.flush_if_dirty(&tmp_dir).expect("flush downloads"));

        // Verify persisted file does not contain the raw URL or secret_token
        let raw_dat = fs::read_to_string(downloads_file_path(&tmp_dir)).expect("read dat");
        assert!(!raw_dat.contains("secret_token=abc"));

        // Reload in a fresh store (simulating restart)
        let mut reloaded = DownloadStore::new_unloaded();
        let outcome = reloaded.ensure_loaded(&tmp_dir).expect("load from disk");
        assert!(matches!(outcome, DownloadsLoadOutcome::Loaded { .. }));
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded.entries()[0].file_name, "kept_on_disk.txt");
        assert_eq!(reloaded.entries()[0].status, DownloadStatus::Completed);
        assert!(reloaded.entries()[0].completed_file_exists_on_disk());

        // Simulate failed write by blocking .tmp with a directory and verify rollback + byte-for-byte preservation
        let valid_bytes_before = fs::read(downloads_file_path(&tmp_dir)).expect("read valid bytes");
        let tmp_block = downloads_tmp_file_path(&tmp_dir);
        fs::create_dir_all(&tmp_block).expect("block .tmp with dir");
        assert!(reloaded.remove_at_and_save(&tmp_dir, 0).is_err());
        assert_eq!(reloaded.len(), 1);
        fs::remove_dir_all(&tmp_block).expect("unblock .tmp");
        let valid_bytes_after =
            fs::read(downloads_file_path(&tmp_dir)).expect("read valid bytes after failed write");
        assert_eq!(valid_bytes_before, valid_bytes_after);

        // Now remove the list entry and verify the downloaded file on disk remains intact!
        let removed = reloaded
            .remove_at_and_save(&tmp_dir, 0)
            .expect("remove entry from list");
        assert_eq!(removed.file_name, "kept_on_disk.txt");
        assert_eq!(reloaded.len(), 0);
        assert!(downloaded_file.is_file());
        assert_eq!(
            fs::read(&downloaded_file).expect("read kept file"),
            b"important user download content"
        );

        // Verify 128-entry cap enforcement
        for i in 1..=140u64 {
            reloaded.insert_started_in_memory(
                &tmp_dir,
                i + 10,
                &format!("https://example.com/file_{i}.bin"),
                &format!("file_{i}.bin"),
                &tmp_dir.join(format!("file_{i}.bin")).to_string_lossy(),
                DownloadStatus::Completed,
                100,
                Some(100),
                1_700_000_000_000 + i,
            );
        }
        assert_eq!(reloaded.len(), MAX_DOWNLOADS_ENTRIES);
        assert_eq!(reloaded.entries()[0].file_name, "file_140.bin");

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_paused_download_and_can_resume() {
        let mut store = DownloadStore::new_unloaded();
        let tmp_dir = std::env::temp_dir().join("kitbw_test_paused_dl");
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        store.insert_started_in_memory(
            &tmp_dir,
            77,
            "https://example.com/archive.zip",
            "archive.zip",
            &tmp_dir.join("archive.zip").to_string_lossy(),
            DownloadStatus::InProgress,
            512,
            Some(1024),
            1_700_000_000_000,
        );
        assert!(store.update_download_can_resume(77, true));
        assert!(store.update_state(77, DownloadStatus::Paused, 512, Some(1024), ""));
        assert!(store.entries()[0].status.is_active());
        assert!(store.entries()[0].can_resume);
        assert!(format_download_progress_label(&store.entries()[0]).starts_with("Paused · "));

        // Shutdown serialization turns active/paused downloads into INTERRUPTED
        let serialized = serialize_downloads(store.entries());
        assert!(serialized.contains("\tINTERRUPTED\t"));
        assert!(serialized.contains("USER_SHUTDOWN"));

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
