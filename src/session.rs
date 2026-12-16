use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

use crate::tabs::{
    MAX_HISTORY_TITLE_BYTES, MAX_HISTORY_URL_BYTES, SavedScrollPosition, TabManager,
};
use crate::url::fallback_title_for_url;

/// Magic header and schema version for the session storage format.
pub const SESSION_MAGIC: &str = "KITBW_SESSION";
pub const SESSION_FORMAT_VERSION: u32 = 1;
/// Maximum accepted session file size on disk (64 KiB) to prevent oversized/DOS file loads.
pub const MAX_SESSION_FILE_BYTES: u64 = 64 * 1024;
/// Maximum number of tabs restored or saved in a session snapshot.
pub const MAX_SESSION_TABS: usize = 64;
/// Session filename inside the resolved profile directory (`%LOCALAPPDATA%\kitbw\User Data\kitbw_session_v1.dat`).
pub const SESSION_FILE_NAME: &str = "kitbw_session_v1.dat";
pub const SESSION_TMP_FILE_NAME: &str = "kitbw_session_v1.dat.tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTabGroup {
    pub id: u64,
    pub title: String,
    pub color: crate::tabs::TabGroupColor,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedTabEntry {
    pub committed_url: String,
    pub title: String,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub safe_to_restore: bool,
    pub is_pinned: bool,
    pub group_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedWorkspace {
    pub id: u64,
    pub name: String,
    pub active_index: usize,
    pub is_active_workspace: bool,
    pub groups: Vec<SavedTabGroup>,
    pub tabs: Vec<SavedTabEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    pub version: u32,
    pub active_index: usize,
    pub clean_exit: bool,
    pub groups: Vec<SavedTabGroup>,
    pub tabs: Vec<SavedTabEntry>,
    pub workspaces: Vec<SavedWorkspace>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionLoadOutcome {
    /// No saved session file exists on disk (clean startup).
    NoSessionFile,
    /// A valid session exists but had 0 restorable tabs.
    EmptySession,
    /// Successfully loaded a valid session snapshot.
    Loaded {
        snapshot: SessionSnapshot,
        skipped_invalid_tabs: usize,
    },
    /// File was corrupted, oversized, or had an incompatible version; quarantined/ignored cleanly.
    InvalidOrIncompatible { reason: String },
}

// Implement Eq for SessionSnapshot so SessionLoadOutcome can derive PartialEq/Eq cleanly
impl Eq for SavedTabEntry {}
impl Eq for SessionSnapshot {}

pub fn session_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SESSION_FILE_NAME)
}

pub fn session_tmp_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(SESSION_TMP_FILE_NAME)
}

/// Validates whether a committed URL is safe and reconstructible via ordinary HTTP/HTTPS GET navigation.
/// Rejects empty strings, `about:*`, non-HTTP(S) schemes, whitespace/control chars, and oversized URLs
/// (never truncates a URL into a different destination).
pub fn is_valid_restorable_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_HISTORY_URL_BYTES {
        return false;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c == '\t' || c == '\n' || c == '\r')
    {
        return false;
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let host_part = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host_part.trim().is_empty()
}

