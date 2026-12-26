use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

use crate::session::is_valid_restorable_http_url;
use crate::tabs::{MAX_HISTORY_TITLE_BYTES, MAX_HISTORY_URL_BYTES};
use crate::url::fallback_title_for_url;

/// Magic header and schema version for the profile-scoped bookmarks file.
pub const BOOKMARKS_MAGIC: &str = "KITBW_BOOKMARKS";
pub const BOOKMARKS_FORMAT_VERSION: u32 = 1;
/// Maximum accepted bookmarks file size on disk (`128 KiB`).
pub const MAX_BOOKMARKS_FILE_BYTES: u64 = 128 * 1024;
/// Maximum number of saved bookmarks per profile (`256`).
pub const MAX_BOOKMARKS_COUNT: usize = 256;
pub const BOOKMARKS_FILE_NAME: &str = "kitbw_bookmarks_v1.dat";
pub const BOOKMARKS_TMP_FILE_NAME: &str = "kitbw_bookmarks_v1.dat.tmp";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BookmarkEntry {
    pub url: String,
    pub title: String,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BookmarkImportSummary {
    pub imported_count: usize,
    pub duplicate_skipped: usize,
    pub invalid_skipped: usize,
    pub folder_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookmarksLoadOutcome {
    NoBookmarksFile,
    EmptyBookmarks,
    Loaded {
        entries: Vec<BookmarkEntry>,
        skipped_invalid_entries: usize,
    },
    InvalidOrIncompatible {
        reason: String,
    },
}

pub fn bookmarks_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(BOOKMARKS_FILE_NAME)
}

pub fn bookmarks_tmp_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(BOOKMARKS_TMP_FILE_NAME)
}

pub fn sanitize_bookmark_title(raw_title: &str, fallback_url: &str) -> String {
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
    let mut end = MAX_HISTORY_TITLE_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].to_string()
}

/// Validates and normalizes a bookmark URL.
/// Rejects empty strings, non-HTTP(S) schemes, control characters, and URLs exceeding `MAX_HISTORY_URL_BYTES`
/// without truncating them into a different destination.
pub fn normalize_bookmark_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Bookmark URL cannot be empty.".to_string());
    }
    if trimmed.len() > MAX_HISTORY_URL_BYTES {
        return Err(format!(
            "Bookmark URL exceeds maximum length ({} > {MAX_HISTORY_URL_BYTES} bytes).",
            trimmed.len()
        ));
    }
    if !is_valid_restorable_http_url(trimmed) {
        return Err(
            "Invalid bookmark URL. Only valid HTTP and HTTPS addresses are supported.".to_string(),
        );
    }
    Ok(trimmed.to_string())
}

/// Canonical URL comparison for duplicate detection.
pub fn bookmark_urls_match(a: &str, b: &str) -> bool {
    let na = a.trim().trim_end_matches('/');
    let nb = b.trim().trim_end_matches('/');
    !na.is_empty() && na.eq_ignore_ascii_case(nb)
}

pub fn serialize_bookmarks(entries: &[BookmarkEntry]) -> String {
    let mut body = String::with_capacity(128 + entries.len() * 128);
    body.push_str(&format!("{BOOKMARKS_MAGIC}\t{BOOKMARKS_FORMAT_VERSION}\n"));
    body.push_str(&format!("META\t{}\n", entries.len()));
    for entry in entries {
        if entry.folder.is_empty() {
            body.push_str(&format!("BM\t{}\t{}\n", entry.url, entry.title));
        } else {
            body.push_str(&format!(
                "BM\t{}\t{}\t{}\n",
                entry.url, entry.title, entry.folder
            ));
        }
    }
    let checksum = fnv1a_64(body.as_bytes());
    body.push_str(&format!("END\t{checksum:016X}\n"));
    body
}

/// Atomically writes `entries` to `<profile_dir>\kitbw_bookmarks_v1.dat` via `kitbw_bookmarks_v1.dat.tmp`,
/// flushing to disk before calling `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
/// If any write or replacement step fails, removes `.tmp` and preserves the last valid committed file on disk.
pub fn save_bookmarks_atomic(profile_dir: &Path, entries: &[BookmarkEntry]) -> Result<(), String> {
    let final_path = bookmarks_file_path(profile_dir);
    let tmp_path = bookmarks_tmp_file_path(profile_dir);

    if entries.len() > MAX_BOOKMARKS_COUNT {
        return Err(format!(
            "Bookmark count ({}) exceeds maximum capacity ({MAX_BOOKMARKS_COUNT}).",
            entries.len()
        ));
    }

    let serialized = serialize_bookmarks(entries);
    if serialized.len() as u64 > MAX_BOOKMARKS_FILE_BYTES {
        return Err(format!(
            "Serialized bookmarks size ({} bytes) exceeds maximum allowed ({MAX_BOOKMARKS_FILE_BYTES} bytes).",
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
                    "Unable to save bookmarks: failed to open temporary file '{}': {e}",
                    tmp_path.display()
                )
            })?;
        tmp_file.write_all(serialized.as_bytes()).map_err(|e| {
            format!("Unable to save bookmarks: failed to write temporary file: {e}")
        })?;
        tmp_file.sync_all().map_err(|e| {
            format!("Unable to save bookmarks: failed to flush temporary file: {e}")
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
                "Unable to save bookmarks: atomic file replacement failed ('{}' -> '{}'): {e}",
                src_tmp.display(),
                dst_final.display()
            )
        })
    }
}

