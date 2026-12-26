use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

use crate::bookmarks::sanitize_bookmark_title;
use crate::session::is_valid_restorable_http_url;
use crate::tabs::{MAX_HISTORY_TITLE_BYTES, MAX_HISTORY_URL_BYTES};

/// Magic header and schema version for the profile-scoped persistent browsing history file.
pub const BROWSING_HISTORY_MAGIC: &str = "KITBW_BROWSING_HISTORY";
pub const BROWSING_HISTORY_FORMAT_VERSION: u32 = 1;
/// Maximum accepted browsing history file size on disk (`256 KiB`).
pub const MAX_BROWSING_HISTORY_FILE_BYTES: u64 = 256 * 1024;
/// Maximum number of deduplicated browsing history entries retained per profile (`512`).
pub const MAX_BROWSING_HISTORY_ENTRIES: usize = 512;
pub const BROWSING_HISTORY_FILE_NAME: &str = "kitbw_history_v1.dat";
pub const BROWSING_HISTORY_TMP_FILE_NAME: &str = "kitbw_history_v1.dat.tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowsingHistoryEntry {
    pub url: String,
    pub title: String,
    pub last_visited_unix_ms: u64,
    pub visit_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowsingHistoryLoadOutcome {
    NoHistoryFile,
    EmptyHistory,
    Loaded {
        entries: Vec<BrowsingHistoryEntry>,
        skipped_invalid_entries: usize,
    },
    InvalidOrIncompatible {
        reason: String,
    },
}

pub fn browsing_history_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(BROWSING_HISTORY_FILE_NAME)
}

pub fn browsing_history_tmp_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(BROWSING_HISTORY_TMP_FILE_NAME)
}

pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1_700_000_000_000)
}

/// Returns `true` if the URL authority contains embedded `user` or `user:password@host` credentials.
pub fn url_contains_embedded_credentials(url: &str) -> bool {
    let trimmed = url.trim();
    let Some((_, rest)) = trimmed.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// Validates and preserves the exact HTTP(S) URL identity (scheme, host, port, path, query, fragment)
/// for persistent browsing history recording.
/// - Rejects empty strings, `about:*`, non-HTTP(S) schemes, control characters, and URLs exceeding
///   `MAX_HISTORY_URL_BYTES` without truncating them into a different destination.
/// - Rejects URLs containing embedded credentials (`user:pass@host` or `user@host`).
pub fn validate_browsing_history_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("History URL cannot be empty.".to_string());
    }
    if trimmed.len() > MAX_HISTORY_URL_BYTES {
        return Err(format!(
            "History URL exceeds maximum length ({} > {MAX_HISTORY_URL_BYTES} bytes).",
            trimmed.len()
        ));
    }
    if !is_valid_restorable_http_url(trimmed) {
        return Err(
            "Invalid browsing history URL. Only valid top-level HTTP and HTTPS addresses are recorded."
                .to_string(),
        );
    }
    if url_contains_embedded_credentials(trimmed) {
        return Err("Rejected URL containing embedded credentials in authority.".to_string());
    }
    Ok(trimmed.to_string())
}

/// Compares two validated HTTP(S) URLs for exact URL identity while normalizing scheme/host ASCII case
/// when there is no path/query difference. Preserves exact path, query, and fragment identity so
/// distinct pages (`?page=1` vs `?page=2`, `#sec1` vs `#sec2`) remain distinct history rows.
pub fn history_urls_identical(a: &str, b: &str) -> bool {
    let ta = a.trim();
    let tb = b.trim();
    if ta == tb {
        return true;
    }
    let Some((scheme_a, rest_a)) = ta.split_once("://") else {
        return false;
    };
    let Some((scheme_b, rest_b)) = tb.split_once("://") else {
        return false;
    };
    if !scheme_a.eq_ignore_ascii_case(scheme_b) {
        return false;
    }
    fn split_authority_and_tail(rest: &str) -> (&str, &str) {
        if let Some(pos) = rest.find(['/', '?', '#']) {
            (&rest[..pos], &rest[pos..])
        } else {
            (rest, "")
        }
    }
    let (auth_a, tail_a) = split_authority_and_tail(rest_a);
    let (auth_b, tail_b) = split_authority_and_tail(rest_b);
    if !auth_a.eq_ignore_ascii_case(auth_b) {
        return false;
    }
    let norm_tail_a = if tail_a.is_empty() { "/" } else { tail_a };
    let norm_tail_b = if tail_b.is_empty() { "/" } else { tail_b };
    norm_tail_a == norm_tail_b
}