/// Builds a `SessionSnapshot` from the current `TabManager`.
/// - Preserves exact tab order and maps the previously active tab index onto the saved restorable list.
/// - Excludes blank tabs (`about:newtab` / uncommitted tabs) and tabs whose current entry is a
///   non-reconstructible POST submission (`non_reconstructible_post == true`).
/// - Rejects any URL exceeding `MAX_HISTORY_URL_BYTES` rather than truncating it.
/// - Sanitizes and bounds page titles while preserving full Unicode characters.
pub fn capture_session_from_tabs(tabs: &TabManager) -> SessionSnapshot {
    let all_tabs = tabs.tabs();
    let current_active_idx = tabs.active_index();
    let mut saved_tabs = Vec::new();
    let mut mapped_active_idx: usize = 0;

    for (idx, tab) in all_tabs.iter().enumerate() {
        if saved_tabs.len() >= MAX_SESSION_TABS {
            break;
        }
        let is_post = tab
            .history
            .current_entry()
            .is_some_and(|e| e.non_reconstructible_post);
        if is_post {
            continue;
        }
        // Only persist committed URLs (never unvalidated address_draft or form contents)
        let Some(committed) = tab.committed_url.as_deref() else {
            continue;
        };
        if !is_valid_restorable_http_url(committed) {
            continue;
        }

        let (sx, sy) = tab.saved_scroll_for_url(committed).unwrap_or((0.0, 0.0));
        let clean_sx = if sx.is_finite() && sx >= 0.0 { sx } else { 0.0 };
        let clean_sy = if sy.is_finite() && sy >= 0.0 { sy } else { 0.0 };

        let clean_title = sanitize_unicode_title(&tab.title, committed);
        if idx <= current_active_idx {
            mapped_active_idx = saved_tabs.len();
        }

        saved_tabs.push(SavedTabEntry {
            committed_url: committed.trim().to_string(),
            title: clean_title,
            scroll_x: clean_sx,
            scroll_y: clean_sy,
            safe_to_restore: true,
            is_pinned: tab.is_pinned,
            group_id: tab.group_id,
        });
    }

    if !saved_tabs.is_empty() && mapped_active_idx >= saved_tabs.len() {
        mapped_active_idx = saved_tabs.len() - 1;
    }

    let saved_groups = tabs
        .groups()
        .iter()
        .filter(|g| saved_tabs.iter().any(|t| t.group_id == Some(g.id)))
        .map(|g| SavedTabGroup {
            id: g.id,
            title: sanitize_unicode_title(&g.title, "Group"),
            color: g.color,
            collapsed: g.collapsed,
        })
        .collect();

    SessionSnapshot {
        version: SESSION_FORMAT_VERSION,
        active_index: mapped_active_idx,
        clean_exit: false,
        groups: saved_groups,
        tabs: saved_tabs,
        workspaces: Vec::new(),
    }
}

pub fn capture_saved_entries_from_slice(
    all_tabs: &[crate::tabs::TabRecord],
    groups: &[crate::tabs::TabGroup],
    current_active_idx: usize,
) -> (usize, Vec<SavedTabGroup>, Vec<SavedTabEntry>) {
    let mut saved_tabs = Vec::new();
    let mut mapped_active_idx: usize = 0;
    for (idx, tab) in all_tabs.iter().enumerate() {
        if saved_tabs.len() >= MAX_SESSION_TABS {
            break;
        }
        let is_post = tab
            .history
            .current_entry()
            .is_some_and(|e| e.non_reconstructible_post);
        if is_post {
            continue;
        }
        let Some(committed) = tab.committed_url.as_deref() else {
            continue;
        };
        if !is_valid_restorable_http_url(committed) {
            continue;
        }
        let (sx, sy) = tab.saved_scroll_for_url(committed).unwrap_or((0.0, 0.0));
        let clean_sx = if sx.is_finite() && sx >= 0.0 { sx } else { 0.0 };
        let clean_sy = if sy.is_finite() && sy >= 0.0 { sy } else { 0.0 };
        let clean_title = sanitize_unicode_title(&tab.title, committed);
        if idx <= current_active_idx {
            mapped_active_idx = saved_tabs.len();
        }
        saved_tabs.push(SavedTabEntry {
            committed_url: committed.trim().to_string(),
            title: clean_title,
            scroll_x: clean_sx,
            scroll_y: clean_sy,
            safe_to_restore: true,
            is_pinned: tab.is_pinned,
            group_id: tab.group_id,
        });
    }
    if !saved_tabs.is_empty() && mapped_active_idx >= saved_tabs.len() {
        mapped_active_idx = saved_tabs.len() - 1;
    }
    let saved_groups = groups
        .iter()
        .filter(|g| saved_tabs.iter().any(|t| t.group_id == Some(g.id)))
        .map(|g| SavedTabGroup {
            id: g.id,
            title: sanitize_unicode_title(&g.title, "Group"),
            color: g.color,
            collapsed: g.collapsed,
        })
        .collect();
    (mapped_active_idx, saved_groups, saved_tabs)
}

