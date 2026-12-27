use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_core::PCWSTR;

pub const PERMS_MAGIC: &str = "KITBW_PERMS";
pub const PERMS_FORMAT_VERSION: u32 = 1;
pub const PERMS_FILE_NAME: &str = "kitbw_permissions_v1.dat";
pub const PERMS_TMP_FILE_NAME: &str = "kitbw_permissions_v1.dat.tmp";
pub const MAX_PERMS_COUNT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SitePermissionKind {
    Camera,
    Microphone,
    Notifications,
}

impl SitePermissionKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Notifications => "notifications",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "camera" => Some(Self::Camera),
            "microphone" => Some(Self::Microphone),
            "notifications" => Some(Self::Notifications),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::Microphone => "Microphone",
            Self::Notifications => "Notifications",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Deny,
}

impl PermissionDecision {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePermissionEntry {
    pub origin: String,
    pub kind: SitePermissionKind,
    pub decision: PermissionDecision,
}

#[derive(Debug, Clone, Default)]
pub struct SitePermissionsStore {
    entries: Vec<SitePermissionEntry>,
    loaded: bool,
}

impl SitePermissionsStore {
    pub fn new_unloaded() -> Self {
        Self {
            entries: Vec::new(),
            loaded: false,
        }
    }

    pub fn ensure_loaded(&mut self, profile_dir: &Path, persist: bool) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if !persist {
            return;
        }
        let path = profile_dir.join(PERMS_FILE_NAME);
        let Ok(mut f) = File::open(path) else {
            return;
        };
        let mut raw = String::new();
        if f.read_to_string(&mut raw).is_err() {
            return;
        }
        self.entries = parse_permissions_str(&raw);
    }

    pub fn entries(&self) -> &[SitePermissionEntry] {
        &self.entries
    }

    pub fn get(&self, origin: &str, kind: SitePermissionKind) -> Option<PermissionDecision> {
        self.entries
            .iter()
            .find(|e| e.origin.eq_ignore_ascii_case(origin) && e.kind == kind)
            .map(|e| e.decision)
    }

    pub fn set(
        &mut self,
        profile_dir: &Path,
        origin: &str,
        kind: SitePermissionKind,
        decision: PermissionDecision,
        persist: bool,
    ) -> Result<(), String> {
        self.ensure_loaded(profile_dir, persist);
        let clean_origin = origin.trim().to_ascii_lowercase();
        if clean_origin.is_empty() {
            return Ok(());
        }
        let prev = self.entries.clone();
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.origin == clean_origin && e.kind == kind)
        {
            existing.decision = decision;
        } else {
            if self.entries.len() >= MAX_PERMS_COUNT {
                self.entries.remove(0);
            }
            self.entries.push(SitePermissionEntry {
                origin: clean_origin,
                kind,
                decision,
            });
        }
        if persist && let Err(err) = save_permissions_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }

    pub fn revoke_index(
        &mut self,
        profile_dir: &Path,
        index: usize,
        persist: bool,
    ) -> Result<(), String> {
        self.ensure_loaded(profile_dir, persist);
        if index >= self.entries.len() {
            return Ok(());
        }
        let prev = self.entries.clone();
        self.entries.remove(index);
        if persist && let Err(err) = save_permissions_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }

    pub fn reset_origin(
        &mut self,
        profile_dir: &Path,
        origin: &str,
        persist: bool,
    ) -> Result<(), String> {
        self.ensure_loaded(profile_dir, persist);
        let prev = self.entries.clone();
        self.entries
            .retain(|e| !e.origin.eq_ignore_ascii_case(origin));
        if persist && let Err(err) = save_permissions_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }

    pub fn reset_all(&mut self, profile_dir: &Path, persist: bool) -> Result<(), String> {
        self.ensure_loaded(profile_dir, persist);
        let prev = self.entries.clone();
        self.entries.clear();
        if persist && let Err(err) = save_permissions_atomic(profile_dir, &self.entries) {
            self.entries = prev;
            return Err(err);
        }
        Ok(())
    }
}

pub fn serialize_permissions(entries: &[SitePermissionEntry]) -> String {
    let mut out = format!("{PERMS_MAGIC}\t{PERMS_FORMAT_VERSION}\n");
    for e in entries.iter().take(MAX_PERMS_COUNT) {
        out.push_str(&format!(
            "PERM\t{}\t{}\t{}\n",
            e.origin,
            e.kind.as_tag(),
            e.decision.as_tag()
        ));
    }
    out
}

pub fn parse_permissions_str(raw: &str) -> Vec<SitePermissionEntry> {
    let mut lines = raw.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let mut hp = header.split('\t');
    if hp.next() != Some(PERMS_MAGIC)
        || hp.next().and_then(|v| v.parse::<u32>().ok()) != Some(PERMS_FORMAT_VERSION)
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines {
        if out.len() >= MAX_PERMS_COUNT {
            break;
        }
        let mut p = line.splitn(4, '\t');
        if p.next() != Some("PERM") {
            continue;
        }
        let (Some(o), Some(k), Some(d)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        if let (Some(kind), Some(decision)) = (
            SitePermissionKind::from_tag(k),
            PermissionDecision::from_tag(d),
        ) && !o.trim().is_empty()
        {
            out.push(SitePermissionEntry {
                origin: o.trim().to_ascii_lowercase(),
                kind,
                decision,
            });
        }
    }
    out
}

pub fn save_permissions_atomic(
    profile_dir: &Path,
    entries: &[SitePermissionEntry],
) -> Result<(), String> {
    let final_path = profile_dir.join(PERMS_FILE_NAME);
    let tmp_path = profile_dir.join(PERMS_TMP_FILE_NAME);
    let data = serialize_permissions(entries);
    let write_res = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| format!("Failed to open permissions tmp: {e}"))?;
        f.write_all(data.as_bytes())
            .map_err(|e| format!("Failed to write permissions tmp: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Failed to sync permissions tmp: {e}"))?;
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
        return Err(format!("Failed to replace permissions file: {err}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_site_permissions_persist_revoke_and_reset() {
        let dir = std::env::temp_dir().join(format!(
            "kitbw_perms_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");

        let mut store = SitePermissionsStore::new_unloaded();
        store
            .set(
                &dir,
                "https://example.com",
                SitePermissionKind::Camera,
                PermissionDecision::Allow,
                true,
            )
            .expect("set camera");
        store
            .set(
                &dir,
                "https://example.com",
                SitePermissionKind::Notifications,
                PermissionDecision::Deny,
                true,
            )
            .expect("set notif");

        let mut reloaded = SitePermissionsStore::new_unloaded();
        reloaded.ensure_loaded(&dir, true);
        assert_eq!(
            reloaded.get("https://example.com", SitePermissionKind::Camera),
            Some(PermissionDecision::Allow)
        );
        assert_eq!(
            reloaded.get("https://example.com", SitePermissionKind::Notifications),
            Some(PermissionDecision::Deny)
        );

        reloaded.revoke_index(&dir, 0, true).expect("revoke camera");
        assert_eq!(
            reloaded.get("https://example.com", SitePermissionKind::Camera),
            None
        );

        reloaded.reset_all(&dir, true).expect("reset all");
        assert!(reloaded.entries().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