/// Produces a privacy-safe 64-bit FNV-1a hex fingerprint of a URL for diagnostic telemetry logs
/// so ordinary browsing URLs never need to be written into diagnostic output.
pub fn url_diagnostic_fingerprint(url: &str) -> String {
    format!("{:016X}", fnv1a_64(url.trim().as_bytes()))
}

pub fn format_visit_timestamp_utc(unix_ms: u64) -> String {
    if unix_ms == 0 {
        return "Unknown time".to_string();
    }
    let total_secs = unix_ms / 1000;
    let secs_of_day = total_secs % 86_400;
    let days_since_epoch = (total_secs / 86_400) as i64;
    let (year, month, day) = civil_from_days(days_since_epoch);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Howard Hinnant's civil_from_days algorithm (converts days since 1970-01-01 UTC to YYYY-MM-DD).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

pub fn serialize_browsing_history(entries: &[BrowsingHistoryEntry]) -> String {
    let mut body = String::with_capacity(128 + entries.len() * 160);
    body.push_str(&format!(
        "{BROWSING_HISTORY_MAGIC}\t{BROWSING_HISTORY_FORMAT_VERSION}\n"
    ));
    body.push_str(&format!("META\t{}\n", entries.len()));
    for entry in entries {
        body.push_str(&format!(
            "HX\t{}\t{}\t{}\t{}\n",
            entry.last_visited_unix_ms,
            entry.visit_count.max(1),
            entry.url,
            entry.title
        ));
    }
    let checksum = fnv1a_64(body.as_bytes());
    body.push_str(&format!("END\t{checksum:016X}\n"));
    body
}

/// Atomically writes `entries` to `<profile_dir>\kitbw_history_v1.dat` via `kitbw_history_v1.dat.tmp`,
/// flushing to disk before calling `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
/// If any write or replacement step fails, removes `.tmp` and preserves the last valid committed file on disk.
pub fn save_browsing_history_atomic(
    profile_dir: &Path,
    entries: &[BrowsingHistoryEntry],
) -> Result<(), String> {
    let final_path = browsing_history_file_path(profile_dir);
    let tmp_path = browsing_history_tmp_file_path(profile_dir);

    if entries.len() > MAX_BROWSING_HISTORY_ENTRIES {
        return Err(format!(
            "Browsing history count ({}) exceeds maximum capacity ({MAX_BROWSING_HISTORY_ENTRIES}).",
            entries.len()
        ));
    }

    let serialized = serialize_browsing_history(entries);
    if serialized.len() as u64 > MAX_BROWSING_HISTORY_FILE_BYTES {
        return Err(format!(
            "Serialized browsing history size ({} bytes) exceeds maximum allowed ({MAX_BROWSING_HISTORY_FILE_BYTES} bytes).",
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
                    "Unable to save browsing history: failed to open temporary file '{}': {e}",
                    tmp_path.display()
                )
            })?;
        tmp_file.write_all(serialized.as_bytes()).map_err(|e| {
            format!("Unable to save browsing history: failed to write temporary file: {e}")
        })?;
        tmp_file.sync_all().map_err(|e| {
            format!("Unable to save browsing history: failed to flush temporary file: {e}")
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
                "Unable to save browsing history: atomic file replacement failed ('{}' -> '{}'): {e}",
                src_tmp.display(),
                dst_final.display()
            )
        })
    }
}

pub fn load_browsing_history(profile_dir: &Path) -> BrowsingHistoryLoadOutcome {
    let tmp_path = browsing_history_tmp_file_path(profile_dir);
    if tmp_path.is_file() {
        let _ = fs::remove_file(&tmp_path);
    }

    let final_path = browsing_history_file_path(profile_dir);
    let meta = match fs::metadata(&final_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return BrowsingHistoryLoadOutcome::NoHistoryFile;
        }
        Err(err) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: format!("metadata_error: {err}"),
            };
        }
    };

    if !meta.is_file() {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "history_path_not_a_regular_file".to_string(),
        };
    }

    if meta.len() > MAX_BROWSING_HISTORY_FILE_BYTES {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_history_file ({} bytes > {MAX_BROWSING_HISTORY_FILE_BYTES} max)",
                meta.len()
            ),
        };
    }

    let mut file = match File::open(&final_path) {
        Ok(f) => f,
        Err(err) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: format!("open_error: {err}"),
            };
        }
    };

    let mut raw_bytes = Vec::with_capacity(meta.len() as usize);
    if let Err(err) = file.read_to_end(&mut raw_bytes) {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!("read_error: {err}"),
        };
    }

    let content = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_utf8_encoding".to_string(),
            };
        }
    };

    parse_browsing_history_str(&content)
}