fn sanitize_unicode_title(raw_title: &str, fallback_url: &str) -> String {
    let filtered: String = raw_title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = filtered.trim();
    if trimmed.is_empty() {
        return fallback_title_for_url(fallback_url);
    }
    if trimmed.len() <= MAX_HISTORY_TITLE_BYTES {
        return trimmed.to_string();
    }
    // Truncate on a valid UTF-8 char boundary for display titles only (never for URLs)
    let mut end = MAX_HISTORY_TITLE_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_string()
}

/// Serializes a `SessionSnapshot` into the versioned line-based UTF-8 format with a CRC-like FNV-1a 64-bit integrity tag.
pub fn serialize_session(snapshot: &SessionSnapshot) -> String {
    let mut body = String::with_capacity(256 + snapshot.tabs.len() * 160);
    body.push_str(&format!("{SESSION_MAGIC}\t{}\n", snapshot.version));
    body.push_str(&format!(
        "META\t{}\t{}\t{}\n",
        snapshot.active_index,
        snapshot.tabs.len(),
        if snapshot.clean_exit { 1 } else { 0 }
    ));
    for g in &snapshot.groups {
        let clean_title = sanitize_unicode_title(&g.title, "Group");
        body.push_str(&format!(
            "GROUP\t{}\t{}\t{}\t{}\n",
            g.id,
            if g.collapsed { 1 } else { 0 },
            g.color.as_tag(),
            clean_title
        ));
    }
    for tab in &snapshot.tabs {
        let safe_flag = if tab.safe_to_restore {
            if tab.is_pinned { 3 } else { 1 }
        } else {
            0
        };
        if let Some(gid) = tab.group_id {
            body.push_str(&format!(
                "TAB\t{safe_flag}\t{:.1}\t{:.1}\t{}\t{}\t{}\n",
                tab.scroll_x, tab.scroll_y, tab.committed_url, tab.title, gid
            ));
        } else {
            body.push_str(&format!(
                "TAB\t{safe_flag}\t{:.1}\t{:.1}\t{}\t{}\n",
                tab.scroll_x, tab.scroll_y, tab.committed_url, tab.title
            ));
        }
    }
    for ws in &snapshot.workspaces {
        let ws_name = sanitize_unicode_title(&ws.name, "Workspace");
        body.push_str(&format!(
            "WS\t{}\t{}\t{}\t{}\n",
            ws.id,
            if ws.is_active_workspace { 1 } else { 0 },
            ws.active_index,
            ws_name
        ));
        for g in &ws.groups {
            let clean_title = sanitize_unicode_title(&g.title, "Group");
            body.push_str(&format!(
                "WGROUP\t{}\t{}\t{}\t{}\t{}\n",
                ws.id,
                g.id,
                if g.collapsed { 1 } else { 0 },
                g.color.as_tag(),
                clean_title
            ));
        }
        for tab in &ws.tabs {
            let safe_flag = if tab.safe_to_restore {
                if tab.is_pinned { 3 } else { 1 }
            } else {
                0
            };
            if let Some(gid) = tab.group_id {
                body.push_str(&format!(
                    "WTAB\t{}\t{safe_flag}\t{:.1}\t{:.1}\t{}\t{}\t{}\n",
                    ws.id, tab.scroll_x, tab.scroll_y, tab.committed_url, tab.title, gid
                ));
            } else {
                body.push_str(&format!(
                    "WTAB\t{}\t{safe_flag}\t{:.1}\t{:.1}\t{}\t{}\n",
                    ws.id, tab.scroll_x, tab.scroll_y, tab.committed_url, tab.title
                ));
            }
        }
    }
    let checksum = fnv1a_64(body.as_bytes());
    body.push_str(&format!("END\t{checksum:016X}\n"));
    body
}

pub fn mark_session_clean_exit(profile_dir: &Path) {
    if let SessionLoadOutcome::Loaded { mut snapshot, .. } = load_session(profile_dir)
        && !snapshot.clean_exit
    {
        snapshot.clean_exit = true;
        let _ = save_session_atomic(profile_dir, &snapshot);
    }
}

