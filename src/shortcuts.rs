use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

use crate::bookmarks::{normalize_bookmark_url, sanitize_bookmark_title};

pub const SHORTCUTS_MAGIC: &str = "KITBW_SHORTCUTS";
pub const SHORTCUTS_FORMAT_VERSION: u32 = 1;
pub const MAX_SHORTCUTS_COUNT: usize = 8;
pub const MAX_SHORTCUTS_FILE_BYTES: u64 = 16 * 1024;
pub const SHORTCUTS_FILE_NAME: &str = "kitbw_shortcuts_v1.dat";
pub const SHORTCUTS_TMP_FILE_NAME: &str = "kitbw_shortcuts_v1.dat.tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTabShortcut {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub struct NewTabShortcutsStore {
    entries: Vec<NewTabShortcut>,
    loaded: bool,
}

impl NewTabShortcutsStore {
    pub fn new_unloaded() -> Self {
        Self {
            entries: Vec::new(),
            loaded: false,
        }
    }

    pub fn ensure_loaded(&mut self, profile_dir: &Path) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let path = profile_dir.join(SHORTCUTS_FILE_NAME);
        let Ok(meta) = fs::metadata(&path) else {
            return;
        };
        if !meta.is_file() || meta.len() > MAX_SHORTCUTS_FILE_BYTES {
            return;
        }
        let Ok(mut f) = File::open(&path) else {
            return;
        };
        let mut raw = String::new();
        if f.read_to_string(&mut raw).is_err() {
            return;
        }
        self.entries = parse_shortcuts_str(&raw);
    }

    pub fn entries(&self) -> &[NewTabShortcut] {
        &self.entries
    }

    pub fn add(&mut self, profile_dir: &Path, url: &str, title: &str) -> Result<usize, String> {
        self.ensure_loaded(profile_dir);
        if self.entries.len() >= MAX_SHORTCUTS_COUNT {
            return Err(format!(
                "Maximum of {MAX_SHORTCUTS_COUNT} new-tab shortcuts reached."
            ));
        }
        let clean_url = normalize_bookmark_url(url)?;
        let clean_title = sanitize_bookmark_title(title, &clean_url);
        let prev = self.entries.clone();
        self.entries.push(NewTabShortcut {
            url: clean_url,
            title: clean_title,
        });
        if let Err(err) = save_shortcuts_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(self.entries.len() - 1)
    }

    pub fn edit(
        &mut self,
        profile_dir: &Path,
        index: usize,
        url: &str,
        title: &str,
    ) -> Result<(), String> {
        self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Shortcut index out of range.".to_string());
        }
        let clean_url = normalize_bookmark_url(url)?;
        let clean_title = sanitize_bookmark_title(title, &clean_url);
        let prev = self.entries.clone();
        self.entries[index] = NewTabShortcut {
            url: clean_url,
            title: clean_title,
        };
        if let Err(err) = save_shortcuts_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }

    pub fn remove(&mut self, profile_dir: &Path, index: usize) -> Result<(), String> {
        self.ensure_loaded(profile_dir);
        if index >= self.entries.len() {
            return Err("Shortcut index out of range.".to_string());
        }
        let prev = self.entries.clone();
        self.entries.remove(index);
        if let Err(err) = save_shortcuts_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }

    pub fn move_by(
        &mut self,
        profile_dir: &Path,
        index: usize,
        delta: isize,
    ) -> Result<usize, String> {
        self.ensure_loaded(profile_dir);
        if index >= self.entries.len() || self.entries.len() <= 1 {
            return Ok(index);
        }
        let target = if delta < 0 {
            index.saturating_sub((-delta) as usize)
        } else {
            (index + delta as usize).min(self.entries.len() - 1)
        };
        if target == index {
            return Ok(index);
        }
        let prev = self.entries.clone();
        let item = self.entries.remove(index);
        self.entries.insert(target, item);
        if let Err(err) = save_shortcuts_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(target)
    }
}

pub fn serialize_shortcuts(entries: &[NewTabShortcut]) -> String {
    let mut out = format!("{SHORTCUTS_MAGIC}\t{SHORTCUTS_FORMAT_VERSION}\n");
    for e in entries.iter().take(MAX_SHORTCUTS_COUNT) {
        out.push_str(&format!("SC\t{}\t{}\n", e.url, e.title));
    }
    out
}

pub fn parse_shortcuts_str(raw: &str) -> Vec<NewTabShortcut> {
    let mut lines = raw.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let mut hp = header.split('\t');
    if hp.next() != Some(SHORTCUTS_MAGIC)
        || hp.next().and_then(|v| v.parse::<u32>().ok()) != Some(SHORTCUTS_FORMAT_VERSION)
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines {
        if out.len() >= MAX_SHORTCUTS_COUNT {
            break;
        }
        let mut parts = line.splitn(3, '\t');
        if parts.next() != Some("SC") {
            continue;
        }
        let (Some(u), Some(t)) = (parts.next(), parts.next()) else {
            continue;
        };
        if let Ok(clean_url) = normalize_bookmark_url(u) {
            out.push(NewTabShortcut {
                title: sanitize_bookmark_title(t, &clean_url),
                url: clean_url,
            });
        }
    }
    out
}

pub fn save_shortcuts_atomic(profile_dir: &Path, entries: &[NewTabShortcut]) -> Result<(), String> {
    let final_path: PathBuf = profile_dir.join(SHORTCUTS_FILE_NAME);
    let tmp_path: PathBuf = profile_dir.join(SHORTCUTS_TMP_FILE_NAME);
    let data = serialize_shortcuts(entries);
    let write_res = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| format!("Failed to open shortcuts tmp file: {e}"))?;
        f.write_all(data.as_bytes())
            .map_err(|e| format!("Failed to write shortcuts tmp file: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Failed to sync shortcuts tmp file: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    let tmp_w: Vec<u16> = tmp_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = final_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mv = unsafe {
        MoveFileExW(
            PCWSTR(tmp_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(err) = mv {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed to replace shortcuts file: {err}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_tab_shortcuts_crud_reorder_and_persistence() {
        let dir = std::env::temp_dir().join(format!(
            "kitbw_shortcuts_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");

        let mut store = NewTabShortcutsStore::new_unloaded();
        let i0 = store
            .add(&dir, "https://example.com", "Example")
            .expect("add 1");
        let i1 = store
            .add(&dir, "https://doc.rust-lang.org", "Rust Docs")
            .expect("add 2");
        assert_eq!(i0, 0);
        assert_eq!(i1, 1);

        store
            .edit(&dir, 0, "https://example.org", "Example Org")
            .expect("edit 0");
        let moved = store.move_by(&dir, 1, -1).expect("move left");
        assert_eq!(moved, 0);
        assert_eq!(store.entries()[0].title, "Rust Docs");
        assert_eq!(store.entries()[1].title, "Example Org");

        let mut reloaded = NewTabShortcutsStore::new_unloaded();
        reloaded.ensure_loaded(&dir);
        assert_eq!(reloaded.entries().len(), 2);
        assert_eq!(reloaded.entries()[0].url, "https://doc.rust-lang.org");

        reloaded.remove(&dir, 0).expect("remove 0");
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(reloaded.entries()[0].url, "https://example.org");

        let _ = fs::remove_dir_all(&dir);
    }
}