pub fn parse_browsing_history_str(content: &str) -> BrowsingHistoryLoadOutcome {
    if content.len() as u64 > MAX_BROWSING_HISTORY_FILE_BYTES {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_history_payload ({} bytes > {MAX_BROWSING_HISTORY_FILE_BYTES} max)",
                content.len()
            ),
        };
    }

    let Some(end_pos) = content.rfind("END\t") else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "missing_end_checksum_record".to_string(),
        };
    };

    let body_part = &content[..end_pos];
    let end_line = content[end_pos..].trim();
    let Some(hex_checksum) = end_line.strip_prefix("END\t") else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_end_record".to_string(),
        };
    };

    let expected_sum = match u64::from_str_radix(hex_checksum.trim(), 16) {
        Ok(v) => v,
        Err(_) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_checksum_hex".to_string(),
            };
        }
    };

    let actual_sum = fnv1a_64(body_part.as_bytes());
    if actual_sum != expected_sum {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "checksum_mismatch (expected {expected_sum:016X}, actual {actual_sum:016X})"
            ),
        };
    }

    let mut lines = body_part.lines();
    let Some(header_line) = lines.next() else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "empty_history_file".to_string(),
        };
    };

    let Some((magic, ver_str)) = header_line.split_once('\t') else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_magic_header".to_string(),
        };
    };

    if magic != BROWSING_HISTORY_MAGIC {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!("unrecognized_magic_header '{magic}'"),
        };
    }

    let version = match ver_str.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: format!("invalid_version_number '{ver_str}'"),
            };
        }
    };

    if version != BROWSING_HISTORY_FORMAT_VERSION {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "incompatible_history_version (found v{version}, supported v{BROWSING_HISTORY_FORMAT_VERSION})"
            ),
        };
    }

    let Some(meta_line) = lines.next() else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "missing_meta_record".to_string(),
        };
    };

    let mut meta_parts = meta_line.split('\t');
    if meta_parts.next() != Some("META") {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_meta_tag".to_string(),
        };
    }
    let Some(declared_count_s) = meta_parts.next() else {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: "missing_history_count".to_string(),
        };
    };
    let declared_count = match declared_count_s.trim().parse::<usize>() {
        Ok(c) => c,
        Err(_) => {
            return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_declared_history_count".to_string(),
            };
        }
    };

    if declared_count > MAX_BROWSING_HISTORY_ENTRIES {
        return BrowsingHistoryLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "declared_history_count_exceeds_bound ({declared_count} > {MAX_BROWSING_HISTORY_ENTRIES})"
            ),
        };
    }

    let mut entries: Vec<BrowsingHistoryEntry> = Vec::with_capacity(declared_count);
    let mut skipped_invalid = 0usize;

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(5, '\t');
        let (Some(tag), Some(ts_s), Some(count_s), Some(url_s), Some(title_s)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            skipped_invalid += 1;
            continue;
        };
        if tag != "HX" {
            skipped_invalid += 1;
            continue;
        }
        let Ok(ts_ms) = ts_s.trim().parse::<u64>() else {
            skipped_invalid += 1;
            continue;
        };
        let Ok(v_count) = count_s.trim().parse::<u32>() else {
            skipped_invalid += 1;
            continue;
        };
        let Ok(clean_url) = validate_browsing_history_url(url_s) else {
            skipped_invalid += 1;
            continue;
        };
        if title_s.len() > MAX_HISTORY_TITLE_BYTES {
            skipped_invalid += 1;
            continue;
        }
        let clean_title = sanitize_bookmark_title(title_s, &clean_url);

        if let Some(existing) = entries
            .iter_mut()
            .find(|e| history_urls_identical(&e.url, &clean_url))
        {
            // Merge any duplicate URL rows in a hand-edited file, keeping the newer timestamp
            if ts_ms >= existing.last_visited_unix_ms {
                existing.last_visited_unix_ms = ts_ms;
                existing.title = clean_title;
                existing.url = clean_url;
            }
            existing.visit_count = existing.visit_count.saturating_add(v_count.max(1));
            skipped_invalid += 1;
            continue;
        }

        if entries.len() >= MAX_BROWSING_HISTORY_ENTRIES {
            skipped_invalid += 1;
            continue;
        }

        entries.push(BrowsingHistoryEntry {
            url: clean_url,
            title: clean_title,
            last_visited_unix_ms: ts_ms,
            visit_count: v_count.max(1),
        });
    }

    if entries.is_empty() {
        return BrowsingHistoryLoadOutcome::EmptyHistory;
    }

    // Ensure newest-first ordering (index 0 = most recent visit)
    entries.sort_by_key(|a| std::cmp::Reverse(a.last_visited_unix_ms));

    BrowsingHistoryLoadOutcome::Loaded {
        entries,
        skipped_invalid_entries: skipped_invalid,
    }
}