pub fn load_bookmarks(profile_dir: &Path) -> BookmarksLoadOutcome {
    let tmp_path = bookmarks_tmp_file_path(profile_dir);
    if tmp_path.is_file() {
        // Clean up any incomplete .tmp file from an interrupted save while preserving the committed file.
        let _ = fs::remove_file(&tmp_path);
    }

    let final_path = bookmarks_file_path(profile_dir);
    let meta = match fs::metadata(&final_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return BookmarksLoadOutcome::NoBookmarksFile;
        }
        Err(err) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: format!("metadata_error: {err}"),
            };
        }
    };

    if !meta.is_file() {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "bookmarks_path_not_a_regular_file".to_string(),
        };
    }

    if meta.len() > MAX_BOOKMARKS_FILE_BYTES {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_bookmarks_file ({} bytes > {MAX_BOOKMARKS_FILE_BYTES} max)",
                meta.len()
            ),
        };
    }

    let mut file = match File::open(&final_path) {
        Ok(f) => f,
        Err(err) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: format!("open_error: {err}"),
            };
        }
    };

    let mut raw_bytes = Vec::with_capacity(meta.len() as usize);
    if let Err(err) = file.read_to_end(&mut raw_bytes) {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!("read_error: {err}"),
        };
    }

    let content = match String::from_utf8(raw_bytes) {
        Ok(s) => s,
        Err(_) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_utf8_encoding".to_string(),
            };
        }
    };

    parse_bookmarks_str(&content)
}

pub fn parse_bookmarks_str(content: &str) -> BookmarksLoadOutcome {
    if content.len() as u64 > MAX_BOOKMARKS_FILE_BYTES {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "oversized_bookmarks_payload ({} bytes > {MAX_BOOKMARKS_FILE_BYTES} max)",
                content.len()
            ),
        };
    }

    let Some(end_pos) = content.rfind("END\t") else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "missing_end_checksum_record".to_string(),
        };
    };

    let body_part = &content[..end_pos];
    let end_line = content[end_pos..].trim();
    let Some(hex_checksum) = end_line.strip_prefix("END\t") else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_end_record".to_string(),
        };
    };

    let expected_sum = match u64::from_str_radix(hex_checksum.trim(), 16) {
        Ok(v) => v,
        Err(_) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_checksum_hex".to_string(),
            };
        }
    };

    let actual_sum = fnv1a_64(body_part.as_bytes());
    if actual_sum != expected_sum {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "checksum_mismatch (expected {expected_sum:016X}, actual {actual_sum:016X})"
            ),
        };
    }

    let mut lines = body_part.lines();
    let Some(header_line) = lines.next() else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "empty_bookmarks_file".to_string(),
        };
    };

    let Some((magic, ver_str)) = header_line.split_once('\t') else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_magic_header".to_string(),
        };
    };

    if magic != BOOKMARKS_MAGIC {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!("unrecognized_magic_header '{magic}'"),
        };
    }

    let version = match ver_str.trim().parse::<u32>() {
        Ok(v) => v,
        Err(_) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: format!("invalid_version_number '{ver_str}'"),
            };
        }
    };

    if version != BOOKMARKS_FORMAT_VERSION {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "incompatible_bookmarks_version (found v{version}, supported v{BOOKMARKS_FORMAT_VERSION})"
            ),
        };
    }

    let Some(meta_line) = lines.next() else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "missing_meta_record".to_string(),
        };
    };

    let mut meta_parts = meta_line.split('\t');
    if meta_parts.next() != Some("META") {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "malformed_meta_tag".to_string(),
        };
    }
    let Some(declared_count_s) = meta_parts.next() else {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: "missing_bookmark_count".to_string(),
        };
    };
    let declared_count = match declared_count_s.trim().parse::<usize>() {
        Ok(c) => c,
        Err(_) => {
            return BookmarksLoadOutcome::InvalidOrIncompatible {
                reason: "invalid_declared_bookmark_count".to_string(),
            };
        }
    };

    if declared_count > MAX_BOOKMARKS_COUNT {
        return BookmarksLoadOutcome::InvalidOrIncompatible {
            reason: format!(
                "declared_bookmark_count_exceeds_bound ({declared_count} > {MAX_BOOKMARKS_COUNT})"
            ),
        };
    }

    let mut entries: Vec<BookmarkEntry> = Vec::with_capacity(declared_count);
    let mut skipped_invalid = 0usize;

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if entries.len() >= MAX_BOOKMARKS_COUNT {
            skipped_invalid += 1;
            continue;
        }
        let mut parts = line.splitn(4, '\t');
        let (Some(tag), Some(url_s), Some(title_s)) = (parts.next(), parts.next(), parts.next())
        else {
            skipped_invalid += 1;
            continue;
        };
        let folder_s = parts.next().unwrap_or("").trim();
        if tag != "BM" {
            skipped_invalid += 1;
            continue;
        }
        if !is_valid_restorable_http_url(url_s) || title_s.len() > MAX_HISTORY_TITLE_BYTES {
            skipped_invalid += 1;
            continue;
        }
        let clean_url = url_s.trim().to_string();
        let clean_title = sanitize_bookmark_title(title_s, &clean_url);
        let clean_folder = sanitize_bookmark_folder(folder_s);
        // Deduplicate on load so corrupted/hand-edited files cannot introduce duplicate URLs
        if let Some(existing) = entries
            .iter_mut()
            .find(|e| bookmark_urls_match(&e.url, &clean_url))
        {
            existing.title = clean_title;
            if !clean_folder.is_empty() {
                existing.folder = clean_folder;
            }
            skipped_invalid += 1;
            continue;
        }
        entries.push(BookmarkEntry {
            url: clean_url,
            title: clean_title,
            folder: clean_folder,
        });
    }

    if entries.is_empty() {
        return BookmarksLoadOutcome::EmptyBookmarks;
    }

    BookmarksLoadOutcome::Loaded {
        entries,
        skipped_invalid_entries: skipped_invalid,
    }
}