/// Atomically writes `snapshot` to `<profile_dir>\kitbw_session_v1.dat` via a temporary file
/// (`kitbw_session_v1.dat.tmp`), flushing to disk before calling `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
/// If `snapshot.tabs` is empty, removes any existing session file so a blank window does not prompt on next launch.
pub fn save_session_atomic(profile_dir: &Path, snapshot: &SessionSnapshot) -> Result<(), String> {
    let final_path = session_file_path(profile_dir);
    let tmp_path = session_tmp_file_path(profile_dir);

    if snapshot.tabs.is_empty() {
        let _ = fs::remove_file(&tmp_path);
        let _ = fs::remove_file(&final_path);
        return Ok(());
    }

    let serialized = serialize_session(snapshot);
    if serialized.len() as u64 > MAX_SESSION_FILE_BYTES {
        return Err(format!(
            "Serialized session size ({} bytes) exceeds maximum allowed ({MAX_SESSION_FILE_BYTES} bytes)",
            serialized.len()
        ));
    }

    {
        let mut tmp_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| {
                format!(
                    "Failed to open temporary session file '{}': {e}",
                    tmp_path.display()
                )
            })?;
        tmp_file
            .write_all(serialized.as_bytes())
            .map_err(|e| format!("Failed to write temporary session file: {e}"))?;
        tmp_file
            .sync_all()
            .map_err(|e| format!("Failed to flush temporary session file: {e}"))?;
    }

    atomic_replace_file(&tmp_path, &final_path)
}

pub fn remove_saved_session(profile_dir: &Path) -> Result<(), String> {
    let final_path = session_file_path(profile_dir);
    let tmp_path = session_tmp_file_path(profile_dir);
    let _ = fs::remove_file(&tmp_path);
    if final_path.exists() {
        fs::remove_file(&final_path).map_err(|e| {
            format!(
                "Failed to remove saved session '{}': {e}",
                final_path.display()
            )
        })?;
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
                "MoveFileExW atomic replacement failed ('{}' -> '{}'): {e}",
                src_tmp.display(),
                dst_final.display()
            )
        })
    }
}

/// Loads and validates `<profile_dir>\kitbw_session_v1.dat`.
/// - Cleans up any leftover `.tmp` file from an interrupted update while keeping the last committed session file intact.
/// - Rejects oversized (`> 64 KiB`), corrupted (bad checksum/footer), or incompatible version files.
/// - Skips individual invalid or non-restorable tab entries rather than truncating URLs.
pub fn load_session(profile_dir: &Path) -> SessionLoadOutcome {
    let tmp_path = session_tmp_file_path(profile_dir);
    if tmp_path.exists() {
        // An unexpected termination occurred mid-write on `.tmp`; discard the incomplete `.tmp`
        // and read the intact committed `kitbw_session_v1.dat`.
        let _ = fs::remove_file(&tmp_path);
    }

    let final_path = session_file_path(profile_dir);
    let meta = match fs::metadata(&final_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return SessionLoadOutcome::NoSessionFile;
        }
        Err(err) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: format!("metadata_error: {err}"),
            };
        }
    };

    if !meta.is_file() {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "session_path_not_a_regular_file".to_string(),
        };
    }

    if meta.len() > MAX_SESSION_FILE_BYTES {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_session_file ({} bytes > {MAX_SESSION_FILE_BYTES} max)",
                meta.len()
            ),
        };
    }

    let mut file = match File::open(&final_path) {
        Ok(f) => f,
        Err(err) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: format!("open_error: {err}"),
            };
        }
    };

    let mut raw_bytes = Vec::with_capacity(meta.len() as usize);
    if let Err(err) = file.read_to_end(&mut raw_bytes) {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!("read_error: {err}"),
        };
    }

    let content = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_utf8_encoding".to_string(),
            };
        }
    };

    parse_session_str(&content)
}