/// On-demand, profile-scoped persistent browsing history store.
/// - Starts unloaded (`loaded: false`) with zero disk I/O and zero heap allocations on blank-window startup.
/// - Maintains at most `MAX_BROWSING_HISTORY_ENTRIES` (`512`) deduplicated URL entries ordered newest-first (`entries[0]` is most recent).
/// - Keeps disk writes off the navigation critical path by marking mutations `dirty = true` during navigation
///   and flushing via a debounced Win32 timer or on explicit panel removal/clear/window close.
#[derive(Debug, Clone)]
pub struct BrowsingHistoryStore {
    loaded: bool,
    entries: Vec<BrowsingHistoryEntry>,
    dirty: bool,
    last_load_error: Option<String>,
}

impl BrowsingHistoryStore {
    pub fn new_unloaded() -> Self {
        Self {
            loaded: false,
            entries: Vec::new(),
            dirty: false,
            last_load_error: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn entries(&self) -> &[BrowsingHistoryEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn approx_heap_bytes(&self) -> usize {
        self.entries
            .iter()
            .map(|e| {
                std::mem::size_of::<BrowsingHistoryEntry>() + e.url.capacity() + e.title.capacity()
            })
            .sum::<usize>()
            + self.last_load_error.as_ref().map_or(0, |s| s.capacity())
    }

    /// Loads browsing history from `<profile_dir>\kitbw_history_v1.dat` on demand if not already loaded.
    pub fn ensure_loaded(&mut self, profile_dir: &Path) -> Option<BrowsingHistoryLoadOutcome> {
        if self.loaded {
            return None;
        }
        self.loaded = true;
        let outcome = load_browsing_history(profile_dir);
        match &outcome {
            BrowsingHistoryLoadOutcome::NoHistoryFile
            | BrowsingHistoryLoadOutcome::EmptyHistory => {
                self.entries.clear();
                self.last_load_error = None;
            }
            BrowsingHistoryLoadOutcome::Loaded { entries, .. } => {
                self.entries.clone_from(entries);
                self.last_load_error = None;
            }
            BrowsingHistoryLoadOutcome::InvalidOrIncompatible { reason } => {
                self.entries.clear();
                self.last_load_error = Some(reason.clone());
            }
        }
        Some(outcome)
    }

    pub fn find_index_by_url(&self, url: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| history_urls_identical(&e.url, url))
    }

    /// Case-insensitive search across both page title and URL (supports full Unicode).
    /// Returns indices into `self.entries()` (which are ordered newest-first).
    pub fn search_indices(&self, query: &str) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return (0..self.entries.len()).collect();
        }
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| {
                if entry.title.to_lowercase().contains(&q) || entry.url.to_lowercase().contains(&q)
                {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Records a user visit in memory without performing synchronous disk I/O on the navigation critical path:
    /// - Policy: **One row per URL, ordered newest-first (`entries[0]` is most recent).**
    /// - When a user visits or revisits `raw_url` via normal navigation (`is_revisit_or_new_visit == true`),
    ///   inserts a new entry at index `0` or moves the existing entry to index `0`, increments `visit_count`,
    ///   updates `last_visited_unix_ms` (monotonically at least `top_ts + 1` so newest-first ordering is deterministic
    ///   even when two visits complete within the same millisecond), and updates `title`.
    /// - Enforces `MAX_BROWSING_HISTORY_ENTRIES` (`512`) and `MAX_BROWSING_HISTORY_FILE_BYTES` (`256 KiB`) by
    ///   evicting the oldest entries from the back (`pop()`).
    /// - Marks `self.dirty = true` so the caller can flush via a debounced timer off the navigation critical path.
    pub fn record_visit_in_memory(
        &mut self,
        profile_dir: &Path,
        raw_url: &str,
        raw_title: &str,
        visited_unix_ms: u64,
    ) -> Result<(usize, bool, u32), String> {
        let _ = self.ensure_loaded(profile_dir);
        let clean_url = validate_browsing_history_url(raw_url)?;
        let clean_title = sanitize_bookmark_title(raw_title, &clean_url);

        let top_ts = self
            .entries
            .first()
            .map(|e| e.last_visited_unix_ms)
            .unwrap_or(0);
        let effective_ts = visited_unix_ms.max(top_ts.saturating_add(1));

        let (was_inserted, new_visit_count) =
            if let Some(existing_idx) = self.find_index_by_url(&clean_url) {
                let mut existing = self.entries.remove(existing_idx);
                existing.url = clean_url;
                existing.title = clean_title;
                existing.last_visited_unix_ms = effective_ts;
                existing.visit_count = existing.visit_count.saturating_add(1);
                let vc = existing.visit_count;
                self.entries.insert(0, existing);
                (false, vc)
            } else {
                let entry = BrowsingHistoryEntry {
                    url: clean_url,
                    title: clean_title,
                    last_visited_unix_ms: effective_ts,
                    visit_count: 1,
                };
                self.entries.insert(0, entry);
                (true, 1)
            };

        self.enforce_capacity_bounds();
        self.dirty = true;
        Ok((0, was_inserted, new_visit_count))
    }

    /// Updates the title of an existing entry in place (e.g. when `DocumentTitleChanged` arrives after commit,
    /// or when a parked tab is reactivated or reloaded) **without** creating a duplicate row, **without**
    /// incrementing `visit_count`, and **without** reordering the entry to the top.
    pub fn update_title_in_place_without_reorder(
        &mut self,
        raw_url: &str,
        raw_title: &str,
    ) -> bool {
        if !self.loaded {
            return false;
        }
        let Ok(clean_url) = validate_browsing_history_url(raw_url) else {
            return false;
        };
        let clean_title = sanitize_bookmark_title(raw_title, &clean_url);
        let Some(idx) = self.find_index_by_url(&clean_url) else {
            return false;
        };
        if self.entries[idx].title != clean_title {
            self.entries[idx].title = clean_title;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn enforce_capacity_bounds(&mut self) {
        while self.entries.len() > MAX_BROWSING_HISTORY_ENTRIES {
            self.entries.pop();
        }
        while self.entries.len() > 1
            && (serialize_browsing_history(&self.entries).len() as u64)
                > MAX_BROWSING_HISTORY_FILE_BYTES
        {
            self.entries.pop();
        }
    }

    /// Flushes pending in-memory visit updates to `<profile_dir>\kitbw_history_v1.dat` atomically.
    pub fn flush_if_dirty(&mut self, profile_dir: &Path) -> Result<bool, String> {
        if !self.dirty || !self.loaded {
            return Ok(false);
        }
        save_browsing_history_atomic(profile_dir, &self.entries)?;
        self.dirty = false;
        Ok(true)
    }

    /// Removes the history entry at `index` and persists the updated history file atomically.
    /// Rolls back in-memory state if the atomic disk write fails so the last valid file on disk and memory stay consistent.
    pub fn remove_at_and_save(
        &mut self,
        profile_dir: &Path,
        index: usize,
    ) -> Result<BrowsingHistoryEntry, String> {
        let _ = self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Selected history entry no longer exists.".to_string());
        }
        let previous_entries = self.entries.clone();
        let was_dirty = self.dirty;
        let removed = self.entries.remove(index);
        if let Err(err) = save_browsing_history_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            self.dirty = was_dirty;
            return Err(err);
        }
        self.dirty = false;
        Ok(removed)
    }

    /// Clears all browsing history entries for the current profile and persists an empty v1 history store atomically.
    /// Rolls back in-memory state if the atomic disk write fails so the last valid file on disk is preserved.
    pub fn clear_all_and_save(&mut self, profile_dir: &Path) -> Result<usize, String> {
        let _ = self.ensure_loaded(profile_dir);
        let cleared_count = self.entries.len();
        let previous_entries = self.entries.clone();
        let was_dirty = self.dirty;
        self.entries.clear();
        if let Err(err) = save_browsing_history_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            self.dirty = was_dirty;
            return Err(err);
        }
        self.dirty = false;
        Ok(cleared_count)
    }

    /// Imports up to 512 recent HTTP(S) visits from a Chromium/Brave/Edge `History` SQLite database
    /// using Windows' built-in `winsqlite3.dll` on a temporary copy so open browsers don't block reading.
    pub fn import_chromium_history_sqlite(
        &mut self,
        profile_dir: &Path,
        history_path: &Path,
    ) -> Result<usize, String> {
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows_core::{PCWSTR, s};

        if !history_path.is_file() {
            return Err("Browser History database not found.".to_string());
        }
        let tmp_db = std::env::temp_dir().join(format!(
            "kitbw_hist_imp_{}.db",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        fs::copy(history_path, &tmp_db)
            .map_err(|e| format!("Failed to copy History database: {e}"))?;

        let res = (|| -> Result<Vec<(String, String, u64)>, String> {
            type FnOpenV2 =
                unsafe extern "C" fn(*const u8, *mut *mut core::ffi::c_void, i32, *const u8) -> i32;
            type FnPrepareV2 = unsafe extern "C" fn(
                *mut core::ffi::c_void,
                *const u8,
                i32,
                *mut *mut core::ffi::c_void,
                *mut *const u8,
            ) -> i32;
            type FnStep = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;
            type FnColText = unsafe extern "C" fn(*mut core::ffi::c_void, i32) -> *const u8;
            type FnColInt64 = unsafe extern "C" fn(*mut core::ffi::c_void, i32) -> i64;
            type FnFinalize = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;
            type FnClose = unsafe extern "C" fn(*mut core::ffi::c_void) -> i32;

            let dll_w: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
            let hmod = unsafe { LoadLibraryW(PCWSTR(dll_w.as_ptr())) }
                .map_err(|e| format!("LoadLibraryW(winsqlite3.dll) failed: {e}"))?;
            let open_v2: FnOpenV2 = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_open_v2"))
                        .ok_or_else(|| "sqlite3_open_v2 missing".to_string())?,
                )
            };
            let prepare_v2: FnPrepareV2 = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_prepare_v2"))
                        .ok_or_else(|| "sqlite3_prepare_v2 missing".to_string())?,
                )
            };
            let step: FnStep = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_step"))
                        .ok_or_else(|| "sqlite3_step missing".to_string())?,
                )
            };
            let col_text: FnColText = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_column_text"))
                        .ok_or_else(|| "sqlite3_column_text missing".to_string())?,
                )
            };
            let col_int64: FnColInt64 = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_column_int64"))
                        .ok_or_else(|| "sqlite3_column_int64 missing".to_string())?,
                )
            };
            let finalize: FnFinalize = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_finalize"))
                        .ok_or_else(|| "sqlite3_finalize missing".to_string())?,
                )
            };
            let close: FnClose = unsafe {
                std::mem::transmute(
                    GetProcAddress(hmod, s!("sqlite3_close"))
                        .ok_or_else(|| "sqlite3_close missing".to_string())?,
                )
            };

            let mut db_cstr = tmp_db.to_string_lossy().into_owned().into_bytes();
            db_cstr.push(0);
            let mut db: *mut core::ffi::c_void = std::ptr::null_mut();
            let rc = unsafe { open_v2(db_cstr.as_ptr(), &raw mut db, 1, std::ptr::null()) };
            if rc != 0 || db.is_null() {
                if !db.is_null() {
                    unsafe {
                        close(db);
                    }
                }
                return Err(format!("sqlite3_open_v2 failed ({rc})"));
            }

            let sql = b"SELECT url, title, last_visit_time FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time ASC LIMIT 512\0";
            let mut stmt: *mut core::ffi::c_void = std::ptr::null_mut();
            let prc =
                unsafe { prepare_v2(db, sql.as_ptr(), -1, &raw mut stmt, std::ptr::null_mut()) };
            let mut rows = Vec::new();
            if prc == 0 && !stmt.is_null() {
                while unsafe { step(stmt) } == 100 {
                    let u_ptr = unsafe { col_text(stmt, 0) };
                    let t_ptr = unsafe { col_text(stmt, 1) };
                    let lvt = unsafe { col_int64(stmt, 2) };
                    if !u_ptr.is_null() {
                        let url = unsafe { std::ffi::CStr::from_ptr(u_ptr.cast()) }
                            .to_string_lossy()
                            .into_owned();
                        let title = if t_ptr.is_null() {
                            String::new()
                        } else {
                            unsafe { std::ffi::CStr::from_ptr(t_ptr.cast()) }
                                .to_string_lossy()
                                .into_owned()
                        };
                        let unix_ms = ((lvt as u64) / 1000).saturating_sub(11_644_473_600_000);
                        rows.push((url, title, unix_ms));
                    }
                }
                unsafe {
                    finalize(stmt);
                }
            }
            unsafe {
                close(db);
            }
            Ok(rows)
        })();
        let _ = fs::remove_file(&tmp_db);
        let rows = res?;

        let _ = self.ensure_loaded(profile_dir);
        let mut imported = 0usize;
        for (url, title, ts) in rows {
            if self
                .record_visit_in_memory(profile_dir, &url, &title, ts)
                .is_ok()
            {
                imported += 1;
            }
        }
        save_browsing_history_atomic(profile_dir, &self.entries)?;
        self.dirty = false;
        Ok(imported)
    }
}