/// On-demand, profile-scoped bookmark manager.
/// Starts unloaded (`loaded: false`) with zero heap allocations and zero disk I/O until
/// a page commits or the user interacts with bookmarks (`Ctrl+D`, star button, or bookmarks panel).
#[derive(Debug, Clone)]
pub struct BookmarkStore {
    loaded: bool,
    entries: Vec<BookmarkEntry>,
    last_load_error: Option<String>,
}

impl BookmarkStore {
    pub fn new_unloaded() -> Self {
        Self {
            loaded: false,
            entries: Vec::new(),
            last_load_error: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn entries(&self) -> &[BookmarkEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn approx_heap_bytes(&self) -> usize {
        self.entries
            .iter()
            .map(|e| std::mem::size_of::<BookmarkEntry>() + e.url.capacity() + e.title.capacity())
            .sum::<usize>()
            + self.last_load_error.as_ref().map_or(0, |s| s.capacity())
    }

    #[allow(dead_code)]
    pub fn last_load_error(&self) -> Option<&str> {
        self.last_load_error.as_deref()
    }

    /// Loads bookmarks from `<profile_dir>\kitbw_bookmarks_v1.dat` on demand if not already loaded.
    /// Returns `Some(BookmarksLoadOutcome)` on the transition from unloaded -> loaded, or `None` if already loaded.
    pub fn ensure_loaded(&mut self, profile_dir: &Path) -> Option<BookmarksLoadOutcome> {
        if self.loaded {
            return None;
        }
        self.loaded = true;
        let outcome = load_bookmarks(profile_dir);
        match &outcome {
            BookmarksLoadOutcome::NoBookmarksFile | BookmarksLoadOutcome::EmptyBookmarks => {
                self.entries.clear();
                self.last_load_error = None;
            }
            BookmarksLoadOutcome::Loaded { entries, .. } => {
                self.entries.clone_from(entries);
                self.last_load_error = None;
            }
            BookmarksLoadOutcome::InvalidOrIncompatible { reason } => {
                self.entries.clear();
                self.last_load_error = Some(reason.clone());
            }
        }
        Some(outcome)
    }

    pub fn find_index_by_url(&self, url: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| bookmark_urls_match(&e.url, url))
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.find_index_by_url(url).is_some()
    }

    /// Case-insensitive search across both bookmark title and URL (supports full Unicode).
    /// Returns indices into `self.entries()` matching `query`.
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

    /// Adds a new bookmark or updates an existing bookmark matching `raw_url`, persisting atomically.
    /// If saving to disk fails, rolls back in-memory changes so memory and disk stay consistent and the
    /// last valid committed file on disk is preserved.
    /// Returns `Ok((index, was_created))` on success.
    pub fn upsert_and_save(
        &mut self,
        profile_dir: &Path,
        raw_url: &str,
        raw_title: &str,
    ) -> Result<(usize, bool), String> {
        let _ = self.ensure_loaded(profile_dir);
        let clean_url = normalize_bookmark_url(raw_url)?;
        let clean_title = sanitize_bookmark_title(raw_title, &clean_url);

        let previous_entries = self.entries.clone();
        let (target_idx, was_created) = if let Some(existing_idx) =
            self.find_index_by_url(&clean_url)
        {
            self.entries[existing_idx].url = clean_url;
            self.entries[existing_idx].title = clean_title;
            (existing_idx, false)
        } else {
            if self.entries.len() >= MAX_BOOKMARKS_COUNT {
                return Err(format!(
                    "Bookmark limit ({MAX_BOOKMARKS_COUNT} bookmarks) reached. Remove an existing bookmark before adding a new one."
                ));
            }
            self.entries.push(BookmarkEntry {
                url: clean_url,
                title: clean_title,
                folder: String::new(),
            });
            (self.entries.len() - 1, true)
        };

        if let Err(err) = save_bookmarks_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            return Err(err);
        }

        Ok((target_idx, was_created))
    }

    /// Edits the bookmark at `index` with a new URL and title, preventing duplicate URLs and persisting atomically.
    /// Rolls back in-memory state if the atomic disk write fails.
    pub fn edit_at_and_save(
        &mut self,
        profile_dir: &Path,
        index: usize,
        raw_url: &str,
        raw_title: &str,
    ) -> Result<usize, String> {
        let _ = self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Selected bookmark no longer exists.".to_string());
        }
        let clean_url = normalize_bookmark_url(raw_url)?;
        let clean_title = sanitize_bookmark_title(raw_title, &clean_url);

        let previous_entries = self.entries.clone();
        let final_idx = if let Some(dup_idx) = self
            .entries
            .iter()
            .position(|e| bookmark_urls_match(&e.url, &clean_url))
        {
            if dup_idx == index {
                self.entries[index].url = clean_url;
                self.entries[index].title = clean_title;
                index
            } else {
                // Merge into existing entry with the same canonical URL so duplicates never occur
                self.entries[dup_idx].url = clean_url;
                self.entries[dup_idx].title = clean_title;
                self.entries.remove(index);
                if index < dup_idx {
                    dup_idx - 1
                } else {
                    dup_idx
                }
            }
        } else {
            self.entries[index].url = clean_url;
            self.entries[index].title = clean_title;
            index
        };

        if let Err(err) = save_bookmarks_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            return Err(err);
        }