pub fn parse_session_str(content: &str) -> SessionLoadOutcome {
    if content.len() as u64 > MAX_SESSION_FILE_BYTES {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_session_payload ({} bytes > {MAX_SESSION_FILE_BYTES} max)",
                content.len()
            ),
        };
    }

    let Some(end_pos) = content.rfind("END\t") else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "missing_end_checksum_record".to_string(),
        };
    };

    let body_part = &content[..end_pos];
    let end_line = content[end_pos..].trim();
    let Some(hex_checksum) = end_line.strip_prefix("END\t") else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_end_record".to_string(),
        };
    };

    let expected_sum = match u64::from_str_radix(hex_checksum.trim(), 16) {
        Ok(v) => v,
        Err(_) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_checksum_hex".to_string(),
            };
        }
    };

    let actual_sum = fnv1a_64(body_part.as_bytes());
    if actual_sum != expected_sum {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "checksum_mismatch (expected {expected_sum:016X}, actual {actual_sum:016X})"
            ),
        };
    }

    let mut lines = body_part.lines();
    let Some(header_line) = lines.next() else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "empty_session_file".to_string(),
        };
    };

    let Some((magic, ver_str)) = header_line.split_once('\t') else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_magic_header".to_string(),
        };
    };

    if magic != SESSION_MAGIC {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!("unrecognized_magic_header '{magic}'"),
        };
    }

    let version = match ver_str.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: format!("invalid_version_number '{ver_str}'"),
            };
        }
    };

    if version != SESSION_FORMAT_VERSION {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "incompatible_session_version (found v{version}, supported v{SESSION_FORMAT_VERSION})"
            ),
        };
    }

    let Some(meta_line) = lines.next() else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "missing_meta_record".to_string(),
        };
    };

    let mut meta_parts = meta_line.split('\t');
    if meta_parts.next() != Some("META") {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_meta_tag".to_string(),
        };
    }
    let Some(active_idx_s) = meta_parts.next() else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "missing_active_index".to_string(),
        };
    };
    let Some(declared_count_s) = meta_parts.next() else {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: "missing_tab_count".to_string(),
        };
    };
    let clean_exit = !matches!(meta_parts.next(), Some("0"));

    let raw_active_idx = match active_idx_s.parse::<usize>() {
        Ok(idx) => idx,
        Err(_) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_active_index".to_string(),
            };
        }
    };
    let declared_count = match declared_count_s.parse::<usize>() {
        Ok(c) => c,
        Err(_) => {
            return SessionLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_declared_tab_count".to_string(),
            };
        }
    };

    if declared_count > MAX_SESSION_TABS {
        return SessionLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "declared_tab_count_exceeds_bound ({declared_count} > {MAX_SESSION_TABS})"
            ),
        };
    }

    let mut valid_groups = Vec::new();
    let mut valid_tabs = Vec::with_capacity(declared_count);
    let mut valid_workspaces: Vec<SavedWorkspace> = Vec::new();
    let mut skipped_invalid = 0usize;
    let mut mapped_active_idx = 0usize;
    let mut raw_tab_idx = 0usize;

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with("WS\t") {
            let mut wp = line.split('\t');
            let (Some(_), Some(id_s), Some(is_act_s), Some(aidx_s), Some(name_s)) =
                (wp.next(), wp.next(), wp.next(), wp.next(), wp.next())
            else {
                continue;
            };
            if let (Ok(wid), Ok(aidx)) = (id_s.parse::<u64>(), aidx_s.parse::<usize>())
                && valid_workspaces.len() < 16
            {
                valid_workspaces.push(SavedWorkspace {
                    id: wid,
                    name: sanitize_unicode_title(name_s, "Workspace"),
                    active_index: aidx,
                    is_active_workspace: is_act_s == "1",
                    groups: Vec::new(),
                    tabs: Vec::new(),
                });
            }
            continue;
        }
        if line.starts_with("WGROUP\t") {
            let mut gp = line.split('\t');
            let (Some(_), Some(ws_s), Some(gid_s), Some(col_s), Some(color_s), Some(title_s)) = (
                gp.next(),
                gp.next(),
                gp.next(),
                gp.next(),
                gp.next(),
                gp.next(),
            ) else {
                continue;
            };
            if let (Ok(wid), Ok(gid)) = (ws_s.parse::<u64>(), gid_s.parse::<u64>())
                && let Some(ws) = valid_workspaces.iter_mut().find(|w| w.id == wid)
            {
                ws.groups.push(SavedTabGroup {
                    id: gid,
                    title: sanitize_unicode_title(title_s, "Group"),
                    color: crate::tabs::TabGroupColor::from_tag(color_s),
                    collapsed: col_s == "1",
                });
            }
            continue;
        }
        if line.starts_with("WTAB\t") {
            let mut tp = line.split('\t');
            let (
                Some(_),
                Some(ws_s),
                Some(safe_s),
                Some(sx_s),
                Some(sy_s),
                Some(url_s),
                Some(title_s),
            ) = (
                tp.next(),
                tp.next(),
                tp.next(),
                tp.next(),
                tp.next(),
                tp.next(),
                tp.next(),
            )
            else {
                continue;
            };
            let gid = tp.next().and_then(|s| s.parse::<u64>().ok());
            if let Ok(wid) = ws_s.parse::<u64>()
                && (safe_s == "1" || safe_s == "3")
                && is_valid_restorable_http_url(url_s)
                && title_s.len() <= MAX_HISTORY_TITLE_BYTES
                && let Some(ws) = valid_workspaces.iter_mut().find(|w| w.id == wid)
                && ws.tabs.len() < MAX_SESSION_TABS
            {
                let sx = sx_s
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .unwrap_or(0.0);
                let sy = sy_s
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .unwrap_or(0.0);
                ws.tabs.push(SavedTabEntry {
                    committed_url: url_s.trim().to_string(),
                    title: sanitize_unicode_title(title_s, url_s),
                    scroll_x: sx,
                    scroll_y: sy,
                    safe_to_restore: true,
                    is_pinned: safe_s == "3",
                    group_id: gid,
                });
            }
            continue;
        }
        if line.starts_with("GROUP\t") {
            let mut gparts = line.splitn(5, '\t');
            if let (Some("GROUP"), Some(id_s), Some(col_s), Some(color_s), Some(title_s)) = (
                gparts.next(),
                gparts.next(),
                gparts.next(),
                gparts.next(),
                gparts.next(),
            ) && let Ok(gid) = id_s.parse::<u64>()
                && gid > 0
                && valid_groups.len() < MAX_SESSION_TABS
            {
                valid_groups.push(SavedTabGroup {
                    id: gid,
                    title: sanitize_unicode_title(title_s, "Group"),
                    color: crate::tabs::TabGroupColor::from_tag(color_s),
                    collapsed: col_s == "1",
                });
            }
            continue;
        }
        let cur_raw_idx = raw_tab_idx;
        raw_tab_idx += 1;
        if valid_tabs.len() >= MAX_SESSION_TABS {
            skipped_invalid += 1;
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(tag), Some(safe_s), Some(sx_s), Some(sy_s), Some(url_s), Some(title_s)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            skipped_invalid += 1;
            continue;
        };
        let group_id = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|g| *g > 0);

        if tag != "TAB" || (safe_s != "1" && safe_s != "3") {
            skipped_invalid += 1;
            continue;
        }

        // Strict validation: reject invalid or oversized URLs rather than truncating into a different URL
        if !is_valid_restorable_http_url(url_s) {
            skipped_invalid += 1;
            continue;
        }
        // Reject oversized titles (> MAX_HISTORY_TITLE_BYTES) as malformed records
        if title_s.len() > MAX_HISTORY_TITLE_BYTES {
            skipped_invalid += 1;
            continue;
        }

        let sx = sx_s
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let sy = sy_s
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);

        if cur_raw_idx <= raw_active_idx {
            mapped_active_idx = valid_tabs.len();
        }

        let clean_title = sanitize_unicode_title(title_s, url_s);
        valid_tabs.push(SavedTabEntry {
            committed_url: url_s.trim().to_string(),
            title: clean_title,
            scroll_x: sx,
            scroll_y: sy,
            safe_to_restore: true,
            is_pinned: safe_s == "3",
            group_id,
        });
    }

    if valid_tabs.is_empty() && valid_workspaces.iter().all(|w| w.tabs.is_empty()) {
        return SessionLoadOutcome::EmptySession;
    }

    if mapped_active_idx >= valid_tabs.len() {
        mapped_active_idx = valid_tabs.len() - 1;
    }

    let _ = SavedScrollPosition {
        committed_url: String::new(),
        scroll_x: 0.0,
        scroll_y: 0.0,
    };

    SessionLoadOutcome::Loaded {
        snapshot: SessionSnapshot {
            version,
            active_index: mapped_active_idx,
            clean_exit,
            groups: valid_groups,
            tabs: valid_tabs,
            workspaces: valid_workspaces,
        },
        skipped_invalid_tabs: skipped_invalid,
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
    fn test_session_roundtrip_unicode_and_scroll_positions() {
        let tmp_dir =
            std::env::temp_dir().join(format!("kitbw_unit_session_rt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp session dir");

        let snapshot = SessionSnapshot {
            version: SESSION_FORMAT_VERSION,
            active_index: 1,
            clean_exit: false,
            workspaces: Vec::new(),
            groups: vec![SavedTabGroup {
                id: 1,
                title: "Docs".to_string(),
                color: crate::tabs::TabGroupColor::Lavender,
                collapsed: true,
            }],
            tabs: vec![
                SavedTabEntry {
                    committed_url: "https://example.com/ümlaut-path?q=日本語&tab=1".to_string(),
                    title: "Ümlaut · 日本語ドキュメント — Tab 1".to_string(),
                    scroll_x: 0.0,
                    scroll_y: 2400.0,
                    safe_to_restore: true,
                    is_pinned: true,
                    group_id: Some(1),
                },
                SavedTabEntry {
                    committed_url: "http://127.0.0.1:18923/tall.html?tab=2".to_string(),
                    title: "Tall Page #2 · 🚀 KitBW".to_string(),
                    scroll_x: 12.0,
                    scroll_y: 4200.0,
                    safe_to_restore: true,
                    is_pinned: false,
                    group_id: None,
                },
            ],
        };

        save_session_atomic(&tmp_dir, &snapshot).expect("atomic session save");

        // Simulate an interrupted update leaving a corrupt .tmp file alongside the valid session file
        let tmp_file = session_tmp_file_path(&tmp_dir);
        fs::write(&tmp_file, b"PARTIAL_INTERRUPTED_WRITE_CORRUPT").expect("write partial tmp");

        let loaded = load_session(&tmp_dir);
        assert!(
            !tmp_file.exists(),
            "Leftover .tmp file should be cleaned up on load"
        );
        match loaded {
            SessionLoadOutcome::Loaded {
                snapshot: s,
                skipped_invalid_tabs,
            } => {
                assert_eq!(skipped_invalid_tabs, 0);
                assert_eq!(s, snapshot);
            }
            other => panic!("Expected Loaded outcome, got {other:?}"),
        }

        remove_saved_session(&tmp_dir).expect("remove session");
        assert_eq!(load_session(&tmp_dir), SessionLoadOutcome::NoSessionFile);
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_corrupted_incompatible_oversized_and_invalid_entries() {
        // 1. Corrupted checksum
        let bad_checksum = "KITBW_SESSION\t1\nMETA\t0\t1\nTAB\t1\t0.0\t0.0\thttps://example.com\tExample\nEND\t0000000000000000\n";
        match parse_session_str(bad_checksum) {
            SessionLoadOutcome::InvalidOrIncompatible { reason } => {
                assert!(reason.contains("checksum_mismatch"));
            }
            other => panic!("Expected checksum_mismatch, got {other:?}"),
        }

        // 2. Incompatible future version
        let mut future_body =
            "KITBW_SESSION\t99\nMETA\t0\t1\nTAB\t1\t0.0\t0.0\thttps://example.com\tExample\n"
                .to_string();
        let sum = fnv1a_64(future_body.as_bytes());
        future_body.push_str(&format!("END\t{sum:016X}\n"));
        match parse_session_str(&future_body) {
            SessionLoadOutcome::InvalidOrIncompatible { reason } => {
                assert!(reason.contains("incompatible_session_version"));
            }
            other => panic!("Expected incompatible_session_version, got {other:?}"),
        }

        // 3. Invalid scheme / oversized URL rejected without truncation while valid siblings survive
        let oversized_url = format!(
            "https://example.com/{}",
            "a".repeat(MAX_HISTORY_URL_BYTES + 10)
        );
        let mut mixed_body = format!(
            "KITBW_SESSION\t1\nMETA\t2\t4\n\
             TAB\t1\t0.0\t0.0\tjavascript:alert(1)\tForbidden\n\
             TAB\t1\t0.0\t0.0\t{oversized_url}\tOversizedUrl\n\
             TAB\t0\t0.0\t0.0\thttps://example.com/post\tNonIdempotentPost\n\
             TAB\t1\t0.0\t1800.0\thttps://example.com/valid\tValid Surviving Tab\n"
        );
        let mixed_sum = fnv1a_64(mixed_body.as_bytes());
        mixed_body.push_str(&format!("END\t{mixed_sum:016X}\n"));
        match parse_session_str(&mixed_body) {
            SessionLoadOutcome::Loaded {
                snapshot,
                skipped_invalid_tabs,
            } => {
                assert_eq!(skipped_invalid_tabs, 3);
                assert_eq!(snapshot.tabs.len(), 1);
                assert_eq!(snapshot.active_index, 0);
                assert_eq!(snapshot.tabs[0].committed_url, "https://example.com/valid");
                assert_eq!(snapshot.tabs[0].scroll_y, 1800.0);
            }
            other => panic!("Expected Loaded with 1 surviving valid tab, got {other:?}"),
        }
    }

    #[test]
    fn test_capture_excludes_post_and_blank_tabs() {
        let mut mgr = TabManager::new();
        // Tab 1: normal GET tab with scroll
        let u1 = "https://example.com/page1".to_string();
        mgr.active_tab_mut().begin_navigation(u1.clone());
        mgr.active_tab_mut().update_committed_url(u1.clone());
        mgr.active_tab_mut().title = "Page 1".to_string();
        mgr.active_tab_mut()
            .history
            .record_commit(&u1, Some("Page 1"), false, false);
        mgr.active_tab_mut().update_saved_scroll(&u1, 0.0, 1200.0);

        // Tab 2: non-reconstructible POST tab
        mgr.add_blank_tab(true);
        let u2 = "https://example.com/submit".to_string();
        mgr.active_tab_mut().begin_navigation(u2.clone());
        mgr.active_tab_mut().update_committed_url(u2.clone());
        mgr.active_tab_mut()
            .history
            .mark_pending_non_idempotent_post();
        mgr.active_tab_mut()
            .history
            .record_commit(&u2, Some("POST Result"), false, false);

        // Tab 3: blank new tab
        mgr.add_blank_tab(true);

        let snap = capture_session_from_tabs(&mgr);
        assert_eq!(snap.tabs.len(), 1);
        assert_eq!(snap.tabs[0].committed_url, "https://example.com/page1");
        assert_eq!(snap.tabs[0].scroll_y, 1200.0);
    }

    #[test]
    fn test_101_session_loads_cleanly_and_group_and_clean_exit_roundtrip() {
        let body_101 =
            "KITBW_SESSION\t1\nMETA\t0\t1\nTAB\t1\t0\t120\thttps://example.com/a\tPage A\n";
        let legacy_101 = format!("{body_101}END\t{:016x}\n", fnv1a_64(body_101.as_bytes()));
        let parsed = match parse_session_str(&legacy_101) {
            SessionLoadOutcome::Loaded { snapshot, .. } => snapshot,
            other => panic!("1.0.1 session must parse: {other:?}"),
        };
        assert!(parsed.clean_exit);
        assert!(parsed.groups.is_empty());
        assert_eq!(parsed.tabs.len(), 1);
        assert_eq!(parsed.tabs[0].group_id, None);

        let snap = SessionSnapshot {
            version: SESSION_FORMAT_VERSION,
            active_index: 0,
            clean_exit: false,
            groups: vec![SavedTabGroup {
                id: 1,
                title: "Research".to_string(),
                color: crate::tabs::TabGroupColor::Mint,
                collapsed: true,
            }],
            tabs: vec![SavedTabEntry {
                committed_url: "https://example.com/r".to_string(),
                title: "Research Tab".to_string(),
                scroll_x: 0.0,
                scroll_y: 42.0,
                safe_to_restore: true,
                is_pinned: false,
                group_id: Some(1),
            }],
            workspaces: Vec::new(),
        };
        let ser = serialize_session(&snap);
        let SessionLoadOutcome::Loaded { snapshot: rt, .. } = parse_session_str(&ser) else {
            panic!("roundtrip 1.1.0 session must parse");
        };
        assert!(!rt.clean_exit);
        assert_eq!(rt.groups.len(), 1);
        assert_eq!(rt.groups[0].title, "Research");
        assert!(rt.groups[0].collapsed);
        assert_eq!(rt.tabs[0].group_id, Some(1));
    }
}