pub fn detect_brave_history_path() -> Option<PathBuf> {
    let local_app_data = std::env::var("LOCALAPPDATA").ok()?;
    let brave = PathBuf::from(local_app_data)
        .join("BraveSoftware\\Brave-Browser\\User Data\\Default\\History");
    brave.is_file().then_some(brave)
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
    fn test_browsing_history_dedup_revisit_ordering_unicode_search_and_delete() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_unit_browsing_history_crud_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let mut store = BrowsingHistoryStore::new_unloaded();
        assert!(!store.is_loaded());

        // 1. Record 3 distinct visits (oldest -> newest)
        store
            .record_visit_in_memory(
                &tmp_dir,
                "https://example.com/page-a?q=1",
                "Page Alpha",
                1_700_000_001_000,
            )
            .expect("record page A");
        assert!(store.is_loaded());
        store
            .record_visit_in_memory(
                &tmp_dir,
                "https://example.com/türkçe?lang=日本語#sec-2",
                "Türkçe & 日本語 ヒストリー",
                1_700_000_002_000,
            )
            .expect("record page B (Unicode)");
        store
            .record_visit_in_memory(
                &tmp_dir,
                "https://www.rust-lang.org/learn",
                "Learn Rust",
                1_700_000_003_000,
            )
            .expect("record page C");

        // Newest-first order: Page C (0), Page B (1), Page A (2)
        assert_eq!(store.len(), 3);
        assert_eq!(store.entries()[0].url, "https://www.rust-lang.org/learn");
        assert_eq!(
            store.entries()[1].url,
            "https://example.com/türkçe?lang=日本語#sec-2"
        );
        assert_eq!(store.entries()[2].url, "https://example.com/page-a?q=1");

        // 2. Updating title in place (e.g. reload or parked reactivation) must NOT reorder or increment visit_count
        assert!(store.update_title_in_place_without_reorder(
            "https://example.com/page-a?q=1",
            "Page Alpha (Reloaded Title)",
        ));
        assert_eq!(store.entries()[2].title, "Page Alpha (Reloaded Title)");
        assert_eq!(store.entries()[2].visit_count, 1);
        assert_eq!(store.entries()[0].url, "https://www.rust-lang.org/learn");

        // 3. Revisiting Page A via a new user navigation moves it to index 0 and increments visit_count to 2
        let (new_idx, was_inserted, vc) = store
            .record_visit_in_memory(
                &tmp_dir,
                "https://example.com/page-a?q=1",
                "Page Alpha (Revisited)",
                1_700_000_004_000,
            )
            .expect("revisit page A");
        assert_eq!(new_idx, 0);
        assert!(!was_inserted);
        assert_eq!(vc, 2);
        assert_eq!(store.len(), 3);
        assert_eq!(store.entries()[0].url, "https://example.com/page-a?q=1");
        assert_eq!(store.entries()[0].visit_count, 2);

        // 4. Search by title and URL (ASCII and Unicode)
        // Order after revisiting Page A: Page A (0), Page C (1), Page B (2)
        assert_eq!(store.search_indices("revisited"), vec![0]);
        assert_eq!(store.search_indices("rust-lang.org"), vec![1]);
        assert_eq!(store.search_indices("日本語"), vec![2]);
        assert_eq!(store.search_indices("türkçe"), vec![2]);
        assert!(store.search_indices("nonexistent_token_999").is_empty());

        // 5. Flush to disk and reload in a fresh store (simulating restart)
        assert!(store.flush_if_dirty(&tmp_dir).expect("flush dirty history"));
        assert!(!store.is_dirty());

        let mut reloaded = BrowsingHistoryStore::new_unloaded();
        let outcome = reloaded.ensure_loaded(&tmp_dir).expect("load from disk");
        assert!(matches!(outcome, BrowsingHistoryLoadOutcome::Loaded { .. }));
        assert_eq!(reloaded.entries(), store.entries());

        // 6. Remove index 2 (Unicode page) and verify it stays removed after reload
        let removed = reloaded
            .remove_at_and_save(&tmp_dir, 2)
            .expect("remove index 2");
        assert!(removed.url.contains("türkçe"));
        assert_eq!(reloaded.len(), 2);

        let mut after_remove = BrowsingHistoryStore::new_unloaded();
        after_remove.ensure_loaded(&tmp_dir);
        assert_eq!(after_remove.len(), 2);
        assert!(after_remove.search_indices("日本語").is_empty());

        // 7. Clear all history and verify empty persistence across restart
        let cleared = after_remove
            .clear_all_and_save(&tmp_dir)
            .expect("clear all history");
        assert_eq!(cleared, 2);
        assert!(after_remove.is_empty());

        let mut after_clear = BrowsingHistoryStore::new_unloaded();
        let clear_outcome = after_clear
            .ensure_loaded(&tmp_dir)
            .expect("load after clear");
        assert_eq!(clear_outcome, BrowsingHistoryLoadOutcome::EmptyHistory);
        assert!(after_clear.is_empty());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_browsing_history_rejects_credentials_enforces_cap_and_preserves_valid_file_on_failed_write()
     {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_unit_browsing_history_fault_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let mut store = BrowsingHistoryStore::new_unloaded();

        // 1. Reject embedded credentials, non-HTTP(S) schemes, and oversized URLs
        assert!(
            store
                .record_visit_in_memory(
                    &tmp_dir,
                    "https://alice:secret123@example.com/private",
                    "Secret Page",
                    1_700_000_001_000
                )
                .is_err()
        );
        assert!(
            store
                .record_visit_in_memory(
                    &tmp_dir,
                    "http://admin@127.0.0.1:8080/dashboard",
                    "Admin Page",
                    1_700_000_001_000
                )
                .is_err()
        );
        assert!(
            store
                .record_visit_in_memory(&tmp_dir, "about:blank", "Blank", 1_700_000_001_000)
                .is_err()
        );
        assert!(
            store
                .record_visit_in_memory(
                    &tmp_dir,
                    "javascript:alert(1)",
                    "Script",
                    1_700_000_001_000
                )
                .is_err()
        );

        // 2. Enforce MAX_BROWSING_HISTORY_ENTRIES (512) by evicting oldest entries
        for i in 1..=(MAX_BROWSING_HISTORY_ENTRIES + 25) {
            store
                .record_visit_in_memory(
                    &tmp_dir,
                    &format!("https://example.com/item/{i}"),
                    &format!("History Item #{i}"),
                    1_700_000_000_000 + (i as u64) * 10,
                )
                .expect("record item within cap");
        }
        assert_eq!(store.len(), MAX_BROWSING_HISTORY_ENTRIES);
        // Most recent item is #537 at index 0; oldest retained is #26 at index 511 (items 1..=25 were evicted)
        assert_eq!(
            store.entries()[0].url,
            format!(
                "https://example.com/item/{}",
                MAX_BROWSING_HISTORY_ENTRIES + 25
            )
        );
        assert_eq!(
            store.entries()[MAX_BROWSING_HISTORY_ENTRIES - 1].url,
            "https://example.com/item/26"
        );
        assert!(
            store
                .find_index_by_url("https://example.com/item/1")
                .is_none()
        );

        store
            .flush_if_dirty(&tmp_dir)
            .expect("flush capped store to disk");

        // 3. Simulate failed write by blocking .tmp with a directory and verify rollback + disk preservation
        let tmp_file_path = browsing_history_tmp_file_path(&tmp_dir);
        fs::create_dir_all(&tmp_file_path).expect("block .tmp with directory");

        assert!(store.remove_at_and_save(&tmp_dir, 0).is_err());
        assert_eq!(store.len(), MAX_BROWSING_HISTORY_ENTRIES);
        assert!(store.clear_all_and_save(&tmp_dir).is_err());
        assert_eq!(store.len(), MAX_BROWSING_HISTORY_ENTRIES);

        fs::remove_dir_all(&tmp_file_path).expect("remove blocking .tmp dir");
        let mut check_disk = BrowsingHistoryStore::new_unloaded();
        check_disk.ensure_loaded(&tmp_dir);
        assert_eq!(check_disk.len(), MAX_BROWSING_HISTORY_ENTRIES);

        // 4. Corrupted checksum & incompatible version detection
        let bad_checksum = "KITBW_BROWSING_HISTORY\t1\nMETA\t1\nHX\t1700000000000\t1\thttps://example.com\tExample\nEND\t0000000000000000\n";
        assert!(matches!(
            parse_browsing_history_str(bad_checksum),
            BrowsingHistoryLoadOutcome::InvalidOrIncompatible { .. }
        ));

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