        Ok(final_idx)
    }

    /// Removes the bookmark at `index` and persists the updated store atomically.
    /// Rolls back in-memory state if the atomic disk write fails.
    pub fn remove_at_and_save(
        &mut self,
        profile_dir: &Path,
        index: usize,
    ) -> Result<BookmarkEntry, String> {
        let _ = self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Selected bookmark no longer exists.".to_string());
        }
        let previous_entries = self.entries.clone();
        let removed = self.entries.remove(index);
        if let Err(err) = save_bookmarks_atomic(profile_dir, &self.entries) {
            self.entries = previous_entries;
            return Err(err);
        }
        Ok(removed)
    }

    /// Removes the bookmark matching `url` and persists atomically.
    #[allow(dead_code)]
    pub fn remove_by_url_and_save(
        &mut self,
        profile_dir: &Path,
        url: &str,
    ) -> Result<Option<BookmarkEntry>, String> {
        let _ = self.ensure_loaded(profile_dir);
        let Some(idx) = self.find_index_by_url(url) else {
            return Ok(None);
        };
        self.remove_at_and_save(profile_dir, idx).map(Some)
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
    fn test_bookmarks_on_demand_crud_unicode_search_and_deduplication() {
        let tmp_dir =
            std::env::temp_dir().join(format!("kitbw_unit_bookmarks_crud_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let mut store = BookmarkStore::new_unloaded();
        assert!(!store.is_loaded());

        // 1. Add ASCII + Unicode bookmarks
        let (idx0, created0) = store
            .upsert_and_save(
                &tmp_dir,
                "https://www.rust-lang.org/learn",
                "Rust Programming Language",
            )
            .expect("add rust bookmark");
        assert!(store.is_loaded());
        assert_eq!(idx0, 0);
        assert!(created0);

        let (idx1, created1) = store
            .upsert_and_save(
                &tmp_dir,
                "https://example.com/ümlaut?q=日本語",
                "Ümlaut · 日本語リファレンス",
            )
            .expect("add unicode bookmark");
        assert_eq!(idx1, 1);
        assert!(created1);
        assert_eq!(store.entries().len(), 2);

        // 2. Duplicate URL updates in place instead of creating a duplicate entry
        let (idx_dup, created_dup) = store
            .upsert_and_save(
                &tmp_dir,
                "https://www.rust-lang.org/learn/",
                "Rust Learn (Updated Title)",
            )
            .expect("upsert duplicate url");
        assert_eq!(idx_dup, 0);
        assert!(!created_dup);
        assert_eq!(store.entries().len(), 2);
        assert_eq!(store.entries()[0].title, "Rust Learn (Updated Title)");

        // 3. Search by title and URL (ASCII and Unicode)
        assert_eq!(store.search_indices("updated"), vec![0]);
        assert_eq!(store.search_indices("rust-lang.org"), vec![0]);
        assert_eq!(store.search_indices("日本語"), vec![1]);
        assert_eq!(store.search_indices("ümlaut"), vec![1]);
        assert!(store.search_indices("nonexistent_query_xyz").is_empty());

        // 4. Edit entry 1's title and URL
        let edited_idx = store
            .edit_at_and_save(
                &tmp_dir,
                1,
                "https://example.com/ümlaut-edited?q=日本語",
                "Edited · 日本語タイトル",
            )
            .expect("edit bookmark 1");
        assert_eq!(edited_idx, 1);
        assert!(store.is_bookmarked("https://example.com/ümlaut-edited?q=日本語"));
        assert!(!store.is_bookmarked("https://example.com/ümlaut?q=日本語"));

        // 5. Simulate restart by creating a new unloaded BookmarkStore and loading from disk
        let mut reloaded = BookmarkStore::new_unloaded();
        assert!(!reloaded.is_loaded());
        let outcome = reloaded.ensure_loaded(&tmp_dir).expect("first load");
        assert!(matches!(outcome, BookmarksLoadOutcome::Loaded { .. }));
        assert_eq!(reloaded.entries(), store.entries());

        // 6. Remove bookmark 0 and verify persistence
        let removed = reloaded
            .remove_at_and_save(&tmp_dir, 0)
            .expect("remove bookmark 0");
        assert_eq!(removed.title, "Rust Learn (Updated Title)");
        assert_eq!(reloaded.entries().len(), 1);

        let mut after_remove = BookmarkStore::new_unloaded();
        after_remove.ensure_loaded(&tmp_dir);
        assert_eq!(after_remove.entries().len(), 1);
        assert_eq!(after_remove.entries()[0].title, "Edited · 日本語タイトル");

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_bookmarks_corrupted_incompatible_invalid_urls_and_failed_write_preservation() {
        let tmp_dir =
            std::env::temp_dir().join(format!("kitbw_unit_bookmarks_fault_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        // 1. Reject invalid schemes and oversized URLs
        let mut store = BookmarkStore::new_unloaded();
        assert!(
            store
                .upsert_and_save(&tmp_dir, "javascript:alert(1)", "XSS")
                .is_err()
        );
        assert!(
            store
                .upsert_and_save(&tmp_dir, "file:///C:/Windows/win.ini", "Local")
                .is_err()
        );
        let long_url = format!(
            "https://example.com/{}",
            "a".repeat(MAX_HISTORY_URL_BYTES + 5)
        );
        assert!(
            store
                .upsert_and_save(&tmp_dir, &long_url, "TooLong")
                .is_err()
        );

        // 2. Save a valid baseline bookmark file
        store
            .upsert_and_save(&tmp_dir, "https://example.com/preserved", "Preserved Entry")
            .expect("save valid baseline");

        // 3. Simulate a failed write by making the .tmp path a directory so opening .tmp for write fails
        let tmp_file_path = bookmarks_tmp_file_path(&tmp_dir);
        fs::create_dir_all(&tmp_file_path).expect("block .tmp path with directory");

        let failed_res = store.upsert_and_save(
            &tmp_dir,
            "https://example.com/should-not-commit",
            "Should Fail",
        );
        assert!(
            failed_res.is_err(),
            "Write must fail when .tmp is blocked by a directory"
        );
        // In-memory state must have rolled back to the 1 preserved entry
        assert_eq!(store.entries().len(), 1);
        assert_eq!(store.entries()[0].url, "https://example.com/preserved");

        // Remove the blocking directory at .tmp and verify the last valid committed file on disk is intact
        fs::remove_dir_all(&tmp_file_path).expect("remove blocking .tmp dir");
        let mut check_disk = BookmarkStore::new_unloaded();
        check_disk.ensure_loaded(&tmp_dir);
        assert_eq!(check_disk.entries().len(), 1);
        assert_eq!(check_disk.entries()[0].url, "https://example.com/preserved");
        assert_eq!(check_disk.entries()[0].title, "Preserved Entry");

        // 4. Corrupted checksum handling
        let bad_checksum = "KITBW_BOOKMARKS\t1\nMETA\t1\nBM\thttps://example.com\tExample\nEND\t0000000000000000\n";
        match parse_bookmarks_str(bad_checksum) {
            BookmarksLoadOutcome::InvalidOrIncompatible { reason } => {
                assert!(reason.contains("checksum_mismatch"));
            }
            other => panic!("Expected checksum_mismatch, got {other:?}"),
        }

        // 5. Incompatible version handling
        let mut future_body =
            "KITBW_BOOKMARKS\t99\nMETA\t1\nBM\thttps://example.com\tExample\n".to_string();
        let sum = fnv1a_64(future_body.as_bytes());
        future_body.push_str(&format!("END\t{sum:016X}\n"));
        match parse_bookmarks_str(&future_body) {
            BookmarksLoadOutcome::InvalidOrIncompatible { reason } => {
                assert!(reason.contains("incompatible_bookmarks_version"));
            }
            other => panic!("Expected incompatible_bookmarks_version, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_bookmark_html_export_and_import_roundtrip_folders_unicode_and_validation() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "kitbw_bookmarks_html_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let mut store = BookmarkStore::new_unloaded();
        store
            .upsert_and_save(&tmp_dir, "https://example.com/existing", "Existing")
            .expect("add existing");

        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><A HREF="https://example.com/existing">Duplicate Existing</A>
    <DT><A HREF="javascript:alert(1)">Bad Script</A>
    <DT><H3>Türkçe &amp; Dev</H3>
    <DL><p>
        <DT><A HREF="https://doc.rust-lang.org/book/">Rust Kitabı — Türkçe</A>
        <DT><A HREF="https://example.com/q?a=1&amp;b=2">Query &lt;Test&gt;</A>
    </DL><p>
</DL><p>"#;

        let summary = store
            .import_bookmarks_html(&tmp_dir, html)
            .expect("import html");
        assert_eq!(summary.imported_count, 2);
        assert_eq!(summary.duplicate_skipped, 1);
        assert_eq!(summary.invalid_skipped, 1);
        assert_eq!(summary.folder_count, 1);
        assert_eq!(store.entries().len(), 3);
        assert_eq!(store.entries()[1].folder, "Türkçe & Dev");
        assert_eq!(store.entries()[1].title, "Rust Kitabı — Türkçe");
        assert_eq!(store.entries()[2].url, "https://example.com/q?a=1&b=2");
        assert_eq!(store.entries()[2].title, "Query <Test>");

        let exported = export_bookmarks_html(store.entries());
        assert!(exported.contains("<H3>Türkçe &amp; Dev</H3>"));
        assert!(exported.contains("https://doc.rust-lang.org/book/"));
        assert!(exported.contains("Query &lt;Test&gt;"));

        let mut reimported_store = BookmarkStore::new_unloaded();
        let res2 = reimported_store
            .import_bookmarks_html(&tmp_dir, &exported)
            .expect("reimport exported");
        assert_eq!(res2.duplicate_skipped, 3);
        assert_eq!(res2.imported_count, 0);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

#[allow(clippy::items_after_test_module)]
pub fn sanitize_bookmark_folder(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.len() <= 96 {
        trimmed.to_string()
    } else {
        let mut end = 96;
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        trimmed[..end].to_string()
    }
}

fn escape_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            let entity = &after[1..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "#39" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn extract_href_attr(tag_attrs: &str) -> Option<String> {
    let lower = tag_attrs.to_ascii_lowercase();
    let idx = lower.find("href")?;
    let mut after = tag_attrs[idx + 4..].trim_start();
    if !after.starts_with('=') {
        return None;
    }
    after = after[1..].trim_start();
    if let Some(q) = after.chars().next().filter(|&c| c == '"' || c == '\'') {
        let rest = &after[1..];
        let end = rest.find(q)?;
        Some(decode_html_entities(&rest[..end]))
    } else {
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        Some(decode_html_entities(&after[..end]))
    }
}

pub fn export_bookmarks_html(entries: &[BookmarkEntry]) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- This is an automatically generated file.\n\
              It will be read and overwritten.\n\
              DO NOT EDIT! -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n\
         <H1>Bookmarks</H1>\n\
         <DL><p>\n",
    );
    let mut unfoldered = Vec::new();
    let mut folder_order: Vec<String> = Vec::new();
    let mut by_folder: std::collections::HashMap<String, Vec<&BookmarkEntry>> =
        std::collections::HashMap::new();
    for entry in entries {
        if entry.folder.is_empty() {
            unfoldered.push(entry);
        } else {
            if !by_folder.contains_key(&entry.folder) {
                folder_order.push(entry.folder.clone());
            }
            by_folder
                .entry(entry.folder.clone())
                .or_default()
                .push(entry);
        }
    }
    for entry in unfoldered {
        out.push_str(&format!(
            "    <DT><A HREF=\"{}\">{}</A>\n",
            escape_html_text(&entry.url),
            escape_html_text(&entry.title)
        ));
    }
    for folder in folder_order {
        out.push_str(&format!(
            "    <DT><H3>{}</H3>\n    <DL><p>\n",
            escape_html_text(&folder)
        ));
        if let Some(items) = by_folder.get(&folder) {
            for entry in items {
                out.push_str(&format!(
                    "        <DT><A HREF=\"{}\">{}</A>\n",
                    escape_html_text(&entry.url),
                    escape_html_text(&entry.title)
                ));
            }
        }
        out.push_str("    </DL><p>\n");
    }
    out.push_str("</DL><p>\n");
    out
}

impl BookmarkStore {
    pub fn import_bookmarks_html(
        &mut self,
        profile_dir: &Path,
        html: &str,
    ) -> Result<BookmarkImportSummary, String> {
        self.ensure_loaded(profile_dir);
        let mut summary = BookmarkImportSummary::default();
        let previous = self.entries.clone();
        let mut folder_stack: Vec<String> = Vec::new();
        let mut pending_folder: Option<String> = None;
        let mut seen_folders: std::collections::HashSet<String> = std::collections::HashSet::new();

        let lower = html.to_ascii_lowercase();
        let mut pos = 0usize;
        while pos < html.len() {
            let Some(rel_lt) = html[pos..].find('<') else {
                break;
            };
            let tag_start = pos + rel_lt;
            let Some(rel_gt) = html[tag_start..].find('>') else {
                break;
            };
            let tag_end = tag_start + rel_gt;
            let tag_inner = &html[tag_start + 1..tag_end];
            let tag_lower = lower[tag_start + 1..tag_end].trim_start();

            if tag_lower.starts_with("dl") && !tag_lower.starts_with("dl/") {
                if let Some(f) = pending_folder.take() {
                    folder_stack.push(f);
                } else {
                    folder_stack.push(String::new());
                }
            } else if tag_lower.starts_with("/dl") {
                if !folder_stack.is_empty() {
                    folder_stack.pop();
                }
                pending_folder = None;
            } else if tag_lower.starts_with("h3") {
                if let Some(close_rel) = lower[tag_end + 1..].find("</h3") {
                    let raw_folder = &html[tag_end + 1..tag_end + 1 + close_rel];
                    let clean = sanitize_bookmark_folder(&decode_html_entities(&strip_html_tags(
                        raw_folder,
                    )));
                    if !clean.is_empty() {
                        pending_folder = Some(clean);
                    }
                    pos = tag_end + 1 + close_rel + 4;
                    continue;
                }
            } else if tag_lower.starts_with("a ") || tag_lower == "a" {
                let href_opt = extract_href_attr(tag_inner);
                let close_rel = lower[tag_end + 1..].find("</a");
                let raw_title = close_rel
                    .map(|c| &html[tag_end + 1..tag_end + 1 + c])
                    .unwrap_or("");
                if let Some(raw_href) = href_opt {
                    match normalize_bookmark_url(&raw_href) {
                        Ok(clean_url) => {
                            if self.find_index_by_url(&clean_url).is_some() {
                                summary.duplicate_skipped += 1;
                            } else if self.entries.len() < MAX_BOOKMARKS_COUNT {
                                let decoded_title =
                                    decode_html_entities(&strip_html_tags(raw_title));
                                let clean_title =
                                    sanitize_bookmark_title(&decoded_title, &clean_url);
                                let folder = folder_stack
                                    .iter()
                                    .filter(|f| !f.is_empty())
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("/");
                                if !folder.is_empty() && seen_folders.insert(folder.clone()) {
                                    summary.folder_count += 1;
                                }
                                self.entries.push(BookmarkEntry {
                                    url: clean_url,
                                    title: clean_title,
                                    folder,
                                });
                                summary.imported_count += 1;
                            } else {
                                summary.invalid_skipped += 1;
                            }
                        }
                        Err(_) => {
                            summary.invalid_skipped += 1;
                        }
                    }
                }
                if let Some(c) = close_rel {
                    pos = tag_end + 1 + c + 3;
                    continue;
                }
            }
            pos = tag_end + 1;
        }

        if summary.imported_count > 0
            && let Err(err) = save_bookmarks_atomic(profile_dir, &self.entries)
        {
            self.entries = previous;
            return Err(err);
        }
        Ok(summary)
    }

    pub fn import_bookmarks_chromium_json(
        &mut self,
        profile_dir: &Path,
        json: &str,
    ) -> Result<BookmarkImportSummary, String> {
        self.ensure_loaded(profile_dir);
        let root = parse_simple_json(json)
            .ok_or_else(|| "Invalid Chromium Bookmarks JSON file.".to_string())?;
        let Some(roots_obj) = json_obj_get(&root, "roots") else {
            return Err("Chromium Bookmarks JSON is missing 'roots'.".to_string());
        };

        let mut summary = BookmarkImportSummary::default();
        let previous = self.entries.clone();
        let mut seen_folders: std::collections::HashSet<String> = std::collections::HashSet::new();

        for (root_key, root_label) in [
            ("bookmark_bar", ""),
            ("other", "Other Bookmarks"),
            ("synced", "Mobile Bookmarks"),
        ] {
            if let Some(branch) = json_obj_get(roots_obj, root_key) {
                let mut stack = Vec::new();
                if !root_label.is_empty() {
                    stack.push(root_label.to_string());
                }
                self.collect_chromium_node(branch, &mut stack, &mut seen_folders, &mut summary);
            }
        }

        if summary.imported_count > 0
            && let Err(err) = save_bookmarks_atomic(profile_dir, &self.entries)
        {
            self.entries = previous;
            return Err(err);
        }
        Ok(summary)
    }

    fn collect_chromium_node(
        &mut self,
        node: &SimpleJson,
        folder_stack: &mut Vec<String>,
        seen_folders: &mut std::collections::HashSet<String>,
        summary: &mut BookmarkImportSummary,
    ) {
        let node_type = json_obj_str(node, "type").unwrap_or("");
        if node_type == "url" {
            let raw_url = json_obj_str(node, "url").unwrap_or("");
            let raw_title = json_obj_str(node, "name").unwrap_or("");
            match normalize_bookmark_url(raw_url) {
                Ok(clean_url) => {
                    if self
                        .entries
                        .iter()
                        .any(|e| bookmark_urls_match(&e.url, &clean_url))
                    {
                        summary.duplicate_skipped += 1;
                    } else if self.entries.len() < MAX_BOOKMARKS_COUNT {
                        let clean_title = sanitize_bookmark_title(raw_title, &clean_url);
                        let folder = folder_stack
                            .iter()
                            .filter(|f| !f.is_empty())
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("/");
                        if !folder.is_empty() && seen_folders.insert(folder.clone()) {
                            summary.folder_count += 1;
                        }
                        self.entries.push(BookmarkEntry {
                            url: clean_url,
                            title: clean_title,
                            folder,
                        });
                        summary.imported_count += 1;
                    } else {
                        summary.invalid_skipped += 1;
                    }
                }
                Err(_) => {
                    summary.invalid_skipped += 1;
                }
            }
            return;
        }

        if let Some(SimpleJson::Arr(children)) = json_obj_get(node, "children") {
            let pushed = if node_type == "folder" {
                let raw_name = json_obj_str(node, "name").unwrap_or("");
                let clean = sanitize_bookmark_folder(raw_name);
                // Avoid duplicating the top-level "Bookmarks bar" folder name
                if !clean.is_empty()
                    && !clean.eq_ignore_ascii_case("Bookmarks bar")
                    && !clean.eq_ignore_ascii_case("Favorites bar")
                    && !clean.eq_ignore_ascii_case("Other bookmarks")
                    && !clean.eq_ignore_ascii_case("Other favorites")
                {
                    folder_stack.push(clean);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            for child in children {
                self.collect_chromium_node(child, folder_stack, seen_folders, summary);
            }
            if pushed {
                folder_stack.pop();
            }
        }
    }
}

pub fn detect_chromium_bookmark_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let Ok(local_app_data) = std::env::var("LOCALAPPDATA") else {
        return (None, None);
    };
    let base = PathBuf::from(local_app_data);
    let chrome = base.join("Google\\Chrome\\User Data\\Default\\Bookmarks");
    let edge = base.join("Microsoft\\Edge\\User Data\\Default\\Bookmarks");
    (
        chrome.is_file().then_some(chrome),
        edge.is_file().then_some(edge),
    )
}

pub fn detect_brave_bookmark_path() -> Option<PathBuf> {
    let local_app_data = std::env::var("LOCALAPPDATA").ok()?;
    let brave = PathBuf::from(local_app_data)
        .join("BraveSoftware\\Brave-Browser\\User Data\\Default\\Bookmarks");
    brave.is_file().then_some(brave)
}

enum SimpleJson {
    Obj(Vec<(String, SimpleJson)>),
    Arr(Vec<SimpleJson>),
    Str(String),
    Other,
}

fn json_obj_get<'a>(val: &'a SimpleJson, key: &str) -> Option<&'a SimpleJson> {
    let SimpleJson::Obj(pairs) = val else {
        return None;
    };
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn json_obj_str<'a>(val: &'a SimpleJson, key: &str) -> Option<&'a str> {
    match json_obj_get(val, key) {
        Some(SimpleJson::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn parse_simple_json(input: &str) -> Option<SimpleJson> {
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    parse_json_val(bytes, &mut pos, 0)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && b[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn parse_json_str(b: &[u8], pos: &mut usize) -> Option<String> {
    if b.get(*pos) != Some(&b'"') {
        return None;
    }
    *pos += 1;
    let mut out = String::new();
    while *pos < b.len() {
        let ch = b[*pos];
        if ch == b'"' {
            *pos += 1;
            return Some(out);
        }
        if ch == b'\\' {
            *pos += 1;
            let esc = *b.get(*pos)?;
            *pos += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\x08'),
                b'f' => out.push('\x0c'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    if *pos + 4 <= b.len() {
                        let hex = std::str::from_utf8(&b[*pos..*pos + 4]).ok()?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        if let Some(c) = char::from_u32(code) {
                            out.push(c);
                        }
                        *pos += 4;
                    }
                }
                _ => out.push(esc as char),
            }
        } else {
            let start = *pos;
            while *pos < b.len() && b[*pos] != b'"' && b[*pos] != b'\\' {
                *pos += 1;
            }
            out.push_str(&String::from_utf8_lossy(&b[start..*pos]));
        }
    }
    None
}

fn parse_json_val(b: &[u8], pos: &mut usize, depth: usize) -> Option<SimpleJson> {
    if depth > 32 {
        return None;
    }
    skip_ws(b, pos);
    let ch = *b.get(*pos)?;
    match ch {
        b'"' => Some(SimpleJson::Str(parse_json_str(b, pos)?)),
        b'{' => {
            *pos += 1;
            let mut pairs = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b'}') {
                *pos += 1;
                return Some(SimpleJson::Obj(pairs));
            }
            loop {
                skip_ws(b, pos);
                let key = parse_json_str(b, pos)?;
                skip_ws(b, pos);
                if b.get(*pos) != Some(&b':') {
                    return None;
                }
                *pos += 1;
                let val = parse_json_val(b, pos, depth + 1)?;
                pairs.push((key, val));
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(&b',') => *pos += 1,
                    Some(&b'}') => {
                        *pos += 1;
                        return Some(SimpleJson::Obj(pairs));
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *pos += 1;
            let mut items = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b']') {
                *pos += 1;
                return Some(SimpleJson::Arr(items));
            }
            loop {
                let val = parse_json_val(b, pos, depth + 1)?;
                items.push(val);
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(&b',') => *pos += 1,
                    Some(&b']') => {
                        *pos += 1;
                        return Some(SimpleJson::Arr(items));
                    }
                    _ => return None,
                }
            }
        }
        _ => {
            while *pos < b.len()
                && !matches!(b[*pos], b',' | b'}' | b']')
                && !b[*pos].is_ascii_whitespace()
            {
                *pos += 1;
            }
            Some(SimpleJson::Other)
        }
    }
}

#[cfg(test)]
mod chromium_import_tests {
    use super::*;

    #[test]
    fn imports_chromium_bookmarks_json_with_folders_and_dedup() {
        let dir = std::env::temp_dir().join(format!("kitbw_bm_json_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        let mut store = BookmarkStore::new_unloaded();
        let json = r#"{
            "roots": {
                "bookmark_bar": {
                    "type": "folder",
                    "name": "Bookmarks bar",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        {
                            "type": "folder",
                            "name": "Dev",
                            "children": [
                                { "type": "url", "name": "GitHub", "url": "https://github.com/" },
                                { "type": "url", "name": "Duplicate", "url": "https://github.com" },
                                { "type": "url", "name": "Bad", "url": "javascript:alert(1)" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        let summary = store.import_bookmarks_chromium_json(&dir, json).unwrap();
        assert_eq!(summary.imported_count, 2);
        assert_eq!(summary.duplicate_skipped, 1);
        assert_eq!(summary.invalid_skipped, 1);
        assert_eq!(summary.folder_count, 1);
        assert_eq!(store.entries()[0].title, "Rust");
        assert_eq!(store.entries()[1].folder, "Dev");
        let _ = fs::remove_dir_all(&dir);
    }
}
